"""Refresh the compositor menu and socket metadata from Blender 5.3's local RNA.
Run blender -b --factory-startup --disable-autoexec -P scripts/compositor_catalog.py
from the repository root. No node implementation or .blend asset is copied.
"""
import ast
import json
from pathlib import Path
import re
import warnings

import bpy

warnings.filterwarnings("ignore", category=DeprecationWarning)
if bpy.app.version[:2] != (5, 3):
    raise RuntimeError("The compositor schema targets Blender 5.3")

tree = bpy.data.node_groups.new("Schema", "CompositorNodeTree")
bpy.context.scene.compositing_node_group = tree
menu = Path(bpy.utils.system_resource("SCRIPTS")) / "startup/bl_ui/node_add_menu_compositor.py"
source = ast.parse(menu.read_text(encoding="utf-8"))
types = {}
for group in source.body:
    if not isinstance(group, ast.ClassDef):
        continue
    category = group.name.removesuffix("_base").split("_")[-1].title()
    for arg in ast.walk(group):
        if isinstance(arg, ast.Constant) and isinstance(arg.value, str):
            if re.fullmatch(r"(?:Compositor|Shader|Geometry|Function)?Node[A-Z]\w+", arg.value):
                types.setdefault(arg.value, category)
types.update(CompositorNodeSwitch="Utilities", NodeReroute="Layout",
             CompositorNodeGroup="Group")

def choices(obj, key):
    # Dynamic enum item lists (especially menu sockets) aren't available in
    # enum_items. RNA reports their current identifiers on invalid assignment.
    try:
        setattr(obj, key, "__uv3d_list_items__")
    except (TypeError, ValueError) as error:
        if "not found in (" in str(error):
            values = ast.literal_eval("(" + str(error).split("not found in (", 1)[1])
            return list(values) if isinstance(values, tuple) else [values]
    return []


def default(obj, key):
    value = getattr(obj, key, None)
    if value is None or isinstance(value, bpy.types.ID):
        return None
    if isinstance(value, (str, bool, int, float)):
        return value
    try:
        return list(value)
    except TypeError:
        return None


def socket(s):
    data = dict(key=s.identifier, name=s.name or s.identifier, kind=s.type)
    if s.type == "MENU":
        data["options"] = choices(s, "default_value")
    value = default(s, "default_value")
    if value is not None:
        data["value"] = value
    if not s.enabled:
        data["hidden"] = True
    return data


def sockets(collection):
    available = [s for s in collection if s.identifier != "__extend__"]
    return [socket(s) for s in sorted(available, key=lambda a: not a.enabled)]


def properties(n, preset):
    fields = []
    skip = {"active_item_index", "active_index", "active_item", "add", "remove",
            "directory", "file_name", "socket_idname", "from_interop_id", "to_interop_id",
            "save_as_render", "use_file_extension", "layer", "view", "define_signature",
            "ui_shortcut", "is_active_output"}
    for p in n.bl_rna.properties:
        key = p.identifier
        if key in bpy.types.Node.bl_rna.properties or key in skip or key in preset or p.is_readonly:
            continue
        if p.type in {"POINTER", "COLLECTION"}:
            continue
        value = default(n, key)
        if value is None:
            continue
        data = dict(key=key, name=p.name or key, kind=p.type, value=value)
        if p.type == "ENUM":
            data["options"] = choices(n, key)
        fields.append(data)
    return fields


def entry(identifier, category, label=None, *, preset=None, asset=None, suffix=""):
    preset = preset or {}
    n = tree.nodes.new(identifier)
    if asset:
        n.node_tree = asset
    for key, value in preset.items():
        setattr(n, key, value)
    if hasattr(n, "bundle_items"):
        for channel in ["Image", "Mask"]:
            n.bundle_items.new("RGBA" if channel == "Image" else "FLOAT", channel)
    if hasattr(n, "format_items"):
        n.format_items.new("FLOAT", "Value")
    data = dict(id=identifier + suffix, name=label or n.bl_label, category=category,
                inputs=sockets(n.inputs), outputs=sockets(n.outputs), settings=properties(n, preset))
    if preset:
        data["preset"] = preset
    if asset:
        data["asset"] = asset.name
    for prop in ["mapping", "curve"]:
        if hasattr(n, prop):
            curve = getattr(n, prop)
            curve.initialize()
            data["curves"] = [[list(p.location) for p in channel.points] for channel in curve.curves]
    if identifier == "CompositorNodeSwitch":
        data["name"] = "Switch (Legacy)"
    if identifier == "CompositorNodeSwitchView":
        data["name"] = "Switch Stereo View"
    if identifier in {"CompositorNodeOutputFile", "NodeGroupOutput", "NodeGroupInput",
                      "CompositorNodeRLayers"}:
        data["inputs"] = [dict(key="Image", name="Render" if identifier.endswith("RLayers") else "Image", kind="RGBA")]
    if identifier in {"NodeGroupInput", "CompositorNodeRLayers"}:
        data["outputs"] = [dict(key="Image", name="Image", kind="RGBA")]
    if identifier == "CompositorNodeGroup" and not asset:
        data["inputs"] = [dict(key=str(i), name="Input " + str(i+1), kind="CUSTOM") for i in range(8)]
        data["outputs"] = [dict(key=str(i), name="Output " + str(i+1), kind="CUSTOM") for i in range(8)]
    if identifier in {"ShaderNodeValue", "CompositorNodeRGB", "CompositorNodeNormal"}:
        data["constant"] = True
    if identifier == "NodeImplicitConversion":
        data["name"] = "Implicit Conversion"
    tree.nodes.remove(n)
    return data


catalog = []
for identifier, category in sorted(types.items()):
    if identifier == "ShaderNodeMix":
        for variant, kind, section in [("Float", "FLOAT", "Math"), ("Color", "RGBA", "Color"),
                                       ("Vector", "VECTOR", "Vector"), ("Rotation", "ROTATION", "Rotation")]:
            catalog.append(entry(identifier, section, "Mix " + variant,
                                 preset={"data_type": kind}, suffix=":" + kind))
    elif identifier == "ShaderNodeMapRange":
        catalog.append(entry(identifier, "Math", "Map Range", preset={"data_type": "FLOAT"}))
        catalog.append(entry(identifier, "Vector", "Map Range (Vector)",
                             preset={"data_type": "FLOAT_VECTOR"}, suffix=":VECTOR"))
    else:
        catalog.append(entry(identifier, category))

assets = Path(bpy.utils.system_resource("DATAFILES")) / "assets/nodes/compositing_nodes_essentials.blend"
with bpy.data.libraries.load(str(assets), assets_only=True) as (available, loaded):
    loaded.node_groups = sorted(available.node_groups)
for group in loaded.node_groups:
    if group and group.bl_idname == "CompositorNodeTree":
        catalog.append(entry("CompositorNodeGroup", "Essentials", group.name,
                             asset=group, suffix=":" + group.name))

catalog.sort(key=lambda item: (item["category"], item["name"]))
assert len({n["id"] for n in catalog}) == len(catalog)
out = Path(__file__).resolve().parents[1] / "src/render/blender/catalog.json"
out.parent.mkdir(exist_ok=True)
out.write_text("[\n" + ",\n".join(json.dumps(item, allow_nan=False, ensure_ascii=False,
               separators=(",", ":")) for item in catalog) + "\n]\n", encoding="utf-8")
print("Exported", len(catalog), "node definitions to", out)
