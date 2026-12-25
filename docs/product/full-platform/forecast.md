# Phase 12F forecast

[Capability matrix](capability-matrix.md) · [Evidence rules](evidence.md) · [Exit criteria](../../../plans/12-engine-foundation.md)

**Closed at the merge of Phase 12** (25 December 2026, 00:34:38 UTC+13). For Phases 13–21, the middle estimate is **2,053 worker hours or 517 continuous hours** with six agents working around the clock. This buys [level 2](evidence.md#capability-levels) within narrow tested ranges. It excludes level 3 experimental validation, level 4 comparisons with commercial tools, pilot programmes and the time engineers need to trust the product. The [phase budgets](#phase-budgets-with-six-workers) estimate technical work only. They give no product release date.

**Final level-2 count: ten of ten**, each for the quantities and ranges that `isogaze capability show` lists. Thirty [hidden problems](../../science/phase12-held-out.md) pass after repairs, and 25 of the first 30 passed at once. The ten subjects below are attempts. A failed check still consumes time. Use the Phase 12 stop rule before committing the next phase.

## Phase 13 measurement after the forecast

The [B29 visible record](../phase-13-status.md) at `56496111` missed the 95% target. The 30-second campaign gained four parts and lost one, from 61 to 64 of 137. Assemblies increased from 7 to 15 of 37. The total was 79 of 174 (45.40%). The [failure groups](../../quality/geometry-release.md) include 33 quality refusals and 30 timeouts. The Phase 12 cost estimates below retain their original basis. The hidden files reached 37 of 87 (42.53%).

## Full team cost through the merge

The six worktrees appear in `orca orchestration worker-list --run run_fa531018e248`. The listing lacks dispatch timestamps. I used the creation entry of each local branch from `git reflog show --date=iso --format='%h %gd %gs' <branch>` as the start of that worker slot. All six started from `a2834005`. The last individual commit is an activity check. Every slot runs through the same end, the merge `e0df0d63` at 00:34:38 on 25 December 2026 UTC+13. The first version of this page stopped at 22:19:43 on 24 December, before the review and its repairs. That keeps idle time, queue waits, failed runs, repairs, reviews, handovers, registry work, the general case model and coordination inside the six slots. A replacement in the same worktree counts once. There is no separate time record for an additional coordinator or for human review outside those slots.

| Orca worktree | Created | Last local commit by cutoff | Commit time | Seconds through merge |
| --- | --- | --- | --- | ---: |
| p12-case | 18:19:42 | `a5f83b69` | 22:06:44 | 22496 |
| p12-engines | 18:19:41 | `96d520fb` | 21:49:52 | 22497 |
| p12-examiner | 18:21:27 | `6cc6bad0` | 22:19:43 | 22391 |
| p12-leftovers | 18:21:27 | `5d1aeddb` | 21:23:51 | 22391 |
| p12-limits | 18:19:41 | `75c71981` | 22:12:40 | 22497 |
| p12-registry | 18:19:41 | `a61e5e55` | 21:51:00 | 22497 |
| **Team** | | | | **134769** |

The team used **37.44 worker hours** through the merge. Dividing by the ten verified analyses gives **3.7436 worker hours for each**. The difference from the allocated ledger below includes unlogged work and occupied time. Adding either the ledger or fixture commit windows again would double count it. The review and its repairs raised the cost by more than half.

**How the rate is calculated** — Loaded hours per verified capability = sum over the six rows of (Phase 12 merge timestamp − worktree creation timestamp) in seconds ÷ 3,600 ÷ final verified cohort count.

## What the workers recorded

The fixture snapshot ends at `b6b7a819` on `feat/phase-12`. The following ledger preserves the timing inputs from the local handoff file `phase12-handoff/effort.csv`, excluding its header from the row numbers. All clock times are on 24 December 2026 at UTC+13. Each row gives the original worker label and the start and end times. The examiner and limits workers entered the same interval for several subjects.

| CSV rows | Worker | Start | End | Subjects in row order |
| --- | --- | --- | --- | --- |
| 1–2 | registry | 18:19:57 | 18:49:15 | linear-static-solid, laminar-duct-flow |
| 3–5 | limits | 18:37:08 | 19:52:09 | steady-conduction, transient-conduction, thermal-stress |
| 6 | engines | 18:40:37 | 19:45:38 | natural-convection |
| 7 | engines | 18:37:27 | 20:07:45 | laminar-flow-general |
| 8 | case | 18:20:00 | 20:13:50 | natural-frequencies |
| 9 | leftovers (takeover) | 20:17:39 | 20:37:32 | material.plausible |
| 10 | leftovers (takeover) | 20:17:39 | 21:28:39 | linear-buckling |
| 11–20 | examiner (takeover) | 20:13:50 | 21:02:22 | harmonic-response, large-displacement, metal-plasticity, laminar-flow-general, natural-convection, steady-conduction, transient-conduction, thermal-stress, natural-frequencies, linear-buckling |
| 21 | engines | 20:09:09 | 21:01:51 | natural-convection |
| 22 | engines | 20:18:00 | 21:14:24 | laminar-flow-general |
| 23 | engines | 20:22:00 | 21:18:46 | steady-conduction |
| 24 | engines | 20:25:00 | 21:19:04 | laminar-flow-general |
| 25 | case | 20:13:14 | 21:45:37 | harmonic-response |
| 26 | case | 20:06:39 | 21:58:05 | metal-plasticity |

Adding all rows would give 25.88 hours. Taking the union of intervals separately for each worker gives 10.04 worker hours. At each change of activity, divide a worker’s time equally among that worker’s active rows. Keep concurrent workers separate. Exclude the two existing baseline runs and the cross-cutting material check (rows 1, 2 and 9) after splitting. This gives **9.38 allocated worker hours** across the ten subjects, or 0.94 hours per attempt. The split is an estimate. For example, the examiner’s shared interval contributes the same amount to each subject even where the work was only a review.

### Effort per capability

The last columns bound the public fixture history. Reproduce them with `git log --no-merges --format='%h %cI' b6b7a819 -- fixtures/capabilities/<name>` using the oldest and newest entries. Commit clocks show elapsed activity across workers, including gaps. Never add them to the CSV hours.

| Capability | CSV rows | Allocated worker minutes | First commit and time | Last commit and time |
| --- | --- | ---: | --- | --- |
| `harmonic-response` | 11, 25 | 50.9 | `4010a893` 18:30:17 | `59d4b4c2` 21:45:37 |
| `laminar-flow-general` | 7, 14, 22, 24 | 94.9 | `4010a893` 18:30:17 | `a61e5e55` 21:51:00 |
| `large-displacement` | 12 | 4.9 | `a9fc4a55` 18:30:13 | `889335b9` 22:12:12 |
| `linear-buckling` | 10, 20 | 65.9 | `a9fc4a55` 18:30:13 | `5d1aeddb` 21:23:51 |
| `metal-plasticity` | 13, 26 | 66.7 | `4010a893` 18:30:17 | `b6b7a819` 22:13:35 |
| `natural-convection` | 6, 15, 21 | 58.4 | `4010a893` 18:30:17 | `59d4b4c2` 21:45:37 |
| `natural-frequencies` | 8, 19 | 115.0 | `c9680669` 18:25:45 | `59d4b4c2` 21:45:37 |
| `steady-conduction` | 3, 16, 23 | 46.4 | `c9680669` 18:25:45 | `59d4b4c2` 21:45:37 |
| `thermal-stress` | 5, 18 | 29.9 | `4010a893` 18:30:17 | `39c381a2` 21:54:08 |
| `transient-conduction` | 4, 17 | 29.9 | `4010a893` 18:30:17 | `59d4b4c2` 21:45:37 |

The intervals include queue waits and repairs performed inside them. They omit unlogged preparation, some takeovers, coordination, and later repairs. The last plasticity interval ends before the passing shaft record. Large displacement has only the shared examiner entry. The two case-worker entries start at a commit, so work before that point is missing. No clock measured focused engineering time, failed-run recovery or queue time separately. The first Elmer choice and the two migration receipts span `a6946f2b` to `1d4c6d6c` on the same day, with other jobs in between. This gives one example of integration, too little to estimate another engine reliably.

## How the matrix is priced

Number the six-column capability rows from the top of the [matrix](capability-matrix.md), starting at linear static, one part. Ignore summary, audit and source tables. Use the phase and first route in the snapshot above. Each row has one primary owner. The measured capability names and matrix rows differ because the matrix combines steady and transient conduction and assigns some measured work to later phases. The forecast covers the full exit scope of those rows, including broadening and retesting the narrow ranges. It gives no automatic completion credit for a first passing example.

Group A uses the rounded logged mean of 0.94 hours for the low case and the full team rate for the middle. The high case doubles the middle for another integration cycle. All other groups and extra packages use the same proportional increase to their middle and high budgets. Their lows keep the direct-work assumptions. We lack evidence that shared work will disappear. The other groups have much wider ranges because the sample covers existing-engine connectors best.

| Scenario input | A | B | G | R | O | D |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Direct low assumption | 1 | 4 | 4 | 2 | 12 | 2 |
| Middle in the original draft `6cc6bad0` | 2 | 12 | 12 | 8 | 48 | 8 |
| High in the original draft `6cc6bad0` | 4 | 40 | 48 | 32 | 192 | 40 |

Multiply the original middle and high rows by the loaded rate divided by the original A middle of 2. The multiplier is 1.87179. Rates below are rounded for display. Use the exact fraction from the team seconds for the phase arithmetic. The allowances are scenarios without probabilities. The original ratios reflect the cost of packaging, mapping and comparison for a new engine, changing topology for geometry, and numerical method development for an in-house engine.

| Group | Matrix row numbers | Count | Low / middle / high hours per row | Reason |
| --- | --- | ---: | --- | --- |
| A | 1–8, 10, 14–15, 17–25, 30–31, 36–43, 45, 48–57, 59, 64, 66, 70, 92–93, 95 | 48 | 1 / 3.74 / 7.49 | Analysis on an installed engine. Reuse the case model, input writer, output reader and evidence checks. Includes local calculations from existing fields. |
| B | 9, 11–13, 16, 26–29, 32–34, 44, 46–47, 58, 60–63, 65, 68–69, 94, 96 | 25 | 4 / 22.46 / 74.87 | New engine or coupling library. Build, package, license, map boundary conditions and cross-check. A shared adapter can serve later rows. A new data model or incompatible licence can consume the high allowance. |
| G | 71–80 | 10 | 4 / 22.46 / 89.85 | Geometry and meshing. Stable selections, repair and remeshing must survive changed topology and unseen parts. |
| R | 81–91, 105–106 | 13 | 2 / 14.97 / 59.90 | Results and reporting. A derived field may be small. Readers, large data and graphical agreement require separate comparison sets. |
| O | 35, 67, 97–98 | 4 | 12 / 89.85 / 359.38 | Own engine or numerical infrastructure. A prototype can reuse a reference answer. Contact, scaling and precision across hardware can require a rewrite. |
| D | 99–104, 107 | 7 | 2 / 14.97 / 74.87 | Documents and manufacture. Catalogues and reports can reuse metadata. Tolerances, revisions and machine-specific release checks depend on physical trials. |

## Phase budgets with six workers

The counts below follow the matrix. Packages pay for implementing and verifying the technical workflow. Pilot sessions, experimental campaigns and commercial comparisons fall outside the totals. The Phase 12 row allocation closes the inventory and carries no future charge. Phase 21 has no dedicated matrix row. Its exit still needs work.

For each phase, multiply the group counts by their rates and add the stated number of extra packages. Each package uses the B range as an explicit allowance for work that crosses rows, such as a comparison suite. The Phase 18 allowance is the most uncertain because the matrix names scaling but the [phase plan](../../../plans/18-own-engines-and-scale.md) also calls for an implicit solver. A package is a budget assumption, not a measured engine delivery.

The [work packages](../../../plans/work-packages.md) set the phase boundaries. The Phase 12 handoff in `phase12-handoff/common.md` (lines 3 and 47) specifies six workers sharing two heavy jobs. The low, middle and high schedules use six, four and two effective slots respectively. The loaded rate already includes ordinary Phase 12 waiting. The lower parallelism allows for additional dependencies between major work packages and for jobs that occupy both heavy slots. Round each phase’s worker hours up once after adding the packages. Divide each column by that effective parallelism and round each phase up to a whole elapsed hour. These are continuous calendar hours with the team available throughout. External waits are added separately.

| Phase | A | B | G | R | O | D | Rows | Extra packages and rationale | Worker hours, low / middle / high | Calendar hours, low / middle / high |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | ---: | ---: |
| [12](../../../plans/12-engine-foundation.md) | 1 | 0 | 0 | 1 | 0 | 2 | 4 | Covered by foundation scope | 0 / 0 / 0 | 0 / 0 / 0 |
| [13](../../../plans/13-geometry-and-meshing.md) | 0 | 0 | 10 | 0 | 0 | 0 | 10 | 1 × Selection persistence and workflow tooling | 44 / 248 / 974 | 8 / 62 / 487 |
| [14](../../../plans/14-structures.md) | 22 | 8 | 0 | 0 | 0 | 1 | 31 | 3 × Assembly, contact and fatigue comparisons | 68 / 345 / 1064 | 12 / 87 / 532 |
| [15](../../../plans/15-fluids-and-heat.md) | 12 | 2 | 0 | 0 | 0 | 0 | 14 | 2 × Turbulence, heat and pump reference suites | 28 / 135 / 390 | 5 / 34 / 195 |
| [16](../../../plans/16-results-beyond-paraview.md) | 0 | 0 | 0 | 10 | 0 | 0 | 10 | 1 × Workflow automation and result-reader comparisons | 24 / 173 / 674 | 4 / 44 / 337 |
| [17](../../../plans/17-coupled-physics.md) | 10 | 13 | 0 | 0 | 2 | 0 | 25 | 3 × Conservation and time-step tests across interacting engines | 98 / 577 / 1992 | 17 / 145 / 996 |
| [18](../../../plans/18-own-engines-and-scale.md) | 0 | 0 | 0 | 2 | 2 | 0 | 4 | 6 × Implicit solid solver beyond the scale rows, with optional flow development in the high case | 52 / 345 / 1288 | 9 / 87 / 644 |
| [19](../../../plans/19-design-search.md) | 3 | 2 | 0 | 0 | 0 | 0 | 5 | 1 × Independent design comparisons and uncertainty checks | 15 / 79 / 248 | 3 / 20 / 124 |
| [20](../../../plans/20-design-to-manufacture.md) | 0 | 0 | 0 | 0 | 0 | 4 | 4 | 1 × Workshop file release and measurement import | 12 / 83 / 375 | 2 / 21 / 188 |
| [21](../../../plans/21-assurance-and-ecosystem.md) | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 3 × Evidence packaging, extension review, recovery and cross-platform replay | 12 / 68 / 225 | 2 / 17 / 113 |
| **Full inventory** | 48 | 25 | 10 | 13 | 4 | 7 | **107** | **Future work only** | **353 / 2053 / 7230** | **62 / 517 / 3616** |

As a cross-check, remove the Phase 12 foundation row costs from the inventory, then add the 21 extra B packages in the phase table. At the original middle rates that gives 47 × 2 + (25 + 21) × 12 + 10 × 12 + 12 × 8 + 4 × 48 + 5 × 8 = 1,094 worker hours before loading and phase rounding.

The total schedules phases serially with the same team. Results work may start alongside geometry, and structures and fluids can overlap after geometry. They share the same six workers, so overlap can fill idle slots but cannot give both phases the full team. Re-estimate at each exit from the actual queue log, failed runs and remaining matrix scope. If an engine must be replaced or the pilot changes the modelling route, price that decision before using the next phase budget.

### Calendar dependencies outside the worker budget

| Dependency | When it matters | What to secure |
| --- | --- | --- |
| Pilot engineers | [Geometry](../../../plans/13-geometry-and-meshing.md), [results](../../../plans/16-results-beyond-paraview.md) and [design trials](../../../plans/19-design-search.md) | Book the independent sessions and the observation month before scheduling acceptance. |
| Comparison licences | [Structures](../../../plans/14-structures.md) and [fluids](../../../plans/15-fluids-and-heat.md) | Arrange permission, licensed seats, models and comparison runs. A missing licence delays the affected comparison claim. |
| Experiments | [Evidence](evidence.md) and [manufacture](../../../plans/20-design-to-manufacture.md) | Reserve the workshop, specimens, instrumentation and independent loading tests. Carry measurement uncertainty into the comparison. |
| Windows machine | [Assurance](../../../plans/21-assurance-and-ecosystem.md) | Reserve a real Windows host for native builds and full replay alongside macOS and Linux. |

Add the uncovered portion of each wait to the dependent milestone. No measured lead times exist for these bookings.

## Where time went

The log supports three recurring costs. It does not separate minutes lost to each. The examples overlap, so their order is a prevention priority rather than a measured ranking.

| Cost | Record | Prevention |
| --- | --- | --- |
| Case assumptions differed from the formula | Rows 8, 10, 16 and 18 record clamps, end rotation, symmetry and probes. `00c8d829` corrected the sliding clamp and `39c381a2` resolved lateral contraction. | Before committing a solve, draw the allowed motion, integrate the applied load and check the probe against the analytical section. Use a small limiting case to separate restraint effects from discretization. |
| Checks rejected correct limiting behaviour | Rows 6, 7, 14, 21 and 26 describe vanishing velocity components, moving walls and release from plastic loading. `4b49ede1` checks active residuals and `fef40a9f` checks moment equilibrium. | Pair each seeded fault with a correct near-zero, unloaded or released example. Define a physical normalization and numerical resolution before running the suite. |
| Shared builds and solver queues | Rows 7–11 and 17 mention contention or rebuilding. Rows 6 and 22 also include long solves. The handoff’s `heavy` wrapper shares the two slots. | Publish one versioned CLI per integration point, batch checks using the same binary, and time queue entry, admission and completion separately. Reserve a slot for short checks during the long mesh studies. |

The rounded shaft also needed an actual mesh repair (`08625f6a`, `b6b7a819`). A topology defect must be fixed before judging a guard. Log those repairs separately in the next phase.
