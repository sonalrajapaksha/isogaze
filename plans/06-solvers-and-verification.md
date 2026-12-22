# Phase 06 — Solver connectors and verification

Requires Phase 05. Use [connectors](../docs/pipeline/connectors.md), [verification](../docs/science/verification.md), [numerics](../docs/science/numerics.md) and [operators](../docs/science/operators.md).

1. Add a filesystem isolation boundary for supervised processes so agent scope covers indirect reads and writes. Enable adapter-backed formats through MCP and record isolated-worker B09 timing, carried from Phase 05.
2. Add the `isogaze-pipeline` crate with the connector contract. Land the OpenFOAM connector for one P0 CFD template, run under the Phase 04 supervisor, with log progress and result read-back.
3. Land the CalculiX connector for linear static analysis, including the result reader or converter.
4. Add the `isogaze-verify` crate. Implement the P0 checks one family per PR with its clean and seeded-defect cases. Add operators the checks need, such as surface integrals and patch fluxes, with B12 records.
5. Produce verification reports stored in the project, printed by `isogaze verify` and returned by the `solve_run`, `verify_run` and `verify_report` tools.

Exit with both solvers run locally from the CLI and through MCP on reference cases, a verification report attached to each result, B16 passing for every P0 check, and B09 cancellation for solver processes.

[Phase 06 status and exit evidence](../docs/product/phase-06-status.md)

Carried to Phase 07:

- The workbench report panel, now in 08B.
- A graph executor that schedules Solve and Verify as separate stages. The
  solver connectors run verification inside the CLI and MCP solve path today.
- The gmsh connector and broader case generation.
- The B15 full mesh, solve and verification loop measurement.
- Windows filesystem confinement and process-tree supervision, now in 08E, and runtime
  coverage on Linux x86-64 and further macOS versions.
