# Phase 07 — P0 Workstation 1.0

Requires Phases 05–06. Use [release engineering](../docs/delivery/release.md), [support docs](../docs/support/docs-and-support.md) and [benchmark gates](../docs/quality/benchmarks.md).

1. Close each P0 acceptance item, verify operator/format support and all open migration, accessibility and visual workflow cases. Complete usage and troubleshooting documentation.
2. Exercise B00–B07, B09–B12 and B14 on declared configurations. Reproduce both benchmark win candidates with comparable methods; document every release-scope decision.
3. Complete offline install and update/rollback, signing/notarization, symbols, SBOM/license inventory, dependency and security verification, safe-mode/fault injection and 8-hour soak.
4. Conduct a pilot/beta and usability gate, review scientific fidelity and field triage, publish the release candidate with a support matrix and known issues, then approve and release the verified artifacts to general availability. Confirm the public update path and rollback controls.

Exit with signed tested native packages and approved P0 evidence. Roll back or stop distribution if a critical numerical, security or durability issue appears; use a verified prior build and preserve user files.
