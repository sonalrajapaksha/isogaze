# Phase 09 — Pilot and P0 Workstation 1.0

Requires Phase 08. Use [discovery](../docs/product/discovery.md), [release engineering](../docs/delivery/release.md), [support docs](../docs/support/docs-and-support.md) and [benchmark gates](../docs/quality/benchmarks.md).

Entry gate: the Phase 01 pilot discovery deferred earlier, release-grade repeat runs of Phase 04 benchmarks on reference configurations, and native Linux and Windows validation.

1. Run a pilot with 5–10 engineers in IP-sensitive teams on their own problems and hardware. Record whether they complete the loop, trust the verification report and accept local execution. Revisit ADR 0002 with the results.
2. Exercise B00–B07, B09–B12 and B14–B17 on declared configurations. Publish solver, mesher, format and check support matrices.
3. Complete signed native packages for macOS, Linux and Windows, offline install, update and rollback, SBOM and license inventory, fault injection and an 8-hour soak.
4. Publish getting started, worked CFD and FEA loops, the verification method, the agent setup guide and known issues. Release to general availability.

Exit with signed tested packages and approved P0 evidence. Stop distribution if a critical numerical, verification, security or durability issue appears; roll back to a verified prior build and preserve user files.
