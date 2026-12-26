# B29 release results

**The 95% target was not met.** The Phase 14 frozen optimized build at `13a95133` processed all 174 visible files one at a time on a quiet host on 26 December 2026. Each SHA-256 matched the [visible manifest](../../fixtures/geometry-corpus/manifest.json). At the original 30-second limit per file, **152 of 174 (87.36%)** met every check and 22 failed, up from 79 of 174 (45.40%) in Phase 13 (`56496111`). The 95% target requires 166 successful files. Because eight visible files omit a declared length unit and five have no closed solid volume, the maximum achievable count under the rules is 161 (92.53%); 152 of those 161 valid closed-solid files passed (94.41%).

The clock includes import, accepted repairs, planning, meshing, quality checks, local repair, and envelope fallback. Each job uses one core and 512 MiB. The limits remain unchanged: 2% relative volume error, 5% surface area error, minimum scaled Jacobian 0.05, maximum aspect ratio 50, and no inverted elements. The frozen Phase 14 runner SHA-256 is `32a804834ce50144933ecd9a8be763bdfe296d126722abf87c505137fcade03d`. The slowest accepted visible file finished in 23.29 s. The earlier Phase 13 [file ledger](geometry-release.csv), [stage ledger](geometry-release-stages.csv), [debug campaign](geometry-final.md), and [paired analysis](geometry-guard-c.md) remain in the repository for historical comparison.

| Result | Parts | Assemblies | Total |
|---|---:|---:|---:|
| Passed | 123/137 (89.78%) | 29/37 (78.38%) | 152/174 (87.36%) |
| `step_import_error` (missing unit) | 8 | 0 | 8 |
| `wall_time_exceeded` | 2 | 5 | 7 |
| `no_solid_volume` (open surface / non-solid) | 3 | 2 | 5 |
| `mesh_generation_error` | 1 | 1 | 2 |
| Mesh quality / volume / area limit | 0 | 0 | 0 |

Unit and non-solid refusals remain in the denominator above. As a diagnostic, the pass rates for parts, assemblies, and all files with declared units and measurable closed solids were 123/126 (97.62%), 29/35 (82.86%), and 152/161 (94.41%) respectively.

## Changes against Phase 13 (`56496111`)

The comparison uses the exact same 174 hashes in both builds. Seventy-three files gained acceptance and zero files regressed.

| Input | Phase 13 `56496111` | Phase 14 `13a95133` | Retained | Gained | Lost | Failed both |
|---|---:|---:|---:|---:|---:|---:|
| Parts | 64/137 (46.72%) | 123/137 (89.78%) | 64 | 59 | 0 | 14 |
| Assemblies | 15/37 (40.54%) | 29/37 (78.38%) | 15 | 14 | 0 | 8 |
| Total | 79/174 (45.40%) | 152/174 (87.36%) | 79 | 73 | 0 | 22 |

All 33 Phase 13 mesh quality refusals, the volume deviation refusal, and 23 of the 30 timeouts were resolved without loosening any quality or geometric tolerance.

## Reserved evaluation

The 87 hidden files reached **57/67 parts (85.07%)** and **17/20 assemblies (85.00%)**, **74/87 in total (85.06%)**, up from 37/87 (42.53%) in Phase 13. The slowest accepted hidden file finished in 20.64 s. Refusals were six timeouts, four missing-unit imports, one area deviation, one cell budget, and one mesh generation error. This file lists visible filenames only. [Hidden result](geometry-corpus.md#hidden-files)

## Remaining visible files by first reported failure

Each filename maps to one SHA-256 in the [visible manifest](../../fixtures/geometry-corpus/manifest.json).

### Missing unit (`step_import_error`, 8 files)

- `vis-part-124-4041bcad.step`
- `vis-part-129-4b2bdfcc.step`
- `vis-part-133-59ad75dc.step`
- `vis-part-139-948eb2bb.step`
- `vis-part-144-a9749db6.step`
- `vis-part-146-c2948970.step`
- `vis-part-154-eea7652f.step`
- `vis-part-157-f25d207e.step`

### Wall time exceeded (`wall_time_exceeded`, 7 files)

- `vis-assembly-006-a5fb6b40.step`
- `vis-assembly-032-889e5446.step`
- `vis-assembly-033-8c2d67d1.step`
- `vis-assembly-035-b05ef95b.step`
- `vis-assembly-extra-010-d0a96772.step`
- `vis-part-073-f1eb6f89.step`
- `vis-part-171-9c006626.step`

### No measurable closed solid (`no_solid_volume`, 5 files)

- `vis-assembly-034-90520011.step`
- `vis-assembly-extra-011-4236aee4.step`
- `vis-part-163-5ada75e4.step`
- `vis-part-164-6d88c4cf.step`
- `vis-part-172-9ce89f23.step`

### Mesh generation error (`mesh_generation_error`, 2 files)

- `vis-assembly-036-c45ba108.step`
- `vis-part-161-20757364.step`
