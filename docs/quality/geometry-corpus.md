# B29 geometry corpus

The reviewed inventory contains 204 parts and 57 assemblies from upstream design repositories. All 261 are real files and zero were generated for this benchmark. The [licence review](geometry-licences.md) records all fourteen decisions. It removed 51 entries by licence and admitted 42 fresh files from reviewed projects before running the new cases.

The original split used seed 20261225. The supplement used seed 20261226. No retained file changed sides. The frozen manifest contains 137 visible parts and 37 visible assemblies. Only the coordinator runs the reserved third. The runner has no knowledge of the split.

## Frozen release measurement

**B29 missed its 95% target.** At `13a95133` (26 December 2026), 152 of 174 visible files met the original 30-second limit and all geometric limits (87.36%), up from 79 of 174 (45.40%) at Phase 13 (`56496111`). The required 95% count is 166; by the rules the maximum achievable count on this manifest is 161 (92.53%), because eight files omit a declared length unit and five contain no closed solid volume, so 95% cannot be reached without guessing units or inventing geometry. Among the 161 valid closed-solid files with declared units, 152 passed (94.41%). All source digests matched the manifest. The frozen runner SHA-256 is `32a804834ce50144933ecd9a8be763bdfe296d126722abf87c505137fcade03d`. The slowest accepted visible file took 23.29 s. See the [release report](geometry-release.md); the earlier Phase 13 [file ledger](geometry-release.csv) and [cell counts and timings](geometry-release-stages.csv) are retained for comparison.

| Visible case | Phase 13 release `56496111` | Phase 14 frozen release `13a95133` | Gained | Lost |
|---|---:|---:|---:|---:|
| Parts | 64/137 (46.72%) | 123/137 (89.78%) | 59 | 0 |
| Assemblies | 15/37 (40.54%) | 29/37 (78.38%) | 14 | 0 |
| Total | 79/174 (45.40%) | 152/174 (87.36%) | 73 | 0 |

There were zero regressions against Phase 13 (`56496111`). The same hashes were measured in both campaigns. The [debug ledger](geometry-final.csv) remains available for historical comparison.

The 22 remaining visible refusals comprised eight missing-unit import refusals (`step_import_error`), seven timeouts (`wall_time_exceeded`: two parts, five assemblies), five files with no measurable closed solid volume (`no_solid_volume`: three parts, two assemblies), and two mesh generation errors (`mesh_generation_error`: one part, one assembly). Zero files failed mesh quality, volume deviation, or surface area deviation limits. None received a guessed scale. The report counts the first cause once per file.

### Hidden files

The coordinator ran each of the 87 hidden files once with the same frozen program (`13a95133`, SHA-256 `32a804834ce50144933ecd9a8be763bdfe296d126722abf87c505137fcade03d`) and limits, one at a time, after the program was frozen. **The 95% target is not met.**

| Hidden case | Phase 13 `56496111` | Phase 14 `13a95133` | Visible, to compare |
| --- | ---: | ---: | ---: |
| Parts | 29/67 (43.28%) | 57/67 (85.07%) | 89.78% |
| Assemblies | 8/20 (40.00%) | 17/20 (85.00%) | 78.38% |
| Total | 37/87 (42.53%) | 74/87 (85.06%) | 87.36% |

The 13 hidden refusals were six timeouts (`wall_time_exceeded`: three parts, three assemblies), four files without a length unit (`step_import_error`), one surface area deviation refusal (`area_deviation_exceeded`), one cell budget refusal (`cell_budget_exceeded`), and one mesh generation error (`mesh_generation_error`). The slowest accepted hidden file took 20.64 s. All checksums matched the manifest. The hidden pass rate (85.06%) tracks the visible rate (87.36%) closely, confirming the mesher improvements generalize to unseen CAD files. File names stay out of the record, so that the set can be used again.

## Reproduction

From the repository root, run the following with the [geometry packages](../pipeline/geometry.md) and pinned Gmsh image installed.

```sh
python3 fixtures/geometry-corpus/fetch.py --verify-only
python3 fixtures/geometry-corpus/fetch.py /tmp/visible-step
cargo run --release --bin isogaze -- b29 /tmp/visible-step --offset 0 --limit 5 --wall-time 30 --out /tmp/b29-000.json
```

The report also has the processor time of each file (`processor_ms`), which is the time of the containers plus the time of the host process. It hardly depends on what else the computer does. `--clock processor` counts the time limit in processor time instead of elapsed time, so that a busy computer can still give a forecast. The elapsed time then only stops a run at five times the limit. The first cell target and the share of each mesher stay the same. A forecast leaves out the start of the containers and all waiting, so it does not replace a result with the elapsed time of a quiet computer.

Increase the offset by five per batch. The 16 bundled NIST originals occupy 2,969,256 bytes. The manifest lists each source revision, original path, licence, size and hash. Use a fresh destination, since the fetcher leaves unrelated files alone.

For each file the supervised geometry worker reads the original volume and surface area, makes the accepted repairs and exports the solids in one container run. The benchmark accepts duplicate removal, gap closure, sliver and edge repair within a one-micrometre review scope. Holes and fillets stay in place. Each applied change carries its own measured deltas. Mesh comparisons use the original measurements throughout.

Each body starts at one eighth of its own diagonal. Thickness and curvature can reduce that spacing. For 512 MiB and 30 seconds the first plan targets 22,937 cells. A single solid with relaxed curved faces can use up to 90,000 estimated cells. A small solid in an assembly can retain its original bulk size and a smaller curvature floor. The ledger names those sizing changes. The hard ceiling is 500,000 actual cells including every copy. The service exports distinct local solids by digest. Each group gets one mesh and each occurrence contributes its own count, area and volume. The solid_results array records body names, requested and planned spacings, mesh metrics and failures. A missing group prevents an assembly pass. The worker counts linear tetrahedra before adding mid-edge nodes. If this first count exceeds the remaining allowance per copy, it increases spacing by 1.15 times the cube root of the count ratio and tries once more. A second overflow stops that solid. The assembly check charges the actual count again after optimization. A 1 m cube with a 0.07 m maximum edge and a 3,000-cell allowance produced 2,570 quadratic tetrahedra after coarsening in the pinned image. The benchmark selects each exported solid as a remaining volume region and clears named boundary selections because it applies no loads or constraints. The product connectivity and quality checks still run. The product mesher builds quadratic tetrahedra. All solids of a file are meshed in one container. Each solid first gets a Gmsh mesh with the [local repair](../pipeline/sizes-and-refinement.md#local-repair-of-the-connections). If that fails or uses 40% of the remaining time, the runner tries the [envelope mesh](../pipeline/sizes-and-refinement.md#envelope-mesh). The runner uses the lower of the structural and independent corner Jacobians and the larger of their aspect ratios against the original B29 thresholds. Volume and area use the corner tetrahedra and exterior triangles. The report records whole-file elapsed time and the largest available peak across import, accepted repair and mesh containers. An absent peak means no measurement was returned. The early trial reports recorded the mesher peak alone.

A failed import stops the file. An optional repair refusal on closed solids keeps the source and records the refusal. The service still stops unusable imports. A file with a body that is a surface and not a solid is refused, because it has no volume to mesh. The deadline includes the supervised stages. Container shutdown and report export can make the reported elapsed time longer than the deadline.

## Region changes

The separate seeded bracket study uses 100 generated edits and reserves 33 before matching. Each case contains before.json, after.json and change.json. Construction identifies the underside, web top and cylindrical bore independently in each model. A deleted bore has empty truth. Imported cases pass through STEP and have no feature history. The parametric cases record construction origins. The visible cases live in phase13-handoff/changes.

## Historical measurements

The [mixed-build intake](geometry-results.md) and [paired deadline experiment](geometry-deadlines.md) retain the early service and mesher evidence. The [frozen release](geometry-release.md) supplies the current visible result.

The [initial 20-case measurements](geometry-baseline.md) describe the original linear checker before service integration.

## Timing a failed batch

Each result includes wall times in milliseconds for supervised read, accepted change application, size planning, first mesh and local retry. A null entry means the operation did not start. The measurements include a failed call's elapsed time. File staging, host checks and teardown also count towards wall time. Earlier schema reports without stage measurements cannot identify which kernel step used the budget.

Use `--compare-wall-time 60` only when a second measurement is requested. The main run keeps the original 30-second deadline. After the primary batch completes, only timeouts get a separate 60-second diagnostic attempt. Other outcomes are reused. Both rates share the original denominator and retain every quality and deviation limit. The JSON comparison lists the repeated attempts and both deadlines. An input digest mismatch aborts comparison. A longer run never converts a primary timeout into a gate pass or changes the CLI exit status.

The assembly runner meshes identical source solids once, then measures all placements. A file fails if one required solid fails. Inspect `solid_results` for individual body IDs, target sizes, estimated cell costs and measured errors. The stage clocks accumulate across distinct solids. `skipped_changes` maps the service change ID to its reason. Accepted changes alone appear in `simplifications`.

## Repeated part check

A local check used the public assembly fixture in `fixtures/phase13/geometry/assembly/shape.step`. It pointed the second occurrence at representation #36 and product #31 and shifted point #20 to (0, 0, -150) mm. The original separate bolt definition stayed in the file. The geometry reader returned three bodies. The B29 run at 62c4cec7 meshed the two plate occurrences together once (2,963 tetrahedra each) and the bolt once (6,111). The total was 12,037 tetrahedra, with minimum scaled Jacobian 0.179712 and whole-file time 14.935 s against the 30 s deadline. This is a synthetic reuse check outside the corpus denominator.

## When to retry a surface

The B29 job supplies its scaled Jacobian and aspect limits to the mesher. Before spending time on elastic optimization or a second surface algorithm it checks the unscaled corner determinant divided by the largest incident edge product, the quadratic scaled Jacobian at all four corners and six edge midpoints, the edge ratio and the inradius aspect ratio. The report recomputes those limits and also checks source volume and area. Ordinary analysis jobs keep the solver's scaled Jacobian and angular distortion checks. A passing benchmark mesh still needs the analysis checks before a solve.

## Empty volume check

Gmsh can complete without throwing when a closed surface encloses zero tetrahedra. After 3D generation the connector checks each requested volume for 3D elements. It clears only the missing volumes and the volume selected for a requested local retry, runs the frontal 3D algorithm once on the empty regions, restores the original algorithm and refuses any volume still empty. In the pinned Gmsh image, clearing the second of two boxes after generation left counts of 394 and zero. The retry returned 394 and 655.

On visible part 115 the fault is in the surface. The local STEP export has a flat face (54) bounded by a 19.999999748 micrometre line and a 20.000147899 micrometre arc. HXT found overlapping triangles on faces 30 and 54 at a zero dihedral angle. Delaunay, frontal and HXT all failed to produce a volume. Requiring three, four or five nodes on each curve also failed. This measurement counts as a refusal. The volume retry preserves the boundary and cannot remove the face.
