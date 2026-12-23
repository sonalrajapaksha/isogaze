# Rendering, picking and 3D interaction

[Master §6](../archive/paraview-alternative-master-spec.md) · VIS-01, VIS-02

P0 offers surfaces, edges, wireframes, outlines, points, scalar coloring, glyphs, transparency, deformation, lighting and clipping. Provide perspective and orthographic cameras, scale/orientation, legends, measurement and numeric widgets. Basic structured volume rendering supports transfer functions and quality controls. P1 adds brick streaming, gradient lighting, iso-volume, multi-volume and advanced transparency. P2 adds distributed compositing and optional XR where justified.

1. Build a render snapshot tagged with project revision and source generation. Stage uploads under bounded device leases. Select visible representations using culling and documented screen-error/budget policies.
2. Record whether geometry uses bounds, sampling, simplification or full resolution, and surface its quality in the view. Use camera-relative drawing where needed. Keep source/render transforms distinct.
3. Pick using ID buffers and spatial hit reconstruction as supported. Map preview hits to source geometry when possible. Expose ambiguous or unavailable picks. Quantitative probes query validated data rather than GPU display buffers.
4. Provide a perceptually uniform default, categorical and color-vision-friendly choices. Explain log domains and distinguish missing/NaN, constant and invalid ranges. Keep color bounds and units visible.
5. On device loss show fallback state, preserve committed project, reconstruct resources or switch to validated lower-feature rendering. Cap uploads during fallback and expose unsupported views and remedies.

Prove no stale snapshots on rapid edits, correct pick IDs at extreme coordinates, selection with culled/decimated blocks, and device-specific numerical/image and fallback cases. Use recorded drivers, tolerant golden tests and measured reference performance under B07 and B11.

## Cutting a model open

**Slice** in the desktop cuts through the middle of the model, across its thinnest direction. The normal and offset can be changed in the Inspector. After **Run Exact**, the view hides the side that the normal points to and colors the cut with the displayed field. With several slices, only the part behind all of them stays. **View > Cut open at slices** shows the whole model again, with the outline of each slice on it. A preview shows the outlines only, because it draws a sample of the cells.

A slice accepts tetrahedra, hexahedra, wedges and pyramids, also mixed in one mesh. Lines and surface cells in the same mesh are left out. Values on the plane are interpolated along the cell edges, which is exact for a linear field and for cells with flat faces. A cell with a bent face is an approximation. A face that two cells share on the plane counts once. Contour, probe and surface extraction still need hexahedra that are aligned with the axes.
