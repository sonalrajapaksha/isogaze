# Phase 06 supervised process evidence

[Phase 06 plan](../../plans/06-solvers-and-verification.md) · [Filesystem isolation decision](../architecture/decisions/0004-supervised-process-filesystem-isolation.md) · [Benchmark gates](../quality/benchmarks.md)

## Scoped adapters

`scoped_adapters_match_cli` compares MCP and CLI catalog and validation results for the Phase 04 OpenFOAM, VTKHDF and Exodus cubes. It compares cell field statistics with CLI results for the matching native cube and checks surface extraction for each adapter. The tests print a skip reason if isolated Python with VTK or a supported confinement backend is unavailable.

B17 checks Exodus and VTKHDF entry paths through a symlinked parent and OpenFOAM with either a `constant` directory or a time-step field linked outside the scope. MCP names the offending path in each refusal. OpenFOAM inspection and validation both refuse the case before worker discovery, and the journal records the same path. A macOS supervisor regression bypasses MCP preflight to exercise a denied boundary read. The worker returns an error with the boundary path. A Linux run that masked Landlock verified default refusal and the separate approval entry for an explicitly unconfined request. A core supervisor test checks allowed reads and staging writes, denied writes through two paths, and denied loopback socket use.

## B09 isolated cancellation

Each trial starts a `field_stats` job for the Phase 04 VTKHDF cube through MCP stdio. The test worker imports VTK and writes its PID to private staging after installing a handler that ignores SIGTERM. It then waits so the harness can cancel a live, unresponsive process. The test measures acknowledgement through the `job_cancel` response and stop through the first terminal `cancelled` status. It also verifies that the PID is gone and staging is empty for each trial. Stop time includes the two-second supervisor grace period, escalation, reaping, cleanup, and MCP status polling at five-millisecond intervals. This workload measures the stop path for an unresponsive VTK process. [B09 acceptance targets](../quality/benchmarks.md)

| OS and environment | VTK | Trials | Acknowledgement p95 | Stop p95 | Longest stop |
| --- | --- | ---: | ---: | ---: | ---: |
| macOS 26.2 arm64 | 9.7.2 | 20 | 8.264 ms | 2.041 s | 2.065 s |
| Linux 7.0.12 arm64 in Docker Desktop | 9.7.3 | 20 | 31.006 ms | 2.123 s | 2.917 s |

Both samples met 100 ms p95 acknowledgement and the 5 s isolated-worker stop target. The fixture runs used a 256 MiB worker memory reservation. A separate Linux run alongside a concurrent test suite exceeded the harness's 10 s status timeout on one trial. The table gives the completed runs. Run the debug-build sample with `ISOGAZE_VTK_PYTHON=/path/to/venv/bin/python cargo test -p isogaze --test phase05_agent mcp_cancel_meets_b09_isolated_targets --locked -- --nocapture`. For fixture parity, set `ISOGAZE_VTK_WORKER` to the absolute worker path if the Cargo target directory is outside the repository.

## Open evidence

Windows needs a filesystem backend and process-tree supervision. Linux x86-64 and additional macOS versions need runtime coverage. The verification report attachment and full B15 loop remain open in Phase 06. The gmsh connector is scheduled for Phase 07.

## Connectors

The pinned OpenFOAM 2412 and CalculiX 2.23 images completed the same cases through the shared Solve executor. The references live in `fixtures/phase06`. The OpenFOAM tolerance includes the developing inlet profile and wedge discretization. The CalculiX tolerance applies to vertical tip displacement. The beam's analytic deflection is `−FL³/(3EI)` with rectangular section inertia `I = bh³/12`. The pipe's analytic pressure drop is `8ρνLU/R²` at the prescribed mean inlet velocity.

| Case | Measured | Analytic | Relative error | Tolerance |
| --- | ---: | ---: | ---: | ---: |
| OpenFOAM pressure drop | 0.323424 Pa | 0.320000 Pa | 1.07% | 8% |
| CalculiX tip displacement | −0.740593 mm | −0.744048 mm | 0.46% | 3% |

The CalculiX fixed face returned a 99.999 N vertical reaction for the 100 N downward load and a peak absolute nodal axial stress of 9.72174 MPa. The computed peak is 3.7% above the 9.375 MPa nominal Euler–Bernoulli root stress. The beam reference gate uses tip displacement. The OpenFOAM artifact includes per-equation residual histories and the five named patches with face counts, areas, pressure and outward flux. Both artifacts carry the solver log and the exact case and image pin. [Solver ADR](../architecture/decisions/0005-solver-versions-and-distribution.md)

A serial debug-build reference sample on macOS arm64 with Docker Desktop recorded 6.587 s for `blockMesh` and `simpleFoam`, with 0.601 s for the rest of the connector. CalculiX, running in the amd64 container, took 0.194 s with 0.722 s for the rest of the connector. The solver intervals are measured inside the container. Connector overhead covers discovery, staging, container setup and removal, conversion and canonical read-back. This sample excludes artifact publication and verification. The full mesh, solve and verification loop remains open for B15.

### B09 solver cancellation

Each trial starts a 100,000-iteration pipe solve through MCP stdio and waits for an iteration or residual in `job_status`, then measures the `job_cancel` response and arrival of the terminal `cancelled` state. The harness checks container removal, host attachment process exit, private staging cleanup and preservation of a prior result. It polls terminal status at five-millisecond intervals. Docker Desktop ran the Linux arm64 image on macOS arm64.

| Trials | Acknowledgement p95 | Stop p95 | Longest stop |
| ---: | ---: | ---: | ---: |
| 20 | 0.884 ms | 173.781 ms | 253.256 ms |

This serial sample met the 100 ms acknowledgement and 5 s external solver stop targets. An earlier sample while building the workspace recorded 135.694 ms acknowledgement p95 and 1.923 s maximum stop. Run the dedicated sample on an otherwise idle build with `cargo test -p isogaze --test phase05_agent mcp_cancel_meets_b09_solver_targets --locked -- --nocapture`. [B09 acceptance targets](../quality/benchmarks.md)

## Verification

### B12 balance operator tolerances

The analytic inputs are recorded in `crates/isogaze-core/tests/phase06_balance.rs`.
The fixture acceptance threshold is absolute error ≤ 10⁻¹² in each output's
units, with relative tolerance zero. Nonfinite input, empty populations and
nonpositive face areas use exact refusal assertions.

| Operator | Analytic expected output | Observed output |
| --- | --- | --- |
| `surface_integral@1` | −2 kg/s through a 1 m² patch sampled on two unequal faces | −2 kg/s |
| `patch_mass_balance@1` | Inward and outward magnitudes 10¹⁶ kg/s, net outward 0.25 kg/s | 10¹⁶ kg/s, 10¹⁶ kg/s, 0.25 kg/s |
| `sum_nodal_forces@1` | [1, 0, 3] N under cancellation of opposing 10¹⁶ N terms | [1, 0, 3] N |

Run the records with `cargo test -p isogaze-core --test phase06_balance --locked`.

### B16 defect detection

The [Phase 06 corpus](../../fixtures/phase-06/README.md) tests six checks on a
clean synthetic CFD pipe and six on a clean synthetic FEA cantilever. All
12 clean checks passed, and each of the 12 single-defect cases failed its
target check. The false-warning rate was 0/12 (0%) across clean check
evaluations. The synthetic check coverage includes convergence, mesh
quality, conservation, bounds, boundary consistency and analytic reference
comparison for both problem classes.

The pinned CalculiX 2.23 image also produced a mean transverse tip
displacement of −1.998035 × 10⁻⁵ m against the Euler–Bernoulli reference of
−2.0 × 10⁻⁵ m. The real-value fixture passed the case-declared tolerance.
The B16 corpus still needs normalized OpenFOAM output and full normalized
CalculiX check inputs from the connector.

### Report integration

The verification crate builds a deterministic versioned report from
normalized solver evidence and case thresholds. The CLI and MCP use the
same report type and project extension. The MCP stdio test exercises a
failed check, verifies that the same report is printed by the CLI, checks
a refusal when the project leaves writable scope and checks that changing
the source invalidates the stored report.

Automatic attachment during `solve.run`, the workbench report view and a
graph Verify executor still need integration with the normalized solver
result producer.
