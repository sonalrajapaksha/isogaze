# Laminar flat plate benchmark

[General laminar flow](phase12-flow.md) · [Phase 15](../../plans/15-fluids-and-heat.md)

`tools/phase15_plate.py` writes an OpenFOAM 2412 case for laminar flow over a flat plate, solves it in the pinned Docker image and compares the local wall friction with the Blasius solution. The comparison uses the same formula, input limits and pass rule as `verify_flat_plate` in `crates/isogaze-core/src/flow/flat_plate.rs`.

```sh
python3 tools/phase15_plate.py run <new-directory>
python3 tools/phase15_plate.py write <new-directory>
python3 tools/phase15_plate.py read <solved-directory>
python3 -m unittest discover -s tools -p 'test_phase15_plate.py'
```

`run` needs Docker and the image from [ADR 0005](../architecture/decisions/0005-solver-versions-and-distribution.md). It never pulls the image. `write` and `read` need only Python. The tests replace Docker with a stub, so they do not check the solver's answer.

## Case

| Quantity | Value |
| --- | --- |
| Free stream speed | 1 m/s |
| Plate length | 1 m, after 0.5 m of symmetry plane |
| Domain height | 0.5 m, about 14 boundary layer thicknesses at the plate end |
| Kinematic viscosity | 5 × 10⁻⁵ m²/s, so the Reynolds number is 10,000 at mid-plate |
| Mesh | 140 × 80 cells, finer at the plate and its leading edge |
| Top | Fixed pressure with free outflow, so the growing boundary layer does not speed up the free stream |

`--refinement 2` and `--refinement 4` multiply the cell count in both directions for a mesh study. A finer mesh can need more `--iterations` and `--wall-seconds`.

## Result

OpenFOAM writes the wall shear stress of each plate face. It is kinematic and points against the flow, so the local friction coefficient is `-2 τx / U²`. The tool compares the faces nearest to 0.25 m, 0.5 m and 0.75 m, each at the Reynolds number of its own centre. The default relative tolerance is 5%. `--tolerance` changes it.

The benchmark passes when all three faces are within the tolerance and the last initial residuals of `Ux`, `Uy` and `p` are at most 10⁻⁵. The tool refuses a result with an incomplete log, a mesh that `checkMesh` rejects, missing faces or reversed flow. `report.json` in the case directory holds the settings, residuals and friction values. The exit code is 0 for a pass, 1 for a failed benchmark and 2 when there is no usable result.

## Measured local friction errors

OpenFOAM 2412 ran for 3,000 iterations on each mesh with the default 5% limit. Both runs passed the residual checks. These results cover laminar flow only.

| Cells | Near 0.25 m | Near 0.50 m | Near 0.75 m |
| --- | --- | --- | --- |
| 140 × 80 | 1.161% | 0.282% | 0.738% |
| 280 × 160 | 1.150% | 0.287% | 0.601% |

The middle station error increased slightly. These two meshes do not establish an order of convergence.
