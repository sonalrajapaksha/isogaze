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

**With feature history.** If both shapes have origins and the region has every face of its features, it gets every face that the same features made in the new shape. This also works when the size and the place of a feature change together. A feature that made no face is lost.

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

### What the shape cannot show

- A hole that was removed, with an equal hole added elsewhere, looks like a hole that moved. Isogaze keeps it. Use feature history to tell the two apart.
- A hole that changed its radius and its place, and a part that was rotated as a whole, are refused without feature history.
- Freeform faces are found only in the same place or after a move without a turn.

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

Only an engineer at an interactive terminal can do this. There is no agent tool for it.

```sh
isogaze regions assign regions.json new-geometry.json --region bearing=f12 \
  --engineer "A. Engineer" --reason "The bearing moved to the new flange" --out new-regions.json
```

The command matches the other regions as usual and refuses if one of them stays lost or ambiguous. It writes a new document on the new shape and leaves the old one unchanged. Change `record` in the project to the new file.

`isogaze regions record` makes a first document from a geometry document and a file such as `{"bearing": ["f3"]}`. `isogaze regions check` prints the report without a run and exits with 7 if a region is refused.

## Contacts between bodies

`isogaze regions contacts geometry.json --cad assembly.step` lists each pair of bodies that touch, overlap, or have a gap of at most 0.5 mm. `--reach` changes that distance.

| Kind | Distance | Area | Proposed as |
| --- | --- | --- | --- |
| `touching` | 0, up to 1 µm | Shared area of the faces | `bonded`. `contact` if they touch only at a point or a line |
| `gap` | Smallest distance | Part of the first face that faces the other body within reach | `contact` |
| `overlap` | Negative mean depth, which is the volume divided by the area | Half of the surface of the shared volume | `contact` |

`area_is_exact` is `true` if the geometry kernel measured the shared area. Otherwise the area is an estimate from 24 × 24 points on each face.

Each entry has the state `proposed`. No analysis reads this report, so a contact never changes a model by itself.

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
| The space is not closed | The message gives the narrowest place on the widest way out, and a width that the passage has at least. The real passage can be several times wider. One leak is reported at a time |
| The openings do not lead to one volume | The message shows which openings belong together. Ask for each volume on its own |
| An open shell | A body without a closed surface has no inside |

The openings must be flat. The place of a leak comes from a coarse mesh of the space around the parts, so it is approximate.

## Evidence

`cargo run -p isogaze-pipeline --example region_changes -- <folder>` checks a folder of seeded design changes. Each change has `before.json`, `after.json` and `change.json` with the regions and the true faces, which are known from how the change was made. One wrong match fails the check. A refusal does not. `--no-origins` runs the same changes without feature history.

| Check, 2026-12-25 | Kept correctly | Refused | Wrong |
| --- | --- | --- | --- |
| 67 visible seeded changes of a bracket, 201 regions, with feature history where the case has it | 189 | 12, all of them really gone | 0 |
| The same changes without feature history | 189 | 12, all of them really gone | 0 |
| 10,000 random changes of a plate, 79,289 regions | 71,620 | 7,669 | 0 |

The seeded changes cover one bracket with three named regions, whose length, width, web height and bore radius change. The random changes are in the unit test. They move, resize, add and remove holes, cut slots, and change the size of the plate. An earlier version made 10 wrong matches in 3,000 of these random changes, all of them with holes that traded sizes or a slot under a changed thickness. The rules above now refuse those cases.

`tests/regions.rs` measures known contacts, closes and meshes a housing, finds a leak within 2 mm, and solves a cantilever that became 10% longer with its load and support found again.
