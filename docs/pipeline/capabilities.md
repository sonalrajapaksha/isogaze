# Capability registry

[Evidence rules](../product/full-platform/evidence.md) · [Capability matrix](../product/full-platform/capability-matrix.md) · [Connectors](connectors.md) · [Case architecture](../product/full-platform/architecture.md#2-case-model-free-of-any-engine)

The registry says how well each kind of analysis is proven. Nobody types a level. The level follows from stored evidence, and the evidence comes from running reference cases.

## Case folders

The cases of a capability are in `fixtures/capabilities/<capability-id>/<case-name>/`. A folder is one of three kinds.

### Reference case

| File | Content |
| --- | --- |
| `README.md` | The problem in words, the source of the reference value, the licence of the data |
| `case.json` | The case document |
| `mesh.json` | A mesh request with its geometry file beside it. Instead of it, `mesh.inp` or `polyMesh/` can hold an exported mesh. A version 1 case has none of them |
| `reference.json` | One reference or a list: `{"quantity", "unit", "value", "relative_tolerance", "source", "set"}`. `set` is `known` or `held_out` |

`quantity` names a number in the `evidence` part of the solve result, for example `pressure_drop_pa`. A `/` goes into a list or an object, for example `frequencies_hz/0`. A quantity that is not there fails the case.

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

`flagged_by` is the id of the check that must fail, or `refusal` when the case must be refused before a solver starts. The folder holds `case.json` and a mesh like a reference case. A mistake that a case file cannot express, such as a damaged solver result, uses `verification.json` with a verification request instead. A mistake that another check finds does not count.
