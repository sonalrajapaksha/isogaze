# Phase 11 — P1 Professional

Requires Phase 10. Use [remote and cluster execution](../docs/platform/compute.md), [extensions](../docs/platform/extensions.md) and the [threat model](../docs/security/threat-model.md).

1. Run solves on customer-controlled machines over authenticated SSH with approved roots, scoped credentials, quotas and reconnect. Review results locally without moving full fields.
2. Add Code_Aster and further connectors through the conformance suite. Add mesh and time-step sensitivity studies (VER-03).
3. Finalize the extension contract for connectors, checks and operators, with isolation, permissions and lifecycle.
4. Add report composition and review packages for design approval, and enterprise audit.
5. Schedule HPC-02 with the bounded partition worker and serial comparison in [ADR 0008](../docs/architecture/decisions/0008-partitioned-execution.md). Exercise B13 on customer-controlled hosts after the local comparison.

Exit with B08 on a real customer-controlled endpoint, published P1 support matrices, and the P0 regression suite passing.

## Backlog

In-situ coupling, domain packs, native GPU solvers and surrogate models stay unscheduled until a customer needs them. Each needs a decision record before it enters a phase. The proposed [ADR 0009](../docs/architecture/decisions/0009-full-engineering-platform.md) would schedule native GPU solvers and surrogate models in Phases 18 and 19.
