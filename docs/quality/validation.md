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

## Independent VTK comparison

Build the release CLI and run the comparison with Python and VTK 9.7. The
optional second binary runs the project compatibility check against a project
saved and executed by `origin/main`.

```sh
~/.cache/isogaze-ci/vtk/bin/python -B tools/compare_with_vtk.py \
  --isogaze target/release/isogaze --main-isogaze /path/to/origin-main/isogaze
```

The script generates and deletes its fixtures in a temporary directory. It uses
tetrahedra, hexahedra, wedges and pyramids separately, in a mixed mesh, and in an
affine-sheared mixed mesh. The mesh side lengths are `1e-6`, `1` and `1e3`.
It compares slice and contour geometry, thresholds, exterior surfaces, probes,
three clip shapes, gradient, divergence, vorticity, Q-criterion, both field
conversions, integrals, warp, streamlines and a contour chained onto a slice.
Each error is the largest difference between the two programs and, where
an analytic value exists, between either program and that value. The CLI's
`execute --node-vtu <id>` writes the selected committed mesh to standard output so the script can measure it
with VTK. A failed workflow writes diagnostics to standard error in this mode.

For lengths, areas and volumes the reported error is divided by the reference
side length to power one, two or three, respectively. The script compares bounds
of points referenced by cells. Float observations use a normalized tolerance of
`3e-6`, with `2e-5` for streamline coordinates and length. Connectivity, cell
types, field associations, component counts and integer values must agree
exactly for reader round trips. VTI and VTR voxels are compared after the
standard voxel-to-hexahedron corner permutation. The reader cases include
VTU ASCII, inline compressed binary and raw appended binary, VTK legacy ASCII
and big-endian binary, and appended VTI, VTR, VTS and VTP.

`tools/compare_curved_cells.py` holds the cases for cells with curved edges. The main
script runs them, and `--curved-only` runs nothing else. The cells are VTK types 24, 25, 26, 27
and 29, with straight edges and with edges that are bent by a map of known volume, at the same
three sizes. Probes, gradients and volumes must agree with the exact value to `1e-6`. Slices
and clips must be within 0.5% of the exact value. The limits against VTK are wider for three reasons:

- `vtkProbeFilter` stops its search for the local coordinates early, so its values are up to
  `2.7e-3` away from the exact ones.
- VTK cuts a curved cell in fewer pieces than Isogaze. Slices and clips are compared within 1%.
- `vtkGradientFilter` gives no value at the tip of a pyramid and wrong values at a side length of
  `1e-6`. Its gradients are compared at the other nodes and sizes.

The script also checks that each cell type is refused when a middle node turns it inside out.

The flow comparison adds 60 checks at the same shapes and scales. The probes agree
with the analytic field and VTK interpolation at the known local coordinates.
The largest scaled probe error was `8.53e-17`. VTK's inverse search in
`vtkProbeFilter` differed from the analytic field by up to `4.89e-4` in these
fixtures. Both streamline endpoints agreed with the exact path within
`1.32e-8` of the cell size. The complete `--curved-only` run with VTK 9.7.2
passed 433 comparisons.

### Expected numerical differences

- Sphere clipping replaces the curved boundary with faces between edge
  intersections. Isogaze uses the sphere-edge intersection and VTK interpolates
  its implicit function between endpoint values. At spacings
  `1/6`, `1/12` and `1/24`, the absolute volume errors against the sphere
  were `8.412e-3`, `2.045e-3` and `5.187e-4` for Isogaze, and
  `2.506e-2`, `6.484e-3` and `1.629e-3` for VTK. The gap between the
  programs fell from `1.664e-2` to `1.111e-3`.
- For affine data on a pyramid, Isogaze computes the volume mean and VTK
  computes the vertex mean. The respective apex weights are `1/4` and
  `1/5`. The separate exact oracles check each answer and the script requires
  the difference to halve when the mesh spacing halves. For the height
  field the measured gaps were `0.0125`, `0.00625` and `0.003125` at
  spacings `1/2`, `1/4` and `1/8`.
- VTK 9.7.2's box clip returned 555 negatively oriented tetrahedra for the
  unit-size wedge case. VTK's signed integral was `-0.1231200050`.
  Summing the magnitudes of the individual cell volumes gives
  `0.1231200050`, against an analytic box volume of `0.12312` and Isogaze's
  `0.1231200000`. The comparison uses geometric volume for clips and checks
  the integration filter separately.

### Reader and CLI behavior

VTK's legacy writer emits cached array ranges after a prior writer has computed
them. The reader regression uses the emitted `L2_NORM_RANGE` record in binary
input and verifies that points, topology, vector data and integers beyond
`2^53` survive. Legacy platform-width `long` is outside the comparison; the
fixture uses VTK's explicit signed and unsigned 64-bit array types.

The failure checks cover malformed and empty files, missing fields, nonfinite
arguments and coordinates, a deleted source, a removed graph dependency,
existing destinations and a read-only destination directory. A valid empty
contour is represented by a zero-cell dataset and an attempted probe on it
fails. Thresholding a field with NaN or infinity omits and counts those
values. The compatibility check compares the surface, slice, contour,
threshold and probe results for a project created by the baseline CLI.

### Recorded run

VTK 9.7.2 and the release CLI on macOS completed 422 comparisons
with zero mismatches in both runs. They took 42.1 and 51.0 seconds. The extended matrix with outside and
whole-cell clips passed 584 comparisons in 72.2 seconds. The baseline project was produced by a
release build of `origin/main` at `2720546`.

| Filter or reader group | Largest normalized error |
| --- | ---: |
| Slice, contour and contour of slice | `1.53e-14` |
| Surface, threshold and probe | `2.75e-13` |
| Plane and box clipping, inside and outside | `1.81e-7` |
| Whole-cell clipping, all three shapes on both sides | `0` |
| Sphere clip on the four-division meshes | `5.43e-2` |
| Gradient, divergence, vorticity and Q-criterion | `1.21e-14` |
| Point-to-cell and cell-to-point conversion | `1.99e-8` |
| Length, area, volume and normal flow integrals | `2.21e-13` |
| Vector warp | `0` |
| Uniform-velocity streamlines | `1.80e-8` |
| Reader round trips | `8.47e-16` |

Clip comparisons also check the outside region for all three shapes and
whole cells on each side. Whole-cell checks compare the exact parent cell IDs,
cell types, and coordinates against the parents of the VTK fragments with
nonzero volume. The run does not cover nonlinear derivative convergence, solver-specific file
formats or changing topology in time.

The release picture CLI refused positive constant data, zero or negative
data, and a range starting at zero with exit code 2 and no output file.
A positive nonconstant field produced a PNG. A steady particle animation
from a copy of posts-demo produced 11 distinct decoded frames in each of
PNG, GIF, and H.264 MP4 at 640 × 420 and 11 frames per second.

### Export color, framing and the sliced-pipe demo

The MP4 test encodes a frame with the light and dark backgrounds, the
legend panel, and three Viridis colors. It decodes the H.264 frame back
to RGB with FFmpeg and checks that every channel at the center of each
patch differs by at most three levels. The encoder converts to
limited-range BT.709 and includes the BT.709 matrix, primaries, and
transfer tags. Chroma is subsampled at sharp color boundaries for
compatibility with standard H.264 players.

The original orbit used the already-open pipe mesh. VTK and Isogaze
both measured a center slice of that mesh at 0.00051528365964 m².
The full pipe gives 0.000999999992549 m² in both programs, within
8 × 10⁻¹² m² of the 0.001 m² analytic section. The full mesh has
a straight slice boundary at each end. The export CLI also skipped
the built-in slice of a saved project, so the earlier movie showed the
old mesh's jagged open side as supplied. The regression test renders the
same cube with and without a saved project slice and requires different
pictures. The new demonstration uses the full pipe with a diametral
slice and the orbit camera above it.

In the posts demonstration, the decoded background was exactly
`#CECECE` and ten samples across the legend differed from the source
PNG by no more than three levels per RGB channel. Both MP4
demonstrations ran for 150 frames at 30 frames per second. The
1440 × 810 GIF held its 150 frames for exactly five seconds and was
8,301,527 bytes. The ray-traced still was 3840 × 2160 at 24 samples per
pixel. The report checks flat palette colors separately from edges where
H.264 stores shared chroma samples.
