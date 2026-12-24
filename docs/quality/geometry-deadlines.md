# B29 deadline comparison

The twenty cases were frozen before their first geometry worker run. They are the last twenty unmeasured entries in the supervised intake. All are parts. This group evaluates the changed worker and does not represent the mixture of parts and assemblies in the entire corpus.

| Same inputs at each deadline | Initial product | Relocation | Conditional repair | Gate-aware repair |
|---|---:|---:|---:|---:|
| 10 cases, 30 s | 0/10 (0.00%) | 0/10 (0.00%) | 3/10 (30.00%) | 7/10 (70.00%) |
| 10 cases, 60 s | 1/10 (10.00%) | 3/10 (30.00%) | 4/10 (40.00%) | 8/10 (80.00%) |
| 15 cases, 30 s | 0/15 (0.00%) | — | 4/15 (26.67%) | 8/15 (53.33%) |
| 20 cases, 30 s | — | — | 6/20 (30.00%) | 10/20 (50.00%) |
| 20 cases, 60 s | — | — | 7/20 (35.00%) | 12/20 (60.00%) |

The 30-second deadline is the acceptance measure. The longer comparison keeps every case that finished without a timeout and replaces only the primary timeout rows with a new attempt. It repeats each timeout from the start. No result from a different revision is substituted for a missing measurement.

| Build | What changed | Primary cases | Separate timeout attempts |
|---|---|---:|---:|
| `62c4cec7` and `75bbbb4a` | Original product integration and repair reporting | 15 | 8 complete |
| `02037228` | Avoid rescoring unaffected nodes | 10 | 8 |
| `0ab6dce0` | Limit cell repair to meshes outside job quality | 20 | 9 |
| `f8c353d5` | Target the measured cell limits and straighten edges at cusps | 20 | 7 |

The service requested pauses as changes landed. The original run retained ten paired reports and five primary failures in its progress log. The stop interrupted the third diagnostic report. The other five had no old run. The second build retained two paired batches. All reported scores use identical inputs within each table row. Machine load varied across runs. A dash indicates an incomplete or unmeasured group.

## Per-part outcomes at the original deadline

Elapsed seconds include cleanup. Passes earn credit only inside the declared deadline. The [attempt ledger](geometry-deadlines.csv) holds the full digests and diagnostic outcomes.

| Case | Initial | Relocation | Conditional repair | Gate-aware repair |
|---|---|---|---|---|
| 105 | mesh quality limit (23.76) | mesh quality limit (15.25) | mesh quality limit (20.39) | pass (8.69) |
| 107 | wall time exceeded (30.22) | wall time exceeded (30.33) | pass (15.50) | pass (15.85) |
| 108 | wall time exceeded (30.12) | wall time exceeded (30.37) | mesh quality limit (28.91) | pass (9.23) |
| 109 | wall time exceeded (30.24) | wall time exceeded (30.57) | wall time exceeded (30.71) | wall time exceeded (34.73) |
| 111 | wall time exceeded (30.17) | wall time exceeded (30.87) | wall time exceeded (33.35) | pass (19.84) |
| 112 | wall time exceeded (30.21) | wall time exceeded (30.77) | pass (25.24) | pass (24.18) |
| 113 | wall time exceeded (30.27) | wall time exceeded (30.71) | wall time exceeded (30.47) | pass (16.54) |
| 114 | wall time exceeded (30.24) | wall time exceeded (30.14) | pass (25.21) | pass (6.55) |
| 115 | mesh generation error (11.30) | mesh generation error (10.04) | mesh generation error (18.57) | mesh generation error (7.78) |
| 116 | wall time exceeded (30.29) | wall time exceeded (30.55) | wall time exceeded (30.45) | wall time exceeded (39.09) |
| 118 | wall time exceeded (30.34) | — | wall time exceeded (32.38) | wall time exceeded (31.47) |
| 121 | wall time exceeded (31.05) | — | wall time exceeded (30.22) | wall time exceeded (30.62) |
| 123 | wall time exceeded (30.16) | — | pass (6.96) | pass (6.58) |
| 124 | units (3.45) | — | unit refusal (3.84) | unit refusal (2.42) |
| 125 | wall time exceeded (30.24) | — | wall time exceeded (30.26) | wall time exceeded (30.55) |
| 126 | — | — | pass (23.76) | pass (28.55) |
| 127 | — | — | wall time exceeded (30.20) | wall time exceeded (36.16) |
| 128 | — | — | wall time exceeded (30.10) | wall time exceeded (30.16) |
| 129 | — | — | unit refusal (3.38) | unit refusal (2.79) |
| 131 | — | — | pass (7.19) | pass (5.17) |

## Measured stage times

| Build | Stage | Reached | Median s | Total s |
|---|---|---:|---:|---:|
| 0ab6dce0 | read | 20 | 4.428 | 98.068 |
| 0ab6dce0 | apply | 1 | 7.426 | 7.426 |
| 0ab6dce0 | plan | 18 | 0.000 | 0.023 |
| 0ab6dce0 | mesh | 18 | 20.172 | 315.226 |
| 0ab6dce0 | retry | 4 | 6.237 | 27.240 |
| f8c353d5 | read | 20 | 3.805 | 84.532 |
| f8c353d5 | apply | 1 | 3.178 | 3.178 |
| f8c353d5 | plan | 18 | 0.000 | 0.017 |
| f8c353d5 | mesh | 18 | 17.468 | 285.043 |
| f8c353d5 | retry | 3 | 0.005 | 2.543 |

On `0ab6dce0` seven original timeouts stopped in first meshing and two in local retry. Only part 116 recovered at the longer deadline. A missing stage time means the stage did not start or an interrupted report did not preserve it. The operator supplied no length assumptions.

On `f8c353d5` the seven timeout retries recovered parts 116 and 127. Four timed out again and one hit the memory limit. The original score remains 10/20.
