"""One isolated Blender 5.3 compositor graph. The host owns all output files."""
import json
import math
from pathlib import Path
import warnings

import bpy

warnings.filterwarnings("ignore", category=DeprecationWarning)
ROOT = Path(__file__).resolve().parent


def socket(collection, key):
    if key.isdigit() and collection and collection[0].node.bl_idname == "CompositorNodeGroup":
        index = int(key)
        if index < len(collection):
            return collection[index]
    for item in collection:
        if item.identifier == key:
            return item
    raise ValueError(f"Socket '{key}' is unavailable for this node configuration")


def datablock(path, collection, name):
    with bpy.data.libraries.load(str(path), link=False) as (available, loaded):
        choices = getattr(available, collection)
        if not choices or (name and name not in choices):
            raise ValueError(f"Select a {collection} data block in {path.name}. Available: {', '.join(choices[:12])}")
        setattr(loaded, collection, [name or choices[0]])
    return getattr(loaded, collection)[0]


def check_group(group, seen):
    if group in seen:
        return
    seen.add(group)
    if group.bl_idname != "CompositorNodeTree":
        raise ValueError("Select a compositor node group")
    for node in group.nodes:
        if node.bl_idname == "CompositorNodeOutputFile":
            raise ValueError("Move File Output nodes outside the imported group into uv3D")
        if node.bl_idname == "CompositorNodeGroup" and node.node_tree:
            check_group(node.node_tree, seen)


def bind_data(n, node):
    kind = node["kind"]
    path = Path(node["path"]) if node["path"] else None
    name = node["params"]["datablock"]
    if node["asset"]:
        folder = Path(bpy.utils.system_resource("DATAFILES")) / "assets/nodes"
        n.node_tree = datablock(folder / "compositing_nodes_essentials.blend", "node_groups", node["asset"])
        return
    if kind == "CompositorNodeGroup":
        if not path:
            raise ValueError("Select a .blend file and compositor group")
        group = datablock(path, "node_groups", name)
        check_group(group, set())
        n.node_tree = group
    elif kind == "GeometryNodeInputFont":
        if path:
            n.font = bpy.data.fonts.load(str(path))
    elif kind == "GeometryNodeInputObject":
        n.object = datablock(path, "objects", name) if path else bpy.context.scene.camera
        if path:
            bpy.context.scene.collection.objects.link(n.object)
            n.object.hide_render = True
    elif kind == "CompositorNodeMask":
        if not path:
            raise ValueError("Select a .blend file containing the mask")
        n.mask = datablock(path, "masks", name)
    elif hasattr(n, "clip"):
        if not path:
            raise ValueError("Select a movie clip or a .blend file with tracking data")
        n.clip = (datablock(path, "movieclips", name) if path.suffix.lower() == ".blend"
                  else bpy.data.movieclips.load(str(path)))
    elif kind in {"CompositorNodeImage", "CompositorNodeCryptomatteV2"}:
        if not path:
            raise ValueError("Choose an image or multilayer Cryptomatte EXR")
        if kind == "CompositorNodeCryptomatteV2":
            n.source = "IMAGE"
        n.image = bpy.data.images.load(str(path))
    elif kind == "GeometryNodeImportText" and path:
        n.inputs[0].default_value = str(path)


def setup_node(tree, node):
    kind = node["kind"]
    n = tree.nodes.new(kind)
    params = node["params"]
    if hasattr(n, "bundle_items"):
        n.bundle_items.new("RGBA", "Image")
        n.bundle_items.new("FLOAT", "Mask")
    if hasattr(n, "format_items"):
        n.format_items.new("FLOAT", "Value")
    bind_data(n, node)
    for k, v in node["preset"].items():
        setattr(n, k, v)
    # Mode changes can rebuild sockets, so apply settings before sockets or links.
    for k, v in params["settings"].items():
        if kind == "CompositorNodeCryptomatteV2" and k == "source":
            continue
        if kind == "FunctionNodeInputMenu" and k == "value":
            continue
        if k.startswith("_") or k not in n.bl_rna.properties or k in bpy.types.Node.bl_rna.properties:
            raise ValueError("Invalid node property")
        setattr(n, k, v)
    for key, value in params["inputs"].items():
        item = socket(n.inputs, key)
        if item.enabled:
            item.default_value = value
    for key, value in params["outputs"].items():
        socket(n.outputs, key).default_value = value

    if params["curves"]:
        mapping = n.curve if kind == "CompositorNodeTime" else n.mapping
        mapping.initialize()
        for curve, points in zip(mapping.curves, params["curves"]):
            while len(curve.points) > 2:
                curve.points.remove(curve.points[1])
            curve.points[0].location = points[0]
            curve.points[-1].location = points[-1]
            for point in points[1:-1]:
                curve.points.new(*point)
        mapping.update()
    if params["ramp"]:
        elements = n.color_ramp.elements
        for index, (pos, color) in enumerate(params["ramp"]):
            element = elements[index] if index < 2 else elements.new(pos)
            element.position = pos
            element.color = color
    return n


def scene_setup(job):
    scene = bpy.context.scene
    camera = scene.camera
    for obj in list(scene.objects):
        if obj != camera:
            bpy.data.objects.remove(obj, do_unlink=True)
    view = job["camera"]
    camera.location = view["transform"]["translation"]
    camera.rotation_mode = "QUATERNION"
    camera.rotation_quaternion = job["rotation"]
    camera.data.sensor_fit = "VERTICAL"
    camera.data.angle = math.radians(view["fov"])
    if view["ortho"]:
        camera.data.type = "ORTHO"
        camera.data.ortho_scale = view["height"]
    scene.render.fps = job["fps"]
    scene.render.fps_base = 1.0
    scene.frame_set(job["frame"])
    # An empty camera render drives the headless compositor. Render Layers
    # has already been resolved by the host, using its chosen render engine.
    scene.render.engine = "CYCLES"
    scene.cycles.samples = 1
    scene.cycles.use_denoising = False
    scene.render.film_transparent = True
    scene.render.resolution_x, scene.render.resolution_y = job["size"]
    scene.render.resolution_percentage = 100
    scene.render.use_compositing = True
    scene.render.compositor_device = "CPU"
    scene.render.compositor_precision = "FULL"
    scene.render.image_settings.file_format = "OPEN_EXR"
    scene.render.image_settings.color_mode = "RGBA"
    scene.render.image_settings.color_depth = "32"
    tree = bpy.data.node_groups.new("uv3D", "CompositorNodeTree")
    scene.compositing_node_group = tree
    tree.interface.new_socket(name="Image", in_out="OUTPUT", socket_type="NodeSocketColor")
    return tree


def strip_sockets(tree, node, job):
    # Strip Info normally reads the implicit sequence modifier context.
    # Expose an explicit library strip when evaluating outside the VSE.
    start, end = job["range"]
    location, rotation, scale = (0, 0), 0.0, (1, 1)
    if node["path"]:
        params = node["params"]
        scene = datablock(Path(node["path"]), "scenes", params["datablock"])
        scene.frame_set(job["frame"])
        editor = scene.sequence_editor
        if not editor:
            raise ValueError("The chosen scene has no sequence editor")
        strip = editor.strips_all.get(params["strip"]) if params["strip"] else editor.active_strip
        if not strip:
            raise ValueError("Choose a video strip by name")
        start, end = strip.frame_final_start, strip.frame_final_end - 1
        if getattr(strip, "transform", None):
            transform = strip.transform
            location = (transform.offset_x, transform.offset_y)
            rotation = transform.rotation
            scale = (transform.scale_x, transform.scale_y)
    sockets = {}
    for label, frame in [("Start Frame", start), ("End Frame", end)]:
        value = tree.nodes.new("FunctionNodeInputInt")
        value.integer = frame
        sockets[label] = value.outputs[0]
    for label, vector in [("Location", location), ("Scale", scale)]:
        value = tree.nodes.new("FunctionNodeInputVector")
        value.vector_dimensions = 2
        value.vector = vector
        sockets[label] = value.outputs[0]
    value = tree.nodes.new("ShaderNodeValue")
    value.outputs[0].default_value = rotation
    sockets["Rotation"] = value.outputs[0]
    return sockets


def evaluate(job):
    if bpy.app.version[:2] != (5, 3):
        raise ValueError(f"Expected Blender 5.3, found {bpy.app.version_string}. Set UV3D_BLENDER to Blender 5.3.")
    tree = scene_setup(job)
    nodes = {}
    strips = {}

    def output_socket(key, name):
        if key in strips:
            return strips[key][name]
        return socket(nodes[key].outputs, name)

    has_size = bool(job["inputs"])
    for key in job["inputs"]:
        n = tree.nodes.new("CompositorNodeImage")
        n.image = bpy.data.images.load(str(ROOT / f"{key}.exr"))
        n.image.alpha_mode = "STRAIGHT"
        nodes[key] = n
    for node in job["nodes"]:
        try:
            if node["kind"] == "CompositorNodeSequencerStripInfo":
                strips[node["id"]] = strip_sockets(tree, node, job)
                continue
            n = setup_node(tree, node)
            nodes[node["id"]] = n
            if not has_size:
                size = None
                if node["kind"] == "CompositorNodeBlankImage":
                    size = n.inputs["Size"].default_value
                elif node["kind"] == "CompositorNodeImage":
                    size = n.image.size
                elif node["kind"] == "CompositorNodeMovieClip":
                    size = n.clip.size
                if size is not None and min(size) > 0:
                    if max(size) > 8192:
                        raise ValueError("Image exceeds the 8192 pixel render limit")
                    render = bpy.context.scene.render
                    render.resolution_x, render.resolution_y = size
                    has_size = True
            for key, source, output in node["links"]:
                a = output_socket(source, output)
                b = socket(n.inputs, key)
                if not a.enabled or not b.enabled:
                    raise ValueError(f"Inactive socket {a.name} or {b.name}. Check the operation and data type.")
                link = tree.links.new(a, b)
                if link is None or not link.is_valid:
                    raise ValueError(f"Cannot connect {a.type} to {b.type}")
        except Exception as exc:
            raise ValueError(f"{node['name']} · {exc}") from exc
    for node in job["nodes"]:
        if node["kind"] == "FunctionNodeInputMenu" and "value" in node["params"]["settings"]:
            nodes[node["id"]].value = node["params"]["settings"]["value"]

    target = job["nodes"][-1]
    result = output_socket(target["id"], target["output"])
    if not result.enabled:
        raise ValueError("Select an enabled output for this node's operation")
    if result.type == "STRING":
        text = tree.nodes.new("CompositorNodeStringToImage")
        tree.links.new(result, text.inputs[0])
        result = text.outputs[0]
    if result.type not in {"VALUE", "RGBA", "VECTOR", "BOOLEAN", "INT", "INT_VECTOR"}:
        raise ValueError(f"Connect the {result.type} output to another Blender node that produces a color or value")
    output = tree.nodes.new("NodeGroupOutput")
    tree.links.new(result, output.inputs[0])
    # save_render takes a literal path. render.filepath is a template and
    # interprets braces and number signs in the user's temporary directory.
    bpy.ops.render.render(write_still=False)
    bpy.data.images["Render Result"].save_render(str(ROOT / "output.exr"), scene=bpy.context.scene)
    if not (ROOT / "output.exr").is_file():
        raise ValueError("Blender produced no compositor image")


if __name__ == "__main__":
    try:
        evaluate(json.loads((ROOT / "request.json").read_text(encoding="utf-8")))
    except Exception as error:
        (ROOT / "failure.txt").write_text(str(error), encoding="utf-8")
        raise
