# Phase 08 — Agent design loop and engineer review

Requires Phase 07. Use the [agent interface](../docs/agent/interface.md), [workspace design](../docs/design/workspace.md), [analysis views](../docs/visualization/analysis.md) and [persistence](../docs/projects/persistence.md).

1. Add proposals: an agent submits a typed change to parameters, case or mesh settings with its rationale. `proposal_submit` and `proposal_status` tools. Approval and rejection are journaled.
2. Add workbench panels for pipeline status, agent activity, verification reports and proposal review, with side-by-side comparison of design iterations.
3. Complete project durability for pipeline projects: journal, autosave, relink, safe-open and recovery after a crash during a solve.
4. Run an agent-driven parametric study on each P0 template with engineer approval at each step, then reproduce it from the CLI on a second machine.

Exit with a complete design loop driven by an external MCP agent, reviewed in the workbench, B11 recovery for solver crash and agent disconnect, and B14 reproduction of the approved run.

[Phase 08 status](../docs/product/phase-08-status.md)
