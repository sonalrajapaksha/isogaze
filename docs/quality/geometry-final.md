# B29 historical debug measurements

The [frozen release at 56496111](geometry-release.md) supersedes this run. The table below preserves the earlier file outcomes.


The debug binary from `0d282bc6` processed one file at a time. All 174 digests match the visible manifest. The 30-second deadline includes service import, accepted repairs, sizing, meshing and retry. Cleanup can extend elapsed time. The memory limit is 512 MiB. The target is 95%. Missing units count as failures. The [file ledger](geometry-final.csv) includes timings, mesh checks and accepted changes. Blank fields mean the runner had no measurement.

A subsequent change at `af9504e3` restores a Netgen step for jobs without solid quality settings. This campaign uses the earlier binary throughout.

| Result | Parts | Assemblies | Total |
|---|---:|---:|---:|
| Passed | 61/137 (44.53%) | 7/37 (18.92%) | 68/174 (39.08%) |
| wall time exceeded | 49 | 28 | 77 |
| unit refusal | 8 | 0 | 8 |
| intersecting facets or segments | 4 | 0 | 4 |
| open or incomplete geometry | 3 | 1 | 4 |
| mesh quality limit | 3 | 0 | 3 |
| optimizer crash | 3 | 0 | 3 |
| empty volume | 2 | 0 | 2 |
| periodic surface | 2 | 0 | 2 |
| inverted or flat element | 1 | 0 | 1 |
| open edge loop | 1 | 0 | 1 |
| step import error | 0 | 1 | 1 |

The [release trials](geometry-profile.md) compare sizing and optimization on fixed subsets.

The [120-second paired diagnostics](geometry-guard.md) compare quality under load after the release trial was stopped.

## Five largest failure groups

These counts are upper bounds on additional passes. A file that stops at one check can still fail another. Ties use alphabetical order.

1. wall time exceeded affected 77 files.
1. unit refusal affected 8 files.
1. intersecting facets or segments affected 4 files.
1. open or incomplete geometry affected 4 files.
1. mesh quality limit affected 3 files.

## Files by first reported failure

Each filename maps to one SHA-256 in the [visible manifest](../../fixtures/geometry-corpus/manifest.json).

### Wall time exceeded

- `vis-assembly-002-22d18959.step`
- `vis-assembly-003-2d80324e.step`
- `vis-assembly-004-47479d96.step`
- `vis-assembly-005-48b5dac3.step`
- `vis-assembly-006-a5fb6b40.step`
- `vis-assembly-009-c58e2a1d.step`
- `vis-assembly-012-dcd229f5.step`
- `vis-assembly-013-dcee37bc.step`
- `vis-assembly-014-1fbe610a.step`
- `vis-assembly-016-493b7a72.step`
- `vis-assembly-017-4c6a21ea.step`
- `vis-assembly-018-4e1e8a65.step`
- `vis-assembly-020-92c009a1.step`
- `vis-assembly-021-9331aabc.step`
- `vis-assembly-029-35fc48ab.step`
- `vis-assembly-031-82fbe890.step`
- `vis-assembly-032-889e5446.step`
- `vis-assembly-033-8c2d67d1.step`
- `vis-assembly-035-b05ef95b.step`
- `vis-assembly-036-c45ba108.step`
- `vis-assembly-037-d6bb46aa.step`
- `vis-assembly-038-ea5c693a.step`
- `vis-assembly-039-edf52c0e.step`
- `vis-assembly-040-f4a50322.step`
- `vis-assembly-extra-006-f37d8343.step`
- `vis-assembly-extra-007-704ce144.step`
- `vis-assembly-extra-010-d0a96772.step`
- `vis-assembly-extra-012-bbc0a052.step`
- `vis-part-041-05e6dd2d.step`
- `vis-part-042-13204370.step`
- `vis-part-043-1b251185.step`
- `vis-part-044-22beb4f4.step`
- `vis-part-046-2fb2879e.step`
- `vis-part-047-351e6a6b.step`
- `vis-part-049-3d6d83d6.step`
- `vis-part-050-42cd6e2e.step`
- `vis-part-052-4ad72916.step`
- `vis-part-053-4c5b76ca.step`
- `vis-part-055-5512c3e1.step`
- `vis-part-056-57757c27.step`
- `vis-part-059-895dcc3a.step`
- `vis-part-061-a15a9b78.step`
- `vis-part-062-a1eafce5.step`
- `vis-part-064-b397da72.step`
- `vis-part-069-dc08f564.step`
- `vis-part-070-dea53388.step`
- `vis-part-071-e721951b.step`
- `vis-part-072-e80b3e4c.step`
- `vis-part-074-f42fef3a.step`
- `vis-part-076-fbf46ee5.step`
- `vis-part-081-153552ca.step`
- `vis-part-083-183c376c.step`
- `vis-part-090-4a900bdd.step`
- `vis-part-091-51b87ec1.step`
- `vis-part-095-6a921d4e.step`
- `vis-part-097-7844a6cc.step`
- `vis-part-099-7d4c2cad.step`
- `vis-part-103-99f8d9b7.step`
- `vis-part-109-df79da45.step`
- `vis-part-118-16e5b371.step`
- `vis-part-121-2dec4148.step`
- `vis-part-125-40b687ab.step`
- `vis-part-128-469b4e61.step`
- `vis-part-142-9f593133.step`
- `vis-part-156-f07f47b3.step`
- `vis-part-160-19460a1a.step`
- `vis-part-162-4cc4e2d8.step`
- `vis-part-165-77cd495d.step`
- `vis-part-167-8c73990b.step`
- `vis-part-171-9c006626.step`
- `vis-part-175-c25241c7.step`
- `vis-part-177-dd34b3e6.step`
- `vis-part-178-e664cfdf.step`
- `vis-part-extra-012-5c39bbe1.step`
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

- `vis-part-077-fe350a14.step`
- `vis-part-168-8cc99add.step`
- `vis-part-170-93aae54a.step`
- `vis-part-173-b733fc62.step`

### Open or incomplete geometry

- `vis-assembly-034-90520011.step`
- `vis-part-163-5ada75e4.step`
- `vis-part-164-6d88c4cf.step`
- `vis-part-172-9ce89f23.step`

### Mesh quality limit

- `vis-part-057-650ad7e8.step`
- `vis-part-084-24ae29b4.step`
- `vis-part-087-2f9bc93f.step`

### Optimizer crash

- `vis-part-174-bee2bb92.step`
- `vis-part-176-dcdde39d.step`
- `vis-part-180-f55cc2ce.step`

### Empty volume

- `vis-part-066-c8b06ef5.step`
- `vis-part-115-fafcb4c0.step`

### Periodic surface

- `vis-part-058-8146b4dc.step`
- `vis-part-073-f1eb6f89.step`

### Inverted or flat element

- `vis-part-101-8ad682e0.step`

### Open edge loop

- `vis-part-161-20757364.step`

### Step import error

- `vis-assembly-extra-011-4236aee4.step`
