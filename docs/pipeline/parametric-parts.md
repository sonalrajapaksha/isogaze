# Parametric parts

A parametric part is a build123d source with declared parameters and named regions. Isogaze keeps the source as the origin of the shape. The STEP file, the measures and the mesh all come from it.

The agent works on parts through the [modelling tools](../agent/modelling.md). This page describes the part, the draft folder and the design file.

## The part

| Field | Content |
| --- | --- |
| `source` | Helpers and the first shape. It may be empty |
| `parameters` | For each name a unit, a smallest and a largest value, and the value. The source sees each parameter as a variable |
| `features` | An ordered list of names and sources. Each one changes the variable `part` |
| `sketch` | One sketch with a plane, points, curves, constraints and an operation |
| `regions` | For each name a build123d expression that gives one or more faces |

Isogaze joins these pieces into one source and runs it in the [geometry service](geometry.md#build-a-part-from-source). The source is untrusted code. It never runs outside that container. An error names the feature and the line in it, for example "line 2 of feature hole".

A value outside its range is refused before anything runs. A parameter needs a unit.

### Feature history

After each feature, Isogaze notes which surfaces are new. A face of the finished part gets the name of the feature that made its surface, for example `rib/plane(0.0, 1.0, 0.0)`. The engineer and the agent then read "the stress is highest on a face of rib" and not a face number. Two features can make faces on the same surface. The face then belongs to the first one.

### Sketch

The sketch solver moves the points until every constraint holds. A sketch that contradicts itself, or whose outline is open, is refused with the reason. The outer outline is the shape, and an outline inside it is a hole. The operation is `extrude_mm`, `revolve_degrees` around the vertical axis of the sketch, or `cut_mm`, which cuts against the direction of the plane.

The sketch is applied after all features. To apply it earlier, put a feature named `sketch` with an empty source at that place.

## Assemblies

The source can build an assembly.

```python
assembly = Assembly()
assembly.add("base", base, "gray")
assembly.add("lid", lid)
assembly.face_to_face("lid", lid.faces().sort_by(Axis.Z)[0], "base", base.faces().sort_by(Axis.Z)[-1])
assembly.coaxial("lid", lid_hole, "base", base_hole)
part = assembly.compound()
```

| Mate | Effect |
| --- | --- |
| `face_to_face(part, face, other, other_face, gap=0)` | The flat faces look at each other, at the distance `gap` |
| `coaxial(part, face, other, other_face)` | The round faces get the same axis. The part keeps its place along it |
| `fixed(part, other)` | The part stays where it is and takes no other mate |

Each mate moves the part that is named first. `face_to_face` turns it until the two faces look at each other. If both look the same way, the part ends up reversed. Choose its opposite face and a negative `gap` instead. Take the faces from the shapes as you added them. `compound` checks every mate again. It refuses mates that contradict each other, a second part without a mate, and parts that overlap by more than 0.01 mm³.

A load case with several bodies names each part as a region. Isogaze joins parts that touch, so that they share the mesh at their common face. Such parts behave as one piece. The load cases of a draft do not model bolts, sliding or lifting. For these, write a case with [contact, bolts and joints](assemblies.md).

## The load case is fixed

A draft gets its load case at the start. For a project with a shape, it is the case of the project. For an empty project, the agent gives the first one, and the engineer sees it in the proposal.

A load or a support acts on a region. `interfaces` says where each of these regions is.

| Field | Content |
| --- | --- |
| `centre_mm` | The centre of a flat face, or a point on the axis of a round face, inside the face |
| `direction` | The outward normal of a flat face, or the axis of a round one |
| `radius_mm` | The radius of a round face |

Each new shape must have exactly one face at each place, within 0.01 mm. If a change removes or moves such a face, the build stops and says which region is lost. The draft never guesses another face.

A pressure region needs one place for every face that the fluid touches. Isogaze does not notice a missing one, because it cannot know which faces are wet. Read the faces of each region in the result, and compare them with the request before you approve.

Only a case with one static step is supported. Other cases are refused.

## How a shape is judged

The requirements come from the [product model](product-model.md). The draft copies them at the start. If one of them changes in the project, the draft stops.

| Quantity | Meaning |
| --- | --- |
| `maximum_displacement_m` and `maximum_von_mises_stress_pa` | The highest value in the whole part, in m and Pa |
| `outputs/<name>/value` | A named output of the case, in the unit that the result gives for it |
| `stress_outside_support_zone_pa` | The highest von Mises stress of all nodes that are farther than `support_zone_mm` from a held face |
| `mass_kg` | Volume of the shape times the density of the material |

A requirement must have the unit of the measured value. Isogaze does not convert units here. It refuses a requirement in another unit, or on a value whose unit it does not know.

The stress beside a rigid support grows without limit when the mesh gets finer, so its value has no meaning. That is why `support_zone_mm` leaves this part out. It is fixed with the load case. The engineer must check the bolts and the material beside them in another way. No capability covers this quantity, so it cannot back a [claim](product-model.md).

The same is true for a sharp inner corner. When the highest stress lies on one, or within a third of the mesh size of one, the shape does not meet the requirements, whatever the number is. The corner can be a line, an arc or a free-form edge. Isogaze looks only at the highest stress. A lower stress at another sharp corner is not reported.

Unless the change gives `mesh_size_mm`, the mesh size is a thirtieth of the longest diagonal or twice the mean wall thickness of the thinnest part, whichever is smaller. A large part with thin walls gets a larger size, so that the mesh stays near 30,000 cells. A full circle gets 16 cells, or as many as `edges_per_turn` says, from 8 to 64. If the mesh has distorted cells, Isogaze tries up to four other sizes between 0.75 and 1.05 times the first one, as long as the last mesh had fewer than 30,000 cells. If it stays distorted, the shape is not solved, and the error names the place and the feature of the worst cell.

A fillet that ends on an open side of the part runs out in a point with an angle near zero. Cells there break the angle limit at every mesh size. Round the whole loop around a joint instead, or use a chamfer.

A solve without `accuracy` uses 0.05. A smaller number asks for closer agreement, and a larger one is refused. Isogaze keeps the mesh size and makes the cells smaller [where the results are decided](sizes-and-refinement.md#refined-places), until the largest displacement and every judged result, stress included, change by no more than this fraction between two distinct meshes. It compares at most three meshes and may first solve one more to adapt the mesh, so one `part_edit` with `solve: true` can cost up to four solves. It also stops when the memory leaves no room for a finer mesh. `mesh.check` holds the changes and the reason for the stop. If the results do not settle, the shape cannot become a proposal, and `not_ready` gives the reason. The proposal repeats the changes.

An engineer can [waive this check](../agent/modelling.md#engineer-decision) for a project. A solve without `accuracy` then uses one mesh, and the proposal names the engineer, the date and the reason. An agent cannot do this.

## The draft folder

`<project>.drafts/<name>/` holds one draft.

| File | Content |
| --- | --- |
| `draft.json` | The request, the state, the fixed load case, the requirements, the budget and the proposal |
| `N.json` | Iteration N with the part, the reason, the result and the solve time. It is never changed |
| `N/` | `geometry.json`, `view.json`, `shape.step`, `names.json`, and for a solved shape `mesh.json`, `case.json`, `stress.json` and `evidence.json` |
| `stop` | An engineer made this file to stop the draft |
| `lock` | Held while a change runs, so that two agents cannot change one draft at the same time |

Isogaze builds each iteration in a hidden folder and renames it when it is complete. The record `N.json` comes last. After a crash, the draft continues from the last record, and the next change removes the unfinished folder. Reading a draft changes nothing in its folder. A draft with a link in it is refused. The time of a run that crashed is not counted.

A draft has 32 iterations and 1,800 s of solve time. The build, the meshes and the solves of one change share the time that is left. When it is used up, a change without a solve still works. A shape that cannot be built or solved also uses one iteration, and its error stays in the record.

## The design file

An empty project has `design/shape.part`, `design/mesh.json` and `design/case.json` without content. `isogaze part new project.json --name "Wall bracket"` makes one. The folder must not have a `design` folder yet, so two projects never share one. If the command stops half-way, `design/.unfinished` names its project. Run the same command again to complete it. Other projects are refused.

A `.part` file holds the part, the interfaces, the named faces, the feature history, the checksum of the joined source, the versions of the geometry packages and the STEP text. The mesher reads the STEP text. `isogaze run` works with it as with a STEP file. A new part project grants it 1 GiB of memory for the mesh and the solve. Change `solve_resources` in the project file for larger parts. See [solve resources](solve-resources.md).

Finishing a draft makes one [proposal](../agent/proposals.md). It lists each changed parameter with its range, feature, named region, interface and sketch, and a changed `support_zone_mm`. A tab in the request becomes a space there, and other control and text direction characters are left out. When the engineer approves it, Isogaze replaces the geometry, the mesh request and, in a project without a load case, the load case in one step.

## Limits

- A part source can only change a project that has a `.part` geometry. A project with a STEP file has no source to change.
- The source, its features and helpers have at most 256 KiB, and a part has at most 128 features.
- One call of an agent tool takes 16 KiB. Build a large part feature by feature.
- Isogaze does not check whether a shape can be made, for example by milling.
