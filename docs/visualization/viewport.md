# Rendering, picking and 3D interaction

[Master §6](../archive/paraview-alternative-master-spec.md) · VIS-01, VIS-02

P0 offers surfaces, edges, wireframes, outlines, points, scalar coloring, glyphs, transparency, deformation, lighting and clipping. Provide perspective and orthographic cameras, scale/orientation, legends, measurement and numeric widgets. Basic structured volume rendering supports transfer functions and quality controls. P1 adds brick streaming, gradient lighting, iso-volume, multi-volume and advanced transparency. P2 adds distributed compositing and optional XR where justified.

1. Build a render snapshot tagged with project revision and source generation. Stage uploads under bounded device leases. Select visible representations using culling and documented screen-error/budget policies.
2. Record whether geometry uses bounds, sampling, simplification or full resolution, and surface its quality in the view. Use camera-relative drawing where needed. Keep source/render transforms distinct.
3. Pick using ID buffers and spatial hit reconstruction as supported. Map preview hits to source geometry when possible. Expose ambiguous or unavailable picks. Quantitative probes query validated data rather than GPU display buffers.
4. Provide a perceptually uniform default, categorical and color-vision-friendly choices. Explain log domains and distinguish missing/NaN, constant and invalid ranges. Keep color bounds and units visible.
5. On device loss show fallback state, preserve committed project, reconstruct resources or switch to validated lower-feature rendering. Cap uploads during fallback and expose unsupported views and remedies.

Prove no stale snapshots on rapid edits, correct pick IDs at extreme coordinates, selection with culled/decimated blocks, and device-specific numerical/image and fallback cases. Use recorded drivers, tolerant golden tests and measured reference performance under B07 and B11.
