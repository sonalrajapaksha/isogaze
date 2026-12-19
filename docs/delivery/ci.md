# CI and verification

## GitHub Actions today

[CI workflow](../../.github/workflows/ci.yml) runs on pull requests, pushes to `main` and `spec/**`, and manual dispatch. It runs the specification checker and Actionlint, uses a read-only token and a pinned checkout action, cancels superseded runs, and exposes a stable **CI result** check. Rust jobs become active automatically when the root Cargo workspace exists. Expect skipped Rust jobs in the specification-only phase. Portable developer preview artifacts are built by [Developer Preview Artifacts](../../.github/workflows/preview-artifacts.yml) for pull requests to `main` and manual dispatch; see [developer preview packaging](developer-preview.md).

The Rust matrix checks formatting, Clippy, locked tests, and a locked build on macOS ARM64, Windows x86-64 and Ubuntu x86-64. The first workspace PR must commit `Cargo.lock` and an exact `rust-toolchain.toml` containing rustfmt and Clippy components. Use workspace default features as the portable baseline, with additional lanes for specialized features once they exist.

Local documentation check:

```sh
python3 tools/check_specs.py
go run github.com/rhysd/actionlint/cmd/actionlint@v1.7.12
git diff --check
```

The checker validates local Markdown links and heading anchors, the release phase index, and coverage of every master requirement, reported complaint and benchmark ID. It checks reference integrity. Scientific correctness and completeness require the evidence below. If available on the GitHub plan, require **CI result** for main merges. Until then, review the result on the PR before merging.

## Growth by implementation stage

| Stage | Merge and release lanes | Evidence |
| --- | --- | --- |
| 01–03 | Fast cases plus portable build; pinned CLI/desktop integration, small fixture corpus, basic parser properties and locked dependency checks once crate manifests exist | Test and numerical report; preview artifacts on supported OS |
| 04–06 | Broaden numerical fixtures and format variants, add deterministic fault injection, export/project migration and isolated adapter verification; run bounded fuzz smoke on PRs and fuller scheduled campaigns | Keyed reports, fixture provenance and corpus changes |
| 07 | Separate candidate builds and signing, installer/update/rollback, SBOM/licenses/dependency findings, scientific goldens, reference GPU/throughput lanes and release evidence | Candidate report and approval; no publish from pull-request jobs |
| 08–09 | Controlled workers and simulated WAN, permissions, reconnect, upgrade and plugin/API conformance | B08, remote security and recovery reports |
| 10–11 | Protected cluster and in-situ runners, rank/driver/ABI matrix, replay and cross-domain validation | B13, end-to-end and release evidence |

Use isolated trusted runners for reference GPUs, cluster devices, private datasets and signing. Keep expensive benchmarks, long-running fuzz, remote and signed package workflows gated by appropriate triggers/credentials. Assign each new test to a requirement and update the evidence link when merging. [GitHub Actions workflow syntax](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax) · [GitHub-hosted runners](https://docs.github.com/en/actions/reference/runners/github-hosted-runners) · [Secure use](https://docs.github.com/en/actions/reference/security/secure-use).
