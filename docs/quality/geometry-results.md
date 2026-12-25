# B29 visible product results

The [frozen 30-second release](geometry-release.md) is current. The [single-build debug run](geometry-final.md) followed this early intake.

**34/174 (19.54%) passed at the declared 30-second gate.** The target is 95%. All 174 eligible files have a measured outcome. The numerator counts only primary passes. The diagnostic at 60 seconds does not enter the target.

Parts passed 33/137 (24.09%). Assemblies passed 1/37 (2.70%). The [source inventory](../../fixtures/geometry-corpus/manifest.json) identifies all inputs by SHA-256. The [per-file measurements](geometry-results.csv) give the file-level owner, reason, quality, time and peak memory.

## Accounting

First intake passed 29/174 (16.67%). The 16 failed-only reference reruns recovered one pass. The score before the final repair experiment was 30/174 (17.24%). The latest result uses the last 30-second measurement for every file, including regressions. Each unique digest counts once. The later frozen comparison reran the same twenty cases at the request of the geometry worker. Its latest score is 10/20 (50.00%).

This is a campaign across product revisions. The [fixed twenty](geometry-deadlines.md) provide a separate comparison on pinned builds. A full run on one final release binary remains outstanding. The 95% gate fails with either accounting method.

## Latest outcomes

| Outcome | Parts | Assemblies | Total |
|---|---:|---:|---:|
| wall time exceeded | 67 | 13 | 80 |
| pass | 33 | 1 | 34 |
| planning budget | 13 | 15 | 28 |
| unit refusal | 8 | 0 | 8 |
| mesh quality limit | 5 | 0 | 5 |
| memory | 4 | 1 | 5 |
| mesh generation error | 4 | 1 | 5 |
| disconnected bodies | 2 | 2 | 4 |
| ambiguous volume assignment | 0 | 2 | 2 |
| open or incomplete geometry | 1 | 1 | 2 |
| overlapping repairs | 0 | 1 | 1 |

## Measurements and handoff

39 files returned final measurements. The other 135 stopped before final measurement. There were 14 attempted retries and 15 accepted changes among the latest results.

The original twenty are analysed in the [baseline report](geometry-baseline.md). Four fell outside the licensing policy. The remaining sixteen scored 0/16 on the first product treatment and 1/16 after a targeted failed-only repeat. The diagnostic on case 045 retained by the team failed both its original and longer gate.

Most reports predate stage clocks. A timeout grouped under the mesher can also include read and repair time. Memory refers to the measured mesh-container peak in the early product trials and to the largest available supervised stage peak in later trials. Missing measurements remain blank. The rows called planning budget include sizing estimates above 500,000 cells. The reports are stored in separate batch folders under the integration handoff. No missing unit was guessed.

The runner used the original area and volume gates of 5% and 2%, minimum scaled Jacobian 0.05, maximum aspect ratio 50 and 512 MiB per container. Time limits stop the supervised job. Teardown can extend observed elapsed time. The reports preserve the elapsed time in that case.
