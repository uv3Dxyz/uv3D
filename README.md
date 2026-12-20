# uv3D

uv3D is a native Rust prototype for procedural modeling. The first milestone connects a 3D viewport, a node editor and a properties panel in one resizable window.

## Run

Use Rust 1.95 or newer, Cargo and a graphics driver with Vulkan support. The app uses egui through eframe and selects only the Vulkan backend of wgpu.

```sh
cargo run --release
```

The starter graph is **Torus Knot → Transform → Material**. The eye on Material is on, so the viewport shows the shaded result. Drag **Tube radius** in Node Properties to reshape it. Select **Material** to change the color or roughness.

## Project files

| File menu | Shortcut | Action |
|---|---|---|
| New Project | **Ctrl+N** | Start with an empty graph, default workspace and fresh undo history. |
| Open Project… | **Ctrl+O** | Open a `.uv` project or an older `.uv3d` file. |
| Open Recent | | Choose from the last ten successfully opened or saved projects. Hover for the full path. **Clear Recent** keeps the files on disk. |
| Save | **Ctrl+S** | Choose a `.uv` file the first time, then update the current file. Saving a legacy project asks for a new `.uv` destination. |
| Save As… | **Ctrl+Shift+S** | Choose a new file. Subsequent saves go to that file. |

An asterisk in the title bar marks unsaved edits to the graph, camera, layout or tool settings. Finish or cancel active transforms, brush strokes and node placement before saving. Creating a project, opening another one or closing the app with unsaved edits brings up **Save**, **Don't Save** and **Cancel**. A failed or cancelled save leaves your work open.

Project files use versioned JSON. They store the graph, node positions, connections, names, visibility, parameters and all attribute values, including inactive resolutions and edits to loaded masks. You can reopen a project without the original attribute files. **Reload** still uses the path recorded on a Load Attribute node.

The project also restores the panel layout, camera, editor pan and zoom, grid, snapping, overlays, modes, selections and paint settings. Opening a project starts a fresh undo history. An invalid file leaves the current project in place.

Click the active node's name at the top of **Node Properties** to rename it. **Enter** confirms and **Esc** cancels. Adding, duplicating or renaming a node automatically resolves conflicts with a numbered suffix such as **Cube.001** or **Cube.002**. Connections follow node IDs, so renaming keeps all wires intact.

## Join a cube to the starter mesh

1. Choose **Add → Cube**. Set its edge length with **Size**.
2. With Cube selected, choose **Add → Transform** and set **Translation X** to **4 m**. Press **F** over the viewport to frame both meshes.
3. Choose **Add → Join Mesh**. It connects the visible nodes and switches their individual previews off. Each input keeps its transform and material.
4. To include another mesh, drag its bottom socket to the empty socket on top of Join Mesh. Another socket appears when all inputs are occupied. Turn off the new source’s eye to display it only through the join.

Join Mesh combines geometry into one indexed mesh. Overlapping surfaces and separate vertices are preserved. A modifier after the join affects the entire result.

## Edit a mesh

1. In **Object Mode**, click a mesh in the viewport. The Node Editor selects the visible node that produced it. For example, clicking the starter mesh selects Material. Clicking either part of a joined mesh selects Join Mesh.
2. Press **Tab** over the viewport to enter Edit Mode. Choose **1** for vertices, **2** for edges or **3** for faces. The viewport toolbar also offers all three modes.
3. Click an element, **Shift+click** to toggle individual elements, or drag a box from empty space. **Shift+drag** adds to the selection. The box selects visible vertices, edge midpoints or face centers. **A** selects all elements in the current mode except those hidden with **H** or **Shift+H**.
4. On a source, Join Mesh or Material, press **G** to move the selection, **R** to rotate or **S** to scale. Move the pointer to preview the result. Left-click or press **Enter** to confirm. Right-click or press **Esc** to cancel. The resulting Transform node becomes active. Its Edit Mode shortcuts control the pivot. You can still drag selected elements directly to make another masked edit.
5. Press **Tab** to return to Object Mode. Use the same transform shortcuts on selected visible objects. **Ctrl+drag** is a shortcut for moving an object.

### Viewport selection tools

Choose a tool on the left of the viewport, or press its key over the viewport. The tool stays active until you switch. These tools work in Object Mode, mesh Edit Mode and Attribute Edit Mode. Paint Mode keeps its own brushes.

| Tool | Key | Use |
|---|---|---|
| Tweak | **T** | Click to select. Drag an object or mesh element to move it through a Transform node. Attribute Edit Mode only changes the selection. |
| Select Box | **B** | Drag a rectangle. This is the default. Start in empty space to avoid dragging a selected element or gizmo. |
| Select Circle | **C** | Click or sweep across visible geometry. Set the radius beside the tool or press **[** and **]**. |
| Select Lasso | **Shift+L** in Edit Mode, **L** in Object Mode | Trace a freehand outline. The last point connects back to the first on release. |

Hold **Shift** while dragging to add to the selection or **Ctrl** while dragging to subtract. In Object Mode with Select Box, **Ctrl+drag** starting on a mesh still moves it. Start the box on empty space to subtract. **Esc** or right-click cancels a selection drag. Box and Lasso test vertices, edge midpoints and face centers. Circle also picks edges and faces crossed by the stroke.

Press **Alt+Z** over the viewport or click the overlapping squares beside the grid button to toggle **X-Ray**. The mesh becomes translucent and hidden elements appear fainter. In Edit Mode, click a vertex, edge or face center dot to pick it through the mesh. Box, Circle and Lasso reach all layers, including overlapping objects in Object Mode. Projects remember X-Ray. Paint Mode keeps its usual surface picking.

**Ctrl+I** inverts the selection and **Alt+A** clears it. These shortcuts act on the panel under the pointer. In Edit Mode, inversion includes every element in the current domain of the edited mesh, even those behind other faces. In Object Mode it acts on visible objects. In the Node Editor it acts on all nodes.

### Connected selections

These shortcuts work in mesh and Attribute Edit Mode. Try them on the starter torus knot with **2** for edges.

| Shortcut | Action |
|---|---|
| **L** | Add the connected geometry under the pointer to the selection. Hover an element or the surface of a face. |
| **Ctrl+L** | Extend the selection to every connected component that contains a selected element. |
| **Alt+click** an edge | Follow an edge loop through successive vertices. Loops stop at ambiguous corners. |
| **Ctrl+Alt+click** an edge | Select an edge ring by crossing each quad to its opposite edge. |
| **Ctrl+click** an element | Extend the selection along the shortest path from the active element. Click again with Ctrl held to continue from the new endpoint. |
| **Ctrl+Numpad +** | Grow the selection by one layer of neighbors. |
| **Ctrl+Numpad −** | Remove one layer from the selection boundary. A fully selected closed mesh has no boundary to remove. |

Hold **Shift** with either loop or ring selection to add it or remove it if already selected. Vertex mode selects the endpoints of the traversed edges. Face mode selects the strip of quads across the clicked edge.

Click a starting element before using **Ctrl+click**, or use the first **Ctrl+click** to start a path. Paths use distances along the transformed mesh and stay within the same connected part of a Join. If the entire path is already selected, **Ctrl+click** removes the clicked element. Vertices connect along edges, edges meet at vertices, and faces connect across shared edges. Growing and shrinking use those same connections.

### Hide and reveal in Edit Mode

Press **H** to hide selected elements or **Shift+H** to isolate the selection by hiding everything else. **Alt+H** reveals everything and adds the newly revealed elements to the selection. For example, hover over one part of a Join, press **L**, then **Shift+H** to work on that part alone.

Hiding a vertex also hides its incident edges and faces. Hiding an edge hides the faces that use it. Shared boundaries remain when you hide a face. Hidden geometry stays out of picking, snapping and connected selections, even with X-Ray enabled. These commands work in mesh and Attribute Edit Mode and leave node outputs and stored attribute values intact. Projects remember hidden geometry while editing. Returning to Object Mode clears the node's temporary hiding.

### Transform orientation and numeric input

Choose **Global** for world axes or **Local** for the active object's rotated axes in the viewport. The gizmo and keyboard transforms use this orientation in both Object and Edit modes.

After **G**, **R** or **S**, press **X**, **Y** or **Z** to lock to an axis. **Shift** with the axis key excludes that axis. Repeat the shortcut to switch orientation for this operation. A third press removes the constraint. With the default Global orientation, the first press is global and the second is local. With Local selected, the order reverses. The viewport shows the current orientation, constraint and value.

| Key sequence | Result |
| --- | --- |
| `G X -2.5 Enter` | Move 2.5 m along negative X. |
| `G X X 2 Enter` | With Global selected, move 2 m along the object's local X axis. |
| `R Z 90 Enter` | Rotate 90° around Z. |
| `S Shift+Z 2 Enter` | Double X and Y while keeping Z unchanged. |
| `G Shift+Z 2 Tab -1 Enter` | Move 2 m along X and −1 m along Y. |
| `S Z 0 Enter` | Flatten the selection along Z at the chosen pivot. |

Type a signed number to override the pointer and snapping. **Tab** cycles through the allowed axes in X, Y, Z order. One scale factor applies to all allowed axes until you enter separate factors. **Backspace** edits the current value and **Delete** clears numeric input.

Free movement follows the view plane and free rotation uses the view axis. When you exclude a rotation axis, its Euler angle stays at zero. Vertical and horizontal pointer movement control the two remaining angles, or you can type them separately.

### Pivot point

Use the menu beside **Global / Local** to choose the center for rotation and scaling. A Transform node uses its translated pivot as its object origin. When editing that pivot, **G** and **R** always act on the node's own pivot.

| Pivot | Object Mode | Mesh selection |
| --- | --- | --- |
| **Median Point** (default) | Average of the selected object origins | Average of the selected vertices, counting shared vertices once |
| **Individual Origins** | Each object turns or scales around its own origin | Each connected group of selected elements uses its own center |
| **Active Element** | Origin of the last selected object | Center of the last selected vertex, edge or face |
| **3D Cursor** | Cursor position | Cursor position |

**Shift+right-click** to place the 3D cursor on a visible surface. In empty space the cursor keeps its current depth. Open the pivot menu to enter exact X, Y and Z coordinates or reset the cursor to the world origin. Moving the cursor leaves previously confirmed transforms unchanged.

For a shared pivot, Local uses the active object's axes. Individual Origins uses each object's own local axes for constrained transforms. Join Mesh counts as one object with a new local frame and an origin at the average of its part origins.

### Transform gizmo

Select a visible object or mesh elements, then choose **Move**, **Rotate** or **Scale** on the left of the viewport. Drag an arrow, ring or square along the red X, green Y or blue Z axis. For Move and Scale, drag a colored plate to use the other two axes or the center circle to transform freely. The white outer rotation ring turns the selection around the view axis.

Release to confirm or press **Esc** to cancel. Click the active tool again to hide the gizmo. The keyboard shortcuts work with the gizmo hidden.

### Viewport snapping

Click the viewport magnet or press **Shift+Tab** over the viewport to toggle snapping. Hold **Ctrl** during a keyboard transform or gizmo drag to temporarily reverse the setting. Release **Ctrl** to restore it. Viewport snapping starts off and works independently of the Node Editor grid.

Open the arrow beside the magnet to choose one target.

| Target | Behavior |
| --- | --- |
| **Increment** | Round movement, rotation and scaling to adjustable steps. Defaults are 0.5 m, 5° and 0.1×. Steps are relative to the starting transform. |
| **Vertex** | Snap to a nearby visible vertex. |
| **Edge** | Use the closest point on a visible mesh edge. |
| **Edge Midpoint** | Snap halfway along the edge in 3D space. |
| **Face** | Use the nearest visible surface under the pointer. |

A mint ring marks the geometry target. **G** moves the pivot to the target along the allowed axes. For **R** and **S**, start with the pointer near a selected vertex. That vertex sets the reference direction or distance from the pivot. Moving geometry is excluded from targets. In Edit Mode you can snap to stationary elements of the same mesh.

### Viewport overlays

Click **Show Overlays** (the overlapping circles) to hide or restore the grid, wire overlay, selection markings, 3D cursor and readouts together. The arrow beside it controls three readouts independently.

- **General Info** shows the active node and the Edit Mode selection.
- **Statistics** shows visible vertex, edge, face and triangle counts.
- **Performance** shows measured frames per second and average milliseconds per frame. It requests continuous redraws while visible.

The transform gizmo and active snap feedback stay available with overlays hidden.

### Transform nodes and masks

Select a **Transform** node in the graph and move the pointer over the viewport. **Tab** switches between two sets of controls.

| Mode on Transform | G | R | S |
| --- | --- | --- | --- |
| Object Mode | Move the node's output | Rotate about the pivot | Scale about the pivot |
| Edit Mode | Move the pivot | Rotate the pivot axes | No action |

Both modes update the same node and keep its connections, including any mask. The gizmo follows the same controls. In Edit Mode, **Pivot Location** and **Pivot Rotation** appear first in Node Properties. You can snap the pivot to the mesh itself without selecting any elements. The small colored axes show its orientation even with Global constraints.

Pivot Location is the center before the node's translation. Pivot Rotation sets the axes for rotation and scale, in XYZ degrees. Changing either pivot field keeps the transform values and re-evaluates the mesh with the new pivot. For example, on a fresh cube Transform, press **Tab**, **G X 1 Enter**, then **Tab** and **R Z 90 Enter** to turn the cube around the center of its right face.

Starting on a source, Join Mesh or Material creates a **Transform** node. In Object Mode it affects the entire mesh. For a mesh selection, the original mesh feeds both **Attribute** and **Transform** through their green inputs. Attribute sends its selection to the orange mask input on Transform.

An **Attribute** stores values on vertices, edges or faces. **Boolean** masks default to false. **Float** masks store weights from 0 to 1. A weight of 0.25 moves a vertex one quarter of the way to its transformed position. A vertex shared by several edges or faces uses their highest weight once. Converting a Float mask to Boolean makes every nonzero value true.

To save a selection separately, select elements in Edit Mode and choose **Add → Attribute** in the Node Editor. **Show selection** restores it on the input mesh. Change the selection, click the Attribute node again and choose **Capture selection** to replace the saved values. With Attribute selected, adding **Transform** connects both its mesh and mask automatically.

Select Attribute to inspect the selection type, vertex count and any individual origins. Select Transform to change orientation, translation, rotation, scale or the pivot. Local axes follow upstream rotations. When editing an existing Transform, viewport gestures are converted into its current orientation. **Ctrl+Z** undoes each confirmed operation and any mask created with it in one step.

Masks identify elements by source, join input path and mesh resolution. Changing a tube’s resolution sets the mask aside until that resolution returns. Disconnecting the **green mesh input on Attribute** leaves its saved selection intact and temporarily disables the masked transform. Reconnecting a matching mesh restores it. Disconnecting the **orange mask input on Transform** applies the transform to the entire mesh. Edits on Join Mesh leave its input nodes intact.

### Save and load attributes

1. Select an **Attribute** node with a selection or painted weights. Right-click the Node Editor, search for **Save Attribute** and place it. Its orange input connects to the selected attribute. Click **Save JSON…** in Node Properties and choose a file on your computer.
2. Select the destination mesh and add **Load Attribute**. Check that the mesh connects to its green input, then click **Load JSON…** and choose the file. The mesh can come from another graph. Use the same primitive layout, tube segment and side counts, and Join Mesh input order. Values follow element indices, so swapping two identical inputs also swaps which part receives each mask.
3. Use **Edit Mode** or **Paint Mode** on the loaded node, or connect its orange output to a Transform mask. Adding **Transform** with **Load Attribute** selected connects both inputs automatically.

The JSON file stores one attribute at the current mesh resolution. It includes the domain, Boolean or Float type, nonzero values and any individual origins. **Reload** replaces edits with the file contents. A failed load keeps the previous values. To write edits to disk, connect **Save Attribute** to **Load Attribute** and click **Save JSON…**. Undo affects the graph and leaves files on disk unchanged.

### Editing and painting attributes

Select a mesh node and add **Attribute**. With the Attribute node selected, choose **Edit Mode** or **Paint Mode** in Node Properties or the viewport mode menu. Both modes show the input mesh without changing visibility in the graph. Use **Done** or **Tab** over the viewport to return to the result.

- Set **Domain** and **Data type** in Node Properties. While the attribute is empty, **1**, **2** and **3** switch its domain between vertices, edges and faces. Once values are stored, the domain stays fixed. **Clear all** resets values across all saved mesh resolutions and unlocks the domain.
- In **Edit Mode**, click, Shift-click, drag a selection box or press **A**. Set **Value** and click **Assign** or press **Enter**. **Remove** or **Delete** resets only the selected elements. Selection is independent of the stored values.
- In **Paint Mode**, choose a brush in the viewport header or Node Properties and left-drag over visible elements. Hold **Shift** to smooth or **Ctrl** to erase. Releasing the modifier restores the chosen brush, even during a stroke. **Esc** or right-click cancels the stroke. **Ctrl+Z** undoes the entire stroke.
- Blue indicates zero, teal indicates half weight and yellow indicates full weight. Vertex values blend across the surface. On a coarse mesh such as a cube, paint near its vertices or choose the face domain to paint whole faces. **W** reveals the wire overlay and vertex targets.

| Brush | Float | Boolean |
| --- | --- | --- |
| Draw | Blend toward **Value**. | Set the chosen true or false value. |
| Add | Increase by **Amount**, up to 1. | Set to true. |
| Subtract | Decrease by **Amount**, down to 0. | Set to false. |
| Smooth | Blend toward the average of each element and its neighbors. | Use the majority of neighboring values. Ties keep the current value. |

Smooth follows mesh connectivity. Vertices share an edge, edges meet at a vertex and faces share a boundary edge. Separate parts of a Join Mesh stay independent.

Press **F** to adjust radius or **Shift+F** to adjust strength. Move the pointer closer to or farther from the center of the ring. Left-click or **Enter** accepts the preview. Right-click or **Esc** restores the original setting. **[** and **]** also resize the brush.

#### Symmetry and falloff

The viewport and Node Properties share the same paint settings for each Attribute node. Toggle **X**, **Y** and **Z** independently to reflect the brush across the mesh's local origin. Two axes give four brush positions and all three give eight. A joined mesh uses one origin at the average of its input origins. Purple rings preview the reflections. Mirrored strokes can reach the far side of the mesh. Where the rings overlap, each element receives the strongest influence once.

Open the **Falloff** curve beside the symmetry buttons to set how strength changes from the center to the rim. Choose **Smooth**, **Linear**, **Sharp**, **Sphere**, **Root** or **Constant**. Choose **Custom** to drag three points vertically at 25%, 50% and 75% of the radius. The curve stays level or decreases toward the rim. **Reset** restores the original curve settings.

Float attributes default to **Smooth** with a full-strength inner quarter. Boolean masks default to **Constant**. On a Boolean mask, strength and falloff control the fraction of elements painted using a repeatable pattern. Use **Constant** at full strength to affect every element under the brush.

Each mesh node remembers its mode when you switch nodes. Editing a hidden node temporarily previews that output alone. Switching back to Object Mode restores the normal previews. Changing visibility explicitly takes priority over this local preview.

## Controls

| Area | Action |
| --- | --- |
| Layout | The viewport fills the left side. The Node Editor sits above Node Properties on the right. Drag either divider to resize. Use **Viewport** or **Nodes** to focus on one editor, then **Layout** to return. |
| 3D Viewport | Middle-drag to orbit, **Shift+middle-drag** to pan and scroll to zoom in either mode. Click an axis to align the camera. |
| Viewport display | Use the projection menu to switch between perspective and orthographic. Press **Shift+G** for the grid or **W** for mesh edges. |
| Node Editor | Nodes flow from top to bottom. Middle-drag or right-drag the background to pan. Scroll to zoom. |
| Select | Left-drag on empty canvas to select every node the box touches. **Shift+drag** adds to the selection. **Shift+click** toggles a node. Click empty canvas to clear the selection. |
| Move | Drag any selected node to move the group. The node you grab snaps to the grid and the others keep their spacing. Node Properties shows the selection count and edits the active node. |
| Duplicate and delete | **Shift+D** starts placing copies of the selection. Connections within the group are copied and outside inputs stay linked. **Delete** removes the selection and bypasses chains of single-input modifiers. Each action can be undone in one step. |
| Find and add | Right-click the canvas or a node, press **Tab** over the canvas, or click **Add**. Type part of a name or initials such as **JM** for Join Mesh. Use **↑** and **↓** to highlight a result, then **Enter** to add it. You can also click a result. **Esc** cancels. |
| Placement | After **Shift+D** or choosing a result from the right-click or **Tab** menu, move the pointer over the canvas and left-click to place. Right-click or **Esc** restores the previous graph and selection. The **Add** button retains automatic placement. New modifiers connect after the active node. |
| Visibility | Click a node’s eye to show or hide its preview. **Ctrl+click** the eye to show only that node. Hidden nodes still feed downstream nodes. |
| Grid snapping | The magnet toggles snapping. Use the arrow beside it to change **Grid width** and **Grid height** independently. New and dragged nodes snap by their centers. The default spacing is 20 × 20 graph units. |
| Connections | Drag from a node’s bottom output socket to the next node’s top input socket. Right-click an input to disconnect it. |
| Node Properties | Drag values, click the arrows to step, or type a value and press Enter. Click a node under **Connections** to inspect it. |
| Shortcuts | **F** frames the mesh or graph under the pointer. Use the viewport's frame button in Paint Mode. **Ctrl+Z** undoes a graph edit and **Ctrl+Y** redoes it. **F1** toggles the controls guide. |

## Development

- `src/graph.rs` defines the graph, checks connections for cycles and evaluates visible branches and their inputs.
- `src/project.rs` handles project files and keyboard shortcuts. `src/files.rs` replaces a saved file only after the new data has been written successfully.
- `src/attribute_file.rs` reads, validates and writes versioned JSON attribute files.
- `src/geometry.rs` builds and joins indexed cubes and tubes. Tube winding ratios reduce to a single closed path. Extreme dimensions can cause self-intersections.
- `src/viewport/` handles object and element picking, mesh selection and interactive transforms. The renderer and picker share the evaluated mesh.
- `src/renderer.rs` and `src/viewport.wgsl` draw the grid, mesh, selection outlines, wire overlay and vertex handles. Geometry buffers are reused when only the camera, transform or material changes.
- `src/main.rs`, `src/ui.rs`, `src/viewport.rs`, `src/nodes.rs`, `src/nodes/menu.rs` and `src/properties.rs` handle the window, layout and interaction.

The current renderer provides an interactive solid preview. Workbench, EEVEE, Cycles and 2D editing are future work.

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```
