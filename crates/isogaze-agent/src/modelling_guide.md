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
6. Before you finish, solve the chosen shape again with `accuracy`, for example 0.05. Isogaze then makes the mesh size a quarter smaller until the largest displacement changes by less than 5%. Each step gives about 2.4 times the cells, so begin with a larger `mesh_size_mm`. Read `mesh.check`. If the finer solve runs out of memory, solve once more with another `mesh_size_mm` or `edges_per_turn` that fits, and compare yourself. The displacement can agree while the stress beside an inner edge rises above its limit. A shape that fails on the finer mesh fails.

When you ask for an `accuracy` and the solves do not reach it, the shape cannot become a proposal. `not_ready` says why. Choose a mesh that fits, or a simpler shape. A finer mesh that failed also blocks every earlier iteration of the same shape.

`part_finish` makes one proposal for the engineer. It needs a solved iteration that meets every requirement. Nothing changes the real design until the engineer approves it.
