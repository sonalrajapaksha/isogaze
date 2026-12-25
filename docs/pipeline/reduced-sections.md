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
