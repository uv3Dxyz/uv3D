# uv3D

uv3D is a native Rust prototype for procedural modeling. Arrange 3D viewports, node editors and properties panels in one resizable window.

## Run

Use Rust 1.95 or newer, Cargo and a graphics driver with Vulkan support. The app uses egui through eframe and selects only the Vulkan backend of wgpu.

```sh
cargo run --release
```

**View → VSync** synchronizes redraws with the monitor by default. Turn it off to test uncapped rendering where supported. This setting lasts for the current session. Disabling it can cause screen tearing and higher GPU use. Enable **Performance** in the viewport overlay menu to display frame timing.

The starter graph is **Torus Knot → Transform → Material**. The eye on Material is on, so the viewport shows the shaded result. Drag **Tube radius** in Node Properties to reshape it. Select **Material** to change the color or roughness.

## Arrange panels

Each workspace tab (**Layout**, **Viewport** and **Nodes**) keeps its own arrangement in the project. Click the icon at the left of a panel header or right-click its title to open the panel menu.

- **Change editors** by choosing **3D Viewport**, **Node Editor** or **Node Properties**.
- **Split** by dragging a corner inward. Drag sideways for columns or up and down for rows. The menu also offers **Split Vertical** and **Split Horizontal** for equal halves. Enlarge the panel if a direction is unavailable.
- **Resize** by dragging a divider. Double-click it to balance the two sides.
- **Maximize** the panel under the pointer with **Ctrl+Space**. Press it again or click the layout icon in the top left to restore the previous arrangement. Maximizing is temporary and leaves the saved layout intact.
- **Move** by dragging the header or its icon onto another panel. Drop near an edge to dock there or in the center to swap. The purple preview shows the drop location. Press **Esc** to cancel.
- **Join** by dragging a corner across a shared divider until **Join panels** appears. The panel you dragged from closes. You can also choose **Close Panel** from its menu.

All panels share the graph and selection. Split a 3D viewport to compare two camera angles, or split the Node Editor to work at two zoom levels. A split copies your manual pan and zoom. Each copy then navigates independently and keeps its view through resizing and reopening a project. Press **F** over a Node Editor to frame the graph and resume automatic fitting on resize.

Scrolling stops at panel boundaries. In very narrow 3D views, open **Viewport display** to switch projection, and use the sliders icon beside the sculpt brush to adjust radius and strength. When a UV or point-pair node is active, the primary viewport hosts its specialized editor and extra viewports keep showing the scene.

**View → Reset panel layout** restores the starting arrangement of all three tabs.

## Edit parameters

Hover over a parameter or its label and press **Ctrl+C**. Move to a compatible parameter and press **Ctrl+V** to paste. The system clipboard also accepts plain numbers, expressions, Boolean values, option names and colors such as `#2A7FFF`. **Backspace** restores just the hovered parameter to its default. While typing, these shortcuts edit the text.

Click a numeric field and type a calculation such as `(2 + 3) / 4`, `2^6`, `sqrt(2)` or `sin(pi / 2)`. Press **Enter** to store the result. Expressions work in grouped edits too. The app ignores invalid expressions and applies the limits of each field.

- Use `+`, `-`, `*`, `/`, `%`, `^` or `**` and parentheses. Constants include `pi`, `tau` and `e`.
- `sin`, `cos` and `tan` use radians. Use `radians(45)` to convert degrees. Other functions include `degrees`, `sqrt`, `abs`, `floor`, `ceil` and `round`.

Hold the left mouse button and drag up or down across numeric fields. The selected fields turn purple.

- Keep holding and drag sideways to adjust the values together from their starting values. Hold **Shift** for smaller steps. Release to confirm.
- Release after the vertical drag to type a shared value. Press **Enter** to apply it. Each field keeps its own limits.
- Press **Esc** to cancel. **Ctrl+Z** undoes a grouped node edit in one step.

The same gestures work on grid dimensions, snapping increments and 3D cursor coordinates.

## Project files

You can open a project directly with `uv3d "path to model.uv"`. Windows builds embed the cube icon in `uv3d.exe`. To show it on `.uv` files and open them from Explorer, run `.\scripts\Register-ProjectFiles.ps1` in PowerShell after `cargo build --release`. Registration applies to the current Windows user and respects existing default apps. If you move the executable, run the script again with `-Executable "C:\path to\uv3d.exe"`.

| File menu | Shortcut | Action |
|---|---|---|
| New Project | **Ctrl+N** | Start with an empty graph, default workspace and fresh undo history. |
| Open Project… | **Ctrl+O** | Open a `.uv` project or an older `.uv3d` file. |
| Open Recent | | Choose from the last ten successfully opened or saved projects. Hover for the full path. **Clear Recent** keeps the files on disk. |
| Recover Autosave | | Open a recovery snapshot as an unsaved copy. Save it under a new name to keep the original file. |
| Save | **Ctrl+S** | Choose a `.uv` file the first time, then update the current file. Saving a legacy project asks for a new `.uv` destination. |
| Save As… | **Ctrl+Shift+S** | Choose a new file. Subsequent saves go to that file. |

An asterisk in the title bar marks unsaved edits to the graph, camera, layout or tool settings. Finish or cancel active transforms, brush strokes and node placement before saving. Creating a project, opening another one or closing the app with unsaved edits brings up **Save**, **Don't Save** and **Cancel**. A failed or cancelled save leaves your work open.

Project files use versioned JSON. They store the graph, node positions, connections, names, visibility, parameters and all attribute values, including inactive resolutions and edits to loaded masks. You can reopen a project without the original attribute files. **Reload** still uses the path recorded on the corresponding Load node.

The project also restores the panel layout, camera, editor pan and zoom, grid, snapping, overlays, modes, selections and paint settings. Opening a project starts a fresh undo history. An invalid file leaves the current project in place.

Click the active node's name at the top of **Node Properties** to rename it. **Enter** confirms and **Esc** cancels. Adding, duplicating or renaming a node automatically resolves conflicts with a numbered suffix such as **Cube.001** or **Cube.002**. Connections follow node IDs, so renaming keeps all wires intact.

While a project has unsaved changes, uv3D schedules a background recovery snapshot every two minutes. It waits for active edits and writes each snapshot to a temporary file before replacing one of two rotating copies. Windows stores these in `%APPDATA%\uv3D\Recovery`. Untitled projects share one pair of slots. Use **File → Recover Autosave** after an interruption. Only completed snapshots appear here. Finish a retopology session with **Create mesh** to include the new mesh in the graph and recovery files.

## Scan and sculpt workflow in v0.3.0

Start with **File → Import PLY or GLB…** or the existing **Load OBJ** node. Select a mesh, then open **Scene → Mesh processing** or press **Tab** over the Node Editor. Editing a node leaves its input available for comparison. Large previews run in the background. The status bar indicates when the viewport is still displaying the input.

| Node | When to use it |
|---|---|
| **Mesh Analysis** | Inspect open boundaries in orange, non-manifold edges and degenerate faces in red, inconsistent winding in violet and isolated vertices in blue. The inspector reports counts. |
| **Mesh Repair** | Merge exact duplicates at zero weld distance or weld nearby points in world units. Remove collapsed and duplicate faces and unreferenced vertices. Optionally correct winding and cap simple loops up to the specified edge count. Check open borders before enabling caps. |
| **Register Scans** | Select the moving mesh first and the fixed reference second. This rigid closest-point fit samples up to 16,384 vertices per iteration. Limit correspondence distance and lower the inlier fraction for partial overlap. Start with **Rigid Alignment** and landmarks for large rotations. Follow registration with **Soft Alignment** for local wrapping. |
| **Voxel Remesh** | Rebuild a quad surface at 16–384 cells along the longest axis. Enable volume filling for closed objects. Open sheets can produce two sides. Additional smoothing softens the grid pattern. |
| **Decimate** | Set the fraction of triangles to keep, maximum relative error and optional boundary lock. UVs influence simplification and the output carries surviving colors. Constraints may prevent reaching the exact target. |
| **Geometry Cache** | Reuse an evaluated mesh. **Freeze geometry** stores positions, connectivity, UVs, colors and materials inside the project and skips upstream nodes. **Resume live input** reconnects updates. **Clear evaluated meshes** on the Mesh processing menu releases temporary caches. |
| **UV Unwrap** | Generate and pack charts with an angle limit, distortion threshold, tile size, padding and optional existing seam constraints. Extra pages use UDIM coordinates. Add a **UV** node set to **Auto** to inspect and edit the result. |

Repair and voxel remeshing generate fresh topology and discard UVs and paint. Keep the original branch for projection. To compare a scan with its simplified mesh, select the two nodes in the order required by each command.

### Multiresolution and reprojection

**Scene → Multiresolution sculpt → Subdivide and sculpt** creates a base Sculpt node if necessary, then adds a Catmull–Clark subdivision and a new Sculpt node. Use **Lower level** and **Higher level** to switch. Each level keeps its own layers. Editing the coarse shape updates finer levels while their local offsets stay attached to matching vertex indices. Changing upstream connectivity may make those offsets inactive.

Select the source first, then the destination. **Scene → Reproject sculpt** creates a Sculpt node on the destination with the original source connected as a reference. **Project surface detail** offsets destination vertices to their nearest source triangles. **Transfer layers, masks and paint** uses the source Sculpt node's undeformed input for correspondence and transfers each layer individually, including visibility, strength, locks, colors, masks and face sets. Set a maximum world distance to avoid reaching across gaps. Zero allows any distance.

### Manual retopology

Select the reference and choose **Scene → Manual retopology…**. Click four corners in order to draw a quad, or enable **Triangles**. Nearby corners snap together. **Continue strip** carries the last edge into the next face. **Shift** and left drag move a point along the reference. **Relax** evens the spacing of interior points and projects them back to the surface. Orbit with middle drag, pan with **Shift** and middle drag, and zoom with the wheel. Right-click, **Backspace** or **Ctrl+Z** undo a drawing action. **Create mesh** commits the faces to a separate editable mesh and hides the reference. **Cancel** discards the session.

### Texture baking and exchange

Select the high-resolution source first and the UV destination last. For a self-bake, select only the UV mesh. Open **Scene → Bake texture** and choose a tile, resolution and pixel padding. Tangent normals use positive Y. Displacement is a 16-bit grayscale PNG with zero at mid-gray and the selected positive and negative range in world units. Color includes vertex paint and material color. Ambient occlusion uses hemisphere rays with adjustable length and sample count. Projection uses the nearest triangle, so separate tightly overlapping parts for predictable results. Baking supports cancellation before writing the PNG.

**File → Export selected PLY…** writes binary little-endian polygon geometry with normals, RGB and face-corner texture coordinates. Import accepts ASCII and both binary byte orders. **Export selected GLB…** writes static triangles or point geometry with normals, colors and the first UV set. GLB import flattens the active scene's node transforms, converts Y-up coordinates to Z-up and reads embedded geometry. Existing vertex colors become a paint layer on import. Mesh exchange excludes animation, skinning, texture images, loose lines and the procedural graph. Save a **.uv** file to retain editable nodes.

See [dense-mesh measurements](PERFORMANCE.md#scan-processing-in-v030) for benchmark inputs and limitations.

## Curves and spline attributes

Press **Tab** in the node editor and search for a curve primitive.

- **Curve Circle** creates a closed circle in the XY plane centered at the origin. **Radius** defaults to 1 m. **Resolution** sets the number of points around the circle, from 3 to 4096, with a default of 32. Use 3 for a triangle or 6 for a hexagonal profile.
- **Curve Line** connects two XYZ positions. **Start** defaults to (0, 0, 0) and **End** to (0, 0, 1) in meters.
- **Bézier**, **Polyline**, **NURBS** and **B-Spline** each start with five editable control points at different heights. The searches `bezier` and `bspline` work too.

With no curve outputs selected, add **Curve** and use **+ Add spline** in its properties to start drawing. To connect existing splines, select several primitives and add **Curve**. Its group input accepts any number of curve outputs, including other Curve nodes. Edit local splines in its properties and connected splines on their source nodes.

- Use **Point** to choose a control point, or click it in the source node’s Edit Mode. Edit its position, insert a point after it, or remove it. **Cyclic** closes the path. **Resolution** sets the samples per span on smooth splines.
- Bézier handles are offsets from the point. B-Spline and NURBS have a degree from 1 to 6, limited by the control count. NURBS also has a positive weight per point. Smooth B-splines use clamped uniform knots on open paths and periodic knots on closed paths.
- **Point Attribute** stores a typed value per control point. **Spline Attribute** assigns one value to a whole spline. In Edit Mode click a control point or a path, Shift-click to extend, then press **Enter** to assign or **Delete** to clear. In Paint Mode brush over points or paths. The **Visualization** setting controls the preview.
- Add **Transform** with either attribute selected to use it as a mask. Moving, rotating or scaling selected controls in curve Edit Mode creates a Point Attribute and a Transform. Changing the display resolution preserves the mask. Inserted points start with the point attribute’s default and inherit the spline value.

Curve data and attributes are saved in the project. Use a curve’s output directly for Transform, Material, Curve, Join Curve or either curve attribute node. Use **Extrude Curve** or **Curve to Mesh** to create geometry for mesh modifiers and OBJ export.

### Shape a Bézier curve with handles

1. In Edit Mode select an anchor to show its handle tips. An interior anchor has two tips. Each open endpoint has one.
2. With Move or Tweak active, drag a tip to bend that side of the curve. You can also click a tip and use **G** to move it, **R** to rotate it around the anchor, or **S** to change its length. Axis constraints and numeric input work with all three shortcuts.
3. Click the anchor to return to moving the control point and both handles together. Handle edits change the source spline and leave its point attributes intact.

### Expose a NURBS knot as a corner

1. Select a NURBS spline and click **Expose knots** in Node Properties. In Edit Mode you can also press **K** or choose the diamond tool on the left. This also works on NURBS splines inside **Curve** and **Join Curve**.
2. Hover anywhere on the path to preview a corner. Click between diamonds to insert a knot exactly along that span, or click a hollow diamond to expose an existing knot. A diamond with a dot selects an existing corner or open endpoint. **Esc** cancels the tool.
3. Drag the gizmo or press **G** to move the corner. The path passes through it and can turn sharply there. Move the neighboring controls to shape the two sides. Press **K** again to expose another knot.

The tool inserts weighted controls to preserve the source shape and selects the corner with the Move gizmo. It updates point weights from earlier viewport moves to preserve their effect. Other point attributes keep their assignments, so masked rotations or scaling can change the displayed shape. **Smooth corner** releases the selected corner while keeping the added controls. **Ctrl+Z** undoes the insertion itself.

### Branch one spline from another

1. Select the spline nodes and add **Curve**, or select an existing **Curve** or **Join Curve** node. Open **Branches** in Node Properties.
2. Click a control point in Edit Mode to set the parent and junction. You can also choose **Parent spline** and enter a **Point** number or use **Path %** to place the junction between points. On NURBS and B-Splines, the junction follows the smooth path at the parameter associated with that control point.
3. Use **Connect spline** and choose **Start** or **End** on an open spline. On **Curve**, you can also click **+ Add branch** to grow a new two-point polyline and then move its free tip.

The attached endpoint follows the parent as you edit it. Several branches can share a junction, and a branch can have branches of its own. Each child has one parent. Use **Edit attachment** to change the endpoint or slide the junction, or **Disconnect** to restore the endpoint’s own position. Removing a parent point releases branches attached to that point.

### Join curves and their attributes

1. Press **Tab** and search for **Join Curve** or **JC**. The node connects visible curve outputs from left to right and hides their individual previews. Meshes stay visible. Each spline keeps its type, control points, settings, transform and material. Editing a source updates the joined result.
2. Drag additional curves to the **wide green input**. The green output carries all the splines as one curve object. Right-click the input to disconnect a branch.
3. Connect **Point Attribute** and **Spline Attribute** outputs to the **wide orange input**. You can also connect an entire attribute group from another Join Curve. Fields merge by attribute name and domain. A Point field named `Influence` stays separate from a Spline field with the same name. Missing values are zero.
4. Right-click the **wide orange output** to expose an attribute. Click its round socket to preview the weights or drag it to the mask input of a Transform on the joined curve.

### Convert between curves and meshes

For a straight extrusion, select a curve and add **Extrude Curve**. Set **Distance** to control the depth. Negative values reverse the extrusion. **Auto** chooses a direction perpendicular to the path plane, or choose world **X**, **Y** or **Z**. Open paths form strips of quads. On closed paths, enable **Fill Caps** to close both ends. Branches share a vertical edge at each junction. A distance of zero outputs just the path edges.

For a quick cylinder, add **Curve Line** and **Curve Circle**. Select the line, Shift-click the circle, then add **Curve to Mesh**. Enable **Fill Caps** to close both ends. Change the line’s endpoints to aim the cylinder and the circle’s radius and resolution to adjust its cross section.

- **Curve to Mesh** samples each input spline at its current resolution. With only **Curve** connected, branches share a vertex at each junction, splitting an edge if necessary. Cyclic splines close the chain without duplicating the first point. With a profile connected, each spline sweeps a separate surface.
- To sweep a surface, select the path first and the profile second, then add **Curve to Mesh**. You can also connect them manually to the left **Curve** and right **Profile Curve** inputs. Each profile spline follows each path. The path supplies the material. Center the profile around the origin and use a Transform to adjust its size. XY, XZ and YZ planar profiles are supported.
- **Fill Caps** is off by default. Turn it on to add a polygon to each end of an open path with a cyclic profile. Open profiles form ribbons. Cyclic paths join their last ring to the first.
- **Mesh to Curve** turns connected edge chains into polyline splines. It splits chains at junctions, preserves closed loops and skips isolated vertices. The optional orange **Selection** input accepts an Edge Attribute from the mesh. Unconnected means all edges. A connected field includes only edges with nonzero weights.
- To convert a selection directly, select mesh edges in Edit Mode and add **Mesh to Curve** in the node editor. It captures the selected edges in an Edge Attribute. You can also select an existing Edge Attribute before adding the node to connect its mesh and selection together.

These nodes update when their inputs change.

## Load and save OBJ meshes

1. Press **Tab** in the node editor, choose **Load OBJ**, then click **Load OBJ…** in Node Properties. The viewport frames the mesh. Use the green output for editing, attributes, transforms and joins.
2. Select the mesh you want to export, add **Save OBJ**, then click **Save OBJ…** and choose a destination. The node exports its green input, including transforms, masked edits and joined parts. It only writes when you click the button. An input with no vertices leaves the destination file untouched.
3. Save your **.uv** project to embed the imported mesh. **Reload** reads the original OBJ again. If loading fails, the existing mesh stays in place. Undo restores changes in the graph and leaves exported files on disk intact.

Import combines object and group records into one mesh, preserving vertex order, triangles, quads, n-gons and UV seams. Each polygon remains a single editable face on import and export. The viewport triangulates faces for display and picking. Internal diagonals stay out of wireframes and edge selection. Export writes one object per joined part in world coordinates. The viewport recalculates normals. Meshes with only vertices or loose edges round-trip as OBJ vertex and line records. OBJ material libraries, custom normals and explicit point primitives are outside the current import and export support.

## UV editor

Select a mesh and use **Tab → UV** in the Node Editor. Selecting the UV node opens a 3D checker on the left and the UV layout on the right. Drag the divider to resize them or choose **UV only** for a larger canvas. Select another node to return to the ordinary viewport.

**Auto** keeps imported OBJ coordinates, seams and tile positions. It generates a box projection for missing UVs. **Box** projects along the dominant face normal and packs the resulting charts. **XY**, **XZ** and **YZ** flatten along a single plane, so front and back faces can overlap. **Faces** gives every polygon its own island. Changing projection clears manual UV edits. Use **Ctrl+Z** to undo.

- Pick **Island**, **Face** or **Vertex**, then click in either pane. Shift-click toggles the selection. Drag empty canvas space to box select. **A** selects all and **Alt+A** clears the selection.
- Choose **Move**, **Rotate** or **Scale** with **G**, **R** or **S**, then drag in the UV pane. Hold **Ctrl** to snap translation to 0.01 units or rotation to 15° steps. **Esc** cancels the drag. Node Properties also provides numeric U and V positions, flips and a 90° rotation.
- **Detach faces** separates the selected faces along their UV boundary. **Weld** averages selected UVs that belong to the same mesh vertex. **Relax** redistributes selected interior UVs using the 3D surface and keeps the island border fixed.
- **Pack islands** moves all islands into the first unit tile with a common scale. This replaces a multi-tile layout. Use the numbered **Frame tile** buttons to inspect individual UDIM tiles while keeping their locations.
- Middle-drag pans the canvas. Drag in 3D to orbit and Shift-drag to pan. Scroll zooms the hovered pane. **F** frames the selection or mesh and **Home** shows all UVs.

Edits are stored on the node. **Reset UV edits** returns to the chosen projection. Connect **Save OBJ** downstream to write the texture coordinates and per-corner indices. The checker is a viewport preview. It does not change the mesh material.

## Join a cube to the starter mesh

1. Choose **Add → Cube**. Set its edge length with **Size**.
2. With Cube selected, choose **Add → Transform** and set **Translation X** to **4 m**. Press **F** over the viewport to frame both meshes.
3. Choose **Add → Join Mesh**. It connects the visible nodes and switches their individual previews off. Each input keeps its transform and material.
4. Drag each additional mesh’s bottom output to the same wide green **group socket** on top of Join Mesh. Turn off the new source’s eye to display it only through the join.
5. Hover over the group socket to see the connection count. Right-click it to disconnect one mesh by name. If only one mesh is connected, right-click removes that link immediately.

Join Mesh combines geometry into one indexed mesh. Overlapping surfaces and separate vertices are preserved. Subdivision refines each part separately. Loop Cut follows a ring on one part.

Connect each branch’s attributes or entire attribute group to the **wide orange input** on Join Mesh. Set **Attribute name** in Node Properties to share a name across branches. Leaving it blank uses the unique node name.

Join Mesh combines attributes when both name and domain match. For example, two vertex attributes named `Weight` become one vertex field, while a face attribute named `Weight` stays separate. Missing branches get the neutral value for the type, such as zero for weights. Matching defaults stay implicit. Standard Boolean masks and Float weights combine as Float. Use the same data type for other fields with matching names and domains. If several definitions apply to one branch, the closest one along its mesh wire wins. For a tie, the first connected definition wins.

## Carry attributes through topology changes

1. Connect the mesh to the modifier’s green input. Create attributes on that same input mesh and give them descriptive names.
2. Drag any number of vertex, edge or face attributes to the **wide orange input**. The round orange input still controls which elements the modifier edits. You can connect the same attribute to both. Adding **Subdivision** with an attribute selected connects the mesh and attribute for you.
3. To chain modifiers, connect both the green mesh wire and the wide orange **Attributes** wire to the next modifier. Hover over the orange socket to see the names. Right-click the group input to remove a wire.
4. Right-click the **wide orange output** on Join Mesh or a modifier. Choose an attribute by name and domain to add a round orange output to that node. Click that socket to preview weights and press **Esc** to exit. Drag it to a mask, filter or Save Attribute input. Dragging the wide output straight to a single input exposes and connects the first compatible attribute.
5. To disconnect a wire, right-click an output and choose its destination, or click **×** beside the wire in **Node Properties → Connections**. Right-click a round attribute socket and choose **Remove output socket** to remove it and all its outgoing wires. Existing projects with Get Attribute nodes still open.

The original attributes stay editable upstream. Subdivision follows the chosen smoothing method. Loop Cut follows the slide position. Duplicated corners keep their weights, split edges and faces inherit their parent values, and welded vertices and combined faces average their inputs. New elements without a source start at the field default. Automatic Boolean interpolation uses a 50% threshold. Unaffected parts pass through unchanged.

## Subdivision and Loop Cut

Select a mesh and use **Tab** in the Node Editor to add either modifier. You can stack them, edit their settings later, undo with **Ctrl+Z** and save the graph in a **.uv** project. Both modifiers preserve OBJ UV seams.

**Subdivision** defaults to **Catmull-Clark** with one level of smoothing. Choose **Simple** to add geometry while keeping the original shape. Each level creates one quad per face corner, so a triangle becomes three quads and a six-sided face becomes six. Set **Levels** from 1 to 6, or use 0 to bypass the node. Press **W** in the viewport to see the edges.

To keep a rim sharp or pin a corner, create a **Vertex Attribute** or **Edge Attribute** on the mesh going into Subdivision. Select or paint the elements there, then connect the attribute output to the matching round orange socket. The inputs from left to right are **Mesh**, **Vertex Crease**, **Edge Crease** and the wide **Attributes** input for transferring fields.

- **Vertex Crease** holds a vertex at its original position at weight 1.
- **Edge Crease** keeps the two halves of an edge sharp at weight 1. Two sharp edges form a crease through a vertex. Three or more hold a corner. To pin the end of a single sharp edge, also use Vertex Crease.
- Use a Boolean attribute for full creases or a Float attribute for softer edges. Values are clamped to 0–1 and applied at every Catmull-Clark level. Empty inputs or zero weights give ordinary smoothing. Simple ignores crease weights.

**Loop Cut** uses the active edge in Edit Mode when added from the menu. You can also create it directly in the viewport.

1. Select the mesh and press **Ctrl+R** over the viewport. Hover near an edge of a quad to preview the cut in yellow.
2. Scroll to choose the number of cuts and left-click to confirm. **Esc** or right-click cancels. In Edit Mode the new loop edges are selected for the next transform.
3. Use **Pick Edge** in Node Properties to change the ring. **Edge** and **Mesh part** count from 1. **Cuts** ranges from 1 to 64. **Slide** moves all cuts together along the crossed edges, with 0 for even spacing and a range of −0.99 to 0.99.

The cut follows opposite edges across quads. It stops at a boundary or an n-gon. The cut adds vertices to the n-gon’s outline or divides a neighboring triangle into a fan to keep the surface connected. If a ring crosses itself, twists or encounters a non-manifold edge, Node Properties shows a warning and the affected part keeps its input geometry. The same applies if a refinement would exceed the viewport buffer limit.

**Edge masks** can drive Loop Cut through the orange input. Select an Edge Attribute and add Loop Cut to connect both inputs automatically. Each positive edge selects its ring. Multiple edges on the same ring count once, and crossing rings form a grid on quads. Disconnect the mask to use **Pick Edge** again.

## Extrude, Inset and Bevel

Select a mesh, press **Tab** over the viewport for Edit Mode and select elements. Press a shortcut and move the pointer to preview the result. For **E**, move right or up to extend and left or down to retract. For **I** and **Ctrl+B**, move farther from the starting point to increase thickness or width. Scroll during **Ctrl+B** to change the segment count.

Type a number or expression such as `1/4` to override the mouse. **Backspace** edits the value and **Delete** returns to mouse control. Left-click or press **Enter** to confirm. Right-click or press **Esc** to cancel and keep the original selection.

Confirming creates an Attribute node containing the selection and connects it to the modifier’s orange mask input. The green input carries the original mesh. **Ctrl+Z** undoes both nodes together.

| Shortcut | Node | Controls |
| --- | --- | --- |
| **E** | Extrude | Set a signed **Distance** along **Normals** or a local X, Y or Z axis. Faces form caps with side walls. Edges form strips. Isolated vertices extend into loose edges, visible in Edit Mode or with **W**. |
| **I** | Inset | Adjust **Thickness** to create a rim and **Depth** to move the inset faces along their normals. Select faces or all the vertices or edges around a face. |
| **Ctrl+B** | Bevel | Set **Width** and use 1 to 32 **Segments** for the edge profile. An edge mask selects edges, a face mask selects their borders and a vertex mask trims corners. Open borders trim their end corners. |

Try selecting the top of a cube in Face Mode, then press **I 0.36 Enter** and **E 0.72 Enter**. The new cap stays selected. Press **Ctrl+B**, type `0.2`, scroll up four notches and click to confirm a five-segment bevel.

Adjust the settings in Node Properties. To change the original selection, edit its Attribute node. Positive mask values include an element and zero excludes it. The mask and modifier must use the same mesh topology.

For Extrude and Inset, **Region** keeps neighboring faces together and **Individual** gives each face a separate rim. **Auto** uses a region when there is a border and separates faces on a fully selected closed surface. Each modifier also works from the node menu. With the orange socket empty it applies to the whole mesh. An empty or incompatible connected mask leaves the input unchanged.

## Fill an edge or face

Press **Tab** over the viewport for Edit Mode. Select elements and press **F** to create a **Fill** node.

| Selection | Result |
| --- | --- |
| Two vertices | Connect them with a new edge. |
| Three or more vertices | Create a triangle, quad or n-gon. Fill follows existing edges and orders loose vertices by position. |
| Open edge chain or two separate edges | Add the missing sides and make a face. |
| Closed edge loops | Cap each loop with one editable face. |

The new geometry stays selected. The original selection is saved as a **Vertex Attribute** or **Edge Attribute** on the orange mask socket. Edit that attribute to change the fill. **Ctrl+Z** undoes both nodes together. If the boundary crosses itself, branches or already has a face, **F** leaves the selection and graph unchanged.

Fill follows the winding of neighboring faces. Set **Face normals** to **Flipped** to reverse the new faces. A selection spanning joined parts uses their transformed positions and the first participating part’s material.

You can also search for **Fill** with **Tab** in the Node Editor. Without a mask it caps open boundaries on each surface, or uses all vertices of a mesh without faces.

## Grid Fill

1. In Edit Mode, press **2** and select the rim of a hole with an even number of edges, at least four. A closed loop of loose edges works too. You can also select just two opposite sides if each pair of opposite sides has equal edge counts.
2. Press **Ctrl+F** over the viewport and choose **Grid Fill** from the Face menu. **Enter** or **1** picks it directly. **Esc** and right-click cancel.
3. Use **Span** to set the number of columns. **0** fits the grid to the boundary automatically. On a regular 12-edge loop, automatic sizing creates a 3 × 3 grid. A span of **2** creates a 2 × 4 grid.
4. Change **Offset** to shift the starting corner around the rim, one vertex per step. Positive and negative values move in opposite directions and wrap around the loop.

The new quads stay selected. An **Edge Attribute** stores the original edge selection and feeds the Grid Fill mask. **Ctrl+Z** removes both nodes together. Invalid selections leave the graph unchanged. For an odd number of edges, press **F** to fill the loop with one polygon.

You can also find **Grid Fill** with **Tab** in the Node Editor. Without a mask it uses all open boundaries on each mesh part.

## Triangulate Faces and Tris to Quads

In Edit Mode press **3**, select faces, then open the **Ctrl+F** Face menu or use a shortcut directly.

| Shortcut | Node | Effect |
|---|---|---|
| **Ctrl+T** | **Triangulate Faces** | Split selected quads and n-gons into editable triangles. |
| **Alt+J** | **Tris to Quads** | Remove the shared diagonal between compatible pairs of selected triangles. |

Both shortcuts store the original selection in a **Face Attribute** and select the resulting faces. In vertex or edge selection, only complete face boundaries count. **Ctrl+Z** undoes the modifier and mask together. Adding either node with **Tab** in the Node Editor applies it to the whole mesh unless you connect a face mask.

For **Triangulate Faces**, **Beauty** favors well-shaped triangles. On quads you can also fix either diagonal or choose the shortest or longest one. Concave quads use the interior diagonal. On n-gons, **Clip** keeps the viewport triangulation.

For **Tris to Quads**, **Face Angle** limits the bend between triangles and **Shape Angle** limits how far each corner can deviate from 90°. Both default to 40°. **Compare UVs** protects UV seams by default. Unpaired triangles stay intact.

## Poke Faces

In Edit Mode, press **3**, select faces and choose **Ctrl+F → Poke Faces** (or press **5** in the menu). Each selected polygon gets one center vertex and a triangle for each of its edges. The new triangles stay selected. The original selection feeds the node through a **Face Attribute** mask. **Ctrl+Z** removes both nodes together.

| Parameter | Effect |
|---|---|
| **Offset** | Move the center along the face normal. Use positive values for peaks and negative values for dents. Zero keeps the center at its calculated position. |
| **Relative Offset** | Scale the offset by the average distance from the center to the corners of each face. Larger faces get proportionally taller peaks. |
| **Center Mode** | **Weighted Median** gives longer edges more influence. **Median** averages the corner positions. **Bounds** uses the midpoint of the face’s bounding box. |

You can also search for **Poke Faces** with **Tab** in the Node Editor. Without a mask it processes every face. For concave polygons, check that the chosen center can connect to every corner without crossing the boundary.

## Subset and Apply Subset

1. In Edit Mode, press **3**, select faces and choose **Ctrl+F → Subset**. This creates a Face Attribute and extracts the selected polygons into a separate mesh. You can also add **Subset** from node search with a Face Attribute selected. The wide orange input carries additional attributes onto the extracted geometry.
2. Move vertices on the subset or add a Transform. Keep the vertex order and polygon connectivity intact.
3. With the edited branch selected, add **Apply Subset**. The three top sockets take the original mesh, edited subset and original face mask, from left to right. When the edited branch leads back to Subset, the node fills these inputs for you. You can also connect them manually, including after saving and reloading the subset as OBJ.
4. Choose **Shared vertices** in Node Properties. **Subset** (default) moves the boundary with the edit. **Original** pins vertices that also belong to unselected faces or loose edges. Vertices belonging only to the subset always take its edited coordinates.

The full mesh keeps its topology, vertex order, UVs and material. A missing or incompatible input leaves the full mesh unchanged. Check the Result section for details. On a closed mesh, selecting just one face can leave every vertex shared, so **Original** can hold the entire face in place.

## Blend Shape

Select the mesh to deform first, then Shift-click the target meshes. Press **Tab** in the Node Editor and choose **Blend Shape**. You can also wire a single base mesh to **Deform** on the left, any number of targets to **Blend Shapes** in the middle, and optional masks to the wide orange **Vertex Attributes** socket on the right.

In **Node Properties → Blend Shapes**, each target has one row with its weight, vertex attribute, **Mute** and **Solo** buttons. Drag or type a weight from 0 to 1. Each weight starts at zero. With all other weights at zero, a weight of 1 matches that target and 0.5 moves halfway toward it. Contributions add independently. For example, a smile and a blink can both be at full strength. **Backspace** over a weight resets it. Right-click the wide socket to disconnect a target.

**Mute** skips a target without changing its weight or mask. **Solo** isolates one target at its current weight and mask, even if muted. Click another target’s **Solo** to switch, or click the active **Solo** again to restore the mix with its mutes. Narrow panels show **M** and **S**. Both settings are saved with the project.

To limit a shape to part of the mesh, connect one or more vertex attributes from the base mesh or a group of attributes. Choose a vertex attribute in the shape’s row. **Pair by Name** matches the target node name to the attribute name exactly. Missing or ambiguous matches leave existing assignments unchanged. You can reuse the same attribute on several shapes.

Each vertex receives the slider weight multiplied by its mask value, clamped to 0 through 1. For example, a weight of 0.8 and a mask of 0.5 apply 40% of the shape offset at that vertex. **Unpaired** uses the full slider weight everywhere. An empty paired mask with a zero default gives zero influence. If a paired field becomes invalid, only that shape is skipped. Choose **Unpaired**, press **Backspace** over its pairing, or disconnect the field to restore whole-mesh influence.

Use meshes with matching vertex order and connectivity. Each offset is measured from the base in world space, so align the meshes before blending. The output keeps the base mesh's materials, topology and attributes. An incompatible active target shows a warning and the other shapes continue to work.

## Transfer Morphs

1. Select **Base**, **Morph**, then **Destination** and choose **Tab → Transfer Morphs**. Base is the source before editing. Morph is the edited version and must keep Base’s vertex order and polygon connectivity. Destination can have different topology.
2. Line up Base and Destination in world space. **Closest surface** interpolates the motion of the nearest source triangle. **Rotate offsets** turns the gap between the meshes with the surface, useful for clothing around a bending arm.
3. Use **Strength** to scale the motion or enter a negative value to reverse it. Connect a destination **Vertex Attribute** to **Influence** to restrict the effect.

## Transfer Attributes

Connect the receiving mesh to **Destination** and drag source fields or an attribute group to the wide orange input. The fields supply their own source geometry. Expose a field from the orange output to use it downstream. The green output keeps the destination’s geometry.

**Closest surface** samples vertex attributes using their interpolation settings. It maps face centers to the nearest surface polygon and edge midpoints to the nearest edge. Fields retain their type, domain and default value.

Both transfer nodes offer two more mappings. **Nearest element** uses the nearest vertex, edge midpoint or face center. **By index** copies in element order and needs equal counts. **Max distance** uses world units. Zero removes the limit. Outside the limit, vertices keep their positions and fields use their default values.

## Surface Deform

Use a simple surface to drive a different mesh. In the Node Editor, select three meshes in order, press **Tab** and search for **Surface Deform**. The green inputs run from left to right.

| Input | What to connect |
| --- | --- |
| Source | The surface in its rest shape. |
| Target | The edited surface. Keep the Source vertex indices and polygon connectivity. A masked Transform on a branch of Source works well. |
| Deform | The mesh to move. It can have different topology and more detail. |
| Influence (orange, optional) | A Vertex Attribute on the Deform mesh. Its weights multiply Strength per vertex. |

With one mesh selected, the node connects it to **Deform**. With two, it connects **Source** and **Target**. You can also wire the three inputs manually. Only the Deform mesh goes to the output, keeping its vertex order, UVs and materials.

The node binds automatically in world space. Place Deform near Source where you want it to follow the surface. Editing Source or Deform rebuilds the binding. Editing Target reuses it. **Strength** blends from the original mesh at 0 to the full deformation at 1. Lower **Interpolation falloff** gives adjacent faces more influence on vertices away from the surface.

To control which vertices move, add a **Vertex Attribute** to the mesh feeding **Deform**. Choose **Float** for smooth weights or **Boolean** for an on/off selection. Assign values in Edit Mode or brush them in Paint Mode, then connect the attribute to **Influence**. You can also select Source, Target and the Vertex Attribute before adding Surface Deform to connect all four inputs automatically.

An unconnected Influence gives every vertex full strength. With an attribute connected, unassigned vertices stay fixed. A weight of 0.5 applies half the current Strength and 1 applies all of it. Painting new weights reuses the binding. Check **Weighted vertices** under **Result** to see how many vertices have nonzero weights.

If Source and Target are incompatible, the node leaves Deform unchanged and explains the issue under **Result**. Equal vertex counts alone do not guarantee matching topology.

## Mesh Deform

Use a simple closed cage to shape the mesh inside it. For example, enclose a detailed model in a cube, select the four top corners of the cube in Edit Mode and rotate them. The original cube is **Source** and the resulting Transform is **Target**.

1. Select the rest cage, the edited cage and the mesh to deform in that order. Press **Tab** in the Node Editor and choose **Mesh Deform**.
2. The three green inputs are **Source**, **Target** and **Deform**. Source and Target must share vertex indices and polygon connectivity. Deform can have its own topology. Only Deform goes to the output, preserving its materials, UVs and vertex order.
3. Optionally connect a **Vertex Attribute** from Deform to the orange **Influence** socket. A weight of 0 pins a vertex and 1 applies the full **Strength**. Use Float to paint a gradient. Leaving the socket empty applies Strength to all bound vertices.
4. Check **Result** for the bound count. Vertices on or inside the cage follow its edits. Vertices outside stay fixed, including those in the open space of a concave cage.

Binding uses [3D mean value coordinates](https://www.cs.rice.edu/~jwarren/papers/meanvalue.pdf). Changing Source or Deform rebuilds the binding. Changes to Target, Strength and Influence reuse it. Keep the cage simple because each bound vertex stores a weight for every vertex of its cage component. Use closed, consistently wound faces without loose edges or self-intersections. Separate cage components work independently. If they overlap, the first enclosing component in face order controls the vertex.

## Point pairs and alignment

Select the mesh you want to move (**Floating**) first, then Shift-click the target (**Fixed**). Press **Tab** in the Node Editor and choose **Select Point Pairs**. The two meshes can have different topology.

Enable **Sync Cameras** in the split viewport header or Node Properties to link both views. This works in **Select Point Pairs** and **Splines To Point Pairs**. The last pane you navigated sets the initial view. Orbit, pan, zoom or press **F** in either pane to move both cameras together. Each view uses its own mesh center and size, so inputs at different positions or scales stay in frame. Switch sync off to navigate independently. The setting is saved per node and defaults to off.

1. Click matching features in the two panes. The numbers determine which points go together. You can pick one side first or alternate sides. Hover over a marker to highlight its partner, drag to move it, or Ctrl-click to remove the pair.
2. Orbit each pane with the middle mouse button, pan with Shift and the middle button, and zoom with the wheel. Press **F** over a pane to frame its mesh. Picks follow their triangles as the input mesh deforms. Re-pick after changing topology or vertex order.
3. Place at least three pairs spread across the surface, away from a single straight line. Choose **+ Rigid Alignment** in Node Properties. The node fits rotation and translation to the pairs. Enable **Uniform scale** if the meshes differ in size.
4. Choose **+ Soft Alignment** on the rigid node to fit local differences. This reuses the fixed mesh and pairs. Soft Alignment keeps the floating mesh’s topology, UVs and materials. Click the fixed mesh’s eye icon to compare the two surfaces.

### Tune Soft Alignment

Start with the defaults. For a face, spread pairs over the forehead, cheeks, chin and nose, then add points or matching curves at the eyelids and along each lip. For nearby meshes, **Soft Alignment** can also fit directly without pairs. **Initial pose** estimates translation, rotation and uniform scale when at least three widely spaced pairs on a connected piece agree. Turn it off to keep your own starting pose.

The fit moves broad regions first, then refines individual vertices. Regions follow mesh connections so nearby layers can move independently. **Fit levels** sets the maximum number of passes. Small meshes automatically use fewer levels. **Iterations** controls the number of updates per level.

- **Adaptive stiffness** gives extra protection to unusually short edges in each neighborhood. Turn it off for uniform edge weights.
- **Detail passes** refines the final surface fit using updated normals. Lower it for noisy scans. Zero skips refinement. Landmark-only and direct projection modes skip these passes automatically.
- If matches jump between lips or fingers, lower **Normal angle** or set **Max distance** just above the expected gap. Zero distance removes the limit. Set the angle to **180°** to allow reversed normals.
- If features slide, add pairs there or increase **Point pairs**. Set **Surface** to zero for a landmark-only deformation.
- Raise **Start smooth** for broad motion and **End smooth** to resist scan noise. Lower **End smooth** for a closer fit. Setting both to zero uses direct nearest-surface projection and bypasses the normal and fold checks.
- **Prevent folds** limits local triangle inversions and collapse. Check for intersections between separate surfaces after large changes in pose.
- **Strength** and an optional floating **Vertex Attribute** on **Influence** blend the result without repeating the solve.

### Background previews

Soft Alignment and Fix Symmetry run large preview solves in the background. Transfer Morphs, Surface Deform and Mesh Deform also build large initial bindings there. The threshold is 1,024 vertices across the inputs. The status bar shows when the viewport is displaying the input temporarily. You can keep editing. Export evaluates the current graph to completion.

Changes to Strength or Influence reuse the solved fit. Soft Alignment reuses the fixed surface index across landmark and solver edits. Fix Symmetry reuses the part and vertex matches when you change side dominance. Transfer bindings are reused while their source and destination geometry and mapping stay the same.

### Mirror landmarks

In **Select Point Pairs**, turn on **X**, **Y** or **Z** in the split viewport header or under **Landmarks**. Combine axes for up to eight markers per click. Each pane reflects the pick across its mesh’s local origin and projects the copies onto the surface. Picks on a mirror plane count once. Click the corresponding feature on the same side of the other mesh to complete the set.

Enable **Topology** to follow matching polygon connections on a deformed or asymmetric mesh. It uses the selected axes and starts with **X** if none are selected. Each mesh needs matching connectivity across its own seam. You can turn Topology off before picking on a scan that lacks that symmetry.

Drag any marker to move its linked copies in that pane. **Ctrl-click** or **Remove last** deletes the whole linked set in both panes. Changing axes affects new sets. **Unlink mirrors** keeps all current landmarks and lets you edit them individually.

### Draw matching surface splines

Select **Floating** first, then Shift-click **Fixed** and add **Splines To Point Pairs**. Both inputs need mesh faces. Select the node to open the two drawing panes. Each pane has its own orbit, pan, zoom and **F** framing controls.

1. Click along a feature, such as a lip contour, to place controls. Right-click or press **Enter** to finish. For a closed loop, click the first point after placing at least three controls. You can also drag a freehand stroke and release to finish. **Esc** cancels the current drawing.
2. Draw the same feature in the other pane, starting at the corresponding end. Matching numbers and colors identify each pair. The two splines may have different numbers of controls. Both must be open or both closed. If you draw several splines on one side first, the other side fills them in order. Select a specific pair in **Surface splines** to override that order.
3. Drag a control to move it, drag a finished span to insert a control, or Ctrl-click a control to remove it. Shift-click an endpoint to continue the line. Alt-click starts a new spline over an existing one. Controls follow the underlying mesh triangles through deformations. Redraw affected pairs if the topology changes.
4. Press **D** over a pane to switch between editing and the sampled point pairs. **Per spline** sets the number of equally spaced samples. **Reverse fixed spline** flips just the selected pair. **Reverse fixed** flips all pairs, and **Closed offset** shifts the starting sample on closed fixed curves.
5. Click **+ Rigid Alignment** or **+ Soft Alignment** to connect both meshes and the purple pairs output automatically.

You can still connect two existing curve outputs to **Splines To Point Pairs**. Place each guide on its mesh in world space. The node matches corresponding splines in input order. Select the two meshes and the pair node when adding an alignment, or wire its three inputs by hand.

## Shrinkwrap

Select **Source** first and **Target** second, press **Tab** in the Node Editor and choose **Shrinkwrap**. Source moves onto Target and keeps its topology, UVs and materials. The meshes can have different topology. The third, orange **Influence** socket accepts a Vertex Attribute from Source. Use a Float attribute for a smooth blend. A weight of 0 pins a vertex and 1 applies the full wrap, including the offset. Leave Influence empty to wrap the whole Source.

| Wrap Method | How it finds a target |
| --- | --- |
| Nearest Surface Point | Finds the closest point on a face or its boundary. |
| Project | Casts along Source vertex normals or local axes. Choose Positive, Negative or Both. Both uses the closest hit. Limit 0 allows any distance. Misses stay in place. |
| Nearest Vertex | Finds the closest Target vertex. Offset follows the line back toward Source. Snap Mode is unavailable. |
| Target Normal Project | Searches for a point whose interpolated Target normal passes through the Source vertex. This can produce smoother results and costs more to compute. |

**Offset** is a signed distance in meters. **Snap Mode** controls its direction and whether the vertex moves.

| Snap Mode | Behavior |
| --- | --- |
| On Surface | Offset along the line toward the original vertex. |
| Outside Surface | Orient the offset along that line toward the exterior. |
| Above Surface | Offset along the smooth Target normal. |
| Inside | Move vertices that lie outside the allowed interior. Positive offsets shrink that interior. |
| Outside | Move vertices that lie inside the exclusion zone. Positive offsets expand that zone. |

Inside and outside follow the hit face normal, so check Target winding and sharp corners. Changes to weights, Offset and Snap Mode reuse the projection. For more about the controls, see [Blender’s Shrinkwrap manual](https://docs.blender.org/manual/en/5.0/modeling/modifiers/deform/shrinkwrap.html).

## Fix Symmetry

Select a mesh and choose **Tab → Fix Symmetry** in the Node Editor. Eyes, teeth, lashes and other disconnected parts can stay in the same mesh. For separate inputs, use **Join Mesh** first. The node moves existing vertices and preserves vertex order, faces, UVs, materials and attributes.

All parts share one mirror plane. The node matches opposite sides within a central piece, such as a head or jaw. It pairs separate left and right pieces by location and polygon connectivity, even when their vertex order differs. Each piece needs consistently wound manifold faces with matching topology on the other side. Open boundaries are supported.

**Result** shows the number of part pairs and flags unmatched pieces. Nearby pieces follow the motion of the main surface. Unmatched pieces keep their shape, and the node never creates a missing counterpart. If nothing matches, it leaves the input unchanged.

- **Auto** fits the plane from the main surface or a pair of detached parts. **Align to axis** rotates it onto the nearest world coordinate plane and centers it along that axis. Turn this off to keep the model in place.
- Choose **X**, **Y** or **Z** as the plane normal when there are several possible matches. **Plane offset** places the plane along that world axis. For example, X with an offset of zero mirrors across the YZ plane.
- **Side dominance** ranges from −1 to +1. **Average** blends both halves. **Negative** or **Positive** takes the shape from that side. Seam vertices move onto the plane.
- **Balance pose** is on by default with **Auto** and **Preserve volume**. When the two sides are posed very differently, the solver blends local joint rotations and refines edge lengths around shoulders, wrists and fingers. Side dominance has more influence on local shape than on the final pose. Turn Balance pose off to copy the chosen side’s pose at −1 or +1.
- With **Balance pose** enabled and nonzero dominance, raise **Joint bias** to follow the dominant side’s joint rotations more closely. Lower it to favor the average rotation while keeping the selected side’s shape.
- **Preserve volume** reduces changes in local widths and edge lengths. It also corrects enclosed volume on closed central pieces when blending the two sides. Increase **Iterations** for more refinement.
- Leave **Strength** at 1 and **Influence** empty for full symmetry. Lower Strength or connect a **Vertex Attribute** to blend the correction locally. For a local edit, turn off **Align to axis** to avoid partially moving the model to the origin.

## Sculpt

Select a mesh and use **Tab → Sculpt** in the Node Editor. The new node opens in **Sculpt Mode** and previews its own output. Press **Tab** over the viewport to switch between Sculpt and Object modes. You can also choose a mode from the viewport header.

Press **B** over the viewport to browse all 74 brushes. Use a family tab or search by name, then click a thumbnail or press **Enter** for the first match. Search recognizes Wrap names such as **Relax**, **Move** and **Sculpt** for **Smooth**, **Grab** and **Draw**. Hover for a tool description. Click the star or right-click a thumbnail to add it to **Favorites**. The project saves favorites and custom presets. The viewport brush button and **More brushes…** in Node Properties open the same library.

The thumbnails illustrate the stroke shape on a sample surface. A preset's strength, falloff, tip image and paint color affect its preview. Results on your mesh also depend on local topology, masks, the view angle and any connected reference.

| Brush | Drag | Ctrl + drag |
|---|---|---|
| **Draw** | Raise the surface along the average normal under the brush | Push inward |
| **Subtract** | Push inward | Raise the surface |
| **Smooth** | Average neighboring vertices | Same |
| **Grab** | Move the vertices under the initial circle, even when the pointer leaves the mesh | Same |
| **Inflate** | Push each vertex outward along its own normal | Deflate |
| **Flatten** | Bring peaks and valleys toward a local plane | Increase contrast |
| **Crease** | Pinch the sides of the stroke together and cut a groove | Pinch and raise a ridge |
| **Clay Strips** | Build a flat ribbon of clay along the stroke | Cut a strip into the surface |
| **Pinch** | Pull vertices inward along the surface | Spread them apart |
| **Scrape** | Shave peaks down to the local plane | Fill valleys up to the plane |
| **Snake Hook** | Pull a tapered tip along the path of the pointer | Same |
| **Clone** | Transfer local shape from a matching mesh | Same |
| **Project** | Move vertices onto the reference surface | Same |
| **CloneProject** | Clone a patch and project it onto the reference in one stroke | Same |

- Hold **Shift** before dragging with a geometry brush to temporarily smooth. With **Mask**, Shift softens the mask.
- Use **F** for radius, **Shift+F** for strength, or **[** and **]** to resize the brush. The viewport and Node Properties both offer **X**, **Y** and **Z** symmetry and a **Falloff** curve.
- Release to commit one stroke. **Esc** or right-click cancels a stroke. **Ctrl+Z** undoes a stroke. **Clear sculpt** resets displacement layers when all are unlocked. It keeps masks, face sets and colors.
- Paint and Sculpt wait for a background mesh calculation to finish before accepting new strokes. If the view or input geometry changes during a stroke, the stroke is canceled.

Sculpt moves existing vertices. Add **Subdivision** before Sculpt for finer detail, especially on a cube. The project saves vertex offsets on the Sculpt node. If the input source, join path or topology changes, incompatible edits stay inactive until the matching input returns.

On large meshes, **Preparing brush geometry** appears while uv3D builds the picking and reference indexes in the background. You can navigate during setup. Starting a stroke immediately can briefly wait for the index. Subsequent strokes reuse it across camera changes and mirrored views.

The viewport updates the affected patch at full resolution. A wide brush, zooming far out or enabling several symmetry axes can cover many more vertices per stroke. Zoom in or reduce the radius with **[** for finer, faster adjustments. See the [large-mesh measurements](PERFORMANCE.md#sculpting-millions-of-vertices) for results across all 74 brushes.

### MatCaps and reference overlays

Click the shaded sphere in the viewport toolbar or open **Viewport shading** in Node Properties. Choose **Material** to use the scene materials, or choose **Porcelain**, **Clay**, **Graphite**, **Copper**, **Pearl** or **Chrome** for view-relative lighting. **Flip lighting** moves highlights to the opposite side. These controls affect the Sculpt viewport only.

Connect a mesh to the second Sculpt input, **Reference**. Enable **Show reference** to draw it over your sculpt. Set the tint and opacity, then enable **X-ray** to see it through the working mesh. The overlay leaves the working surface available for picking and sculpting.

**Surface deviation** colors each sculpt vertex by its distance to the nearest reference triangle. Green indicates a match. Orange is in front of that triangle and blue is behind it, according to its winding. Set **Full color at ±** in world units. Inconsistent reference normals can reverse the colors locally. The first measurement runs in the background on large meshes. During a wide stroke, the colors may follow the geometry by a few frames. Release finishes any outstanding measurements.

### Masks, face sets and layers

- Press **M** to paint protection. Darker vertices move less. **Ctrl** erases, **Shift** softens, **Alt+M** clears and **Ctrl+I** inverts.
- In the Mask brush settings, select **Box** or **Lasso** and drag to outline a region. **Feather** softens the inside edge in screen pixels. **Linear** and **Radial** fade from full protection at the start to zero at the end of the drag. Choose **Add**, **Subtract**, **Replace** or **Intersect** and adjust **Strength**. The shape applies on release to projected vertices in the viewport. It reaches through the mesh. **Front faces only** filters by normal direction, so a hidden surface facing the camera may still receive the mask.
- Use **Masking** to fill, grow, shrink, soften or sharpen a mask. **Filter passes** controls the number of iterations. **Mask by geometry** replaces the mask using cavities, ridges, unsigned curvature or open boundaries. For curvature masks, raise **Threshold** to ignore gentle bends and adjust **Contrast** to strengthen the result. **From attribute…** copies a matching scalar vertex field, clamped to 0–1.
- **Face Set Paint** assigns a numbered group to polygons. Ctrl removes assignments. The group overlay appears while this brush is active. **Mask this set** protects the vertices of the chosen group. Invert that mask to work inside the group.
- **New layer** adds a displacement layer above the active one. Select a row to rename it or adjust its strength. Visibility, locking, duplication, reordering and clearing are independent. Negative strength reverses displacement. **Merge down** combines two visible, unlocked layers at their current strengths. Masks and paint belong to the Sculpt node and are shared across its layers.
- **Erase** removes the active layer's contribution. **Erase Displacement** removes its normal component. **Smear Displacement** pulls detail from a neighboring vertex. These operate on the active layer at the current resolution. The **Layer** brush builds toward a specified height on that layer.

### Custom brushes

Start with a brush and adjust radius, strength, falloff and symmetry. Under **Custom brush**, choose a stroke method for a stamping tool. **Freehand** follows the pointer, **Line** previews a straight stroke, **Drag Dot** moves one stamp and **Anchored** keeps its center fixed while you drag to resize and rotate. Grab and cloth tools have their own drag behavior.

**Spacing** is a percentage of tip diameter. Zero gives continuous strokes. **Stabilize** sets the trailing distance in pixels. **Pen radius** and **Pen strength** respond to pressure when the input device supplies it. **Load PNG tip** uses brightness multiplied by opacity, with white giving full influence. Use angle, scale, tiling and stroke direction to adjust the tip.

**Hardness** widens the full-strength center of tips that use the falloff curve. **Grazing fade** softens strokes on surfaces viewed nearly edge-on. **Protect open edges** pins boundary vertices. Leave this off when using the boundary brushes. Cloth brushes expose **Stiffness** to control how strongly they preserve edge lengths. **Height** controls buildup or groove depth on brushes such as Draw, Clay Strips and Crease.

Give the brush a name and choose **Save as new**. Project brushes appear at the top of the **B** palette. Use **Update** to overwrite a preset or **Save as new** to make a variation. **Export** and **Import** share settings and the embedded tip between projects in uv3D's `.uvbrush` format. A Blender `.blend` brush library requires recreating its settings and exporting its brush tip as a PNG.

### Additional brush families

| Family | What to try |
|---|---|
| Shape | Draw Sharp, Clay, Clay Thumb, Blob, Crease Sharp, Fill, Scrape Multiplane, Plateau and Trim build volumes or refine edges. Density redistributes existing vertices and preserves vertex count. |
| Deform | Try Grab 2D, Grab Silhouette, Elastic Grab, Elastic Snake Hook, Pull, Thumb, Nudge, Pose or Twist. Relax Slide and Relax Pinch redistribute vertices along the surface. Boundary tools need an open edge within reach. |
| Wrap | Move Surface and Relax Surface slide over connected triangles. Mirror Clone finds corresponding vertices across a local axis using the input topology. Relax Project and Move Project combine smoothing or dragging with projection onto Reference. Scene Project uses other visible meshes. |
| Cloth | Grab, planar and random grab, drag, push, inflate, expand, pinch, folds, stretch, bend and boundary variants solve local edge-length constraints with the surrounding mesh pinned. They work on the existing mesh without a scene-wide cloth simulation or collisions. |
| Color | Use hard, soft, pressure or square tips, Paint Blend, Airbrush, the Blend variants, Blur, Sharpen and Smear. Ctrl removes color. The project stores vertex colors and displays them in Object Mode. Standard OBJ export omits this paint. |

These are native uv3D tools for fixed-topology meshes. Dynamic topology, multiresolution subdivision grids and Blender's brush file format are outside this workflow.

### Using a reference mesh

Select the mesh to edit, Shift-select the **Reference** surface, then optionally Shift-select a separate **Clone Source** before adding **Sculpt**. On an existing node, connect the green inputs in that same order. Leave **Clone Source** empty to clone from **Reference**. Changing either input leaves earlier strokes intact.

- **Clone** requires matching topology and vertex order. It aligns the source patch to the current surface before transferring detail. Enable **Copy positions** in Node Properties to use the source vertices' exact world positions as targets.
- **Project** works across different topologies. It traces both directions along each vertex normal and takes the nearest triangle hit. **Max distance** defaults to zero, which uses the brush radius in world space. Enter a positive distance to set a fixed reach. Misses leave vertices untouched.
- **CloneProject** uses both settings. It projects from each cloned position along the editable vertex's normal. Strength and falloff apply once to the combined movement. If no surface is within reach, the vertex stays in its original position.

To repair a stretched patch while keeping it on a scan, connect the scan to **Reference** and an undeformed copy of your editable mesh to **Clone Source**. Paint with **CloneProject**. One **Ctrl+Z** undoes both changes.

## Smooth Mesh

Select a mesh and use **Tab → Smooth Mesh** in the Node Editor. You can also select a **Vertex Attribute** to connect both its mesh and its weights automatically. Leave the orange **Influence** socket empty to smooth the entire mesh. With an attribute connected, a weight of 0 pins a vertex and 1 applies the full Factor on each pass. Pinned vertices still guide their neighbors.

Each pass moves vertices toward the average midpoint of their connected edges, following [Blender’s Smooth modifier](https://raw.githubusercontent.com/blender/blender/main/source/blender/modifiers/intern/MOD_smooth.cc). All vertices use the positions from the start of the pass. Loose edges count, isolated vertices stay fixed and disconnected parts stay separate. Smoothing preserves topology, UVs and materials.

- **Factor** defaults to **0.5**. At **1** a fully weighted vertex moves halfway toward the average position of its neighbors. Negative values move away from that average.
- **Iterations** runs **1–1000** passes and defaults to **1**. More passes soften details and can shrink the mesh.
- **X**, **Y** and **Z** control the local axes independently. All start enabled. For example, enable only **Z** to soften a height field while keeping the footprint fixed.

## Laplacian Smooth

Select a mesh and use **Tab → Laplacian Smooth** to relax surface detail while keeping the original topology. Select a **Vertex Attribute** instead to connect both its mesh and its weights. An empty **Influence** socket applies the full effect everywhere. With a connected attribute, each weight scales the local strength on every pass and zero pins the vertex.

- **Factor** controls the interior using cotangent weights. **Border** independently smooths open edges and loose curves using inverse edge lengths. Both default to **0.01**. Set Border to **0** to keep an outline fixed. Negative values exaggerate detail.
- **Iterations** defaults to **1**. Use **0** to bypass the node or up to **1000** passes to repeat the effect. Each pass solves for the enabled local **X**, **Y** and **Z** coordinates.
- **Preserve Volume** starts enabled. It compensates for shrinkage separately on each closed shell, respecting pinned vertices and disabled axes. Open surfaces have no enclosed volume. On a regular cube, turn this off to see uniform shrinkage.
- **Normalized** starts enabled for consistent smoothing across mesh scales. Turn it off to increase the relative influence on smaller faces.

The node uses an implicit solve based on [Blender’s Laplacian Smooth modifier](https://github.com/blender/blender/blob/main/source/blender/modifiers/intern/MOD_laplaciansmooth.cc). If extreme settings prevent convergence, the input passes through unchanged and Node Properties shows a warning.

## Corrective Smooth

Select the output of a deformation such as a masked Transform, Mesh Deform or Surface Deform. Press **Tab → Corrective Smooth** in the Node Editor. Connect a **Vertex Attribute** from the same mesh to **Influence** to limit the correction. A weight of zero pins a vertex and an empty socket gives every vertex full influence.

The node smooths both the current pose and its rest shape, then restores surface detail in the orientation of the bent mesh. The rest shape comes from the original mesh or the latest operation that rebuilt its topology. Place the deformation after that operation so the node can compare the two shapes. At the default **Scale** of **1**, an undeformed input stays unchanged.

- **Factor** controls the strength of each pass and starts at **0.5**. **Iterations** defaults to **5** and accepts **0–1000**. Zero bypasses smoothing.
- **Smooth Type** offers **Simple** for equal neighbor weights and **Length Weight** for weights based on the current edge lengths.
- **Only Smooth** previews the relaxed surface. With it turned off, **Scale** sets how much detail returns. **0** leaves the surface smooth and values above **1** exaggerate the detail.
- **Pin Boundaries** holds vertices on open polygon edges in their incoming positions. Both toggles start off.

For background on the technique, see [Blender’s Corrective Smooth manual](https://docs.blender.org/manual/en/4.5/modeling/modifiers/deform/corrective_smooth.html).

## Solidify

In Edit Mode press **3**, select faces and choose **Ctrl+F → Solidify** (or press **6** in the menu). The original selection becomes a **Face Attribute** mask. The two surfaces and the rim faces stay selected. **Ctrl+Z** removes both nodes together. Use **Tab** in the Node Editor to add Solidify directly. Without a mask it processes every face.

**Thickness** sets the distance between the surfaces in local mesh units. It defaults to **0.01 m**. Zero passes the original mesh through. Negative values reverse the direction.

| Offset | Placement with positive thickness |
|---|---|
| **−1** (default) | Keep the outer surface in place and build inward. |
| **0** | Split the thickness equally across the original surface. |
| **+1** | Keep the inner surface in place and build outward. |

Adjacent selected faces form a shared shell. Side walls close its borders, including holes. Vertices along the mask boundary split from unselected faces so the surrounding geometry stays in place. Closed surfaces get a second surface with reversed winding. Use consistent face normals and reduce Thickness if the shell intersects itself at tight folds.

## Bridge Edge Loops

1. In Edit Mode press **2** for edge selection. Select two separate boundary loops or two open edge chains. You can also use loose edges or select across parts of a **Join Mesh**.
2. Press **Ctrl+E** over the viewport and choose **Bridge Edge Loops**. Press **Enter** or **1** to choose it directly. **Esc** and right-click cancel.
3. In Node Properties, set **Number of Cuts** from 0 to 64. Zero connects the sides directly. Each cut adds one intermediate row of vertices.
4. On closed loops, **Twist** shifts the destination by a signed number of vertices. Try **1** and **−1** to turn the bridge in opposite directions. Open chains keep their endpoints aligned.

The new faces stay selected. An **Edge Attribute** stores the original edge selection and feeds the orange mask socket. Edit that attribute to change the boundaries. **Ctrl+Z** removes both nodes together. You can also use **Tab** to add the node after an Edge Attribute. Without a mask it uses all open borders and loose edges.

Matching counts produce quads. Different counts add triangles where needed. For a stack of three or more loops, Bridge orders their centers along the widest axis. Intermediate loops need both sides free. The selection must form separate, unbranched paths of the same kind. Edges with two faces are already occupied. Bridging joined parts uses their transformed positions and the first participating part’s material.

## Delete, Dissolve and Merge

Select elements in Edit Mode and press **X** or **M** over the viewport. Click an option, press its number, or use the arrow keys and **Enter**. **Esc**, right-click or a click outside the menu cancels. Each choice creates a modifier and an Attribute node with the original vertex, edge or face selection. **Ctrl+Z** removes both together.

| Menu | Options | Result |
| --- | --- | --- |
| **X** | Vertices, Edges, Faces | Delete the chosen elements. Deleting vertices also removes their incident edges and faces. Deleting edges removes incident faces. Deleting faces removes the edges and vertices they leave unused. |
| **X** | Only Edges & Faces, Only Faces | Keep the vertices, or keep both the vertices and edges. Switch to vertex or edge selection to work on the remaining geometry. |
| **X** | Dissolve Vertices, Dissolve Edges, Dissolve Faces | Remove internal edges and rebuild each connected region as one face. Use **Edge Loops** to remove a selected loop and its intermediate vertices, including on curved sides. |
| **X** | Limited Dissolve | Join neighboring faces within the **Max angle** in Node Properties. The default is 5°. |
| **M** | At Center, At Cursor | Merge to the average vertex position or the captured 3D cursor position. **Use 3D Cursor** updates that stored position. |
| **M** | At First, At Last | In vertex selection, use the first or last clicked vertex. Selections without click history use the lowest or highest selected vertex index. |
| **M** | Collapse, By Distance | Collapse each connected group of selected edges to its center, or weld nearby selected vertices using the **Distance** in Node Properties. |

You can add all three nodes from the Node Editor with **Tab**. When added after an Attribute, **Mask Domain** chooses the matching vertex, edge or face operation. An unconnected mask applies to the whole input. A connected empty mask leaves the mesh unchanged.

**Weld a seam across parts.** Select **Join Mesh**, enter Edit Mode and press **1** for vertices. Select the vertices on both sides of the seam, or press **A** to select all. Choose **M → By Distance**. Then press **3**, select the adjacent faces and choose **X → Dissolve Faces**. You can also select the shared edge and choose **X → Dissolve Edges**. The resulting n-gon selects, paints and extrudes as one face.

Merge uses the transformed positions of all participating parts. Across parts, **Distance** uses world units and the combined mesh takes the first participating part’s material. Unselected parts keep their transforms and materials. Within one part, **Distance** uses local mesh units. **Collapse** operates on each connected group separately.

Dissolve needs one continuous boundary per region. For a closed shell or a region with a hole, Node Properties reports the problem and keeps the affected part unchanged. Dissolve those regions in smaller sections.

## Edit a mesh

1. In **Object Mode**, click a mesh in the viewport. The Node Editor selects the visible node that produced it. For example, clicking the starter mesh selects Material. Clicking either part of a joined mesh selects Join Mesh.
2. Press **Tab** over the viewport to enter Edit Mode. **Ctrl+Tab** opens a pie menu with the selected node’s available modes. Meshes offer Object and Edit, and connected Attribute nodes also offer Paint. Click a mode, or hold **Ctrl+Tab**, move toward a mode and release **Tab**. Right-click or press **Esc** to dismiss the menu. In Edit Mode, choose **1** for vertices, **2** for edges or **3** for faces.
3. Click an element, **Shift+click** to toggle individual elements, or drag a box from empty space. **Shift+drag** adds to the selection. The box selects visible vertices, edge midpoints or face centers. **A** selects all elements in the current mode except those hidden with **H** or **Shift+H**.
4. On a mesh node other than Transform, press **G** to move the selection, **R** to rotate or **S** to scale. Move the pointer to preview the result. Left-click or press **Enter** to confirm. Right-click or press **Esc** to cancel. The active node, mode and element selection stay in place. Repeat the shortcut to adjust the same Transform.
5. In Object Mode, use the same transform shortcuts on selected visible objects. With a gizmo active, **Ctrl+drag** moves an object.

### Viewport selection tools

Choose a tool on the left of the viewport, or press its key over the viewport. Only one tool is active at a time. Choosing a selection tool hides the transform gizmo. These tools work in Object Mode, Edit Mode and Attribute Edit Mode. Paint Mode keeps its own brushes.

| Tool | Key | Use |
|---|---|---|
| Tweak | **T** | Click to select. Drag an object or mesh element to move it through a Transform node. Attribute Edit Mode only changes the selection. |
| Select Box | **B** | Drag a rectangle, even when starting over an already selected point or a former gizmo handle. |
| Select Circle | **C** | Click or sweep across visible geometry. Set the radius beside the tool or press **[** and **]**. |
| Select Lasso | **Shift+L** in Edit Mode, **L** in Object Mode | Trace a freehand outline. The last point connects back to the first on release. |

Hold **Shift** while dragging to add to the selection or **Ctrl** while dragging to subtract. **Esc** or right-click cancels a selection drag. Box and Lasso test vertices, edge midpoints and face centers. Circle also picks edges and faces crossed by the stroke.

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

Type a signed number or a calculation to override the pointer and snapping. For example, press **R**, **Z**, type `360/8` and press **Enter** to rotate 45 degrees. **Tab** cycles through the allowed axes in X, Y, Z order. One scale factor applies to all allowed axes until you enter separate factors. **Backspace** edits the current value and **Delete** clears numeric input.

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

Release to confirm or press **Esc** to cancel. Click the active gizmo tool again or press **B** to switch to Select Box. Dragging a selection rectangle from empty space also switches to Select Box. The keyboard shortcuts work with the gizmo hidden.

### Proportional editing

Hover over the viewport and press **O** or click the concentric circles beside the magnet. Object Mode and Edit Mode remember separate toggles. Select what to move, rotate or scale, then use **G**, **R**, **S** or the gizmo.

- During the transform, scroll **down** to grow the influence circle or **up** to shrink it. **Page Up** and **Page Down** also work. The arrow beside the circles lets you set the radius in meters. **Shift+O** cycles the eight falloff curves.
- In Edit Mode, influence starts at every selected vertex, including the vertices of selected edges and faces. You can also select curve control points. Hidden vertices stay put. **Connected Only** (**Alt+O**) measures distance along visible edges, keeping disconnected pieces separate. **Projected from View** measures distance in the view plane, ignoring depth. With both off, distance is measured in 3D.
- Confirming an edit stores the falloff in a Float **Vertex Attribute** or **Point Attribute** connected to the Transform. You can edit or paint that mask later. The source selection stays intact. **Esc** or right-click cancels the preview.
- In Object Mode, nearby visible geometry follows according to the distance between object origins. The affected objects keep their own Transform nodes. Bone poses and pivot edits stay independent of proportional editing.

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

### Bones

Press **Tab** in the node editor and search for **Bone**. With nothing selected, the node displays a one-meter octahedral bone pointing along local +Y. Select a bone and add another to place a child at the parent’s tip.

- Connect a blue bone output to **Bone Parent** on the left. The child inherits translation, rotation and scale, even when the parent is hidden. Transforming a selected chain moves it once.
- Connect a mesh to the green **Mesh Display** input on the right to replace the default shape. You can also select a mesh before adding Bone. Its materials and geometry remain live. The source preview turns off so clicking the shape selects the bone. Disconnect the mesh to restore the default shape.
- In **Object Mode**, use **G**, **R** and **S** to pose a bone. In **Edit Mode**, **G** and **R** change its rest position and axes in the parent’s space. **S** has no effect in Edit Mode. The shape is for display and picking. Use **Bone Deform** to skin a mesh.

### Automatic Weights

1. Position the bones inside the mesh in **Edit Mode**. Each bone runs one unit along its local Y axis from its pivot. Custom display meshes only affect how the bones look.
2. Select the mesh and the bones to bind. Press **Tab** and add **Automatic Weights**. The left input takes the mesh and the wide blue input takes any number of bones.
3. Use **Preview** beside a bone in Node Properties to see its weights. Press **Esc** to exit. You can also right-click the wide orange output to expose individual Float vertex attributes. Each field follows its bone’s name.
4. With **Automatic Weights** selected, add **Bone Deform** and click **Pair by Name**. This connects the mesh, bones and weight group. To use an existing Bone Deform, connect the same mesh and bones to it and drag the orange group output to its Vertex Attributes input.

Automatic Weights spreads influence from visible rest segments along connected mesh edges and normalizes the result per vertex. A fully occluded island falls back to proximity. Changing the input geometry or rest pose updates the weights. Posing bones in **Object Mode** reuses them.

### Bone Deform

1. Make a **Vertex Attribute** on the mesh for each bone. Choose **Float** to paint smooth transitions or **Boolean** for rigid regions. For automatic pairing, set **Attribute name** to the bone’s exact name.
2. Select the mesh, bones and attributes together and add **Bone Deform** with **Tab**. Alternatively, connect the mesh on the left, bone outputs to the wide blue middle socket and vertex attributes to the wide orange socket on the right. The orange socket also accepts whole attribute groups and uses their vertex fields.
3. In **Node Properties → Bone Pairings**, choose a vertex attribute beside each bone. **Pair by Name** fills in exact, case-sensitive matches. Ambiguous or unmatched names keep their current assignments. Choose **Unpaired** or hover over the field and press **Backspace** to clear it. Existing pairs follow renames.
4. Pose a bone in **Object Mode**. Its children follow, even when the parent has no weights of its own. The mesh updates from the rest pose defined by the bones’ pivot locations and rotations.

Each **Bone Pairings** row includes a **Weight** from 0 to 1. It starts at 1. Bone Deform first normalizes each vertex’s positive attribute values across paired bones, then scales each contribution by its row weight. For example, a weight of 0.5 applies half the bone’s translation, even when it’s the only bone. The unused influence stays in the rest pose. Hover over the weight and press **Backspace** to reset it to 1.

**Mute** turns off a bone’s direct contribution without changing its weight or pairing. **Solo** isolates one bone at a time, temporarily overriding its mute. Click the active **Solo** again to restore the mix. These controls affect skinning on this node only. Child bones still inherit their parent’s pose. Narrow panels show **M** and **S**.

Bone Deform defaults to linear blend skinning. Enable **Preserve Volume** to use dual-quaternion blending and reduce pinching at bends and twists. Bone scale still applies. Vertices with zero total weight stay in place. The mesh keeps its topology, materials and UVs.

### Transform nodes and masks

Select a **Transform** node in the graph and move the pointer over the viewport. **Tab** switches between two sets of controls.

| Mode on Transform | G | R | S |
| --- | --- | --- | --- |
| Object Mode | Move the node's output | Rotate about the pivot | Scale about the pivot |
| Edit Mode | Move the pivot | Rotate the pivot axes | No action |

Both modes update the same node and keep its connections, including any mask. The gizmo follows the same controls. In Edit Mode, **Pivot Location** and **Pivot Rotation** appear first in Node Properties. You can snap the pivot to the mesh itself without selecting any elements. The small colored axes show its orientation even with Global constraints.

Pivot Location is the center before the node's translation. Pivot Rotation sets the axes for rotation and scale, in XYZ degrees. Changing either pivot field keeps the transform values and re-evaluates the mesh with the new pivot. For example, on a fresh cube Transform, press **Tab**, **G X 1 Enter**, then **Tab** and **R Z 90 Enter** to turn the cube around the center of its right face.

When using **G**, **R**, **S** or the gizmo on a source, Join Mesh or Material, the source stays active and the viewport shows the transformed result. In Object Mode these tools reuse the unmasked **Transform** on that branch. In Edit Mode the first operation creates an **Attribute** with the selection and connects it to the orange mask input of a Transform. Selecting different elements creates a separate pair.

Reselect the same elements, in any order, to adjust their existing Transform. Matching checks the element domain, mesh part, topology, indices and full weights along the connected stack of Transform nodes. Fractional paint weights and unrelated branches stay untouched. Select the Transform itself and press **Tab** over the viewport to edit its pivot.

### Attribute types and presets

Choose **Vertex Attribute**, **Edge Attribute** or **Face Attribute** for a mesh, or **Point Attribute** or **Spline Attribute** for a curve. Each node keeps its domain when you change **Preset** or **Data type** in Node Properties.

| Preset | Data type | Suggested use |
| --- | --- | --- |
| Selection mask | Boolean | On/off selections |
| Weight | Float | Deformation influence from 0 to 1 |
| Unbounded float | Float | Signed quantities or values above 1 |
| ID | Integer | Discrete identifiers with nearest sampling |
| Crease | Float | Sharp transitions with a grayscale preview |
| Stiffness | Float | Full influence by default and painted exceptions |
| UV | Vector 2 | Coordinate pairs |
| Normal | Vector 3 | Directions with normalized interpolation |
| Velocity | Vector 3 | Motion vectors with a magnitude preview |
| RGBA color | Color | Four channels with a color picker |
| Rotation | Quaternion | Unit rotations in X, Y, Z, W order |
| Transform matrix | Matrix | A 4 × 4 matrix, initially the identity |
| Text label | String | Named regions with distinct preview colors |

Choose **Vector 4** directly for four independent channels. A preset applies all settings together. Changing the type converts assigned values, which can discard components or precision. **Ctrl+Z** undoes a change. The preset menu shows **Custom** when the current settings differ from every preset.

- **Default** supplies the value of unassigned elements. **Remove**, **Delete** and erasing restore it. Changing the default retains different assigned values, including explicit zeros.
- **Minimum** and **Maximum** set the display range for numeric fields. Enable **Clamp** to limit both existing and new values to that range. Turn it off before entering signed or larger values. The limits apply per channel. Booleans, text and rotations use their own type rules.
- **Interpolation** controls how a node combines source elements. Automatic uses Linear for continuous data, Threshold for Boolean, Nearest for Integer and String, and Spherical for Quaternion. Choose Majority for labels, Any or All for masks, or Normalized for direction vectors. Only compatible options appear.
- **Visualization** changes the preview in Edit and Paint Mode. Choose Weight, Grayscale, Signed, Categories, Color, Direction, Magnitude or Off where available. Categories gives the same value a consistent color. The range and preview never rescale the stored data.

### Using attributes as masks

Transform and other influence inputs accept Boolean, Integer and Float attributes. They limit the influence to 0 through 1 while retaining the original field. A weight of 0.25 moves a vertex one quarter of the way to its transformed position. A vertex shared by several edges or faces uses their highest weight once. Converting a Float mask to Boolean makes every nonzero value true.

To save a selection separately, select elements in mesh Edit Mode and add the matching attribute node in the Node Editor. For example, a face selection goes into **Face Attribute**. **Show selection** restores it on the input mesh. Change the selection, click the Attribute node again and choose **Capture selection** to replace the saved values. With Attribute selected, adding **Transform** connects both its mesh and mask automatically.

Select Attribute to inspect the selection type, vertex count and any individual origins. Select Transform to change orientation, translation, rotation, scale or the pivot. Local axes follow upstream rotations. When editing an existing Transform, viewport gestures are converted into its current orientation. **Ctrl+Z** undoes each confirmed operation and any mask created with it in one step.

Masks identify elements by source, join input path and mesh resolution. Changing a tube’s resolution sets the mask aside until that resolution returns. Disconnecting the **green mesh input on Attribute** leaves its saved selection intact and temporarily disables the masked transform. Reconnecting a matching mesh restores it. Disconnecting the **orange mask input on Transform** applies the transform to the entire mesh. Edits on Join Mesh leave its input nodes intact.

### Convert Attribute

Select an attribute or filter, add **Convert Attribute**, then choose **Target domain**. Each output element combines its directly connected sources according to the interpolation setting. Unassigned elements use the field default. Standard weights use the average. For example, a face with one fully weighted corner and three unassigned corners gets a weight of 0.25.

| Target | From vertices | From edges | From faces |
| --- | --- | --- | --- |
| Vertex | Same value | Edges meeting at the vertex | Faces touching the vertex |
| Edge | Both endpoints | Same value | Faces sharing the edge |
| Face | All corners | Boundary edges | Same value |

### Attribute Math

Select an attribute and add **Attribute Math**. The orange input on the left is **A**, the one on the right is **B**. Each empty input shows a numeric field in Node Properties. Type a value or expression such as `1/2`. Both values default to 0. Connecting a wire hides the number and disconnecting restores it. **Swap A and B** swaps both wires and numbers.

To combine two attributes, select the first, Shift-click the second, then add **Attribute Math**. They need the same mesh and domain. Use **Convert Attribute** to match the domains. With two numbers and no mesh input, the result is a constant. Connect it to another Math node or to the mask of a Transform with a mesh input.

**Add**, **Subtract** (A − B), **Multiply**, **Divide** (A ÷ B), **Minimum** and **Maximum** operate on each element independently. Unassigned elements use the field default. Division by zero returns zero. Standard weights stay between 0 and 1. For unclamped results, choose **Unbounded float** on the source. Vector, matrix and color operations work per channel, and a scalar operand applies to every channel.

### Invert and remap attributes

**Invert Attribute** computes `1 − value`. An unassigned element with the default weight of 0 gets a weight of 1.

**Remap Attribute** maps input weights on the horizontal axis to output weights on the vertical axis. The diagonal passes weights through unchanged. Click the graph to add or select a point, then drag it or edit **X · Input** and **Y · Output**. The two endpoints move vertically. Use **Delete** over the graph to remove the selected interior point, or **Reset** to restore the diagonal.

- **Clamped** smooths the curve while keeping peaks and valleys at their control points.
- **Auto** uses a smooth tangent through each interior point.
- **Vector** gives straight segments between adjacent Vector points.
- **Factor** blends the original weights at 0 with the full curve result at 1.

Select a filter to preview its output without changing the source. Math, Invert and Remap accept numeric fields and colors. Boolean inputs contribute 0 or 1. Connect the result to another filter, the matching Save Attribute node or a compatible mask input.

### Smooth Attribute

Select an attribute or a loaded mask and add **Smooth Attribute**. Its orange output keeps the same domain. Standard Boolean masks produce Float weights. Typed fields use their own interpolation rules. Select the filter to preview the weights. Edit the source node to change the original mask. Connect the filter to a **Transform**, another **Smooth Attribute** or the matching Save node.

Each iteration averages an element with its immediate neighbors, then mixes the old value toward that mean by **Strength**. Set **Iterations** from 1 to 1,000. The defaults are one iteration and 0.5 strength. At strength 1, an isolated vertex of weight 1 on a cube gives itself and its three neighbors a weight of 0.25 after one iteration. More iterations spread the weights farther along connected geometry.

### Save and load attributes

1. Select the source attribute or filter. Add **Save Vertex Attribute**, **Save Edge Attribute** or **Save Face Attribute** to match its domain. The orange input connects automatically. Click **Save JSON…** in Node Properties.
2. Select the destination mesh and add **Load Vertex Attribute**, **Load Edge Attribute** or **Load Face Attribute**. Click **Load JSON…** and choose a file of that domain. The mesh can come from another graph. Use the same primitive layout, tube segment and side counts, OBJ vertex and face order, and Join Mesh input order. Values follow element indices, so swapping two identical inputs also swaps which part receives each mask.
3. Edit or paint the loaded values, or add **Transform** with the Load node selected to connect both the geometry and the mask.

Older projects keep each saved attribute's domain. Older Load nodes use their embedded data and Save nodes use their connected attribute. File nodes without domain information default to Vertex.

The JSON file stores one attribute at the current mesh resolution. Version 2 stores the domain, type, default, limits, clamp state, interpolation, visualization, values that differ from the default, and any individual origins. Version 1 Boolean and Float files still load with their original mask settings. **Reload** replaces edits with the file contents. A failed load keeps the previous values. To write edits to disk, connect the Load output to the matching Save input and click **Save JSON…**. Undo affects the graph and leaves files on disk unchanged.

### Editing and painting attributes

Select a mesh node and add a vertex, edge or face attribute. With that node selected, choose **Edit Mode** or **Paint Mode** in Node Properties or the viewport mode menu. Both modes show the input mesh without changing visibility in the graph. Use **Done** or **Tab** over the viewport to return to the result.

- Set **Preset** or **Data type** and adjust **Attribute settings**. **Clear all** restores defaults across all saved mesh resolutions. The **1**, **2** and **3** shortcuts change selection domains on mesh nodes only.
- In **Edit Mode**, click, Shift-click, drag a selection box or press **A**. Set **Value** and click **Assign** or press **Enter**. **Remove** or **Delete** resets only the selected elements. Selection is independent of the stored values.
- In **Paint Mode**, choose a brush in the viewport header or Node Properties and left-drag on the surface. Hold **Shift** to smooth or **Ctrl** to erase. Releasing the modifier restores the chosen brush, even during a stroke. **Esc** or right-click cancels the stroke. **Ctrl+Z** undoes the entire stroke.
- Each brush sample starts on the frontmost face under the cursor. The radius in pixels converts to a surface distance at that depth. The brush follows connected faces around corners and stops at gaps. A large brush can reach the far side if the path around the mesh is short enough.
- Weights run from blue (0) through cyan (0.25), green (0.5) and yellow (0.75) to red (1). Vertex values blend across the surface. On a coarse mesh such as a cube, paint near its vertices or choose the face domain to paint whole faces. **W** reveals the wire overlay and vertex targets.

| Brush | Weight preset | Boolean |
| --- | --- | --- |
| Draw | Blend toward **Value**. | Set the chosen true or false value. |
| Add | Increase by **Amount**, up to 1. | Set to true. |
| Subtract | Decrease by **Amount**, down to 0. | Set to false. |
| Smooth | Blend toward the average of each element and its neighbors. | Use the majority of neighboring values. Ties keep the current value. |

Draw and Smooth also work with typed values. For text and integer smoothing, choose **Majority** to let neighboring categories win. Add and Subtract are available for numeric fields, colors and masks. Smooth follows mesh connectivity. Vertices share an edge, edges meet at a vertex and faces share a boundary edge. Separate parts of a Join Mesh stay independent.

Press **F** to adjust radius or **Shift+F** to adjust strength. Move the pointer closer to or farther from the center of the ring. Left-click or **Enter** accepts the preview. Right-click or **Esc** restores the original setting. **[** and **]** also resize the brush.

#### Symmetry and falloff

The viewport and Node Properties share the same paint settings for each Attribute node. Toggle **X**, **Y** and **Z** independently to reflect the brush across the mesh's local origin. Two axes give four brush positions and all three give eight. A joined mesh uses one origin at the average of its input origins. Purple rings preview the reflections. Mirrored strokes can reach the far side of the mesh. Where the rings overlap, each element receives the strongest influence once.

Open the **Falloff** curve beside the symmetry buttons to set how strength changes from the center to the rim. Choose **Smooth**, **Linear**, **Sharp**, **Sphere**, **Root** or **Constant**. Choose **Custom** to drag three points vertically at 25%, 50% and 75% of the radius. The curve stays level or decreases toward the rim. **Reset** restores the original curve settings.

Float attributes default to **Smooth** with a full-strength inner quarter. Boolean masks default to **Constant**. On a Boolean mask, strength and falloff control the fraction of elements painted using a repeatable pattern. Use **Constant** at full strength to affect every element under the brush.

Each mesh node remembers its mode when you switch nodes. Editing a hidden node temporarily previews that output alone. Switching back to Object Mode restores the normal previews. Changing visibility explicitly takes priority over this local preview.

## Controls

| Area | Action |
| --- | --- |
| [Panels](#arrange-panels) | Click a header icon to change editors. Drag a corner to split, a divider to resize or a header to dock or swap. |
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
| Connections | Drag between a bottom output and a top input. Wide group inputs accept multiple outputs. Right-click an input or output to disconnect a wire, or click **×** in **Node Properties → Connections**. |
| Cut connections | Hold **Ctrl** and drag the **right mouse button** across wires. Crossed wires turn red. Release to cut them together, press **Esc** to cancel, or use **Ctrl+Z** to restore the entire cut. |
| Node Properties | Drag values, click the arrows to step, or type a value and press Enter. Click a node under **Connections** to inspect it. |
| Shortcuts | **F** frames the graph or the viewport in Object Mode. In Edit Mode it fills the selection. In Paint Mode it adjusts brush radius. The viewport’s frame button works in every mode. **Ctrl+Z** undoes a graph edit and **Ctrl+Y** redoes it. **F1** toggles the controls guide. |

## Development

- `src/graph.rs` defines the graph, checks connections for cycles and evaluates visible branches and their inputs.
- `src/project.rs` handles project files and keyboard shortcuts. `src/files.rs` replaces a saved file only after the new data has been written successfully.
- `src/attribute_file.rs` reads, validates and writes versioned JSON attribute files.
- `src/geometry.rs` builds and joins indexed cubes and tubes. Tube winding ratios reduce to a single closed path. Extreme dimensions can cause self-intersections.
- `src/modeling.rs` caches generated meshes. `src/modeling/` implements subdivision, loop cuts, extrusion, insets and bevels, and `src/viewport/cut.rs` previews rings on the input mesh.
- `src/viewport/` handles object and element picking, mesh selection and interactive transforms. The renderer and picker share the evaluated mesh.
- `src/renderer.rs` and `src/viewport.wgsl` draw the grid, mesh, selection outlines, wire overlay and vertex handles. Geometry buffers are reused when only the camera, transform or material changes.
- `src/panels.rs` and `src/panels/` manage the workspace trees, panel controls and editor views.
- `src/main.rs`, `src/ui.rs`, `src/viewport.rs`, `src/nodes.rs`, `src/nodes/menu.rs` and `src/properties.rs` handle the window, layout and interaction.

The [performance measurements](PERFORMANCE.md) cover OBJ files, attribute evaluation and interactive viewport redraws. Run the CPU and file benchmark with `cargo test --release benchmark_grid -- --ignored --nocapture`.

The renderer provides an interactive solid preview, wire overlays, and a UV checker alongside the 2D UV layout.

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release
```

For timing measurements and the two optional live GPU checks, see [Performance measurements](PERFORMANCE.md). The optional symmetry comparison also needs a base OBJ at `UV3D_SYMMETRY_OBJ` and matching `_wrap_0.obj`, `_wrap_1.obj` and `_wrap_-1.obj` reference files.
