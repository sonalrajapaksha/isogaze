# Named regions, contacts and fluid volumes

[Connectors](connectors.md) · [Architecture](../product/full-platform/architecture.md#5-meshing) · [Threat model](../security/threat-model.md)

Loads and supports belong to named regions. When a design change gives a new shape, Isogaze looks for each region in the new shape. A region that it cannot find with certainty stops the run. It never guesses.

## Region document

A region document holds the regions and the shape on which somebody chose them.

| Field | Meaning |
| --- | --- |
| `version` | `1` |
| `geometry` | The complete geometry document of that shape, with the measured properties and neighbours of each face |
| `origins` | Optional. The feature that made each face, for example `{"f3": "web_hole/side"}` |
| `regions` | Each `name` with its `faces`. A face belongs to at most one region |
| `assignments` | The regions that an engineer assigned again, with the faces, the engineer, the reason and the checksum of the CAD file |

A face number is only an index into the recorded shape. The number of a face in the new shape is never used to find it.

## How a region is found

**With feature history.** If both shapes have origins and the region has every face of its features, it gets every face that the same features made in the new shape. This also works when the size and the place of a feature change together. A feature that made no face is lost. If a feature made fewer faces than before, the region is kept only when the shape shows that the missing faces were joined. Otherwise the region is ambiguous.

**Without feature history.** Isogaze compares all faces of both shapes, in this order:

1. A face with the same place, shape and size is the same face.
2. A face on the same surface was cut, extended, split or joined. The same surface means the same plane, axis or centre.
3. A face with the same shape and size at another place was moved. Several equal faces must move together, or each by less than a quarter of their distance. A round face counts as moved only if no other round face of the same direction is unexplained or closer to the new place.
4. A flat face that changed both its size and its place is found by its neighbours. At least three quarters of them, and at least three, must agree. Two are enough for an outer face of the part.

The kind of surface, the direction, and whether it is a hole or a shaft must always agree. Two pieces of evidence that point to different faces make the region ambiguous.

| Outcome | Meaning | Run |
| --- | --- | --- |
| `kept` | The faces were found. Two faces of the same region may have been joined | Continues |
| `split` | A face became several faces, and all of them belong to the region | Continues |
| `lost` | No face of the new shape fits | Stops |
| `ambiguous` | Several faces could fit, or a face was joined with a face outside the region. The candidates are listed | Stops |

**A part that was turned as a whole.** If both shapes have the same faces, Isogaze looks for one rotation and move that puts every face onto a face of the same kind, size and neighbours. The whole part was then turned, and each region goes along. Two cases stay ambiguous:

- The part fits itself in several ways, and the ways give different faces for the region. A bore in the middle of a symmetric plate is still found.
- The rules above found a face at its old place, but the rotation takes it to another one. A plate whose holes moved from one end to the other looks like a plate that was turned.

### What the shape cannot show

- A hole that was removed, with an equal hole added elsewhere, looks like a hole that moved. Isogaze keeps it. Use feature history to tell the two apart.
- A symmetric part that was turned into its own place looks unchanged. A symmetric part that was moved and turned looks as if it was only moved. Isogaze takes the smaller motion.
- A hole that changed its radius and its place is refused without feature history.
- A hole pattern that turned while the rest of the part stayed is refused, also with feature history. The engineer or the agent then names the faces again.
- A part that was turned and also changed is refused, except for the faces that the rules above still find.

## In the pipeline

Add `regions` to the `pipeline` entry of the project:

```json
"regions": {"record": "regions.json", "geometry": "geometry.json", "origins": "origins.json"}
```

`geometry` is the geometry document of the CAD file that the mesh request names. Its `shape_sha256` must be the checksum of that file. In the mesh request, select a recorded region by its name:

```json
{"name": "bearing", "select": {"by": "region"}}
```

Before the mesh stage, each such selection becomes a `faces` selection with the area and the centre of each face. The mesher must find exactly one surface for each of them. All regions of the record must be found, including those that the mesh request does not use.

`isogaze run` exits with 7 if a region is lost or ambiguous. The message gives the names, the reasons and the possible faces. No mesh and no solve starts.

## Assign a region again

Only an engineer can do this. An agent can propose the faces with `region_propose`. The proposal is an entry of the [product model](product-model.md) and must name every region that is lost. It can also name new regions. When the engineer confirms it with `isogaze product confirm` or in the desktop, Isogaze writes the faces, the engineer and the reason into the region record. If the shape changed in the meantime, the confirmation is refused.

An engineer at an interactive terminal can also assign a region directly.

```sh
isogaze regions assign regions.json new-geometry.json --region bearing=f12 \
  --engineer "A. Engineer" --reason "The bearing moved to the new flange" --out new-regions.json
```

The command matches the other regions as usual and refuses if one of them stays lost or ambiguous. It writes a new document on the new shape and leaves the old one unchanged. Change `record` in the project to the new file.

`isogaze regions record` makes a first document from a geometry document and a file such as `{"bearing": ["f3"]}`. `isogaze regions check` prints the report without a run and exits with 7 if a region is refused.

## In a draft

Each new shape of a draft is compared with the last one that was built. A region that is now on other faces stops the iteration before the mesh. In a draft the agent may choose the new faces, and the choice is recorded. [Changes of a draft](../agent/modelling.md)

## Contacts between bodies

`isogaze regions contacts geometry.json --cad assembly.step` lists each pair of bodies that touch, overlap, or have a gap of at most 0.5 mm. `--reach` changes that distance.

| Kind | Distance | Area | Proposed as |
| --- | --- | --- | --- |
| `touching` | 0, up to 1 µm | Shared area of the faces | `bonded`. `contact` if they touch only at a point or a line |
| `gap` | Smallest distance | Part of the first face that faces the other body within reach | `contact` |
| `overlap` | Negative mean depth, which is the volume divided by the area | Half of the surface of the shared volume | `contact` |

`area_is_exact` is `true` if the geometry kernel measured the shared area. Otherwise the area is an estimate from 24 × 24 points on each face. A thin face may fall between every sample. The kernel still checks for a shared face in that case.

### Accept or refuse a contact

`isogaze regions propose-contacts project.json` and the agent tool `contact_propose` measure the shape of the project and store each contact as an entry of the [product model](product-model.md). An agent can choose another model for a pair and must give a reason. It cannot state an area or a distance. A pair that is already stored for this shape is not proposed again, unless it was refused and somebody chooses a model for it.

| State | Meaning | Effect on `isogaze run` |
| --- | --- | --- |
| `proposed` | Nobody decided yet | None. The contact is not applied |
| `accepted` as `bonded` | The engineer confirmed it | Refused unless the case joins both bodies: either with a contact with the behaviour `bonded`, or with a `bonded` interaction and `joins_bodies` in the mesh request |
| `accepted` as `contact` | The engineer confirmed it | Refused unless a `frictionless` or `friction` contact of the [case](assemblies.md) names both bodies |
| `refused` | The engineer withdrew it, with a reason | None |
| `out_of_date` | The shape changed after the contact was found | Refused if it was accepted. Find the contacts again and withdraw the old entry |

A contact does not enter the case by itself. `isogaze regions draft-contacts project.json` and the agent tool `contact_draft` write the accepted contacts as `interactions` for the case, with the `boundaries` and `volumes` that the mesh request needs for them. For a curved contact surface, `region_sizes_m` suggests an element size with 24 elements around. Add `--friction 0.15` for contact with friction. They change nothing in the project. They refuse while a proposal is undecided. Contacts that share a face of a body also share one named surface.

There are two ways to join a bonded pair. A contact with the behaviour `bonded` joins separate meshes and works for each pair on its own. A `bonded` interaction needs `joins_bodies`, which gives both bodies one mesh with shared cells at the common face. It joins all bodies that touch, not only the accepted pairs. A load or support on a face that another body partly covers acts on the free part of that face. A face that is covered completely is refused. The join can number the faces anew. So the mesher finds each face again by its area, centre and bounding box, or by pieces that together have the area and centre of the old face. If neither fits, it refuses the mesh request. When two separate bodies touch with equal faces, both faces have the same area and centre. A face in a mesh request can then name its `body` by `volume_m3` and `centre_m`, and only a face of that body fits. This needs `joins_bodies: false`. The mesher refuses the request when two bodies have the same volume and centre. `draft-contacts` writes the body of each face.

`isogaze solve` and the agent tool `solve_run` take a case file without a project, so they do not know the contacts.

## Fluid volume inside a part or an assembly

`isogaze regions fluid geometry.json --cad housing.step --request fluid-request.json --out fluid` closes the chosen openings with flat faces and takes the space behind them.

```json
{
  "version": 1,
  "openings": [
    {"name": "inlet", "kind": "inlet", "at": {"rim_face": "f4"}},
    {"name": "outlet", "kind": "outlet", "at": {"edges": ["e9"]}}
  ],
  "wall": "wall"
}
```

A `rim_face` is a face with exactly one hole. Otherwise give the edges of one flat loop. The new folder has `fluid.step` and `fluid.json`. The `boundaries` in `fluid.json` fit into a mesh request and name each inlet and outlet. All other faces belong to the wall region.

| Refusal | Meaning |
| --- | --- |
| The space is not closed | The message gives the narrowest place on the widest way out, and a width that the passage has at least. The real passage can be several times wider. Up to 8 leaks are listed, the widest first. The message says when there may be more |
| The openings do not lead to one volume | The message shows which openings belong together. Ask for each volume on its own |
| An open shell | A body without a closed surface has no inside |

The openings must be flat. The place of a leak comes from a coarse mesh of the space around the parts, so it is approximate. After a leak is found, Isogaze closes it in that mesh and searches again. Two leaks that are close together compared with their width can be listed as one. The search checks both sides of each leaking opening and reports an incomplete search if it runs out of attempts or cannot check an opening.

## Agent tools

| Tool | Work |
| --- | --- |
| `region_read` | Regions with their state, and the faces of the shape, 64 for each call. `first_face` gives the next ones |
| `region_propose` | Faces for lost or new regions, for the engineer to confirm |
| `contact_read` | Contacts with their state |
| `contact_propose` | Finds the contacts and stores them as proposals. A job |
| `contact_draft` | Writes the accepted contacts as interactions, surfaces and bodies for the case and the mesh request. A job |
| `fluid_extract` | Fluid volume with named openings, or its leaks. A job |

No tool confirms, withdraws or assigns.

## For the desktop

| Function | Result |
| --- | --- |
| `region_views(project)` | `RegionView` for each region: name, state, faces, candidates and reason |
| `contact_states(project)` | `ContactView` for each contact: entry, state and the contact with its face pairs |
| `Docker::fluid_view(project, request, destination, limits, token)` | `FluidView` with the openings and one of `closed`, `leaks` or `separate`. A leak is a result here and not an error |

The first two read files only. The last one starts containers.

## Evidence

`cargo run -p isogaze-pipeline --example region_changes -- <folder>` checks a folder of seeded design changes. Each change has `before.json`, `after.json` and `change.json` with the regions and the true faces, which are known from how the change was made. One wrong match fails the check. A refusal does not. `--no-origins` runs the same changes without feature history.

| Check, 2026-12-25 | Kept correctly | Refused | Wrong |
| --- | --- | --- | --- |
| 67 visible seeded changes of a bracket, 201 regions, with feature history where the case has it | 189 | 12, all of them really gone | 0 |
| The same changes without feature history | 189 | 12, all of them really gone | 0 |
| 60 visible wide changes, 646 regions, without feature history, first run | 602 | 44, of which 11 are really gone | 0 |
| 33 hidden seeded changes of the bracket, 99 regions | 91 | 8, all of them really gone | 0 |
| 30 hidden wide changes, 311 regions, without feature history | 290 | 21, of which 5 are really gone | 0 |
| 10,000 random changes of a plate, 79,289 regions | 71,620 | 7,669 | 0 |

The wide changes cover an enclosure, a pump and two imported STEP files, with splits, merges, moved, resized, added and removed holes, and parts turned as a whole. Their truth was committed as checksums before the first run, and the matcher was not changed after it. 30 more wide changes were set aside, and the coordinator ran them after the matcher was finished. [How they were made](../../fixtures/phase13/regions/README.md#wide-changes)

33 of the 44 refusals had a true match that an engineer must choose. Most come from four causes:

- A bore changed its radius and its neighbours changed too.
- A bore changed its size while another round face has the same axis, for example a chamber and a shaft hole.
- One turned enclosure has 10 regions whose faces also fit at their old places.
- A moved hole looks like several others.

The seeded changes cover one bracket with three named regions, whose length, width, web height and bore radius change. The random changes are in the unit test. They move, resize, add and remove holes, cut slots, and change the size of the plate. An earlier version made 10 wrong matches in 3,000 of these random changes, all of them with holes that traded sizes or a slot under a changed thickness. The rules above now refuse those cases.

`tests/regions.rs` measures known contacts, closes and meshes a housing, finds a leak within 2 mm and three leaks at once within 3 mm, and solves a cantilever that became 10% longer with its load and support found again.
