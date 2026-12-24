# Sizes and refinement

Call `GeometryDocument::plan_size` with a target spacing in metres, measured contact widths in metres and a cell ceiling. It uses the smallest of the target, one third of each width, one third of twice volume divided by surface area and a 24-segment circumference on supported curved faces. The volume-to-area rule approximates thickness for wide thin plates. It can miss local webs. Estimated tetrahedra equal volume divided by the volume of a regular tetrahedron of that edge size, rounded up. Check the actual count and source digest with `SizePlan::check_result` before export. A size target is a spatial resolution, with no guarantee on stress accuracy.

Pass the STEP path relative to the geometry root to `tetra_request` and use `MeshJob::new` and the supervised Gmsh connector. The single closed solid and its faces supply the volume and boundary names. Overlapping face boxes can be ambiguous. A rectangular axis-aligned solid also supports `sweep_block` for quadratic hexes or `flow_sweep` for an OpenFOAM prism request across opposite ends. The latter has uniform axial layers.

For rectangular stock `reduce_block` constructs a centreline with rectangular section or a midsurface with thickness at a 10:1 aspect ratio. Ambiguous stock is refused. These are inspection meshes. Calling `require_solver` refuses both until the engine has the corresponding elements.

For small cracks `GeometryView::wrap_seams` snaps tessellated vertices to a grid and requires two oppositely directed uses per edge. Corresponding triangles move by at most the maximum vertex displacement by convex interpolation. The reported bound adds the source tessellation deviation. Inspect intersections and approve the changed surface before use. Large gaps and collapsed triangles need repair.

## Static refinement

Compare two successful solves on the same design with identical supports, material and loads. Use `GeometryDocument::refine_static` with the finer plan, the coarse and fine static evidence, a fractional target and the remaining cell allowance. The indicator is the change in maximum displacement divided by its fine magnitude. It assumes comparable peak locations. The next global edge size scales with the square root of target over indicator, constrained to 50–90% of the last size. Check at least three levels independently for rate. A peak on two planar regions at a unique concave straight edge returns the edge ID and stops peak-driven refinement. A singular point stress cannot justify a shape edit. Evaluate compliance or displacement away from that edge.

The independent CalculiX study in `tools/mesher/static_study.py` halves in-plane spacing on a quarter plate with a circular hole and a re-entrant L. It compares work under distributed traction. A single solid layer through thickness and a symmetry condition on the bottom are common to every level. The study measures in-plane convergence only.

For near-wall flow, call `MeshJob::with_wall_spacing` before staging a sweep. The requested transverse spacing must be smaller than the bulk edge length. The section uses all perimeter curves with a Gmsh boundary layer field, growth factor 1.2 and total requested width capped at the lesser of five first spacings and one bulk edge. The extrusion carries those triangles along the duct. Inspect the resulting first interior distances and quality before accepting. The uniform sweep remains the default for existing requests.

### Reading static evidence

A maximum at an edge tagged concave and shared by exactly two planes is a potential elastic singularity when the nodal coordinates lie on the line within modelling tolerance. The CAD edge ID identifies the location for inspection. A fillet has a finite radius and needs its own curvature-resolved comparison. Constraint and force membership describe the boundary conditions at a peak. A unique shape cause requires review of the load path.
