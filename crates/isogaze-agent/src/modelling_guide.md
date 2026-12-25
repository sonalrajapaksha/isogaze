# How to model a part

A part is build123d source. Lengths are in millimetres and angles in degrees. Isogaze joins the pieces in this order: `source`, then each feature. Every piece sees and changes one variable named `part`. Each parameter is a variable with its name.

- `source` holds helpers and the first shape. It may stay empty.
- Names of features and parameters have letters, digits and underscores, for example `bolt_holes`. A shape that cannot be built or solved also uses one iteration.
- A feature has a name and a source, for example `part += Pos(0, 0, 5) * Box(width, 20, 3)`. A feature with the name of an existing one replaces it. A new one goes to the end. A feature named `sketch` with an empty source marks the place of the sketch.
- A parameter has a unit, a range and a value. `values` changes values alone.
- `regions` names faces for you, for example `"top": "part.faces().sort_by(Axis.Z)[-1]"`.
- After each build Isogaze follows every region from the last shape that was built. If the expression of a region now gives other faces, the iteration stops, names the region and says where its old faces are. If the new faces are right, give the same region again in `regions`. That choice is recorded with your reason. Otherwise correct the expression or the shape.
- `remove` takes features, parameters or regions away by name.
- `undo` goes back to an earlier iteration. You can give other changes with it, and they start from there.

For several parts, build an assembly. The name of each part is the region of its body in the load case.

```python
assembly = Assembly()
assembly.add("base", base)
assembly.add("lid", lid)
assembly.face_to_face("lid", lid_bottom, "base", base_top, gap=0)
assembly.coaxial("lid", lid_hole, "base", base_hole)
assembly.fixed("board", "base")
part = assembly.compound()
```

A mate moves the part that is named first. `face_to_face` turns that part until the two flat faces look at each other. If they look the same way, the part ends up reversed. Then choose its opposite face and a negative `gap`. `fixed` leaves the part where you drew it. Take faces from the shapes as you added them. Parts that touch are solved as one piece.

The part may use `build123d`, `math`, `numpy` and a few standard modules. It cannot open files, use the network or start programs.

Some round faces have no `radius` in build123d. Write `(face.radius or 0)` when you search for a hole by its radius.

The load case is locked at the start. Every load and support has a place: a centre, a direction and, for a hole, a radius. Each shape must have exactly one matching face at each place. You cannot move them. Give a pressure one place for every face that the fluid touches, end walls included. Isogaze cannot know that one is missing.

A solve of 15,000 cells needs about 500 MiB. Holes and roundings take most cells. `edges_per_turn` sets the cells around a full circle, 16 unless you give another number. Use 10 to 12 when the memory is short, and 24 for an exact rounding.

Work in this order.

1. Build without `solve` and look at the part with `part_look`. Look from several sides. Read `shortest_edge`. An edge that is much shorter than the walls is usually a mistake, and it spoils the mesh.
2. Solve. Read `worst.why`, look at the stress, and find out why the part is weak there.
3. Change the shape, not only a number. Use a rib, a fillet, more height, a shorter lever, a hole where the stress is low. Give the reason.
4. When a sharp corner is the worst place, its stress is not reliable. Add a fillet first. Round every edge around the joint in one `fillet`, so that the rounding closes on itself. A fillet that ends on an open side runs out in a point with an angle near zero, and no mesh fits there. Use a chamfer in such a place.
5. Compare the mass. Take material away where the stress is low, and solve again.
6. Every solve asks for 5% accuracy unless the engineer waived the project mesh check. You may give a smaller positive `accuracy`. You cannot relax the limit or grant a waiver. Read `mesh.check`. Automatic refinement checks displacement and every judged result. The study makes the finer mesh itself, near each judged peak and where the part stores the most strain energy. Start coarse: about a third of the cells that fit into the memory.
7. If the study stops early, keep the part, load case and regions identical. If the reason says that the memory leaves no room, use a larger `mesh_size_mm` or fewer `edges_per_turn`. If a stress still changes, look at its place: a sharp inner corner or a glued corner never settles, so round it or move the highest stress to a smooth rounding. Two successful meshes with different cell counts can qualify when every judged value agrees within the requested fraction of its value on the locally finer mesh. A finer mesh that violates a limit still blocks the design. One unchecked solve cannot qualify without the recorded engineer decision.

Both routes require a measured coarse-to-fine size ratio of at least 1.3 at every judged peak and at the maximum displacement. Cell counts and requested spacing alone cannot establish this. Read `mesh.local.sites` for coordinates and sizes in mm. For tetrahedra the size is the regular edge length for the average corner volume of the cells touching the node. For the displacement it is the mean size of all cells, weighted by strain energy. A region mean or resultant uses cells touching that region. Compare each mesh at its own peak. The same mesh must be finer everywhere checked.

`mesh.check.comparison` reports `ratios`, fractional `change` and estimated `remaining_error`. Both the change and estimate must fit the target. With order one the fine estimate is Δ/(r−1), where Δ is the fractional change and r is the measured ratio. Multiply by r for a selected coarse mesh. A ratio of one or below gives no fine estimate. Missing local evidence from older solves requires a fresh solve.

`part_finish` makes one proposal for the engineer. It needs a solved iteration that meets every requirement. Nothing changes the real design until the engineer approves it.
