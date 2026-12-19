# Phase 01 local evidence

[Phase plan](../../plans/01-discovery.md) · [Discovery criteria](discovery.md) · [Benchmark gates](../quality/benchmarks.md)

## Local development machine

| Item | Observed |
| --- | --- |
| Hardware | Mac14,2, Apple M2, 8 physical cores, 8 GiB unified memory |
| OS | macOS 26.2 build 25C56, ARM64 |
| Local tools | Rust 1.96.0, Python 3.13.14 |
| Reference status | Development machine. The master specifies 16 GB unified memory for reference workstation A. Local timings can establish that a workflow runs and guide investigation. Qualifying measurements still require the reference configuration. |

## Work in progress

| Work item | Initial evidence required |
| --- | --- |
| ParaView baseline and fixtures | [Recorded ParaView 6.2.1 headless baseline](phase-01-paraview.md) with synthetic multiblock, OpenFOAM and temporal workloads. A [matched synthetic selective-read comparison](phase-01-closeout.md) now compares checked outputs against a narrow Rust spike. Interactive Qt feedback, a representative pilot workflow and reference hardware remain open. |
| Parse/render prototype | [Verified local CPU spike](phase-01-prototype.md). Two clean-archive runs reproduced identical output files and exercised catalog paging, lease refusal, cancellation and stale-revision handling. A [native macOS proof](phase-01-desktop.md) reproduced Metal presentation, docking, internal focus and missing accessibility labels. The [engineering follow-up](phase-01-closeout.md) fixed both labels, verified OS key events on macOS, and exercised compatibility-worker parity and fault containment. Desktop selection and GPU mesh rendering remain open. Native Linux and Windows checks are deferred while those systems are unavailable. |
| Pilot recruitment and permission | The [pilot session protocol](phase-01-pilot.md) is ready locally. The user deferred recruitment and interviews. Dataset permissions remain pending. |
| Architecture decision | Compare platform and backend evidence against [ADR 0001](../architecture/decisions/0001-rust-core-and-isolated-adapters.md). Keep it proposed until the evidence supports acceptance. |

For each pilot interview, capture one recent workflow from input to exact output, the native reader/producer version, representative data scale, what slowed or failed, the workaround, acceptable wait, switching constraints, and willingness to evaluate. Record limitations of the sample. Record the technical issue separately from permissions to use data or quote the participant.

The phase remains open until the exit criteria are demonstrated. Local prototype results carry their actual measurement scope.
