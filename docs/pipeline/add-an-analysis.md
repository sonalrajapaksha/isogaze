# Add an analysis

[Case model](case-model.md) · [Capability registry](capabilities.md) · [Connectors](connectors.md) · [Evidence rules](../product/full-platform/evidence.md)

This is the recipe for one capability. Natural frequencies are the pattern.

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
   | `mesh_quality`, `mesh_failures` | Stop a bad mesh before the solve |

   Solids use the parts in `src/solid_analysis/`: `SolidModel` for surfaces, supports and loads, `deck` for the input, `results` and `outputs` for the reading.
4. **Plug it in.** Add one line for the capability to `connect` in `connector.rs`. Supervision, limits, cancellation, the pipeline, the CLI and the agent then work without more code.
5. **Add the evidence.** Give `AnalysisEvidence` in `general_evidence.rs` a variant. Names carry their unit, for example `frequencies_hz`, because reference cases address them.
6. **Add the checks** as pure functions in `crates/isogaze-verify/src/analysis/`, and list their ids in `Capability::own_checks`. A stored report without one of them is invalid. `solver_finished`, `finite_element_mesh` or `finite_volume_mesh`, and `expected_values` are required for every analysis.
7. **Seed mistakes.** Each one must be flagged by the check that is meant for it, or be refused.
