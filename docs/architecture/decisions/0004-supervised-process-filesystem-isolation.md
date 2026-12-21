# ADR 0004. Supervised process filesystem isolation

Accepted for Phase 06 step 1 on 22 December 2026.

## Decision

Check the canonical entry path against the project's readable roots. For OpenFOAM, walk its enclosing case directory before worker discovery. Canonicalize each entry, follow directory links within the readable roots, and visit each resolved directory once. If a path resolves outside the roots, refuse with `PermissionDenied`, name the case entry and its resolved target, and journal the refusal. Give the supervised worker a private staging directory. Let the OS decide whether each file access is inside the granted paths, including accesses through links created during OpenFOAM field and time selection.

`FilesystemConfinement` describes readable source paths, trusted executable and library paths, and one writable staging directory. `supervise_filesystem_process` applies that policy before running the command under the existing process-group, memory and cancellation supervisor. The existing unscoped CLI and desktop entry points keep their standalone adapter policy.

On macOS, use a default-deny `sandbox-exec` profile with network access denied. The profile allows metadata lookup for path traversal and uses the system dyld bootstrap rules when present. Those rules permit access to the OS loader and cryptex paths. On Linux arm64 and x86-64, require Landlock ABI 3 for path access and truncation control. A seccomp filter denies socket creation and io_uring, with native syscall architecture checks. Landlock permits metadata queries outside the readable roots. Read grants include Python's installed runtime and system loader libraries. A supervised Python probe reads installation metadata without loading the site startup configuration or receiving a dataset path. The worker runs with a clean environment and Python isolated mode. The interpreter, its installation, and the worker script are administrator-controlled dependencies. Put VTK in a virtual environment or a system installation accessible from isolated Python. [Linux Landlock documentation](https://docs.kernel.org/userspace-api/landlock.html)

If the platform lacks the selected confinement, MCP returns `PermissionDenied` unless the project sets `approval.allow_unconfined_adapters` and permits process starts. The server journals that approval before invoking the adapter. A failed confined launch ends that request. Windows currently lacks both this filesystem backend and the existing process-tree supervisor, so approval alone cannot run an adapter there.

## Prototype evidence

The prototype copied the Phase 04 OpenFOAM cube into an approved directory. It moved the case's `constant` directory outside the grant, linked it back into the case, and opened `constant/polyMesh/boundary` with a private staging directory as the working directory. The case marker and case directory passed canonical root checks in every run. An open of the case marker was the in-scope control.

| Variant | Host | Observed indirect read | In-scope control |
| --- | --- | --- | --- |
| Canonical case root and private staging only | macOS 26.2 arm64 and Linux 7.0.12 arm64 | 138 bytes read on both hosts | Open succeeded |
| sandbox-exec | macOS 26.2 arm64 | `EPERM`, 0 bytes | Open succeeded |
| Landlock | Linux 7.0.12 arm64, ABI 8 | `EACCES`, 0 bytes | Open succeeded |
| Windows | No Windows host | Filesystem backend unavailable by design | Pending |

The Rust prototype also canonicalized the known boundary reference directly and rejected its resolved path. Canonicalizing known files is useful for refusing entry path symlinks. The case walk checks filesystem entries. The OS still enforces accesses initiated by include directives and protects against changes after preflight. The OpenFOAM catalog fails when boundary metadata or a field header cannot be read. It refuses boundary includes because its catalog parser cannot expand them. Copying a resolved case to staging would also add a full dataset copy. The OS boundary covers file opens while leaving the source in place. B17 repeats the OpenFOAM check through VTK and MCP. It also checks VTKHDF and Exodus entry paths through symlinked parents. [Phase 06 evidence](../../product/phase-06-status.md)

## Limits

Apple deprecates `sandbox-exec`. A host where the profile fails to load refuses the request. The Linux test used the container's local filesystem. A Docker Desktop host bind mount did not permit the worker's Landlock-protected file open, so the Linux run copied sources into the container first. [Apple sandbox behavior and limitations](https://openai.com/index/inside-the-codex-sandbox/)

The grants cover honest readers and constrain their actual filesystem opens. Directory roots also authorize data the owner places under those roots, including hard-linked data. Keep project roots and runtime files under engineer control. Deployment still needs Windows containment and broader OS and filesystem coverage. Solvers must declare their own runtime paths and writable staging when they adopt the supervisor.
