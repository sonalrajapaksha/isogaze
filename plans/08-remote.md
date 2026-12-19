# Phase 08 — Managed remote and live execution

Requires Phase 07. Use [remote contracts](../docs/platform/compute.md) and [threat model](../docs/security/threat-model.md).

1. Implement authenticated SSH/daemon bootstrap, capabilities, scoped worker execution, approved roots, credential lifecycle and job/session quotas.
2. Add remote catalog, demand requests, local geometry or remote image mode, bounded data/control transport and idempotent commit.
3. Implement reconnect/resume, expired-session checkpoint recovery and live-aware watchers. Add operational metrics, upgrade and rollback.
4. Exercise WAN simulation, real worker, authz, revocation, reconnect, cancellation and cross-version behavior.

Exit with B08 and remote security/recovery results, a worker deployment guide and the remote journey verified on a real endpoint. Roll back version changes using documented protocol compatibility and preserved checkpoints.
