# Add an analysis

[Case model](case-model.md) · [Capability registry](capabilities.md) · [Connectors](connectors.md) · [Evidence rules](../product/full-platform/evidence.md)

This is the recipe for one capability. Natural frequencies are the pattern: `solid_analysis/frequency.rs` for the connector, `analysis/frequency.rs` in `isogaze-verify` for the checks, and `fixtures/capabilities/natural-frequencies/` for the cases.

1. **Write the reference cases first.** Put them in `fixtures/capabilities/<capability-id>/`, with the tolerance fixed before the first run.
2. **Check that the case model can say it.** The step types, conditions and outputs of the ten capabilities of Phase 12 exist. Add only what is missing in `case/general/`, with a refusal for what the connector does not do.
3. **Write a connector.** It implements the trait `Connector` in `crates/isogaze-pipeline/src/connector.rs`:

   | Method | Does |
   | --- | --- |
   | `write` | Writes the solver input and returns the script that runs it |
   | `read` | Turns the solver files into a dataset, the evidence and the digests of the files |
   | `checks` | Builds the checks from the stored evidence only, so a report can be made again without a solve |
   | `limits` | The tolerances as JSON. A change of them makes a stored report out of date |
   | `limitations` | What the checks do not cover, in plain words |
   | `conditions` | The setting and the numbers that place a result inside or outside the [range](capabilities.md). Without it every result stays at level 1 |
   | `reached` | The numbers of the range that are known only after the solve, such as the largest strain |
   | `mesh_quality`, `mesh_failures` | Stop a bad mesh before the solve |

   Solids use the parts in `src/solid_analysis/`: `SolidModel` for surfaces, supports and loads, `deck` for the input, `results` and `outputs` for the reading.
4. **Plug it in.** Add one line for the capability to `connect` in `connector.rs`. Supervision, limits, cancellation, the pipeline, the CLI and the agent then work without more code.
5. **Add the evidence.** Give `AnalysisEvidence` in `general_evidence.rs` a variant. Names carry their unit, for example `frequencies_hz`, because reference cases address them.
6. **Add the checks** as pure functions in `crates/isogaze-verify/src/analysis/`, and list their ids in `Capability::own_checks`. A stored report without one of them is invalid. `solver_finished`, `finite_element_mesh` or `finite_volume_mesh`, and `expected_values` are required for every analysis.
7. **Seed mistakes.** Each one must be flagged by the check that is meant for it, or be refused.

   Prefer a check that needs no expected value, because a user has none. For natural frequencies, the mass from the solver against the mass of the mesh finds a wrong density, and the number of zero frequencies finds a missing support.
8. **Show it.** Fields named `mode_001_shape` appear as mode shapes, and `requested_answers` in the desktop lists the requested outputs without more code. Add a line there only if a shown field has its own number, as a mode has its frequency.
9. **Write down the range** in [the case model](case-model.md): what is computed, what each check fails on, and what is refused.

## What the first capability taught

- **Try the solver alone first.** A deck of a few elements shows the order of the result blocks, the sign rules and the behaviour on a wrong input within a minute.
- **Read fixed columns.** A negative number touches the column before it in the result files of CalculiX.
- **A formula has its own error.** A beam formula ignores shear, so the error against it stops falling on a fine mesh. Use `"against": "differences"` for such a mesh study.
- **A support on a face can hold more than you want.** Side guides stop the lateral contraction of a bar, and a face held along its normal cannot rotate. Name a line in the mesh, or declare the free motions.
- **Stop at one load that balances itself.** A pure moment has no net force, so a balance check needs another measure of size.
