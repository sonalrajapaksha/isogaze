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
| `mesh.json` | A mesh request with its geometry file beside it, or a built-in mesh, which has no `geometry` entry. Instead of it, `mesh.inp` or `polyMesh/` can hold an exported mesh. A version 1 case has none of them |
| `reference.json` | One reference or a list: `{"quantity", "unit", "value", "relative_tolerance", "source", "set"}`. `set` is `known` or `held_out` |

`quantity` names a number in the `evidence` part of the solve result, for example `pressure_drop_pa`. A `/` goes into a list or an object, for example `frequencies_hz/0`. A version 3 case names its outputs, for example `outputs/tip_displacement/value`. The name is only a label. The case document also declares the type of the output, such as `displacement`, `stress` or `temperature`, and Isogaze stores this type with the evidence. A quantity that is not there fails the case.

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

### Time study

`time-study.json` has the same rules for the time step. It lists cases that differ in `time_step_s`, and all of them use the mesh of the main case:

```json
{
  "quantity": "outputs/primary/value",
  "against": "reference",
  "expected_order": 1.0,
  "order_tolerance": 0.5,
  "cases": [
    {"case": "case-dt-coarse.json", "time_step_s": 1.0},
    {"case": "case-dt-medium.json", "time_step_s": 0.5},
    {"case": "case.json", "time_step_s": 0.25}
  ]
}
```

A case with another time step than the study says is refused. `transient-conduction` needs a time study for level 2.

### Seeded mistake

A folder with `mistake.json` holds a wrong analysis that the checks have to find:

```json
{"mistake": "The outlet pressure is given in bar", "flagged_by": "cfd.reference-comparison"}
```

`flagged_by` is the id of the check that must fail or warn, `refusal` when the case must be refused before a solver starts, or `stop` when the solve must stop with an [explanation](convergence.md) after the repairs that Isogaze may do on its own. The folder holds `case.json` and a mesh like a reference case. A mistake that a case file cannot express, such as a damaged solver result, uses `verification.json` with a verification request instead. A mistake that another check finds does not count. `analysis.expected-values` does not count either, because it works only for a user who knows the answer already. It may flag the mistake as well.

## Run the cases

```sh
isogaze capability check linear-static-solid
isogaze capability check linear-static-solid --case deep-beam
isogaze capability check linear-static-solid --cases /path/to/held-out --record fixtures/capabilities/linear-static-solid/evidence.json
```

`--cases` takes the folder of the capability or the folder that holds it. `isogaze capability check --help` lists the options.

Each solve may take 120 seconds. `--wall-time <seconds>` changes this limit for every solve of the command, including those of a mesh study.

`--engine-sha256 <digest>` runs the cases on a native engine from the [engine store](engine-store.md) instead of the solver image. Docker is then needed only for cases with a mesh request. The evidence of each engine build is stored beside that of the others, so a rebuilt engine starts at level 1 and reaches level 2 with its own cases.

`check` runs each case in the solver, prints `pass` or `FAIL`, and writes `evidence.json` beside the cases or to the path after `--record`. It needs Docker and the solver images. It exits with 7 if a case failed, and it still records the failure. A run of a whole folder replaces the earlier evidence of its set and engine, so a case that was deleted disappears from the evidence too. A run of one case replaces only that case, and removes evidence of any engine for older files of the case.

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
| 2 | For one kind of analysis, at least five reference cases pass, five of them confirm the same type of quantity, a mesh study of that type shows its order, and no reference case fails inside the range. For the whole capability, at least three seeded mistakes are found by a refusal, by an explained stop or by a check that needs no expected value, and none is missed |

Every type of quantity is judged alone. A capability can be at level 2 for `displacement` while `stress` is at level 1 in the same report. `standing.outputs` in a result lists each output with its level, and `ranges[].quantities` in `capability show` lists each type with its number of cases and its studies. An output also needs a case that confirms its type in the same way: at a point, or as the mean, minimum or maximum of a region. Results of versions 1 and 2 have fixed names, and there the name is the type.

Levels 3 to 5 need experiments and shared cases with the reference tool. The registry cannot give them yet.

Evidence counts only for the engine that made it: the same name, version and image digest. After an update the level is 1 until the cases have run again.

The range is the span of the passing reference cases, with 1% for rounding. A kind is one set of equations with one family of elements. In the code it is the `setting` of the conditions. Each kind has its own range and needs its own five cases and its own mesh study. Cases of different kinds are not added up. Differences in shape are numbers in the range, such as slenderness. Every case of a kind should give the same numbers, because a result without one of them is outside the range. The ducts and beams of the first two capabilities also separate their shapes by setting, because no number describes the shape of a section. The version 3 solid analyses keep the shape out of the setting. Instead a result must have a combination of `features` that at least one passing case has: the shape, the steps, the loads and their direction, the supports, one body or several, and the hardening law. So axial bars say nothing about a plate in bending. Isogaze recognises a block, a cylinder or a sector of one about the z axis, and an eighth of a hollow sphere, from the surface of the mesh. Any other part is not comparable and stays at level 1. The numbers of the range are:

| Analysis | Numbers |
| --- | --- |
| All | Longest and middle side to the thinnest side, thinnest side to the longest element edge, scaled Jacobian, aspect ratio |
| With stress or vibration | Poisson ratio, stiffness contrast between the bodies |
| Natural frequencies and buckling | Number of modes. For buckling also the strain at the first buckling load |
| Harmonic response | Damping ratio, highest frequency to the first natural frequency |
| Large displacement and plasticity | Displacement to the longest side, stress to stiffness. For plasticity also the plastic strain |
| Heat | Biot number with the thinnest side, conductivity contrast. For transient heat also the Fourier number of the whole time and of one time step |
| Thermal stress | The numbers for steady heat, and the largest free thermal strain. A uniform temperature counts as Biot number 0 and conductivity contrast 1 |

Some of these numbers are known only after the solve. Before it, the level is 1 and the reason names the missing number.

A mesh finer than the coarsest passing case and a duct longer than the shortest one are inside. A result outside is at level 1. So is a result whose shape Isogaze cannot compare with the cases, such as a bend or a bracket. A failed case outside the range stays in the list and does not lower the level.

### Known limit: one range for all shapes

The numbers of the range are shared by all passing cases of a kind. A combination of shape, steps, loads and supports needs only one passing case to be admitted, and it then gets the whole range. The registry does not check that a case with this combination was near these numbers.

For example, the longest side in the buckling cases is 50 to 400 times the thinnest, and the middle side is 1 to 100 times the thinnest. The 400 comes from one copper tube and the 100 from one square plate on guided edges. The two clamped blocks are columns with a ratio of 50 and 100, and a middle side of 1 and 2. A clamped strip with the sides 400, 50 and 1 has a combination that passed and lies inside both bounds, so these numbers do not keep it out of level 2. No case resembles it.

A reader who needs certainty should compare the result with the nearest case in `isogaze capability show`.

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

Add a line to the list in `crates/isogaze-pipeline/src/capability/mod.rs` and an `evidence.json` without cases. Give the conditions of its results in `conditions()` and `reached()` of its connector. Each number there becomes a bound of the range.

### Flow wall resolution

`flow.mesh-resolution` compares a second-order estimate of relative error with the tightest requested relative accuracy, without reading an expected result. The wall width is twice the largest normal distance from a wall face to its owner cell centre on either side. Divide the wall separation by that width to obtain N. This counts cells on a uniform grid and credits refinement next to the walls on a graded grid.

- For a developed rectangular duct, take the smaller N of the two transverse directions. The [aspect-two study](../../fixtures/capabilities/laminar-flow-general/developed-rectangular-duct-aspect2/README.md) gave pressure errors of 7.19%, 2.01% and 0.534% at N = 6, 12 and 24. Multiplying by N² gives 2.59, 2.89 and 3.07. The square duct at N = 12 gave 2.92%, or 4.20 after scaling. Round up to estimate 4.3/N². Eight cells give 6.72% against a 3% request.
- For opposing isothermal walls, use N across the thermal gap. The [Ra = 1000 study](../../fixtures/capabilities/natural-convection/de-vahl-davis-cavity-ra1e3/README.md) gives scaled errors near 1.1–1.2 at 10, 20 and 40 cells. The [Ra = 10000 study](../../fixtures/capabilities/natural-convection/de-vahl-davis-cavity-ra1e4/README.md) gives 7.97, 9.02 and 10.24 at 12, 24 and 48 cells. Use 1.3 for conduction and interpolate linearly in the square of the measured mean Nusselt number Nu because thermal layer thickness scales as gap/Nu. Rounding (10.24 − 1.3)/(2.243² − 1) upward gives 2.4. Divide N by √(1.3 + 2.4 max(Nu² − 1, 0)) to get effective wall cells. The estimated relative error is the inverse square of this count. With only heat flow requested, the fallback divisor is √10.4 × max(1, Ra/10000)^(1/4), using laminar boundary-layer scaling.

The registry requires at least the smallest proven effective wall count, using the solved count when available. Warnings identify where to refine. These estimates screen wall spacing for pressure loss and mean heat transfer. They cannot bound errors from abrupt interior coarsening, an unresolved inlet, or a different geometry. Other geometries receive a not-applicable check and require a separate mesh study.
