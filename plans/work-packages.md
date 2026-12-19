# Pull request sequence and verification

Each row is a starting pull request or explicitly named PR series. Split a series by the listed unit of change, with contract tests and a runnable integration at each merge. Links to the phase entry explain the workflow and exit. Dependencies within each phase are shown below. All work also depends on the prerequisite phase exits in the [phase plan](README.md).

| Change | Depends on | Evidence before merge |
| --- | --- | --- |
| **00A** Add specs, original master and phase map | — | The specification checker covers every requirement, complaint and benchmark. |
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
| **05A** Implement P0 spatial and geometry suites | — | One method family per PR with per-method B12 records. |
| **05B** Implement field, flow, sampling and reduction suites | — | One method family per PR. Independent references and partition/association checks. |
| **05C** Add temporal fusion and exact comparisons | 05B | B05 and F-TIME including incompatible sinks, irregular spacing and latest seek. |
| **05D** Complete 3D and linked analysis views | 05A, 05B | Separate PRs for linked charts/table and render features. B06 interaction, B07 and fallback. |
| **06A** Deliver manifest, journal, relink and safe-open | — | Separate schema/journal and recovery PRs. B11 and older project recovery. |
| **06B** Add state import and coverage reports | 06A | Supported and placeholder nodes reopen, unknown sources are actionable. |
| **06C** Complete exact outputs and automation | 06A | Separate PRs for dataset/table, figures/animation and Python/CLI parity. B06 exact completeness, B09 cancellation, B14. |
| **07A** Complete support matrix, worked examples and pilot | — | B10 plus scoped variant/operator sign-off and documented improvements supported by measurements. |
| **07B** Build, sign and verify installer/update candidates | — | OS-specific packaging PRs, rollback and offline install, SBOM, artifact and license checks. |
| **07C** Release P0 | 07A, 07B | All P0 benchmarks and requirement evidence, approved GA artifacts and staged rollout. |
| **08A** Authenticate and authorize a limited remote job | — | Worker bootstrap and capability/version agreement, approved roots and owner-only status/outputs. |
| **08B** Add locality, reconnect and streaming | 08A | Separate data/control and resume PRs. WAN latency, idempotent commits and checkpoint tests under B08. |
| **08C** Add watcher and operations contract | 08A | Completed/partial files, quotas, observability and deploy/upgrade checks. |
| **09A** Expand formats, operators, analysis and reports | — | PR series by supported variant/operator/workflow, with reference and migration fixtures. |
| **09B** Deliver extension isolation and enterprise review workflows | — | ABI conformance, least-privilege worker/permissions, named revisions and audit. Split ABI from sharing. |
| **09C** Add optional grounded assistant | 09B | Typed graph diff, validated costs, scoped data, explicit approval and offline manual parity. |
| **09D** Release P1 | 09A, 09B, 09C | B08, P0 regression suite, P1 support matrix and operator/format evidence. |
| **10A** Land rank plan, partitions and halo exchange | — | Serial/partition identity, limits, reference reductions and cancel. |
| **10B** Add scheduler adapters and distributed compositing | 10A | Individual Slurm/PBS and compositing PRs. Validate cleanup, method equality and bounded buffers. |
| **10C** Run supported multi-node configurations | 10B | B13 across 1/4/16/64 ranks, documented performance and faults. |
| **11A** Add in-situ ingestion and replay | — | Versioned ABI, bounded buffers/overhead and distinct preview/missing-data counts. |
| **11B** Deliver specialist domain packs | — | One validated domain workflow per PR with numerical/format matrix and independent fixtures. |
| **11C** Deliver web sharing and validated collaboration | — | Viewer and permission/edition flows in separate PRs, conflicts and reconnect exercised. |
| **11D** Release P2 | 11A, 11B, 11C | P0/P1 regression, B13, distributed conformance and cross-domain references. Verify safe rollout. |

For a merge reversal, revert the smallest change and rerun its required and downstream checks. Keep candidate-specific schema changes readable by the previous version or preserve a snapshot and documented migration recovery path. For an operational rollback use the release and protocol compatibility procedures for that phase.
