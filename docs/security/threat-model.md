# Threat model and data governance

[Master §12](../../ParaView-Alternative-Master-Spec.md) · SEC-01, SEC-02, REL-01, OPS-01

Protect simulation inputs, project integrity, credentials, analytical correctness and app availability. Treat imported files, archive contents, links, collections, metadata, plugins, worker messages and assistant inputs as untrusted at their boundaries.

| Boundary | Defensive requirements | Verification |
| --- | --- | --- |
| Local ingest and project open | Bound decode, sizes, recursion and allocation. Check path containment, integer conversions and references. Disable unsafe external document resolution and script execution. Isolate vetted native parsers. | Rejected malformed and oversized fixtures, property tests and reader fuzzing; safe-open and crash containment. |
| Files, output and caches | Read-only source access by default. Authorize writable destinations, bind caches to validated source/version/method, protect credentials with OS keychain, ensure atomic committed outputs. | Supply stale cache and changed inputs, interrupt export and exercises for cross-project data boundaries. |
| Telemetry and support | Offline core analysis. Telemetry opt-in, exclude raw datasets, prompts, paths and secrets by default. Use rotating logs and reviewed support exports. | Verify no connection needed for offline workflow and inspect retained/exported data. |
| Worker and protocol | Use established authenticated transport, SSH host verification and scoped identities. Authorize project/session/action, approve roots, verify data integrity and audit remote events. | Reject invalid identities, authorization failures, expiry and revoked access. Run upgrade, fault and version compatibility tests. |
| Extensions and AI | Trust manifests, sandbox isolation, explicit permissions and quotas. Validate graph changes and authority independently of plugin/model output. | Unapproved actions fail safely. Show approved scopes and prove core workflows work with all optional services disabled. |
| Build and distribution | Pin dependencies, inventory licenses, scan and generate SBOM, isolate signing, review unsafe/FFI, protect installer/update integrity. | Reproducible provenance, signed candidate verification and rollback exercise for each supported OS. |

Define data retention, enterprise audit access and privacy obligations before exposing hosted capabilities. Review distributor rights on optional adapters and fixture permissions before publication. Document incident reporting and readiness gates in [release engineering](../delivery/release.md).
