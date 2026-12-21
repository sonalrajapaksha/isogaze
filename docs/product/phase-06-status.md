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

Windows needs a filesystem backend and process-tree supervision. Linux x86-64 and additional macOS versions need runtime coverage. Solver and mesher connectors, solver cancellation, and verification remain in later steps of Phase 06 and Phase 07.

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
