# Meshes that stress the median dual

Isogaze solves flow on tetrahedra on their median dual, with one polyhedral cell around each mesh node. These small OpenFOAM meshes hold the shapes that break a simple version of that method. A generated script wrote them from structured grids of a 30 × 10 × 10 mm duct, except `gmsh-step`, which gmsh 4.15.2 made from two joined boxes with a maximum size of 2.5 mm. They contain no third-party geometry.

Each folder is an OpenFOAM `polyMesh`. `case.json` works with every folder. For `enclosed-zone`, add the region `probe` to `fluid.regions`.

| Folder | Shape | Expected |
| --- | --- | --- |
| `shared-node` | Two ducts that touch at one wall node | Accepted. No flow passes between the ducts |
| `shared-edge` | Two ducts that touch along an edge | Refused, with the position of the edge |
| `folded` | One interior node moved past its opposite faces | Refused: negative cell volume |
| `flipped-face` | One internal face listed with the wrong direction | Refused: non-orthogonality above 90° |
| `thin-plate` | A plate that ends inside the duct, 0.1 duct widths thick | Accepted with a warning: 25 wall faces have their cell centre behind them |
| `gmsh-step` | A duct that steps from 5 to 10 mm high | Accepted with a warning: 7 wall faces have their cell centre behind them |
| `unused-point` | A point that no face uses | Accepted, and the point is left out |
| `enclosed-zone` | One tetrahedron in the middle is its own zone | Refused: the zone is too thin to keep a cell |
| `concave` | A duct with an L-shaped section | Accepted. The split cells keep the volume of each cell |

`crates/isogaze-pipeline/src/polymesh/dual.rs` and `crates/isogaze-pipeline/tests/dual_mesh.rs` hold the tests. [Limits of the median dual](../../../docs/pipeline/connectors.md#limits-of-the-median-dual) explains the rules.
