# B29 supervised product run

Latest visible score **24/154 (15.58%)**. The gate requires 95%. All inputs are checksum-matched to the visible inventory. The results cover 154 of 174 eligible files.

The first attempts passed 23/154 (14.94%). Failed-only repeats passed 1/16 (6.25%). The latest totals use one outcome per SHA-256, including regressions. No untested file is a pass.

Parts passed 23/117 (19.66%). Assemblies passed 1/37 (2.70%).

## Outcomes

| Outcome | Assemblies | Parts | Total |
|---|---:|---:|---:|
| wall_time_exceeded | 13 | 60 | 73 |
| planning budget | 15 | 13 | 28 |
| pass | 1 | 23 | 24 |
| unit refusal | 0 | 6 | 6 |
| mesh_quality_limit | 0 | 5 | 5 |
| memory | 1 | 4 | 5 |
| disconnected bodies | 2 | 2 | 4 |
| mesh_generation_error | 1 | 3 | 4 |
| ambiguous volume assignment | 2 | 0 | 2 |
| open or incomplete geometry | 1 | 1 | 2 |
| overlapping repairs | 1 | 0 | 1 |

## Experiments on the original failures

The [linear baseline](geometry-baseline.md) passed 0 of 20. The licence review left 16 available for product trials. The first product run passed 0/16 (0.00%). After relocation and optional repair fallback the retained reference retry passed 1/16 (6.25%).

| Reference | First product result | Latest result | Time (s) |
|---|---|---|---:|
| assembly 002 | wall_time_exceeded | pass | 28.99 |
| assembly 003 | refused repair | planning budget | 14.21 |
| assembly 004 | wall_time_exceeded | wall_time_exceeded | 30.32 |
| assembly 005 | disconnected bodies | disconnected bodies | 28.75 |
| assembly 006 | wall_time_exceeded | wall_time_exceeded | 30.20 |
| assembly 009 | planning budget | planning budget | 4.26 |
| part 041 | repair volume disagreement | wall_time_exceeded | 30.39 |
| part 042 | refinement budget | wall_time_exceeded | 46.52 |
| part 043 | wall_time_exceeded | wall_time_exceeded | 30.68 |
| part 044 | planning budget | planning budget | 8.28 |
| part 045 | wall_time_exceeded | wall_time_exceeded | 31.38 |
| part 046 | wall_time_exceeded | wall_time_exceeded | 30.22 |
| part 047 | repair volume disagreement | wall_time_exceeded | 30.20 |
| part 048 | wall_time_exceeded | wall_time_exceeded | 30.36 |
| part 049 | refinement budget | mesh_quality_limit | 28.71 |
| part 050 | memory | memory | 17.86 |

## Measurement coverage

29 files returned completed mesh measurements. The remaining 125 stopped before a final measurement. There were 11 attempted refinements and 12 applied repairs in the latest reports.

The original and retry folders are preserved separately in the phase handoff. Limits stayed at 30 seconds per file, 512 MiB per container, 0.05 minimum scaled Jacobian, 50 maximum aspect ratio, 2% volume deviation and 5% area deviation. Deadline stops include container startup and teardown overhead. Product connector failures keep the kernel or worker reason when the service supplied one.

## Scope of this checkpoint

The queue paused for service profiling after 154 distinct visible cases. Twenty further visible parts have no product result yet. The [case ledger](geometry-results.csv) contains the 154 first attempts and 16 failed-only reference attempts. The elapsed column includes process supervision. A blank peak or measurement means the corresponding worker returned no sample. The raw batch JSON is in the private integration handoff under b29-product-reference, b29-product-visible and b29-repaired-reference. Reference and general visible runs are disjoint by digest.

The 73 deadline stops include both import and meshing. The old failure-owner field routed all timeouts to the mesher. It cannot locate the bottleneck. The newly added stage clocks and the optional longer diagnostic were introduced after these attempts. No score here credits an extended deadline. The planning count groups estimates over 500,000 cells. Assembly refusals include disconnected bodies and ambiguous product geometry selections. A model omitting length units requires an explicit unit assumption before measurement.

The initial retained bracket repairs, global sizing trials and ambiguous-box checks are described in [the failure analysis](geometry-baseline.md). The gate still fails even if all 20 unmeasured files pass.

## Deadline comparison on one failure

A separate diagnostic on retained part 045 kept the original 30-second limit and requested a 60-second comparison. The original attempt spent 3.98 s in read, 9.33 s in the first mesh and 12.10 s in refinement. It timed out after 30.72 s including shutdown. The separate attempt spent 4.46 s in read, 15.61 s in mesh and 20.51 s in refinement. It finished after 45.73 s with minimum scaled Jacobian 0.003634 against 0.05. Neither attempt required a geometry change. The pass rate was 0/1 at each deadline. The primary exit status was 7. The longer measurement changes neither the checkpoint totals nor the pass gate.
