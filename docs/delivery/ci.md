# CI and verification

## GitHub Actions today

[CI workflow](../../.github/workflows/ci.yml) runs on pull requests, pushes to `main` and `spec/**`, and manual dispatch. It runs the specification checker and Actionlint, uses a read-only token and a pinned checkout action, cancels superseded runs, and exposes a stable **CI result** check. [Live external tools](#live-external-tools) run when related files change. Rust jobs become active automatically when the root Cargo workspace exists. Expect skipped Rust jobs in the specification-only phase. Portable developer preview artifacts are built by [Developer Preview Artifacts](../../.github/workflows/preview-artifacts.yml) for pull requests to `main` and manual dispatch; see [developer preview packaging](developer-preview.md).

The Rust matrix checks formatting, Clippy, locked tests, and a locked build on macOS ARM64, Windows x86-64 and Ubuntu x86-64. The first workspace PR must commit `Cargo.lock` and an exact `rust-toolchain.toml` containing rustfmt and Clippy components. Use workspace default features as the portable baseline, with additional lanes for specialized features once they exist.

## Live external tools

**These jobs have not run yet.** They have passed Actionlint, and the change detection and result check were tested locally. The first push will be the first run.

The job **Live external tools on Linux x86-64** pulls the pinned OpenFOAM, CalculiX and gmsh images by digest and runs the Docker tests with `ISOGAZE_REQUIRE_TEST_TOOLS=1`, so a missing image fails the job. The digests in the workflow must match the ones in the source. The tests never pull, so a digest that differs also fails.

It runs only when a change touches the core, pipeline, verify, CLI or test support crate, `fixtures`, `.github/workflows`, `Cargo.lock`, the root `Cargo.toml` or `rust-toolchain.toml`, or when the workflow is started by hand. If the changed files cannot be determined, it runs. **CI result** accepts a skipped live job only when no such file changed. A change to only the agent crate does not start it, although some live tests use that crate. Start the workflow by hand for those.

### What runs when

On each push and pull request that starts it, the job runs these tests:

- The connector tests and the median dual tests, including ducts that touch at one node.
- The mesher unit tests that start gmsh.
- One swept pipe, one tetrahedral pipe and three beams compared with theory. One of the beams is held out.
- The `isogaze mesh` command, and one project whose changes rerun only the affected stages.

These live tests **do not run on a push**. They run only in the job **All live tests and held-out cases**, which starts only when the workflow is started by hand:

- The other held-out pipes, ducts, bends and beams.
- The refinement series on tetrahedra, the STEP pipe, and the live flow cases of the accuracy range check.
- The other project runs, including a tetrahedral pipe at the recommended density saved through `isogaze run`, the engineer override and recovery after an interrupted run.
- The live MCP and agent jobs.

The Rust job compiles these tests, but they return early there because it has no solver images. Start the manual run before a release and after a change to a solver input, a mesh rule, the project runner or the agent tools. A push to the same branch cancels a manual run.

### Expected time

The tests for each push took 91 s with two test threads on an Apple M2. A runner that is four times slower would need about 6 minutes. With an assumed 8 minutes for the images and 6 for the build, the job needs about 20 of its 45 minutes. This is an estimate, because no run on the runner has been recorded. Check the time of the first run.

The manual job may take 350 minutes. Its long held-out cases have no estimate for a runner, and each solve stops after 20 minutes.

Both jobs leave out the B09 timing tests and the tests that need VTK. The VTK tests still skip in CI.

These tests may behave differently on native amd64. Some of them run only in the manual job:

| Tests | Reason |
| --- | --- |
| `step_cantilever_meshed_by_gmsh_meets_the_tetrahedral_limits`, `mesh_case_and_version_two_solves_match_cli_and_mcp`, `a_change_reruns_only_the_stages_it_can_affect`, `a_poor_mesh_stops_before_solve_until_an_engineer_accepts_it`, `a_solve_that_fails_verification_prints_its_summary_and_exits_7` | gmsh makes [another cantilever mesh on amd64](../product/phase-07-status.md#gmsh-on-amd64). With the earlier mesher settings it contained a sliver that failed the quality limit. The mesher now optimizes tetrahedra to remove slivers |
| `step_pipe_meshed_by_gmsh_passes_every_check`, `swept_pipe_error_falls_with_refinement`, `a_swept_mesh_runs_from_step_to_report`, `a_flow_change_reuses_the_mesh`, and the gmsh unit tests | The meshes have different counts and quality on amd64. The unit tests passed there under emulation |
| `openfoam_pipe_matches_hagen_poiseuille`, `full_pipe_on_tetrahedra_matches_hagen_poiseuille`, `rotated_pipe_with_custom_region_names_passes_every_check` | The amd64 build of OpenFOAM has no recorded run. Rounding and residuals can differ |
| `a_direct_solve_passes_and_an_under_converged_solve_fails`, `real_solves_pass_at_micronewton_and_kilonewton_loads`, and the other CalculiX tests | CalculiX has run only under emulation. The residuals are at rounding level |
| `a_cancelled_mesh_leaves_no_container_and_no_output`, `cancellation_and_wall_time_stop_the_mesher_and_clean_up`, `a_solve_past_its_wall_time_says_so` | They depend on how quickly the runner starts and stops a container |

Local documentation check:

```sh
python3 tools/check_specs.py
go run github.com/rhysd/actionlint/cmd/actionlint@v1.7.12
git diff --check
```

The checker validates local Markdown links and heading anchors, the release phase index, and coverage of every master requirement and benchmark ID. It checks reference integrity. Scientific correctness and completeness require the evidence below. If available on the GitHub plan, require **CI result** for main merges. Until then, review the result on the PR before merging.

## Growth by implementation stage

| Stage | Merge and release lanes | Evidence |
| --- | --- | --- |
| 01–03 | Fast cases plus portable build; pinned CLI/desktop integration, small fixture corpus, basic parser properties and locked dependency checks once crate manifests exist | Test and numerical report; preview artifacts on supported OS |
| 04–06 | Broaden numerical fixtures and format variants, add deterministic fault injection, export/project migration and isolated adapter verification; run bounded fuzz smoke on PRs and fuller scheduled campaigns | Keyed reports, fixture provenance and corpus changes |
| 07 | Separate candidate builds and signing, installer/update/rollback, SBOM/licenses/dependency findings, scientific goldens, reference GPU/throughput lanes and release evidence | Candidate report and approval; no publish from pull-request jobs |
| 08–09 | Controlled workers and simulated WAN, permissions, reconnect, upgrade and plugin/API conformance | B08, remote security and recovery reports |
| 10–11 | Protected cluster and in-situ runners, rank/driver/ABI matrix, replay and cross-domain validation | B13, end-to-end and release evidence |

Use isolated trusted runners for reference GPUs, cluster devices, private datasets and signing. Keep expensive benchmarks, long-running fuzz, remote and signed package workflows gated by appropriate triggers/credentials. Assign each new test to a requirement and update the evidence link when merging. [GitHub Actions workflow syntax](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax) · [GitHub-hosted runners](https://docs.github.com/en/actions/reference/runners/github-hosted-runners) · [Secure use](https://docs.github.com/en/actions/reference/security/secure-use).
