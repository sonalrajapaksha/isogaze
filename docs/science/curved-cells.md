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
| `Element::face_type(face)` | The VTK type of a face from its node list: 5, 9, 22, 23 or 28 |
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

## Flow and point samples

Streamlines, steady and time-dependent particles, probes, and line profiles locate points directly in quadratic tetrahedra, hexahedra, wedges, and pyramids. They interpolate point fields using all nodes and read cell fields from the enclosing cell. This sampling does not split the original geometry into straight pieces. Streamline and particle positions still carry the numerical error of the time integrator. An inlet with named point membership uses its curved faces when it includes their middle nodes.
