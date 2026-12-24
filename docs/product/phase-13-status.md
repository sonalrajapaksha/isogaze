# Phase 13 status

[Phase 13 plan](../../plans/13-geometry-and-meshing.md) · [Geometry corpus](../quality/geometry-corpus.md) · [Evidence map](../quality/traceability.md)

## B29 visible geometry

**The 95% target is not met.** At the original 30-second deadline, the release at `56496111` accepted 64 of 137 parts and 15 of 37 assemblies. That is 79 of 174 visible cases (45.40%). The runner SHA-256 is `ee53cf6d0d40bf558063e61fd6b5c69deb5eb08ba36f0798a99559fb011b2f3f`.

Compared with the same files at `0d282bc6`, parts rose from 61 to 64 with four gains and one loss. Assemblies rose from seven to 15 with eight gains and no loss. The one loss, `vis-part-085-292ccb61.step`, measured a minimum scaled Jacobian of 0.04208 against 0.05.

The [release measurements](../quality/geometry-release.md) record 33 mesh quality failures, 30 timeouts, 18 generation errors, nine import refusals, four sizing errors and one volume deviation. The [paired trials](../quality/geometry-guard-c.md) use a diagnostic deadline. They have no effect on the release result.

## Reserved B29 measurement

Pending the coordinator's independent result.
