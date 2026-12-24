# Rendering, picking and 3D interaction

[Master §6](../archive/paraview-alternative-master-spec.md) · VIS-01, VIS-02

P0 offers surfaces, edges, wireframes, outlines, points, scalar coloring, glyphs, transparency, deformation, lighting and clipping. Provide perspective and orthographic cameras, scale/orientation, legends, measurement and numeric widgets. Basic structured volume rendering supports transfer functions and quality controls. P1 adds brick streaming, gradient lighting, iso-volume, multi-volume and advanced transparency. P2 adds distributed compositing and optional XR where justified.

1. Build a render snapshot tagged with project revision and source generation. Stage uploads under bounded device leases. Select visible representations using culling and documented screen-error/budget policies.
2. Record whether geometry uses bounds, sampling, simplification or full resolution, and surface its quality in the view. Use camera-relative drawing where needed. Keep source/render transforms distinct.
3. Pick using ID buffers and spatial hit reconstruction as supported. Map preview hits to source geometry when possible. Expose ambiguous or unavailable picks. Quantitative probes query validated data rather than GPU display buffers.
4. Provide a perceptually uniform default, categorical and color-vision-friendly choices. Explain log domains and distinguish missing/NaN, constant and invalid ranges. Keep color bounds and units visible.
5. On device loss show fallback state, preserve committed project, reconstruct resources or switch to validated lower-feature rendering. Cap uploads during fallback and expose unsupported views and remedies.

Prove no stale snapshots on rapid edits, correct pick IDs at extreme coordinates, selection with culled/decimated blocks, and device-specific numerical/image and fallback cases. Use recorded drivers, tolerant golden tests and measured reference performance under B07 and B11.

## How the view is drawn

The crate `isogaze-render` draws the 3D view. It has no window, so the desktop and the command line use the same code. The graphics card draws through `wgpu`. When there is no usable graphics card, or when it stops, the processor draws the same picture and the view shows **Drawn by the processor** with the reason.

A solid mesh is drawn as its outer faces only. A face that two cells share is never visible, so it is left out. The view sharpens for a moment after the camera stops, because it adds up 16 slightly shifted pictures to smooth the edges. A pick always uses one exact picture and gives the number of the source cell.

`RenderSnapshot::with_layer` adds any `Dataset` to the picture with a `Style`: one color or a field, opacity, line width in pixels or tubes, and balls for single points. A pick tells which layer it hit. Layer 0 is the model.

### Large models

The window never builds a picture itself. `app/picture_work.rs` gives each request to one worker thread, which builds the picture, copies it to the graphics card in parts of 8 MB and hands it over complete. Until then the old picture stays, and its camera fit, picks, markers and overlays stay with it. The view says **Preparing 5.0 million cells** after 300 ms.

- Only the newest request waits. A running build stops when the model or its results changed, or when it has run for 400 ms. A shorter build finishes, so that a slider still shows steps on the way.
- When a file is read, its memory reservation shrinks from the estimate for reading to the true size of the data. Opening also reserves a share for the picture, so the first picture uses this share before it asks for more. What the first picture leaves over is given back at once. Later pictures reserve what they need.
- A reservation counts as taken from the moment it is made. The free memory of the computer does not show it until the bytes are allocated, so the desktop subtracts reserved bytes that are not allocated yet (`Lease::mark_allocated` ends this). Without it, two large requests made close together would both see the same free memory. On a computer where the processor and the graphics card share memory, models and pictures draw on this one pool, and all pictures together stay within 70% of what the graphics card recommends.
- The worker reserves what a picture needs beyond that share, in main memory and on the graphics card. If the old and the new picture do not fit together, the old one is released first, its last image stays on the screen, and the view says that it is preparing. If the new one still does not fit, the view shows a simpler model and says so. It joins the points in each of 256 boxes along a side, has no mesh lines, and needs at most 64 MB. Its picks still give true cells. It is never saved as a picture. Only when this one does not fit either, the view gives the reason and the amount that is missing.
- A run of filters reserves its own estimated peak, without the model, because the memory of the model is already in use. `clip_memory.rs` estimates a clip from the cells that it keeps and cuts. `tests/graph_memory.rs` measures the real peak with a counting allocator: no tested filter may need more than its estimate, and the estimate of a plane or sphere clip may be at most twice the need. A run waits up to 5 seconds while a picture is still taking its memory, if the filters could fit afterwards. If the filters do not fit, the message names them, the memory they need, the memory that is free, and what helps.
- The graphics card is also started by a worker, and the key results of a model with more than 100,000 points or cells are computed by one.
- **Cancel** stops the build. The camera fit that belonged to it is kept for the next picture. The button is in the status bar while a picture is prepared, also when it only waits for the graphics card to start. Afterwards **Prepare picture** in the view starts it again.
- A wait for the graphics card ends when you cancel, when the card is lost, or after 60 seconds without an answer. If the copy to the card fails, the processor draws the picture and the status bar shows **Software renderer** with the reason.
- The bounds and field ranges in the panels are computed by the same worker, once for each dataset.

A model with more than 600,000 triangles also gets a simpler one with at most 400,000. The worker measures how long the graphics card needs for the full model. If that is more than 30 ms, the view draws the simpler model while you turn it, and the full model when you stop. The simpler model joins nearby corners and leaves out the lines of the mesh. Picks, saved pictures, movies and ray tracing always use the full model.

### The first view and Fit view

The first view, **Fit view** (`R`) and the views in the **View** menu show the whole model with a margin of at least 8% on each side. `Camera::frame_model` uses the same method as a saved picture, with the eight corners of the box around the model. If you change the size of the view before you move the camera, the model is fitted again. After you move the camera, a new size does not change it.

### Cells with curved edges

Faces of [quadratic cells](../science/curved-cells.md) are drawn as curved. Each face is split into flat triangles along its true shape: 8 parts along each edge, or 4 parts if 8 would need more than 2 million triangles. A larger model gets 2 parts, up to 4 million triangles (500,000 faces). Above that, faces are drawn straight between their corners, as in a mesh without middle nodes. All faces of one dataset use the same number, so neighbours meet without gaps. The distance to the true surface becomes four times smaller each time the number doubles.

- The color of each triangle is the value of the quadratic field in its middle. A linear mesh uses the average of the corners, as before. The color range runs from the lowest to the highest node, so a place where the field goes past all its nodes has the end color. If you type the range yourself, such a place has the "above range" or "below range" color.
- The lines show only the true edges of the cells, and they follow the curve. **Points** shows only true nodes.
- A pick gives the source cell, the value in its middle, and the node nearest to the pointer on the screen. This can be a middle node, or a node on the far side of the cell.
- A slice or a clip cuts the cells into straight pieces first. The view leaves out the lines between pieces of the same cell when they lie in one smooth face (up to 35° between them), so the lines are the sides of the true cells and of the cut. It also leaves out the faces inside the solid where a whole piece meets the halves of a cut one. A pick on such a piece also names its curved cell. A new file does not store this, so a clip that is saved and opened again shows all its pieces.
- A sampled volume finds the place inside the curved cell for each sample and uses the quadratic field there.

To measure this in the real window, start `isogaze-desktop --audit-events --open <file>`. It then draws without a pause and prints each gap between frames of 50 ms or more (`[HOLD]`), and the time at which the picture appears or is refused (`[PICTURE]`).

The decision, its limits and measured frame times are in [ADR 0007](../architecture/decisions/0007-gpu-rendering.md).

## Seeing inside

**View > Appearance > See inside** sets the opacity of the whole picture, of the model surface and of each filter that is drawn as a layer. Surfaces that overlap are sorted for each pixel, up to 8 of them, and 4 while the camera moves. Layers behind these are left out, so a model with many see-through walls can look lighter in the depth than it is. At 0 % a surface is hidden. When the model surface is hidden, its outline stays.

**Show the field as a volume** draws the displayed field as a colored cloud. The app samples the field on a regular grid with 16 to 240 samples along the long side, and keeps a mask for places outside the mesh. Each solid cell with straight edges is split into tetrahedra for this, and the field is linear in each of them. The view states the size of the grid with the word "approximate": details smaller than one grid step are lost, and thin walls can look thicker or thinner. Raise the number of samples to see whether the picture changes. The opacity points say how dense each part of the color range is. A mesh without solid cells is refused. The work runs in the background, can be cancelled, and reserves its memory first.

## Light and ray tracing

**View > Appearance > Smooth shading** rounds the light over faces that meet at less than 35 degrees. Sharper edges stay sharp. It changes the light only, not the shape or the values. A model with more than 2 million triangles stays flat.

**Darken corners** and **Soft shadows** make the shape easier to read. They make colors darker, so switch them off to compare a color with the legend. See-through surfaces neither cast nor receive shadows. The software path does not draw these two.

**Ray trace when the view rests** replaces the picture with an exact one, with shadows and dark corners, when the camera stops. It starts with one sample and improves up to 256. The view states the number. Moving the view shows the fast picture again. Picking works in both.

[Save the view as a picture or a video](../projects/automation-and-export.md#pictures-and-videos)

## Cutting a model open

**Slice** in the desktop cuts through the middle of the model, across its thinnest direction. The normal and offset can be changed in the Inspector. After **Run Exact**, the view hides the side that the normal points to and colors the cut with the displayed field. With several slices, only the part behind all of them stays. **View > Cut open at slices** shows the whole model again, with the outline of each slice on it. A preview shows the outlines only, because it draws a sample of the cells.

A slice accepts tetrahedra, hexahedra, wedges and pyramids, also mixed in one mesh. Lines and surface cells in the same mesh are left out. Values on the plane are interpolated along the cell edges, which is exact for a linear field and for cells with flat faces. A cell with a bent face is an approximation. A face that two cells share on the plane counts once. Probe and surface extraction accept the same cells.

## Chains of filters in the view

A new filter takes the node that is selected in the Pipeline panel. When a probe is selected, the new filter takes the input of the probe. The panel lists each filter below its input, and **Input** in the Inspector changes the input. A node cannot take its own result or that of a filter that depends on it. **Remove** gives the input of the removed node to the filters that used it. Undo and Redo restore the filter setup and rerun changed filters. While that runs, Model shows **Updating**. A loaded source stays available while its filters update.

**Hide** and **Show** change what the view draws. The view uses a visible model that contains the selected field when one is available. The first visible model is the default. Slice, contour and streamline overlays belong to the model they take as input. When only those are visible, it is the first of them. The legend, the fields in the menu and the view modes belong to it. Its slices and contours cut it open or stand inside it. Every other visible node is a layer over it in the same color range. A layer that does not have the displayed field has one plain color. Lines are 2.5 pixels wide. The camera frame stays that of the source, so the view does not move when a node is hidden.

A surface, a threshold, a clip, a warp and every filter that computes fields hide their input, because they show the same shape or a part of it. The input stays visible until the filter has run. Opening another dataset starts a new outline.

A saved project keeps the added filters, their inputs and the hidden nodes. [Storage format](../runtime/graph.md#chains-of-filters)

## Clips, formulas and bent shapes

**Clip** keeps one side of a plane, a box or a sphere. The cut faces are closed, so the inside shows as solid. **Keep whole cells** leaves the cells uncut and keeps each cell that reaches the chosen side.

**Calculator** shows an error below the formula while you type, with the position of the first wrong character. **Integrate** lists its values under **Result**. The values line up on the right, and hovering shows their full precision.

**Gradient**, **Vorticity**, **Divergence** and **Q-criterion** are in the flow group of the **Filters** menu. Changing **Quantity** runs the derivative and colors the result by the new field. A velocity gradient contains nine components and the view colors by their magnitude in inverse seconds when the velocity is in meters per second.

When the model has a point field with three components and "displacement" or "deformation" in its name, the viewport shows the button **Deformed shape**. One click bends the model along that field and runs the filter. Gray lines show the original outline. The automatic scale makes the largest shift a tenth of the diagonal of the model, so the picture usually exaggerates the shift. The picture states the scale factor, also when a later filter uses the bent shape. The Inspector warns when sizes and integrals belong to a scaled shape. For real sizes, integrate before the warp. Clear **Automatic scale** and enter 1 to see the true shape.

[Methods and limits](../science/operators.md#clipping-field-maths-and-bent-shapes)

## Surfaces of equal value

**Contour** in the desktop starts at the middle of the range of the field. After **Run Exact**, the view draws the surface where the field has that value. It hides the skin of the solid cells and keeps the outline: the edges where two boundary faces meet at more than 30 degrees. Shells and lines stay visible, and **Wireframe** keeps the mesh lines. When a slice cuts the model open, the remaining part stays and the surface stands on the cut. With **Cut open at slices** off, the model stays whole and shows the lines of the slices and contours. **View > See contours inside** shows the whole model again, with the lines of the contour on it.

A contour accepts the same cells as a slice. Box-shaped cells that are aligned with the axes, with a linear field, give one exact polygon for each cell. Other cells are split into tetrahedra, and the field is linear in each of them. The split starts at the lowest point number of the cell and of each face, so two cells always divide a shared face the same way and the surface has no gaps. The result is exact for a linear field. For a curved field, the error falls as the mesh becomes finer.

A face between two cells that has the chosen value at every corner counts once. A value outside the range of the field gives an empty contour. A constant field is refused.

## Color maps

Choose a preset from the color-map menu. Color settings control the scale,
range, reversal, discrete steps, and colors for missing, below-range and
above-range values. Data range includes all tuples in the displayed dataset.
**Retained mesh** uses the full primary shown mesh after active cuts,
including available cut-face samples. Hidden nodes are excluded. Occluded
mesh samples contribute, so orbiting keeps the same range. A decimated
preview labels the range as sampled and omits slice cutaways. All time steps
combines the finite bounds
of the selected field and component across loaded frames, after the filters
that are shown have run on each frame. Custom range uses the entered bounds. A logarithmic scale
requires strictly positive bounds and data; otherwise the legend reports the
refusal and shows the linear scale in use.

The legend shows the active range and scale. Field names with a known unit
suffix, such as `speed_m_s` or `pressure_pa`, supply that unit. In Color
settings, edit a preset's color points or share the map as versioned JSON
through a file or the clipboard. JSON includes the stops, reversal, steps,
and the three special colors. The plot range and scale belong to the data
view and stay local to it.

## Following the flow

Click **Streamlines** in the viewport to trace from the inlet in both
directions. The filter prefers `velocity_m_s`, then `velocity` or `U`,
then the first three-component field. The Inspector lets you choose a
different velocity field, seed geometry, direction, and integration limits.
The filter publishes polylines that can feed another filter. The committed
output lists why the traces stopped.

By default, the viewport shows streamlines through the model outline.
Use **View > See streamlines inside** to restore the solid skin. Choose a
color field in the viewport to color lines by that field.

A flow result that contains its named inlet or has a matching staged
project mesh seeds from the centers of the faces carrying that inlet,
shifted slightly into the adjacent solids. The Inspector shows the
boundary label. Without that geometry, the Inspector says that the
seed grid starts just inside the upstream side of the solid bounds on the
dominant mean-flow axis.
