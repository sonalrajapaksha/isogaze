# Phase 06 — Solver connectors and verification

Requires Phase 05. Use [connectors](../docs/pipeline/connectors.md), [verification](../docs/science/verification.md), [numerics](../docs/science/numerics.md) and [operators](../docs/science/operators.md).

1. Add the `isogaze-pipeline` crate with the connector contract. Land the OpenFOAM connector for one P0 CFD template, run under the Phase 04 supervisor, with log progress and result read-back.
2. Land the CalculiX connector for linear static analysis, including the result reader or converter.
3. Add the `isogaze-verify` crate. Implement the P0 checks one family per PR with its clean and seeded-defect cases. Add operators the checks need, such as surface integrals and patch fluxes, with B12 records.
4. Produce verification reports stored in the project, printed by `isogaze verify` and returned by the `solve.run`, `verify.run` and `verify.report` tools.

Exit with both solvers run locally from the CLI and through MCP on reference cases, a verification report attached to each result, B16 passing for every P0 check, and B09 cancellation for solver processes.
