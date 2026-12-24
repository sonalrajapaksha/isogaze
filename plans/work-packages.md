# Pull request sequence and verification

Each row is a starting pull request or explicitly named PR series. Split a series by the listed unit of change, with contract tests and a runnable integration at each merge. Links to the phase entry explain the workflow and exit. Dependencies within each phase are shown below. All work also depends on the prerequisite phase exits in the [phase plan](README.md).

| Change | Depends on | Evidence before merge |
| --- | --- | --- |
| **00A** Add specs, original master and phase map | — | The specification checker covers every requirement and benchmark. |
| **00B** Add Actions validation and Rust activation gate | 00A | Actionlint, local docs checks and hosted CI result. |
| **01A** Record pilot data rights, interview findings and exact baseline setup | — | Approved fixture manifests and recorded source/environment identities. |
| **01B** Reproduce catalog performance and measure typed ingest/cancel spike | 01A | B01/B02/B04/B09 prototype counters and sample output; compare matched methods. |
| **01C** Evaluate desktop framework and compatibility worker | 01A | Docking, rendering, assistive technology, cancel and worker fault demo across target OS. |
| **01D** Review ADR, pilot workflow and initial variant commitments | 01B, 01C | Recorded decisions with risks, candidate platforms and committed evidence. |
| **02A** Land workspace/toolchain and typed dataset primitives | — | Locked CI matrix, F-MESH and allocation/shape invariants. Separate workspace setup if needed. |
| **02B** Add synthetic source and VTK catalog/read path | 02A | F-CUBE and real VTK, dtype preservation and source/payload accounting. |
| **02C** Build typed DAG, revision/cancel handling and headless execution | 02A | Type/cycle rejection, interrupted jobs and stable prior results. |
| **02D** Land first operators | 02B, 02C | One operator per PR as needed. Slice/contour/threshold/probe analytic outputs on the headless path. |
| **03A** Desktop shell, catalogs and graph controls | — | Live input, virtual browse and keyboard route; B02 subset. |
| **03B** Render and time controls | — | Real data coloring, selected ID, preview/stale labels and recent-seek behavior. |
| **03C** Join analysis, minimal project and exact exports in preview | 03A, 03B | Reopen, cancel and verify an OpenFOAM-derived VTK workflow; B09/B12 subset. |
| **04A** Introduce budgeting, leases, eviction and cancellation supervisor | — | B03/B09 fixtures, with cancellation of shared work and rejection before allocation. |
| **04B** Add advanced local readers | 04A | One family per PR (VTK collections, OpenFOAM, VTKHDF, Exodus and pilot adapters); B01/B04 and variant preservation. |
| **04C** Implement source generations, scalable browsing and optional analysis cache | 04A | B02, changed input, reuse, and bounds above RAM-scale input. |
| **05A** Add `isogaze-agent` with tool schemas and boundary parsing | — | Schema round-trip tests; dependencies as recorded in ADR 0003. |
| **05B** Expose Phase 05 tools through the library API | 05A | Each tool matches its CLI command on Phase 02–04 fixtures; typed errors and journal entries. |
| **05C** Serve tools over MCP stdio with jobs and cancel | 05B | MCP client session test; B09 timing through MCP. |
| **05D** Add agent scope, enforcement and adversarial suite | 05B | B17 for Phase 05 tools; path, tool and budget refusals journaled. |
| **05E** Generalize graph stages | — | Existing recipes, desktop workflow and CLI parity unchanged; stage planning tests. |
| **06A** Add connector contract and OpenFOAM connector | 05E | Pinned-version conformance, supervised run, progress, cancel and read-back on a reference case. |
| **06B** Add CalculiX connector | 06A | Linear static reference case with result read-back. |
| **06C** Add verification checks | 06A | One check family per PR with clean and seeded-defect cases; B16 per check. |
| **06D** Produce verification reports and solve tools | 06B, 06C | `isogaze verify`, `solve_run`, `verify_report` on both solvers. |
| **07A** Add gmsh connector | 06A | STEP to mesh with quality metrics exported for both solvers. |
| **07B** Add case document and templates | 06D | Validation refusals and generated input for both P0 classes. |
| **07C** Wire pipeline stages with reuse | 07A, 07B, 05E | Full local loop from one project; B15; stage reuse on parameter change. |
| **08A** Add proposals and approval | 07C, 05D | Journaled approve and reject; no unapproved design writes under B17. |
| **08B** Add workbench review panels, including the report panel carried from Phase 06 | 08A | Keyboard route through pipeline, report and proposal review; iteration comparison. |
| **08C** Complete pipeline project durability | 07C | B11 including solver crash and agent disconnect. |
| **08D** Run agent design studies | 08A, 08B, 08C | Approved study on each template reproduced on a second machine under B14. |
| **08E** Add Windows filesystem confinement and process-tree supervision | 07C | Adapter and connector runs confined, supervised and cancelled on native Windows; B09 and B17 there. |
| **09A** Run pilot and revisit ADR 0002 | 08D | Recorded pilot outcomes and decision update. |
| **09B** Build, sign and verify installers | — | OS packaging, rollback, offline install, SBOM and license checks. |
| **09C** Release P0 | 09A, 09B | All P0 benchmarks and requirement evidence, support matrices, approved GA artifacts. |
| **10A** Add STEP import and preparation | 09C | Healing and fluid extraction on pilot geometry. |
| **10B** Keep region assignments across changes | 10A | Ten-change stability test with unmapped-region report. |
| **10C** Add parametric code-CAD and a CAD-tool connector | 10A | Agent loop from a parametric model; connector chosen from pilot evidence. |
| **11A** Add customer-controlled remote execution | 09C | B08 on a real endpoint; authz, revocation and reconnect. |
| **11B** Add connectors, sensitivity studies and extensions | 09C | Conformance suite, VER-03 reports, extension isolation. |
| **11C** Release P1 | 11A, 11B, 10C | P1 support matrices and P0 regression suite. |
| **12A** Build the capability registry and audit today's levels | 08D, ADR 0009 | B18 on the existing capabilities; the same level in CLI, desktop and agent. |
| **12B** Raise solver limits to the granted cores, memory and time | 08D | B03 and B09 at the larger limits; a stopped solve continues. |
| **12C** Add the general case model | 12A | Both existing templates give byte-identical solver input. |
| **12D** Add natural frequencies with CalculiX | 12B, 12C | Level 2 with held-out cases and seeded mistakes. |
| **12E** Add the engine store, native builds, materials, requirements and claims | 12A | One item per PR; B28 for two engines. |
| **12F** Raise ten capabilities to level 2 and publish the forecast | 12D, 12E | Level evidence, effort for each capability, corrected matrix, first 50 exam problems. |

Phases 13–21 get their packages when the phase before them exits, because the forecast from 12F may change them.

For a merge reversal, revert the smallest change and rerun its required and downstream checks. Keep candidate-specific schema changes readable by the previous version or preserve a snapshot and documented migration recovery path. For an operational rollback use the release and protocol compatibility procedures for that phase.
