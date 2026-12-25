# B29 release results

**The 95% target was not met.** The optimized build at `56496111` processed the 174 visible files one at a time, in manifest filename order. Each SHA-256 matched. At 30 seconds per file, 79 met every check and 95 failed. The 95% target requires 166 successful files. The count includes every import refusal.

The clock includes import, accepted repairs, planning, meshing, quality checks and local retry. Cleanup may extend measured elapsed time. Each job uses one core and 512 MiB. The limits are 2% relative volume error, 5% surface area error, minimum scaled Jacobian 0.05, maximum aspect ratio 50 and no inverted elements. The [ledger](geometry-release.csv) includes the source hashes, timings and changes. A blank means the operation supplied no measurement. The [previous campaign](geometry-final.md) used a debug binary. The [paired analysis](geometry-guard-c.md) used a different deadline and has its own ledger.

The frozen runner was built from `56496111412039ecf9cc6208a3707ab50cbbd7dd`. Its SHA-256 is `ee53cf6d0d40bf558063e61fd6b5c69deb5eb08ba36f0798a99559fb011b2f3f`. No concurrent benchmark case ran on this host. The [stage ledger](geometry-release-stages.csv) contains 2,485 completed mesh operations. Timers count 22 files with a refinement attempt. The 30-second limit includes the first mesh and any retry. Container compute omits service read and host-side work.

The first solid refusal determines the owner when a later solid also fails. The raw causes were 33 quality, 30 deadline, 18 generation, nine import, four sizing and one volume failure. The table splits those groups by the observed reason. A file can have several problems. The ledger counts it once. Thirteen early refusals also reached 30 seconds before cleanup, ten for quality and three during generation. None of the 79 accepted files exceeded 30 seconds.

| Result | Parts | Assemblies | Total |
|---|---:|---:|---:|
| Passed | 64/137 (46.72%) | 15/37 (40.54%) | 79/174 (45.40%) |
| mesh quality limit | 23 | 10 | 33 |
| wall time exceeded | 26 | 4 | 30 |
| unit refusal | 8 | 0 | 8 |
| intersecting facets or segments | 4 | 2 | 6 |
| open or incomplete geometry | 3 | 1 | 4 |
| optimizer crash | 3 | 1 | 4 |
| empty volume | 2 | 1 | 3 |
| periodic surface | 2 | 1 | 3 |
| inverted or flat element | 0 | 1 | 1 |
| open edge loop | 1 | 0 | 1 |
| step import error | 0 | 1 | 1 |
| volume deviation exceeded | 1 | 0 | 1 |

Unit refusals stay in the table above. As a diagnostic, the pass rates for parts, assemblies and all files with declared units were 64/129 (49.61%), 15/37 (40.54%), 79/166 (47.59%) respectively.

## Changes against the debug run

The comparison uses the same 174 hashes in both builds. Twelve files gained acceptance and one lost it. Build mode, sizing, repairs and machine load changed together.

| Input | Previous | Current | Retained | Gained | Lost | Failed both |
|---|---:|---:|---:|---:|---:|---:|
| Parts | 61/137 | 64/137 | 60 | 4 | 1 | 72 |
| Assemblies | 7/37 | 15/37 | 7 | 8 | 0 | 22 |
| Total | 68/174 | 79/174 | 67 | 12 | 1 | 94 |

The lost file, `vis-part-085-292ccb61.step`, reached a minimum scaled Jacobian of 0.04208 against the 0.05 lower bound. Its aspect ratio was 10.604 against the upper bound of 50. Its area and volume were within tolerance. The ledger retains this refusal.

All 33 quality refusals reported a scaled Jacobian below 0.05. Seventeen of them also exceeded the aspect limit of 50. The four sizing refusals reported that the planner needed measurable closed solids. The eight missing units were refused without an assumed scale. The remaining import failure was a changed body count on STEP export. The only volume failure was a 4.05% deviation on body 6 of part 069.

## Reserved evaluation

The hidden files reached 29/67 parts and 8/20 assemblies, 37/87 in total. This ledger covers visible files only. [Hidden result](geometry-corpus.md#hidden-files)

## Deadline by stage

- First meshing was the last recorded stage in 24 timeouts.
- Local refinement was the last recorded stage in 4 timeouts.
- Repair application was the last recorded stage in one timeout.
- Import was the last recorded stage in one timeout.

## Five largest failure groups

These counts are upper bounds on additional passes. A file that stops at one check can still fail another. Ties use alphabetical order.

1. Thirty-three meshes missed a quality limit.
2. The clock stopped 30 files.
3. Eight imports lacked units.
4. Six files had intersecting facets or segments.
5. Four files lacked a measurable closed solid. Four optimizer crashes tied for fifth.

## Files by first reported failure

Each filename maps to one SHA-256 in the [visible manifest](../../fixtures/geometry-corpus/manifest.json).

### Mesh quality limit

- `vis-assembly-004-47479d96.step`
- `vis-assembly-005-48b5dac3.step`
- `vis-assembly-014-1fbe610a.step`
- `vis-assembly-029-35fc48ab.step`
- `vis-assembly-031-82fbe890.step`
- `vis-assembly-037-d6bb46aa.step`
- `vis-assembly-039-edf52c0e.step`
- `vis-assembly-040-f4a50322.step`
- `vis-assembly-extra-007-704ce144.step`
- `vis-assembly-extra-012-bbc0a052.step`
- `vis-part-041-05e6dd2d.step`
- `vis-part-042-13204370.step`
- `vis-part-044-22beb4f4.step`
- `vis-part-047-351e6a6b.step`
- `vis-part-049-3d6d83d6.step`
- `vis-part-055-5512c3e1.step`
- `vis-part-056-57757c27.step`
- `vis-part-057-650ad7e8.step`
- `vis-part-059-895dcc3a.step`
- `vis-part-062-a1eafce5.step`
- `vis-part-070-dea53388.step`
- `vis-part-071-e721951b.step`
- `vis-part-084-24ae29b4.step`
- `vis-part-085-292ccb61.step`
- `vis-part-087-2f9bc93f.step`
- `vis-part-090-4a900bdd.step`
- `vis-part-095-6a921d4e.step`
- `vis-part-099-7d4c2cad.step`
- `vis-part-101-8ad682e0.step`
- `vis-part-109-df79da45.step`
- `vis-part-118-16e5b371.step`
- `vis-part-156-f07f47b3.step`
- `vis-part-178-e664cfdf.step`

### Wall time exceeded

- `vis-assembly-009-c58e2a1d.step`
- `vis-assembly-033-8c2d67d1.step`
- `vis-assembly-035-b05ef95b.step`
- `vis-assembly-038-ea5c693a.step`
- `vis-part-043-1b251185.step`
- `vis-part-046-2fb2879e.step`
- `vis-part-050-42cd6e2e.step`
- `vis-part-053-4c5b76ca.step`
- `vis-part-061-a15a9b78.step`
- `vis-part-064-b397da72.step`
- `vis-part-072-e80b3e4c.step`
- `vis-part-074-f42fef3a.step`
- `vis-part-076-fbf46ee5.step`
- `vis-part-081-153552ca.step`
- `vis-part-083-183c376c.step`
- `vis-part-097-7844a6cc.step`
- `vis-part-103-99f8d9b7.step`
- `vis-part-121-2dec4148.step`
- `vis-part-125-40b687ab.step`
- `vis-part-128-469b4e61.step`
- `vis-part-142-9f593133.step`
- `vis-part-160-19460a1a.step`
- `vis-part-165-77cd495d.step`
- `vis-part-167-8c73990b.step`
- `vis-part-171-9c006626.step`
- `vis-part-175-c25241c7.step`
- `vis-part-177-dd34b3e6.step`
- `vis-part-extra-014-aaebfe18.step`
- `vis-part-extra-024-6b9a2316.step`
- `vis-part-extra-028-7abf071f.step`

### Unit refusal

- `vis-part-124-4041bcad.step`
- `vis-part-129-4b2bdfcc.step`
- `vis-part-133-59ad75dc.step`
- `vis-part-139-948eb2bb.step`
- `vis-part-144-a9749db6.step`
- `vis-part-146-c2948970.step`
- `vis-part-154-eea7652f.step`
- `vis-part-157-f25d207e.step`

### Intersecting facets or segments

- `vis-assembly-012-dcd229f5.step`
- `vis-assembly-032-889e5446.step`
- `vis-part-077-fe350a14.step`
- `vis-part-168-8cc99add.step`
- `vis-part-170-93aae54a.step`
- `vis-part-173-b733fc62.step`

### Open or incomplete geometry

- `vis-assembly-034-90520011.step`
- `vis-part-163-5ada75e4.step`
- `vis-part-164-6d88c4cf.step`
- `vis-part-172-9ce89f23.step`

### Optimizer crash

- `vis-assembly-003-2d80324e.step`
- `vis-part-174-bee2bb92.step`
- `vis-part-176-dcdde39d.step`
- `vis-part-180-f55cc2ce.step`

### Empty volume

- `vis-assembly-006-a5fb6b40.step`
- `vis-part-066-c8b06ef5.step`
- `vis-part-115-fafcb4c0.step`

### Periodic surface

- `vis-assembly-036-c45ba108.step`
- `vis-part-058-8146b4dc.step`
- `vis-part-073-f1eb6f89.step`

### Inverted or flat element

- `vis-assembly-extra-010-d0a96772.step`

### Open edge loop

- `vis-part-161-20757364.step`

### Step import error

- `vis-assembly-extra-011-4236aee4.step`

### Volume deviation exceeded

- `vis-part-069-dc08f564.step`
