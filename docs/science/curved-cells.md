# Cells with curved edges

A dataset keeps VTK cell types 21 to 29 as they are in the file. They have nodes in the middle of their edges, so an edge can be a parabola and a field can change with the square of the distance in one cell. `isogaze_core::shape` is the only place that knows the nodes, faces and functions of a cell. Readers, filters, the 3D view and charts all use it.

| Type | Cell | Corners | Nodes |
| --- | --- | --- | --- |
| 21 | Edge | 2 | 3 |
| 22 | Triangle | 3 | 6 |
| 23, 28 | Quadrilateral | 4 | 8, 9 |
| 24 | Tetrahedron | 4 | 10 |
| 25, 29 | Hexahedron | 8 | 20, 27 |
| 26 | Wedge | 6 | 15 |
| 27 | Pyramid | 5 | 13 |

## The shape module

The node order, the faces and the local coordinates (0 to 1) are those of VTK. A test compares the functions with values from VTK 9.7.

| Call | Result |
| --- | --- |
| `shape::element(cell_type)` | The table of one cell type: `corners`, `nodes`, `dimension`, `edges` with their middle node, and `faces` with their middle nodes. The linear types 3, 5, 9, 10, 12, 13 and 14 are in the same table. |
| `Element::face_type(nodes)` | The VTK type of a face from its number of nodes: 5, 9, 22, 23 or 28 |
| `Element::face_corners(face)` | The corners of a face, without its middle nodes |
| `element.functions(at)` | One weight for each node, and its derivatives along the three local coordinates |
| `element.position(nodes, at)`, `element.tangents(nodes, at)` | The place in space, and the three derivatives of the place |
| `element.locate(nodes, point)` | The local coordinates of a point in a solid cell, or nothing if the point is outside |
| `element.split(level)` | The cell cut into straight pieces with 2^level parts along each edge. `places` gives each new point as weights of the nodes, and `pieces` lists linear cells of these places. |
| `element.range(values)` | Two numbers that no value in the cell passes. A quadratic field can be higher than all its nodes. |
| `element.straight_error(values, level)` | A limit for the difference between the true function and the pieces of `split(level)`, if each piece is drawn with its own linear functions. It becomes four times smaller with each level. In a pyramid it becomes two times smaller, because of the tip. |
| `element.flat_error(values, level)` | The same limit for pieces that are drawn or cut as flat triangles or tetrahedra |
| `element.node_place(node)` | The local coordinates of a node |
| `element.is_turned(nodes)` | True if the middle nodes turn a part of the cell inside out |

The weights at the places on a face are the same numbers, bit by bit, from both cells that share the face. A face that is split as a triangle or quadrilateral gives the same places again. To join the pieces of neighbours, use the node numbers and weights of a place as its key. A place with one weight is a node of the mesh.

The functions reproduce every field of second degree in a cell with straight edges. The pyramid is the exception, as in VTK: it reproduces such fields on its faces and along its height, but not across its inside.

## What each filter does

| Filter | Result on cells with curved edges |
| --- | --- |
| Probe | The true function of the cell at the point. A point in the bulge of a face is inside the cell. |
| Integrate, point to cell | Gauss points on the true shape. The volume of a cell and the integral of its fields are exact to rounding. Lengths and areas in space contain a square root, so they are very near but not exact. |
| Gradient, divergence, vorticity, Q-criterion | The derivatives of the true functions at each node, also at the middle nodes. The value at a node is the mean of its cells. |
| Surface | True curved faces, VTK types 22, 23 and 28, that point outward |
| Threshold, and a clip that keeps whole cells | The true cells |
| Warp | Moves the middle nodes also |
| Calculator, cell to point | One value for each node or cell, as for other cells |
| Slice, contour, clip that cuts | Straight pieces, with a limit for the error. See the next section. |
| Streamlines | See [flow tracing](operators.md#flow-tracing) |

A pyramid has a tip where its local coordinates meet. The gradient there is taken at a distance of 10⁻⁶ of the height below the tip.

## Cuts are approximations

A plane cuts a curved cell along a curve. The slice, contour and clip filters split the cells into straight pieces first, and cut these. A slice or contour splits only the cells that the cut can reach. `element.range` finds these cells, so a cut through a bulge or through a peak between the nodes is not missed. A clip splits all cells at the same level, so that the pieces fit together. If the shape cuts no cell, a clip keeps the true cells. A clip that keeps whole cells also returns true cells, but it uses the pieces to decide if the shape cuts a cell. With a plane it checks the corners of the finest pieces (16 parts along each edge) in the cells where the nodes alone do not decide. A cell that only touches the shape within the error limit can thus be on either side.

All cells of one cut use the same number of parts along each edge: 1, 2, 4, 8 or 16. The filter takes the smallest number that keeps the limit below 0.1% of the model size and of the field range for a slice or contour, and below 0.4% for a clip. The result carries all point fields, so all of them count, also in a slice of the geometry only. It also stops at 16 parts, or when the pieces of the next step would need more than 128 MB. The first step, 2 parts, is allowed up to 512 MB. A larger mesh is cut as if its cells had only corners, instead of being refused. In all cases the result reports the limit that was really reached, so a mesh with steep fields can stay above these goals. In a clip with a ball, the limit includes the flat pieces of the ball.

The result reports the limit that was reached:

- A slice or contour has `approximation` with `parts_per_edge`, `largest_place_error` and `largest_value_error`. The value error is that of the chosen field; the errors of the other fields that the result carries are not listed. The CLI and the agent tools print it. A result without curved cells does not have this entry.
- A clip has the measures `straight parts along each curved edge`, `largest distance from the true shape` and one `largest error of point <field>` for each point field.

The place error is a length: no point of a piece is farther from its true place. The value error is the largest difference between the field in a piece and the true function at the same local coordinates. Both are limits, and the real error is usually much smaller. With twice the number of parts the limit becomes four times smaller. In a pyramid it becomes two times smaller, because of the tip.

The [memory estimate](../runtime/graph.md) counts these pieces before the filter starts.

`Dataset::pieces_of` gives the curved cell of each straight piece. Later filters keep this list, and files do not store it. The 3D view uses it to leave out the lines between pieces of one cell, and a pick names the curved cell. See [cells with curved edges](../visualization/viewport.md#cells-with-curved-edges).

## Cells that are turned inside out

If a middle node is too far from the middle of its edge, a part of the cell is turned inside out. Such a cell has no correct volume or values. Filters that need its shape stop and name the cell. A middle node at a quarter of the edge, as used at the tip of a crack, is allowed. A cell with all its nodes in mirror order is also allowed.

The check does not depend on a few sample places. The local size of a solid cell (the determinant of its Jacobian) is a polynomial. `shape/bernstein.rs` writes it with Bernstein coefficients, and the polynomial is never below the smallest coefficient. If a coefficient is negative, the cell is cut into halves along each axis and checked again, up to 6 times. The result is certain in these terms:

- In a solid cell that is accepted, the local size is nowhere below −0.1% of its largest value. The usual cell with positive coefficients is positive everywhere.
- A cell is refused if a negative size is found at a place, or if the limit of −0.1% cannot be shown after 6 rounds.

For faces and lines in space, the same check uses the part of the normal or the tangent that points along its mean. A single face that bends by more than 90° away from its mean normal is therefore refused.

Filters that only choose cells or move points do not make this check.

## Flow and line profiles

Streamlines, steady and time-dependent particles, and line profiles locate points directly in the quadratic volume. They interpolate point fields using all nodes and read cell fields from the enclosing cell. They refuse a turned solid and name it. Streamline and particle positions still carry the numerical error of the time integrator. An inlet with named point membership uses its curved faces when the membership includes their middle nodes.
