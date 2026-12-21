# ADR 0005. Solver versions and distribution

Accepted for Phase 06 steps 2 and 3 on 22 December 2026. Covers SOL-01 and CASE-01.

## Decision

Use OpenCFD OpenFOAM 2412 for steady incompressible laminar pipe flow and CalculiX CrunchiX 2.23 for a linear static cantilever. These templates have analytic references for pressure drop, beam deflection and static force balance. Use `blockMesh` and `simpleFoam` for the pipe and a structured C3D8I deck for the beam. The gmsh version and distribution decision belongs to Phase 07.

| Solver | Install reference | Container platform |
| --- | --- | --- |
| OpenFOAM 2412 | `opencfd/openfoam-dev@sha256:2b206bc51fd428996d0ebbe67d751cc8f7e8d86aa431a62e6b409a40a5f38483` | Linux arm64 or amd64, selected to match the host architecture |
| CalculiX 2.23 | `ale10tech/calculix-core@sha256:cb7a2dfb40482a322f6ebc38750a2e03c9487933149c7385de0efdda86eef370` | Linux amd64, emulated on the Apple Silicon prototype |

Install images explicitly with `docker pull` and the references above. Use `--platform linux/amd64` for the CalculiX pull on arm64. The connector checks the local image by digest and disables pulls during solves. The container checks the solver version before computation. Changing a pin requires rerunning the conformance cases and updating the support matrix.

OpenFOAM and CalculiX are distributed separately under their upstream GPL terms. Isogaze launches them as separate processes and exchanges files and logs. It neither links nor bundles their executables. Redistribution under an Isogaze release would need its own source and license compliance review. [OpenFOAM image](https://hub.docker.com/r/opencfd/openfoam-dev/tags) · [CalculiX image build](https://github.com/AlexanderHuels/fem-docker)

## Process boundary

The local Docker daemon and CLI are trusted host dependencies. The CLI uses a local Unix socket and a private Docker config with a clean environment. Agent requests cannot select a socket, image, entrypoint, mount, command or raw solver directive. Docker's control connection requires the Unix socket, so the host CLI is supervised by the same process-group implementation as ADR 0004 without the adapter's socket-denying profile. The daemon applies the filesystem and network boundary to the solver itself. [ADR 0004](0004-supervised-process-filesystem-isolation.md)

The agent authorizes the tool, process starts, the canonical case path and the destination parent before processing the case. Isogaze reads the typed JSON and writes generated solver inputs into a private directory under the authorized output root. The container sees those files through a read-only bind. The user case and project filesystem stay outside the container. The only writable host bind is the private work directory. The container runs with a read-only root, a capped temporary filesystem, network disabled, no Linux capabilities, no new privileges and the caller's UID and GID.

Docker caps memory and swap at 256 MiB each as a combined limit, CPU at one core and PIDs at 64. The supervisor measures the host client and limits it separately. It polls aggregate staging size, sets a 64 MiB per-file hard limit inside the container and rejects outputs above the staging budget. The container times out independently of the Docker client. Cancellation stops or escalates the attached CLI process group, then removes the named container by force and waits for daemon confirmation before reporting a terminal state. The output artifact is published atomically to a new path after read-back and a cancellation check.

## Alternatives and evidence

Docker keeps installed binaries and their dependencies pinned across hosts with a local Linux engine. Native executables remain an option for platforms with process and filesystem containment. A native route would require a trusted executable and runtime path, exact version checks, the ADR 0004 filesystem profile and the same reference and cancellation tests before it enters the support matrix. It would also need coverage for native library dependencies.

The selected pins completed both reference runs in Docker Desktop on macOS arm64. OpenFOAM produced an ASCII VTU with pipe pressure and velocity. CalculiX produced FRD displacements, stresses and forces on the beam nodes. The measured values and cancellation protocol are recorded with the phase evidence. [Phase 06 evidence](../../product/phase-06-status.md)
