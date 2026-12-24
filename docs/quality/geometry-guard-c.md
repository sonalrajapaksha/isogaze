# B29 curved mesh diagnostics

[Trial B](geometry-guard.md) lost three reference outcomes on this fixed panel. Trial C ran the baseline and candidate alternately on each file. Both use the same 120-second diagnostic wall limit and frozen geometric limits. The [ledger](geometry-guard-c.csv) records their hashes, individual controls and deviations. These figures are diagnostic. Only a separate quiet run at 30 seconds can count toward the acceptance target.

| Candidate against reference | Retained | Gained | Lost | Both refused |
|---|---:|---:|---:|---:|
| c120 | 12 | 5 | 0 | 7 |

## Fixed identities

All twelve formerly successful parts met the limits before the remaining twelve files ran. Against the original membership the counts were 12 | 5 | 0 | 7 in retained, gained, lost, both refused order.

Trial C used the original sizing ceiling when relaxed curvature on a single solid required it. Small assembly pieces whose bulk target had been relaxed kept curvature sampling. The worker used the initial optimizer and elastic repair, then tried the common CAD-constrained node movement from `3db55372`. Each extra projection search has a 0.5-second deadline, checked between node neighborhoods. Edge movement uses quarter steps up to the midpoint of the chord. A final local projection handles any remaining failures. Every trial retains the original thresholds.

On 080 the earlier 104.2 s came from the first mesh, with no local refinement. Candidate C restored 37,764 cells. Of 16.66 s measured computation, 9.428 s went to the elastic step, 0.612 s to CAD projection and 0.306 s to edge repair. The reference used 12.097 s in the paired trial. The earlier binary lacked stage counters, so its 104.2 s cannot be divided retrospectively. The [operation timings](geometry-operations.csv) include per-stage tetrahedra and elapsed milliseconds. These are nested in the container measurement, which also includes startup of Python, import, output and uninstrumented work.

## Measurements

Elapsed and compute time are seconds. Compute covers the measured Gmsh jobs of a file, including local retries. It excludes CAD import, staging, shutdown and checks on the host. Times are shown side by side because the host was busy. A dash means no completed measurement. Cell counts give the initial and retry tetrahedra where retained.

### c120

| Input | Reference | Candidate | Wall old / new | Compute old / new | Cells old / new |
|---|---|---|---:|---:|---:|
| vis-part-045-29120c49.step | accepted | accepted | 41.88 / 22.93 | 17.13 / 13.98 | 21493 / 21493 |
| vis-part-048-3b3a35bc.step | accepted | accepted | 52.80 / 20.89 | 18.65 / 9.69 | 47371 / 47371 |
| vis-part-051-4987bfe7.step | accepted | accepted | 38.24 / 19.98 | 17.32 / 16.19 | 153654 / 153654 |
| vis-part-054-4e643d85.step | accepted | accepted | 25.58 / 24.22 | 12.02 / 16.56 | 91431 / 91431 |
| vis-part-063-a64d8486.step | accepted | accepted | 29.26 / 29.64 | 16.45 / 23.37 | 13293 → 23975 / 13293 → 23739 |
| vis-part-067-cfa4960e.step | accepted | accepted | 39.72 / 30.09 | 22.52 / 24.33 | 117916 / 117916 |
| vis-part-068-d2c71807.step | accepted | accepted | 42.81 / 22.41 | 19.65 / 18.29 | 151021 / 151021 |
| vis-part-075-f57227aa.step | accepted | accepted | 10.51 / 26.66 | 2.84 / 4.25 | 12334 / 12334 |
| vis-part-078-ffdd42b6.step | accepted | accepted | 34.86 / 27.43 | 12.48 / 7.81 | 51326 / 51326 |
| vis-part-080-0aed9337.step | accepted | accepted | 19.64 / 23.97 | 12.10 / 16.66 | 37764 / 37764 |
| vis-part-082-16b248dc.step | accepted | accepted | 41.81 / 26.99 | 20.69 / 16.13 | 100572 / 58119 |
| vis-part-094-60549636.step | accepted | accepted | 23.21 / 13.99 | 10.93 / 9.98 | 30071 / 30071 |
| vis-assembly-013-dcee37bc.step | volume deviation exceeded | accepted | 65.73 / 26.32 | 23.19 / 12.14 | 186130 / 106920 |
| vis-assembly-016-493b7a72.step | volume deviation exceeded | accepted | 27.67 / 13.83 | 8.96 / 6.80 | 126522 / 85150 |
| vis-assembly-017-4c6a21ea.step | volume deviation exceeded | accepted | 26.60 / 14.11 | 8.80 / 6.89 | 126113 / 84880 |
| vis-assembly-018-4e1e8a65.step | volume deviation exceeded | accepted | 23.97 / 8.43 | 10.78 / 3.81 | 99870 / 57524 |
| vis-assembly-020-92c009a1.step | volume deviation exceeded | accepted | 24.79 / 10.27 | 10.85 / 5.17 | 106861 / 61460 |
| vis-part-041-05e6dd2d.step | mesh quality limit | inverted or flat element | 56.29 / 68.29 | 37.12 / 28.57 | 33145 → 40804 / 33145 → — |
| vis-part-042-13204370.step | mesh quality limit | mesh quality limit | 66.81 / 55.67 | 41.54 / 50.52 | 70700 → 94785 / 70700 → 94785 |
| vis-part-043-1b251185.step | mesh generation error | mesh quality limit | 72.21 / 97.12 | 32.00 / 88.14 | 89699 → — / 89699 → 137155 |
| vis-part-044-22beb4f4.step | mesh quality limit | mesh quality limit | 51.07 / 53.44 | 36.11 / 49.09 | 40230 → 49276 / 40230 → 49276 |
| vis-part-046-2fb2879e.step | wall time exceeded | mesh quality limit | 120.18 / 72.48 | 45.52 / 56.46 | 124134 → — / 124134 |
| vis-part-047-351e6a6b.step | optimizer crash | mesh quality limit | 48.53 / 58.44 | 18.27 / 46.83 | — / 63375 |
| vis-part-049-3d6d83d6.step | mesh quality limit | mesh quality limit | 76.05 / 58.07 | 55.37 / 51.17 | 32370 → 53842 / 32370 → 54302 |
