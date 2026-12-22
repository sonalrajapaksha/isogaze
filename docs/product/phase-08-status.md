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

Unit tests stop an approval after 0, 1, 2 and 3 of its three files. Recovery finishes each one once. They also edit each file before and after it was replaced, and check every row of the [recovery table](../agent/proposals.md#states-and-recovery). A CLI test makes one file unwritable. The approval is refused, no file changes, and the proposal stays pending.

Six tests start the real `isogaze proposal approve` in a pseudo-terminal and kill it with SIGKILL. The test watches the project files to choose the moment, so the program has no test switch.

| Killed | Next command | Result |
| --- | --- | --- |
| Intent stored, no file replaced | `isogaze run` | Applied |
| | Decision on another proposal | Applied |
| One or two of three files replaced | `isogaze run` | Applied |
| | Decision on another proposal | Applied |
| | `isogaze run` after an edit to a file that was not yet replaced | Abandoned. The replaced files have their old content |
| All three files replaced, final state not stored | `isogaze run` after an edit to one of them | Applied. The edit stays |

Afterwards both proposals are readable, the journal holds one outcome, a replayed approval is refused, and a new decision can take the lock. SIGKILL stops the process, not the machine, so a power failure is not covered.

### Independent review

A review of `4df38db` led to these changes.

| Finding | Change |
| --- | --- |
| A crash after the last file was replaced, followed by an edit, reverted part of an applied change | Staged files show which files were replaced. A missing journal entry is added later |
| A submission could read a half-written design, and parallel submissions could pass the limit of 64 | Submissions and decisions share a lock in the proposal store. It is not the stage store lock, so an agent can still submit during a run |
| Recovery read a replaced input of any size, and listing had no memory budget | Recovery compares the size first. The tools reserve memory for the stored records |
| Text direction characters could be stored, and the CLI prompt printed them inside text values | Refused in rationales, values, engineer names and reasons. Removed from client names |
| Staged files could be on another file system than the input | They are now beside the input |
| Long journal entries from two processes had no lock | Each append and each read takes a file lock |
| A space after a minus sign in a `.geo` file hid every parameter | Accepted |

The approval does not take the 08C project lock yet. That is part of the merge.

### Stages that rerun after approval

| Project | Approved change | Stages that ran again |
| --- | --- | --- |
| Cantilever, STEP geometry | Young's modulus | case, solve, verify |
| | Reference tolerance | verify |
| | Mesh size | mesh, case, solve, verify |
| Pipe, `.geo` geometry | Inlet velocity | case, solve, verify |
| | Mesh size | mesh, case, solve, verify |
| | Pipe length with its reference length | all five |

A pending or rejected proposal reruns nothing. The cantilever passes verification after each change. The pipe fails it each time, because this test uses 20 iterations and a coarse mesh to stay short. The pipe rows show which stages run, not a valid flow result. The [design study](../agent/design-study.md) uses a converged pipe.

### Limits

- A STEP file has no named parameters, so a proposal can change its mesh request and case but not its shape.
- Approval rewrites JSON documents with sorted keys.
- An agent with a shell under the engineer's account can bypass approval. [What approval protects against](../agent/proposals.md#what-approval-protects-against)
- Windows was checked with clippy only. The proposal CLI tests need a Unix terminal.

## 08D

Prepared, not complete. [Design study](../agent/design-study.md)

- Both studies have a starting design, three planned changes, an external MCP agent and a comparison tool with a tolerance that was committed first.
- `phase08_study` drives both studies with the real agent and real solvers. Its decisions are test decisions through the library, and do not count as engineer approvals.
- On the same machine, a copy of each approved design gives identical arrays.

Open: an engineer must approve each step, and a second machine must reproduce the approved runs under B14.
