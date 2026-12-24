# Geometry service

[Connectors](connectors.md) · [Local engine store](engine-store.md) · [ADR 0011](../architecture/decisions/0011-geometry-service.md) · [Threat model](../security/threat-model.md)

The geometry service reads a STEP file and describes what is in it. It names faults, proposes repairs, and makes only the changes that an engineer accepted. It covers GEO-01 and the reading and repair parts of GEO-03.

## Install the packages

The service uses OpenCASCADE 7.9.3 and build123d 0.12.0. The [engine catalog](../../engines/catalog.json) pins each package by version and SHA-256. Install them once.

```sh
python3 tools/engine_store.py fetch geometry-0.12.0-aarch64
python3 tools/engine_store.py rebuild geometry-0.12.0-aarch64 --container dolfinx/dev-env@sha256:26cba2e85b7899e2938ff67fcc725a61a1c08ecb7d64455a223ea002f8de4436
```

On an Intel or AMD computer, use `geometry-0.12.0-x86_64`. The first command needs a network connection. The second one runs without a network. The installation uses about 360 MB.

Isogaze refuses to start the service when the packages are missing, and prints the commands above. Before each run, the service compares every package file with the checksums that were recorded at installation. It names a file that is missing, changed or added, and stops before it loads any package.

## Run the service

`GeometryJob::read` reads a file. `GeometryJob::apply` makes accepted changes. `GeometryJob::build` runs a [build123d source](#build-a-part-from-source). `Docker::geometry` runs each of these jobs and returns a `GeometryResult`.

| Field | Content |
| --- | --- |
| `document` | The [geometry document](#geometry-document) |
| `view` | Triangles for each face and points for each edge, for drawing only. `deviation_m` is the requested distance to the true surface |
| `shape` | The STEP file that the document describes. It is the source file when nothing was changed |
| `regions` | The faces of each region that a build123d source named |
| `container_peak_bytes` | The peak memory of the container, when Docker reports it |
| `packages` | The digest of the installed packages |

The service runs in the pinned gmsh image with no network, a read-only file system and one core. `GEOMETRY_GRANT` gives it 1 GiB of memory and 256 MiB of disk. A CAD file may have 64 MiB, 2,000 bodies, 50,000 faces and 200,000 edges. An assembly may be 64 levels deep.

### Build a part from source

The source gets a dict named `parameters` and must set `part` to a build123d part, solid or compound. Labels, colours and the tree of a compound are kept. Lengths are in millimetres, as always in build123d. The source may set `regions`, a dict from a name to one face or a list of faces of `part`. A face may have several names. A name has 1 to 200 printable characters.

```python
from build123d import *

with BuildPart() as plate:
    Box(parameters["length"], 40, 10)
    Hole(parameters["hole"] / 2)
part = plate.part
regions = {"bore": plate.faces().filter_by(GeomType.CYLINDER)}
```

The source runs in a process of its own. When it has ended, the service reads the STEP file that it left and measures that file, so a source cannot state its own measures. A region face that fits no face of the file, or more than one, stops the job. The same source and values give the same STEP file, byte for byte, on the same packages.

The source may import `build123d`, `collections`, `copy`, `dataclasses`, `enum`, `functools`, `itertools`, `math`, `numpy` and `typing`. Isogaze refuses the job, with the line of the source, when it imports something else, opens a file, uses the network, starts a program or raises an error. It may use 70% of the time limit. These checks give clear messages. The protection is the container, because Python code can go around checks inside its own process, and a function of the kernel can open a file without them. Such a file can only be one of the image, of the packages or of the job itself.

The document of a built part has findings but no proposed changes. Change the source instead.

## Geometry document

`geometry.json` has version 1. All lengths are metres, in the frame of the CAD file, which is also the frame of the mesh. The Rust types are in [document.rs](../../crates/isogaze-pipeline/src/cad/document.rs). A document that lists an id twice, or refers to an id that it does not list, is refused.

| Part | Content |
| --- | --- |
| `source` | File name, checksum, declared unit and STEP schema. `shape_sha256` is the checksum of the STEP file that the document describes |
| `parts` | The tree of parts. Each has a name, a colour, its parent and its placement in the parent |
| `bodies` | Solids and open shells, with volume, area, centre and bounds. `tolerance_m` is the largest tolerance that the kernel used. The loose surfaces of one part form one open shell |
| `faces` | Type, area, centre, outward normal, bounds, colour and neighbours. Round faces also have an axis or origin and a radius. `hollow` is true when the material is outside the round face, as in a hole |
| `edges` | Type, length, ends, the faces that meet there, and how they meet |
| `tolerances` | Geometric tolerances and dimensions with their limits, for files that hold them as data |
| `findings` | Faults and small features |
| `changes` | Proposed, accepted and refused changes |
| `not_read` | What the file holds and the service did not read, with the number and the reason |

An id such as `face-7` is the same each time the same file is read. After a repair, a face that still exists keeps its id. When a face is split, one piece keeps the id and the other pieces get new ones. After a design change, use the [named regions](regions.md) and not the ids.

## Findings

Each size limit is a field of `GeometryLimits`. A limit that is not set follows from the diagonal of the largest body.

| Finding | Meaning | Limit, part of the diagonal | Proposed change |
| --- | --- | --- | --- |
| `gap` | Edges that lie close together but are not joined | `gap_m`, 0.002 | `close_gap` |
| `open_shell` | A face is missing, so there is no volume | | None. Isogaze does not invent a face |
| `sliver_face` | The face is very narrow. Its width is twice its area divided by its perimeter | `sliver_width_m`, 0.0005 | `remove_sliver_face` |
| `small_edge` | The edge is very short | `small_edge_m`, 0.001 | `remove_small_edge` |
| `small_hole` | A round hole, with its bottom when it has one | `small_radius_m`, 0.01 | `remove_hole` |
| `small_fillet` | A chain of round faces that run smoothly into their neighbours | `small_radius_m`, 0.01 | `remove_fillet` |
| `thin_wall` | Two opposite faces are close together | `thin_wall_m`, 0.005 | None |
| `duplicate_face` | The same face or solid is there twice | | `remove_duplicate_face`. None for a solid |
| `self_intersection` | The body cuts through itself | | None |
| `invalid_shape` | OpenCASCADE finds the body invalid | | None |
| `unlikely_size` | The model is smaller than 1 mm or larger than 10 m | | None |
| `size_mismatch` | The file states a volume or an area that differs from the shape by more than 1% | | None |

## Changes

A change is `proposed` until someone decides. `GeometryJob::apply` takes the reviewed document and a decision for each change. The service examines the file again and compares each decided change with the reviewed one. It refuses a decision when the kind, faces or edges differ, or when the CAD file changed after the review.

Accepted changes are made in the order of the list. Each one records the volume and area before and after it. The total for a body must stay within `maximum_volume_change` and `maximum_area_change`, which are 1% unless the caller sets them. Beyond that, the whole job is refused and nothing is returned. The area of a duplicate face does not count as a change, because it was counted twice before.

Some methods of the kernel work on the whole body and take away more than they were asked to. The service compares the faces and small edges before and after each change. When something else is gone, or when another proposed change was made without a decision, the job is refused. The message names what is gone and the changes to accept together. An accepted change that an earlier accepted change already made has the same volume and area before and after.

A repair can also join a face with its neighbour. The surface stays, but one of the two ids ends. `joined_faces` in the effect of the change lists these ids, so check the regions that use them.

A job is also refused when the kernel cannot make a change, when a change breaks a solid into pieces, or when the result is not valid. Writing a STEP file can change a free-form shape a little. On two of the sample files, the volume of a body changed by up to 0.01%, and the centre of a face moved by up to 8 micrometres. So the service writes the changed shape, reads it again, and describes what it read. The declared deviation covers this difference too, also for bodies without a change. The last accepted change of a body carries it in its measures after the change. A final comparison refuses a file whose volume or area differs from the document by more than one part in a million.

## Limits

- One change that the kernel cannot make stops the whole job, and slivers on real parts often share a method that takes away a neighbour. Accept such changes one by one, or keep the original shape.
- A file that does not name its length unit is refused. Some files from the 1990s have none. Save them again in a CAD program with a unit.
- OpenCASCADE corrects small faults while it reads a file, such as edges that miss their surface by less than the declared accuracy. The document gives the resulting tolerance but does not list these corrections one by one.
- A wrong unit is found only when the size is unlikely or when the file states its volume or area. A part of 100 inches that is declared as 100 mm looks normal.
- The check for thin walls samples up to five places on each face. A wall that is thin only between them is missed.
- The checks for thin walls and self-intersection do not run on a body with more than 1,000 faces. The document says so in `not_read`.
- The changed STEP file holds the bodies at their place in the assembly, with part names and colours. The tree of parts and the colours of single faces are kept only in the geometry document.
- A change applies to one body. When an assembly uses a part twice, each use has its own changes.
- OpenCASCADE loses the sign of a lower limit. Isogaze writes it as negative. When the file has a lower limit above the nominal size, the limits are left out and listed in `not_read`.
- Angular dimensions, datums, drawn notes, materials, joints and triangle geometry are not read.

## Evidence

`cargo test -p isogaze-pipeline --lib cad::` runs the service on the files in [fixtures/phase13/geometry](../../fixtures/phase13/geometry). The files are made by `python3 tools/generate_phase13_geometry.py`.

| Files | What they prove |
| --- | --- |
| `bracket`, `assembly` | Shared documents for the other parts of Phase 13. Names, colours, placement and volumes |
| `inch_plate` | Inches, a face colour, a flatness tolerance and a diameter with limits |
| `faults/open_shell`, `wrong_unit`, `self_intersection`, `size_lie`, `twice` | The fault is named and no change is proposed |
| `faults/cut_off` | A damaged file is refused |
| Sources in the tests | Parts, regions and a repeated build with the same bytes. Eight hostile or wrong sources are refused, one that never ends and one that fills the memory among them |
| `faults/two_slivers` | Accepting one of the two slivers is refused, because the kernel removes both. Accepting both gives the exact volume |
| `faults/gap`, `duplicate`, `sliver`, `small_edge`, `features` | The accepted repair gives the volume calculated by hand. The kernel closes the gap of 0.03 mm in part, which leaves 0.1% |
