"""Check the Blender 5.3 socket catalog and render previewable nodes in isolation.

Run from the repository root with:
blender -b --factory-startup --disable-autoexec --python-exit-code 1 -P scripts/check_compositor.py
"""
import json
from pathlib import Path
import tempfile
import runpy

import bpy

directory = Path(__file__).resolve().parents[1] / "src/render/blender"
worker = runpy.run_path(str(directory / "worker.py"))
catalog = json.loads((directory / "catalog.json").read_text(encoding="utf-8"))
blank = next(n for n in catalog if n["id"] == "CompositorNodeBlankImage")
external = {
    "CompositorNodeImage", "CompositorNodeMask", "CompositorNodeTrackPos",
    "CompositorNodePlaneTrackDeform", "CompositorNodeKeyingScreen",
    "CompositorNodeMovieClip", "CompositorNodeMovieDistortion", "CompositorNodeStabilize",
    "CompositorNodeCryptomatteV2", "GeometryNodeImportText",
}
adapters = {
    "CompositorNodeRLayers", "NodeGroupInput", "NodeGroupOutput",
    "CompositorNodeViewer", "CompositorNodeOutputFile", "CompositorNodeGroup",
}


def describe(entry):
    return dict(id=1, kind=entry["id"].split(":")[0], name=entry["name"],
                preset=entry.get("preset", {}), links=[], asset=entry.get("asset"),
                path=None, params=dict(datablock="", inputs={}, settings={}, outputs={},
                                       ramp=[], curves=entry.get("curves", [])),
                output=entry["outputs"][0]["key"])


def verify(entry, root):
    node = describe(entry)
    tree = bpy.data.node_groups.new("Check", "CompositorNodeTree")
    try:
        if node["kind"] in external:
            actual = tree.nodes.new(node["kind"])
        else:
            actual = worker["setup_node"](tree, node)
        for side in ["inputs", "outputs"]:
            for field in entry[side]:
                worker["socket"](getattr(actual, side), field["key"])
    finally:
        bpy.data.node_groups.remove(tree)
    if node["kind"] in external or entry["outputs"][0]["kind"] not in {
        "RGBA", "INT_VECTOR", "INT", "BOOLEAN", "VECTOR", "VALUE", "STRING"
    }:
        return 0
    source = describe(blank)
    source["id"] = 2
    source["params"]["inputs"] = {"Size": [40, 24], "Color": [0.5, 0.2, 0.1, 1.0]}
    nodes = [node]
    if node["kind"] == "CompositorNodeBlankImage":
        node["params"]["inputs"] = source["params"]["inputs"]
    elif entry["inputs"] and entry["inputs"][0]["kind"] == "RGBA":
        nodes.insert(0, source)
        node["links"].append([entry["inputs"][0]["key"], 2, "Image"])
    target = root / "output.exr"
    target.unlink(missing_ok=True)
    job = dict(size=[40, 24], camera=dict(transform=dict(translation=[0, -9, 0]),
               fov=40, ortho=False), frame=7, fps=24, inputs=[], nodes=nodes,
               range=[1, 250], rotation=[1, 0, 0, 0])
    worker["evaluate"](job)
    if target.stat().st_size == 0:
        raise RuntimeError("Empty result")
    return 1


with tempfile.TemporaryDirectory() as temp:
    root = Path(temp)
    worker["evaluate"].__globals__["ROOT"] = root
    checked = rendered = 0
    for entry in catalog:
        if entry["id"] in adapters:
            continue
        try:
            rendered += verify(entry, root)
            checked += 1
        except Exception as error:
            raise RuntimeError(f"{entry['id']} failed") from error
    print(f"Checked {checked} Blender socket definitions and rendered {rendered} isolated previews")
