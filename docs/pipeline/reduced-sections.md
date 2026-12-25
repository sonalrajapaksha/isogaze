# Reduced static sections

Use a version 3 body with a section. Dimensions are in metres. The shell offset is the signed distance of the mesh reference surface from the middle, divided by thickness. Positive follows the right-hand normal of the mesh connectivity. A fully fixed selection restrains rotations on shells and beams. Partial supports restrain translations only.

| kind | inputs | element |
| --- | --- | --- |
| shell | thickness_m, optional offset from −0.5 to 0.5 | S3 or S4 |
| membrane | thickness_m | M3D3 or M3D4 |
| beam | size_m as two dimensions, direction as the first cross-section axis | B31 |
| truss | area_m2 | T3D2 |

Use GeometryDocument::mid_surface with opposing STEP faces or reduce_block with a size plan. Pass the mesh, parsed case and named zero-based node lists to Docker::solve_reduced with a staging directory, solve limits and cancellation token. ReducedMesh::static_deck exposes the same input for inspection. Use a point, edge or face node list. Each surface_force is a total force in newtons distributed equally among the selected nodes. This describes equal nodal forces and does not integrate a uniform traction on unequal tributary areas.

The result uses original node order and zero-based element indices. Integration point numbers retain CalculiX numbering. CalculiX expands shells and beams internally. Integration stresses are raw global tensor values in the solver order. A Gauss point is inside the section. Do not label it as an outer fibre. Nodal forces include applied forces. Use unloaded restrained nodes to inspect reactions.

Known limit: one small-displacement elastic static step. The reduced route is a Rust API and has no stored capability evidence yet. The ordinary volume route refuses a section to prevent an accidental solid solve.

## STEP command

Run `isogaze geometry shell part.step case.json` to list the source face ids and normals. Repeat with `--skins 'outer,inner' --out result.json` using the two ids from that source. Separate additional pairs with a semicolon. The first face defines the positive direction. Use `x_min`, `x_max` and the corresponding y and z names for the extreme node sets of the mid-surface in metres. A constant coordinate has no selectable extremes. This command uses the CAD display triangulation, which can be very coarse even on a large plane. Check refinement before using a peak stress.

## Axial references

Run `isogaze capability check reduced-sections`. The patch inputs use zero lateral contraction and a straight axis. For each of the four section types, five rectangles vary in length, section, stiffness and load. The target is the mean axial displacement, PL/(EA), to 0.02%. Compare the reaction at the fixed end with the total force to 0.1%. The original two, four and eight segment trials are saved as exact-strain-study.json. Uniform strain can give the exact answer at each resolution. In that event the order is undefined and this series cannot demonstrate convergence. Seeded mistakes change the section thickness, align the beam axis with its length and move the reference surface outside the wall.

The first run gave identical printed values on all three meshes for uniform strain and pure couples. The six original trial plans are retained as exact-strain-study.json for reproduction. They are patch tests. The transverse-force cantilevers measure order using successive displacement differences on 8, 16 and 32 elements. Their reference is the slender beam displacement PL³/(3EI) with a 2% bound and a minimum observed order of 1.5. The order check uses differences because shear deformation persists even when the mesh is fine.

A moment uses the three rotational degrees of freedom on a shell or beam. The specified total is divided equally across the selected nodes. A prescribed displacement uses metres with an empty component left unconstrained.
