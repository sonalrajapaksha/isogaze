# B29 paired diagnostics

The optimized campaign stopped after 108 visible files. Among those files 20 met the requirements in both builds, five gained acceptance, 16 lost it and 67 failed both. There is no whole-set figure from that interrupted job.

The diagnostic panel was frozen before the next change. It contains the first twelve former passes lost, sorted by name, the five recovered assemblies and seven original timeouts. The [ledger](geometry-guard.csv) lists every digest, stage measurement and change. Each pair ran the reference first, then the candidate on the same file. The reference is the original debug binary built at `0d282bc6`. Both sides have a diagnostic deadline of 120 seconds. Quality, volume and area limits are unchanged. Only the separate 30-second run counts towards acceptance.

| Candidate against reference | Retained | Gained | Lost | Both refused |
|---|---:|---:|---:|---:|
| b120 | 8 | 6 | 3 | 7 |

In trial B the reference on 082 exhausted the diagnostic deadline. A change from that timeout to a measured result is listed separately from the five gains against the original file identities.

| Against the frozen outcomes | Retained | Gained | Lost | Both refused |
|---|---:|---:|---:|---:|
| b120 | 9 | 5 | 3 | 7 |

Trial B restored the original linear and elastic path and relaxed only interior spacing where curvature needed a smaller lower bound. HXT fell back to Delaunay on failure. The missed cases were 045 (memory on retry), 067 (deadline in initial meshing) and 068 (Jacobian). File 080 used 104.2 seconds in one mesh and no local retry. Both stages of 080 can be distinguished in the later instrumented trial.

[Candidate C](geometry-guard-c.md) repeats this diagnostic with a fresh reference for each file. Neither panel is a deadline score.

## Measurements

Elapsed and compute time are seconds. Compute covers the measured Gmsh jobs of a file, including local retries. It excludes CAD import, staging, shutdown and checks on the host. Times are shown side by side because the host was busy. A dash means no completed measurement. Cell counts give the initial and retry tetrahedra where retained.

### b120

| Input | Reference | Candidate | Wall old / new | Compute old / new | Cells old / new |
|---|---|---|---:|---:|---:|
| vis-part-045-29120c49.step | accepted | memory | 35.64 / 48.48 | 26.15 / 21.73 | 21493 / 18930 → — |
| vis-part-048-3b3a35bc.step | accepted | accepted | 19.30 / 37.83 | 8.26 / 15.10 | 47371 / 43860 |
| vis-part-051-4987bfe7.step | accepted | accepted | 47.11 / 67.39 | 23.60 / 61.51 | 153654 / 181315 → 231853 |
| vis-part-054-4e643d85.step | accepted | accepted | 29.94 / 17.97 | 15.03 / 12.09 | 91431 / 86183 |
| vis-part-063-a64d8486.step | accepted | accepted | 26.59 / 27.31 | 14.63 / 22.30 | 13293 → 23975 / 13293 → 23829 |
| vis-part-067-cfa4960e.step | accepted | wall time exceeded | 33.72 / 120.17 | 17.38 / — | 117916 / — |
| vis-part-068-d2c71807.step | accepted | mesh quality limit | 51.55 / 100.94 | 22.09 / 84.56 | 151021 / 146406 → 151508 |
| vis-part-075-f57227aa.step | accepted | accepted | 9.11 / 6.69 | 2.04 / 2.04 | 12334 / 12334 |
| vis-part-078-ffdd42b6.step | accepted | accepted | 19.45 / 11.72 | 6.66 / 7.06 | 51326 / 51326 |
| vis-part-080-0aed9337.step | accepted | accepted | 20.52 / 118.97 | 12.43 / 104.20 | 37764 / 31237 |
| vis-part-082-16b248dc.step | wall time exceeded | accepted | 120.31 / 44.29 | 44.81 / 30.90 | — / 99445 |
| vis-part-094-60549636.step | accepted | accepted | 17.63 / 19.93 | 9.36 / 14.24 | 30071 / 30071 |
| vis-assembly-013-dcee37bc.step | volume deviation exceeded | accepted | 65.71 / 47.92 | 24.42 / 20.21 | 186130 / 106920 |
| vis-assembly-016-493b7a72.step | volume deviation exceeded | accepted | 43.66 / 19.68 | 15.11 / 7.86 | 126522 / 83097 |
| vis-assembly-017-4c6a21ea.step | volume deviation exceeded | accepted | 32.43 / 19.11 | 11.06 / 8.29 | 126113 / 82866 |
| vis-assembly-018-4e1e8a65.step | volume deviation exceeded | accepted | 38.79 / 19.08 | 15.31 / 4.94 | 99870 / 56704 |
| vis-assembly-020-92c009a1.step | volume deviation exceeded | accepted | 82.94 / 46.13 | 33.95 / 12.37 | 106861 / 59674 |
| vis-part-041-05e6dd2d.step | mesh quality limit | mesh quality limit | 89.63 / 99.10 | 49.34 / 79.81 | 33145 → 40804 / 32121 → 40717 |
| vis-part-042-13204370.step | mesh quality limit | mesh quality limit | 90.36 / 72.59 | 57.84 / 64.43 | 70700 → 94785 / 70700 → 94785 |
| vis-part-043-1b251185.step | mesh generation error | wall time exceeded | 75.45 / 120.19 | 44.29 / — | 89699 → — / — |
| vis-part-044-22beb4f4.step | mesh quality limit | wall time exceeded | 59.10 / 120.13 | 41.27 / — | 40230 → 49276 / — |
| vis-part-046-2fb2879e.step | wall time exceeded | wall time exceeded | 120.98 / 120.56 | 49.62 / — | 124134 → — / — |
| vis-part-047-351e6a6b.step | optimizer crash | optimizer crash | 75.37 / 50.77 | 34.30 / 29.58 | — / — |
| vis-part-049-3d6d83d6.step | mesh quality limit | mesh quality limit | 66.40 / 76.06 | 45.45 / 68.05 | 32370 → 53842 / 32370 |
