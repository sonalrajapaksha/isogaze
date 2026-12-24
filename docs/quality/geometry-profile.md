# B29 release experiments

The [attempts](geometry-profile.csv) use the original 30 seconds, 512 MiB and the same quality, area and volume thresholds. Each batch used one worker. The first eight visible part timeouts in file order with a measured mesh stage and under ten seconds in service import were selected before the experiments. The eight deliberately emphasize difficult parts.

| File | 1D | 2D | 3D | Netgen | Move corners | Order | Elastic | Straighten |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| vis-part-041-05e6dd2d.step | 1.90 | 0.94 | 0.57 | 3.99 | 0.81 | 1.42 | 8.10 | 0.76 |
| vis-part-042-13204370.step | 1.74 | 1.48 | 3.99 | 5.67 | 2.23 | 2.20 | 0.00 | 1.57 |
| vis-part-043-1b251185.step | 2.03 | 2.59 | 2.17 | 4.33 | 4.72 | 2.45 | 0.00 | 1.05 |
| vis-part-044-22beb4f4.step | 2.03 | 2.26 | 2.56 | 6.66 | 5.78 | 3.61 | 0.00 | 0.85 |
| vis-part-046-2fb2879e.step | 1.89 | 0.98 | 1.59 | 7.52 | 7.68 | 2.76 | 0.00 | 1.62 |
| vis-part-047-351e6a6b.step | 1.29 | 2.26 | 1.23 | 5.58 | 3.25 | 3.28 | 0.00 | 1.20 |
| vis-part-049-3d6d83d6.step | 0.99 | 1.27 | 1.02 | 4.38 | 3.39 | 1.61 | 7.50 | 0.46 |
| vis-part-050-42cd6e2e.step | 0.66 | 0.51 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 |

Times are seconds summed across completed calls. Zero means no completion marker. Timed out calls are censored. The Rust progress callback captured Gmsh stage timings and a monotonic clock measured explicit optimization and order changes. Repeated methods count each invocation. Netgen used 38.1 seconds versus 13.1 for tetrahedron generation. A release binary with timing enabled timed out on all eight. Three isolated launches of the cached Gmsh image with an empty command took 0.46, 0.36 and 0.31 seconds. The one-core grant precludes extra meshing threads. Separate workers retain their own memory and cancellation boundaries.

## Results by attempt

| Trial | Files | Pass | Timeouts | Quality refusal |
|---|---:|---:|---:|---:|
| Original release | 8 | 0 | 8 | 0 |
| Resource sizing | 8 | 0 | 6 | 2 |
| Linear optimization | 8 | 0 | 3 | 3 |
| Revised optimization | 8 | 0 | 3 | 4 |
| All original timeouts | 77 | 5 | 34 | 21 |
| Two seam retries | 2 | 0 | 0 | 0 |
| Before edge and sizing changes | 34 | 0 | 3 | 21 |
| After edge and sizing changes | 34 | 3 | 16 | 7 |

The initial sizing target takes the smaller of 800 cells per second and 20 KiB per cell after reserving 64 MiB for import. That gives 22,937 planned cells in this grant. Actual cells and container memory remain independently checked. The unchanged hard cell cap includes any refinement. Mesh sizing entries identify changes per body.

The linear trial moved the corner repair before order elevation and tried HXT for large volumes. The next trial used the native optimizer on solid-quality jobs. A fallback without periodic pairing left one periodic refusal and hit memory on the other case. The later trial retained the size floor to bound the retry.

Across the 77 original timeouts, five passed and 34 still hit the deadline. Assembly 013 bodies 7–9 and 14–16 and assemblies 018 and 020 bodies 7–9 each retained tetrahedra. Each source volume was 2.35619e-6 m³. Relaxation changed 4.146 mm to 19.94–35.22 mm, leaving 54–69 cells in these bodies. The mesh captured only 44–58% of their volume. These solids were coarsened, and each remained present.

## Curved cells and local sizing

The 34-file check includes 21 quality refusals, three volume refusals, seven ambiguous retry locations and the original eight profiles. Five cases overlap. Every file used the same 30-second budget. The first retry uses only the failing solid. The Rust runner subtracts elapsed time before staging each new job and blocks a retry when less time remains than the initial mesh consumed.

The worker first tries to move nodes without leaving their CAD entities. For curved cells still below the declared limit whose corner Jacobian passes, the worker moves shared edge nodes by 25%, 50%, 75% or 100% of the original distance to the chord. It rechecks neighboring tetrahedra after each move. The ledger reports the total edge count and largest displacement. The area and volume calculation uses corner nodes. A separate maximum CAD surface distance is not measured in this run.

Only the three volume cases passed. Body 7 reached 5,059–5,117 cells in those three assemblies, with measured volume error 0.842% or less after rounding. For bodies costing less than 100 cubes of their target length, the model uses the original bulk target and a quarter-size floor on curves. No source body was removed. All seven ambiguous lookups disappeared. The remaining failures across the 34 were 16 timeouts, eight inverted or flat elements and seven quality failures. None of the 21 prior quality refusals passed. Twelve now hit the deadline, four had inverted or flat elements and five still failed quality.
