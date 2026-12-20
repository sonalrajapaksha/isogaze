# Packaging, releases and operations

[Master §§12–15](../archive/paraview-alternative-master-spec.md) · REL-01 through REL-03, OPS-01

P0 ships supported native packages on Apple Silicon macOS, Linux x86-64 and Windows x86-64. Declare tested OS versions, architectures, device/driver matrix, unsupported modes, minimum resources and performance evidence. Test offline install, first run, upgrade, rollback, failure recovery, clean uninstall and compatibility with prior project versions. Sign installers and update manifests using protected release credentials and required OS notarization. Preserve a verified prior version and a safe update rollback path. Release candidates retain matching symbols, build provenance, SBOM, dependency/license notices and relevant numerical and performance reports.

Publishing follows preview → pilot/beta → candidate → general availability. A candidate report maps requirements to independent evidence, summarizes uncovered variants and identifies migration/rollback steps. Critical numerical, security, data-loss or recovery defects block a release. Any supported-scope change requires an explicit decision and updates to published support and benchmark gates. Demonstrate project durability before handling field deployments.

P1 operations cover worker provisioning, negotiated versions, health/heartbeats, resource reservations, job accounting, storage cleanup, credentials and authorization, controlled rollout and tested rollback. Verify remote partitions, disconnection, expired session and checkpoint recovery. P2 adds cluster/in-situ deployment limits, scheduler/ABI compatibility and on-call diagnostics for distributed failures.

Support a stop-rollout procedure, artifact withdrawal where necessary, mitigation/recovery guidance, fix-forward or version rollback, and incident review. Document how to recover installed clients and user work independently.
