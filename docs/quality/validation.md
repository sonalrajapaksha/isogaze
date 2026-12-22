# Scientific validation and fixture plan

[Master §§5, 12–13](../archive/paraview-alternative-master-spec.md) · SCI-02, REL-03

Each fixture record supplies ID, generator or origin and rights, version/seed, checksum, geometry/grids, associations, expected numerical or discrete terms, tested methods and quality, and allowed storage and sharing. Keep deterministic small cases in pull-request CI. Generate scale cases or fetch vetted licensed archives by explicit request under known disk and runtime budgets. Publish size/checksum manifests and use protected storage for private pilot data.

| Fixture set | Construction and oracle | Initial phase |
| --- | --- | --- |
| F-CUBE | Unit cube, plane cuts and linear/constant fields. Analytic volume/area, field and gradients. Test orientations and precision. | 02 |
| F-MESH | Synthetic unstructured, structured and polydata, large IDs, degenerate and concave cells. Predeclared supported and rejected forms plus exact connectivity. | 02 |
| F-BLOCKS | 900/30k/160k hierarchies with fixed-total-byte and growing datasets. Verify stable identity, browsing/paging and no excluded decoding. | 03 |
| F-TIME | 100/1,000-step generator, irregular times, missing fields, changing topology and matching-topology variant. Independent weighted and sample statistics plus separate-pass counters. | 05 |
| F-FOAM | Producer-pinned reconstructed case and selected decomposed cases including static/moving mesh, patch and binary/compressed variants. Verify with solver outputs and controlled generated data; scale archive in B04. | 04 |
| F-FEA | VTK and Exodus sets, point/cell data and known deformation/stress. Compare analytic or solver-reference terms and validate exports. | 04 |
| F-RESILIENCE | Controlled resource refusal, incomplete writes, corrupt inputs, disk-full, device/worker loss, stale revisions and moved inputs. Assert isolation and durable recovery. | 04–07 |
| F-COMPAT | Per-variant reader/writer round trips with pinned third-party reader and explicit preservation assertions. | 07 |
| F-REMOTE / F-CLUSTER | WAN simulation plus real worker; partition/halo and distributed reductions with serial truth at multiple rank counts. | 08 / 10 |
| F-IN-SITU / F-DOMAINS | Replay captured frames and independently validated cross-domain datasets, with explicit schemas and rights. | 11 |

Before numerical execution, record output variables, units, associations, atol/rtol or a suitable norm, scale, mask/NaN rules and expected topology/IDs. Compare analytic first where possible. Record exact library versions and use independently implemented formulas or solver/VTK references as appropriate. Keep a review entry for differences in algorithms and measured error. A failed exact comparison cannot be waived merely because two renderings look alike.

Use parser fuzzing, properties for translation/permutation/partition invariance where valid, tolerant GPU image comparisons, and deterministic headless end-to-end tests. Track crashes, data loss, stale commits and false precision as release blockers. Preserve reports and log fixture/software identity, benchmark hardware, failed trials and device limitations.

## Tests that need Docker or VTK

These tests skip when their tool is missing, so a passing run does not prove that they ran. Set `ISOGAZE_REQUIRE_TEST_TOOLS=1` to make each skip a failure:

```sh
ISOGAZE_REQUIRE_TEST_TOOLS=1 ISOGAZE_VTK_PYTHON=/path/to/python cargo test --workspace --locked
```

[Local CI](../delivery/ci.md#local-ci) sets the variable for you. An empty value or `0` leaves the skips in place. The Docker tests need the pinned images on the machine. The VTK tests need `ISOGAZE_VTK_PYTHON` to name a Python with VTK. The three in `phase05_agent` and the catalog test in `phase04_adapter_supervisor` also need filesystem confinement. The [live CI job](../delivery/ci.md#live-external-tools) sets the variable for the Docker tests.

| Test target | Needs | Tests |
| --- | --- | --- |
| `isogaze-pipeline` unit tests | Docker | `a_direct_solve_passes_and_an_under_converged_solve_fails`, `real_solves_pass_at_micronewton_and_kilonewton_loads`, `real_cantilever_result_normalizes_to_verification_inputs`, `ambiguous_or_incomplete_selections_are_refused`, `cancellation_and_wall_time_stop_the_mesher_and_clean_up`, `geo_groups_and_selections_name_the_regions_together`, `step_cantilever_bends_correctly_in_calculix`, `step_pipe_exports_a_poly_mesh_that_check_mesh_accepts`, `swept_step_pipe_exports_prisms_that_check_mesh_accepts`, `step_meshes_meet_the_verification_limits_at_three_sizes`, `a_volume_that_is_not_a_straight_sweep_is_refused` |
| `connectors` | Docker | `calculix_cantilever_matches_euler_bernoulli`, `openfoam_pipe_matches_hagen_poiseuille` |
| `external_mesh` | Docker | All nine |
| `held_out` | Docker | `reference_pipe_agrees_with_theory`, `reference_beam_agrees_with_the_three_dimensional_solution`, and the ignored held-out cases, which run only with `--ignored` |
| `phase07_pipeline` | Docker | `a_change_reruns_only_the_stages_it_can_affect`, `a_flow_change_reuses_the_mesh`, `a_swept_mesh_runs_from_step_to_report`, `a_poor_mesh_stops_before_solve_until_an_engineer_accepts_it`, `a_solve_past_its_wall_time_says_so`, `a_solve_that_fails_verification_prints_its_summary_and_exits_7` |
| `phase07_agent` | Docker | `mesh_case_and_version_two_solves_match_cli_and_mcp`, `a_cancelled_mesh_leaves_no_container_and_no_output`, `a_poor_generated_mesh_comes_with_a_warning_and_is_not_solved` |
| `phase07_mesh` | Docker | `mesh_publishes_an_artifact_and_a_solver_export` |
| `phase05_agent` | Docker | `solver_results_match_cli_and_mcp`, `mcp_cancel_meets_b09_solver_targets` |
| `phase05_agent` | VTK | `scoped_adapters_match_cli`, `scoped_openfoam_reads_report_reader_warnings`, `mcp_cancel_meets_b09_isolated_targets` |
| `phase04_adapter_supervisor` | VTK | `optional_real_vtk_worker_runs_under_supervisor`, `confined_openfoam_catalog_rejects_denied_boundary_read` |
| `phase04_vtk_adapter` | VTK | `optional_vtk_worker_outputs_are_read_by_core` |
| `phase04_formats_cli` | VTK | `cli_adapter_refusals_cover_staging_and_worker_memory`, `cli_normal_access_to_openfoam_vtkhdf_and_exodus_via_adapter` |
| `isogaze-desktop` unit tests | VTK | `desktop_normal_open_supports_openfoam_vtkhdf_and_exodus_via_adapter` |

New tests that need a tool call `isogaze_test_support::skip` with the reason.
