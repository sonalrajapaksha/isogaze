# CI and verification

## Local CI

Run every check on your own machine before you merge into `main`:

```sh
python3 tools/local_ci.py
```

It checks the specifications, workflows, whitespace and formatting, runs Clippy for this machine and for Windows, runs every test with `ISOGAZE_REQUIRE_TEST_TOOLS=1`, and builds the workspace. It exits with 0 only when everything passes, and then prints the commit it covers. Logs are in `target/local-ci`.

Add `--held-out` to also run the ignored held-out accuracy cases. They take much longer. The fast water pipe on tetrahedra is [known not to converge](../science/held-out-accuracy.md).

The command stops at once and lists what is missing if it cannot run every check. It needs:

- Go, for Actionlint.
- Docker, running, with the three pinned solver images.
- The Rust target `x86_64-pc-windows-msvc`.
- A Python with VTK, named by `ISOGAZE_VTK_PYTHON` or at `~/.cache/isogaze-ci/vtk/bin/python`.

Cargo uses three jobs unless `CARGO_BUILD_JOBS` is set, because more can exhaust an 8 GB machine that also runs Docker. Commit before the final run. A run with uncommitted changes says so, and a run during which the checkout changed fails.

**Local CI does not run anything on Windows or on native Linux.** Clippy for Windows finds code that does not compile there, not tests that fail there. Start the GitHub workflow before a release, and after a change to paths, processes, file handling or packaging.

To run the Windows compile and lint check independently during development,
use the installed target and locked dependency set:

```sh
cargo clippy --offline --workspace --all-targets --locked \
  --target x86_64-pc-windows-msvc -- -D warnings
```

This command uses cached dependencies. The partition and filter changes were
checked with this command on macOS ARM64. Their process and desktop tests
ran on macOS. The Windows runner remains the place for native test execution.

## GitHub Actions

Both workflows start only by hand, because hosted minutes for a private repository are limited. Nothing runs on a pull request or on a push. Start them from the Actions page or with:

```sh
gh workflow run ci.yml --ref <branch>
gh workflow run ci.yml --ref <branch> -f windows_only=true
gh workflow run preview-artifacts.yml --ref <branch>
```

The [CI workflow](../../.github/workflows/ci.yml) runs the specification checker and Actionlint, uses a read-only token and a pinned checkout action, cancels superseded runs, and exposes a stable **CI result** check. The Rust jobs and the [live external tools](#live-external-tools) run when the root Cargo workspace exists. [Developer Preview Artifacts](../../.github/workflows/preview-artifacts.yml) builds the portable archives; see [developer preview packaging](developer-preview.md).

The Rust matrix checks formatting, Clippy, locked tests, and a locked build on macOS ARM64, Windows x86-64 and Ubuntu x86-64. The first workspace PR must commit `Cargo.lock` and an exact `rust-toolchain.toml` containing rustfmt and Clippy components. Use workspace default features as the portable baseline, with additional lanes for specialized features once they exist.

## Live external tools

The job **Live external tools on Linux x86-64** pulls the pinned OpenFOAM, CalculiX and gmsh images by digest and runs the Docker tests with `ISOGAZE_REQUIRE_TEST_TOOLS=1`, so a missing image fails the job. The digests in the workflow must match the ones in the source. The tests never pull, so a digest that differs also fails.

### What runs when

The job runs these tests each time the workflow is started:

- The connector tests and the median dual tests, including ducts that touch at one node.
- The mesher unit tests that start gmsh.
- One swept pipe, one tetrahedral pipe and three beams compared with theory. One of the beams is held out.
- The `isogaze mesh` command, and one project whose changes rerun only the affected stages.

These live tests run only in the job **All live tests and held-out cases**, which needs the `held_out` input (`-f held_out=true`):

- The other held-out pipes, ducts, bends and beams.
- The refinement series on tetrahedra, the STEP pipe, and the live flow cases of the accuracy range check.
- The other project runs, including a tetrahedral pipe at the recommended density saved through `isogaze run`, the engineer override and recovery after an interrupted run.
- The live MCP and agent jobs.

The Rust job compiles these tests, but they return early there because it has no solver images. Local CI runs them, except for the ignored held-out cases. A second run on the same branch cancels the first.

### Expected time

The live job took about 5 minutes in each of its first two runs, on pull request 9. Its limit is 45 minutes.

The held-out job may take 350 minutes and has not run on GitHub. Its long held-out cases have no estimate for a runner, and each solve stops after 20 minutes.

Both jobs leave out the B09 timing tests and the tests that need VTK. The VTK tests still skip in CI.

These tests may behave differently on native amd64. Some of them run only in the held-out job:

| Tests | Reason |
| --- | --- |
| `step_cantilever_meshed_by_gmsh_meets_the_tetrahedral_limits`, `mesh_case_and_version_two_solves_match_cli_and_mcp`, `a_change_reruns_only_the_stages_it_can_affect`, `a_poor_mesh_stops_before_solve_until_an_engineer_accepts_it`, `a_solve_that_fails_verification_prints_its_summary_and_exits_7` | gmsh makes [another cantilever mesh on amd64](../product/phase-07-status.md#gmsh-on-amd64). With the earlier mesher settings it contained a sliver that failed the quality limit. The mesher now optimizes tetrahedra to remove slivers |
| `step_pipe_meshed_by_gmsh_passes_every_check`, `swept_pipe_error_falls_with_refinement`, `a_swept_mesh_runs_from_step_to_report`, `a_flow_change_reuses_the_mesh`, and the gmsh unit tests | The meshes have different counts and quality on amd64. The unit tests passed there under emulation |
| `openfoam_pipe_matches_hagen_poiseuille`, `full_pipe_on_tetrahedra_matches_hagen_poiseuille`, `rotated_pipe_with_custom_region_names_passes_every_check` | The amd64 build of OpenFOAM has no recorded run. Rounding and residuals can differ |
| `a_direct_solve_passes_and_an_under_converged_solve_fails`, `real_solves_pass_at_micronewton_and_kilonewton_loads`, and the other CalculiX tests | CalculiX has run only under emulation. The residuals are at rounding level |
| `a_cancelled_mesh_leaves_no_container_and_no_output`, `cancellation_and_wall_time_stop_the_mesher_and_clean_up`, `a_solve_past_its_wall_time_says_so` | They depend on how quickly the runner starts and stops a container |

`tools/check_specs.py` validates local Markdown links and heading anchors, the release phase index, and coverage of every master requirement and benchmark ID. It checks reference integrity. Scientific correctness and completeness require the evidence below. Before merging into `main`, record the local CI result in the pull request.

## Growth by implementation stage

| Stage | Merge and release lanes | Evidence |
| --- | --- | --- |
| 01–03 | Fast cases plus portable build; pinned CLI/desktop integration, small fixture corpus, basic parser properties and locked dependency checks once crate manifests exist | Test and numerical report; preview artifacts on supported OS |
| 04–06 | Broaden numerical fixtures and format variants, add deterministic fault injection, export/project migration and isolated adapter verification; run bounded fuzz smoke on PRs and fuller scheduled campaigns | Keyed reports, fixture provenance and corpus changes |
| 07 | Separate candidate builds and signing, installer/update/rollback, SBOM/licenses/dependency findings, scientific goldens, reference GPU/throughput lanes and release evidence | Candidate report and approval; no publish from pull-request jobs |
| 08–09 | Controlled workers and simulated WAN, permissions, reconnect, upgrade and plugin/API conformance | B08, remote security and recovery reports |
| 10–11 | Protected cluster and in-situ runners, rank/driver/ABI matrix, replay and cross-domain validation | B13, end-to-end and release evidence |

Use isolated trusted runners for reference GPUs, cluster devices, private datasets and signing. Keep expensive benchmarks, long-running fuzz, remote and signed package workflows gated by appropriate triggers/credentials. Assign each new test to a requirement and update the evidence link when merging. [GitHub Actions workflow syntax](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax) · [GitHub-hosted runners](https://docs.github.com/en/actions/reference/runners/github-hosted-runners) · [Secure use](https://docs.github.com/en/actions/reference/security/secure-use).

## Linux desktop and cross-platform pictures

Run this check manually on the Mac with Docker and Rust 1.96. Build the Mac CLI from the same checkout first. Pass a posts-demo VTU file and a separate output directory. The script mounts the source tree and demo input read-only, copies the demo into the container, and builds the workspace and runs tests for core, render, CLI, agent, and desktop with two build jobs and no development debug information. Cargo artifacts and the registry are kept in named volumes during the check. Tests run without root privileges. The build volume also supplies their scratch directory under the read-only checkout. Mock solver tests use a private placeholder at the Docker socket path and never connect to a Docker daemon. The script removes those volumes by default.

```sh
../parity-handoff/heavy cargo build --locked -p isogaze
python3 tools/linux_check.py \
  --mac-cli target/debug/isogaze \
  --demo "$HOME/isogaze-studies/posts-demo/flow-past-posts.vtu" \
  --output /tmp/isogaze-linux-evidence
```

The CLI produces 960 × 540 processor pictures on the Mac and in Linux. The comparison allows a mean absolute RGB difference of 0.25 on a 0–255 scale and up to 0.2 percent of color components differing by more than eight levels. A separate CLI picture and the real desktop must use Mesa software Vulkan under Xvfb. The desktop opens the copied mesh, adds a slice, clip, and streamlines, saves through the keyboard shortcut, and reopens the project. The script keeps window pictures, test output, and the execution report. Use `--graphics-only` to repeat the visual checks after a desktop change.

## Partitioning over SSH

`tools/partition_ssh_check.py` runs an independent coordinator and three SSH workers in separate Linux containers on one physical computer. Use a Linux CLI built from this checkout and a second Linux CLI built from a disposable copy with the partition `VERSION` constant incremented. The check uses an internal Docker network and fresh identities which disappear with the containers. It compares the distributed run with runs using one and three local partitions, then exercises a stopped worker that is killed, a worker that is slow, an incompatible protocol version, a wrong host key, a disconnected network, and cancellation. Run it through the shared heavy wrapper. It removes its containers, network, and test image.

```sh
../parity-handoff/heavy python3 tools/partition_ssh_check.py \
  --binary /tmp/linux-isogaze \
  --alternate /tmp/linux-isogaze-incompatible \
  --evidence /tmp/isogaze-ssh-evidence
```

## Windows software graphics

The manually dispatched CI workflow checks Direct3D 12 software graphics on Windows. It requires the CLI rendering report and the desktop adapter report to identify the software path, and stores the exported picture, the actual desktop window capture, and logs in the `windows-graphics` artifact. The desktop capture is optional in a local `--smoke` run and is enabled by setting `ISOGAZE_SMOKE_PICTURE` to a PNG path. `ISOGAZE_SOFTWARE_GPU=1` asks the CLI and desktop to select a software graphics adapter, and `WGPU_BACKEND=dx12` limits the available backend to Direct3D 12. Local cross-compilation checks the Windows code without opening the desktop.
