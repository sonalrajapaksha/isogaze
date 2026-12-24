# Capability registry

[Evidence rules](../product/full-platform/evidence.md) · [Capability matrix](../product/full-platform/capability-matrix.md) · [Connectors](connectors.md) · [Case model](case-model.md)

The registry says how well each kind of analysis is proven. Nobody types a level. The level follows from stored evidence, and the evidence comes from running reference cases.

## Case folders

The cases of a capability are in `fixtures/capabilities/<capability-id>/<case-name>/`. A folder is one of three kinds.

### Reference case

| File | Content |
| --- | --- |
| `README.md` | The problem in words, the source of the reference value, the licence of the data |
| `case.json` | The case document |
| `mesh.json` | A mesh request with its geometry file beside it, or a built-in block mesh, which has a `block` entry. Instead of it, `mesh.inp` or `polyMesh/` can hold an exported mesh. A version 1 case has none of them |
| `reference.json` | One reference or a list: `{"quantity", "unit", "value", "relative_tolerance", "source", "set"}`. `set` is `known` or `held_out` |

`quantity` names a number in the `evidence` part of the solve result, for example `pressure_drop_pa`. A `/` goes into a list or an object, for example `frequencies_hz/0`. A version 3 case names its outputs, for example `outputs/tip_displacement/value`, and each name counts as its own quantity. A quantity that is not there fails the case.

A reference case passes when the solve finishes, no verification check fails, and every quantity is within its tolerance.

### Mesh study

A reference case that also has `mesh-study.json` is a mesh study:

```json
{
  "quantity": "tip_displacement_m",
  "against": "reference",
  "expected_order": 2.0,
  "order_tolerance": 0.5,
  "meshes": [
    {"mesh": "mesh-coarse.json", "size": 0.02},
    {"mesh": "mesh-medium.json", "size": 0.01},
    {"mesh": "mesh.json", "size": 0.005}
  ]
}
```

At least three meshes run, from coarse to fine. `size` is any length that is proportional to the element size. With `"against": "reference"` the order is the slope of the error against `size` on logarithmic axes. With `"against": "differences"` it comes from the last three meshes alone, for a problem without an exact value. The study passes when the error or difference gets smaller with each mesh and the order is at least `expected_order - order_tolerance`.

### Seeded mistake

A folder with `mistake.json` holds a wrong analysis that the checks have to find:

```json
{"mistake": "The outlet pressure is given in bar", "flagged_by": "cfd.reference-comparison"}
```

`flagged_by` is the id of the check that must fail or warn, or `refusal` when the case must be refused before a solver starts. The folder holds `case.json` and a mesh like a reference case. A mistake that a case file cannot express, such as a damaged solver result, uses `verification.json` with a verification request instead. A mistake that another check finds does not count. `analysis.expected-values` does not count either, because it works only for a user who knows the answer already. It may flag the mistake as well.

## Run the cases

```sh
isogaze capability check linear-static-solid
isogaze capability check linear-static-solid --case deep-beam
isogaze capability check linear-static-solid --cases /path/to/held-out --record fixtures/capabilities/linear-static-solid/evidence.json
```

Each solve may take 120 seconds. `--wall-time <seconds>` changes this limit for every solve of the command, including those of a mesh study.

`check` runs each case in the solver, prints `pass` or `FAIL`, and writes `evidence.json` beside the cases or to the path after `--record`. It needs Docker and the solver images. It exits with 7 if a case failed, and it still records the failure. A run of a whole folder replaces the earlier evidence of its set, so a case that was deleted disappears from the evidence too. A run of one case replaces only that case.

The evidence is compiled into Isogaze. Build again after a run. An agent therefore cannot raise a level by writing a file.

```sh
isogaze capability list
isogaze capability list --cases fixtures/capabilities
isogaze capability show linear-static-solid
```

`list --cases` reads the evidence from the folder instead. It leaves out each known case whose files are missing or changed.

## How the level is found

| Level | Rule |
| --- | --- |
| 0 | No case ran from start to end |
| 1 | A case ran, but a rule of level 2 is not met |
| 2 | For one kind of analysis, at least five reference cases pass, five of them confirm the same quantity, one of them has a mesh study that shows its order, and no reference case fails inside the range. For the whole capability, at least three seeded mistakes are found by a refusal or by a check that needs no expected value, and none is missed |

Levels 3 to 5 need experiments and shared cases with the reference tool. The registry cannot give them yet.

Evidence counts only for the engine that made it: the same name, version and image digest. After an update the level is 1 until the cases have run again.

The range is the span of the passing reference cases, with 1% for rounding. A kind is one set of equations with one family of elements. In the code it is the `setting` of the conditions. Each kind has its own range and needs its own five cases and its own mesh study. Cases of different kinds are not added up. Differences in shape are numbers in the range, such as slenderness. Every case of a kind should give the same numbers, because a result without one of them is outside the range. The ducts and beams of the first two capabilities also separate their shapes by setting, because no number describes the shape of a section. A mesh finer than the coarsest passing case and a duct longer than the shortest one are inside. A result outside is at level 1. So is a result whose shape Isogaze cannot compare with the cases, such as a bend or a bracket. A failed case outside the range stays in the list and does not lower the level.

A report stores the capability, the engine and the conditions of its result, and never a level. The level is worked out when the report is shown. A report without these facts, such as one from an older version, is at level 1.

## Where the level is shown

| Place | Shown |
| --- | --- |
| `isogaze verify`, `solve` and `run` | The level and its reasons on the error output, and `standing` in the summary |
| `isogaze case template` | The level of the capability on the error output |
| MCP tools `solve_run`, `verify_run` and `verify_report` | The level under `provenance`, and a warning if the result is experimental |
| MCP tool `capability_list` | The registry, as in `isogaze capability list` |
| Desktop | The **Capabilities** tab, the verification report, the comparison, and the line beside the legend |

## Add a capability

Add a line to the list in `crates/isogaze-pipeline/src/capability/mod.rs` and an `evidence.json` without cases. Give the conditions of its results in `conditions.rs`. Each number there becomes a bound of the range.
