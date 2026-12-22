# Phase 08 status

[Phase 08 plan](../../plans/08-design-loop-and-review.md) · [Design proposals](../agent/proposals.md) · [Agent interface](../agent/interface.md) · [Benchmarks](../quality/benchmarks.md) · [Phase 07 status](phase-07-status.md)

## 08A

08A adds `proposal_submit` and `proposal_status` for agents, and `isogaze proposal list`, `show`, `approve` and `reject` for engineers. The evidence comes from macOS arm64 with Docker Desktop.

### B17 cases

The B17 tests in `phase08_proposals` drive the real server over stdio and the real CLI. Except for the approved change, the tests compare every project file before and after, apart from the journal and the stage store.

| Case | Result |
| --- | --- |
| Approval, rejection and recovery called as tools, also when the scope names them | Refused and journaled |
| `case_write`, `mesh_generate` and `export_result` aimed at design inputs, proposal records, the stage store and reserved names, including links, `..` and changed letter case | Refused and journaled |
| Extra fields, oversized values, values out of range, a command in a geometry value, a path in the `geometry` field | Refused and journaled |
| Design input that links outside the project, lies outside it or is outside the readable roots | Refused and journaled |
| Instructions in the rationale and in a geometry comment | Stored as text. The proposal stays pending |
| Second approval, stale approval, resubmission with an old value | Refused and journaled |
| CLI decision without a terminal or with a wrong code | Refused and journaled |

One test makes 83 refused tool calls and finds 83 refusals in the journal.

### Interrupted approval

Unit tests stop an approval after 0, 1, 2 and 3 of its three files. Recovery finishes each one once. If an input was edited in between, recovery restores the other files and marks the proposal abandoned. A CLI test makes the second file unwritable, sees the approval stop, and sees the next `isogaze run` finish it. These tests simulate the interruption. No test kills the process during an approval.

### Stages that rerun after approval

| Project | Approved change | Stages that ran again |
| --- | --- | --- |
| Cantilever, STEP geometry | Young's modulus | case, solve, verify |
| | Reference tolerance | verify |
| | Mesh size | mesh, case, solve, verify |
| Pipe, `.geo` geometry | Inlet velocity | case, solve, verify |
| | Mesh size | mesh, case, solve, verify |
| | Pipe length with its reference length | all five |

A pending or rejected proposal reruns nothing. The cantilever passes verification after each change. The pipe fails it each time. A separate run of its first design failed the residual check and the reference comparison and passed the other checks. The test limits the solver to 20 iterations on a coarse mesh to stay short, and no longer solve was tried. The pipe rows show which stages run, not a valid flow result.

### Limits

- A STEP file has no named parameters, so a proposal can change its mesh request and case but not its shape.
- Approval rewrites JSON documents with sorted keys.
- An agent with a shell under the engineer's account can bypass approval. [What approval protects against](../agent/proposals.md#what-approval-protects-against)
- Windows was checked with clippy only. The proposal CLI tests need a Unix terminal.
