# Design proposals and approval

[Agent interface](interface.md) · [Threat model](../security/threat-model.md) · [Durable projects](../projects/persistence.md) · [Phase 08 plan](../../plans/08-design-loop-and-review.md)

An agent cannot change a design. It submits a proposal, and an engineer approves or rejects it. Approval writes the change to the project's geometry, mesh request and case documents. The next `isogaze run` reruns only the stages that the change affects.

## Submit a proposal

`proposal_status` with `{}` lists the current design parameters and the proposals, newest first. Each parameter shows the name, value and unit that `proposal_submit` expects. Pass `{"proposal_id":"p-0001"}` to read one proposal.

```json
{
  "changes": [
    {
      "document": "case",
      "parameter": "/boundaries/0/mean_velocity_m_s",
      "old": 0.002,
      "new": 0.001
    }
  ],
  "rationale": "A lower inlet velocity keeps the pressure drop below the target."
}
```

| Document | Parameter | Fixed fields |
| --- | --- | --- |
| `geometry` | Name of a number that a `.geo` file assigns exactly once, as in `radius = 0.005;` | A STEP file has no named parameters |
| `mesh` | JSON pointer into the mesh request | `version`, `geometry`, `solver` |
| `case` | JSON pointer into the case document | `version`, `problem` |

A value is a number, a text, or a list of either. `null` stands for an absent field, so an optional setting can be added or removed. One proposal holds 1 to 32 changes. Put changes that depend on each other in one proposal, such as a pipe radius and the radius in its reference formula. Control characters and characters that change the text direction are refused, because they could disguise what you approve. The rationale is limited to 4,000 characters, and a project to 64 pending proposals.

The server checks that each old value is current, applies the change to a private copy, and reads the copy with the same code that `isogaze run` uses. The case must also name the regions of the mesh request. The same checks run again at approval. A proposal can loosen a verification limit, because that limit is part of the case. Review such a change with care.

The scope must allow `proposal_submit` and `proposal_status`, and its readable roots must hold the design inputs. No writable root is needed, because the server writes the proposal record itself.

## Decide a proposal

```sh
isogaze proposal list project.json
isogaze proposal show project.json p-0001
isogaze proposal approve project.json p-0001 --engineer "A. Engineer" --reason "Within the target"
isogaze proposal reject project.json p-0001 --engineer "A. Engineer" --reason "Outside the test range"
```

`approve` and `reject` need an interactive terminal. They show the change and ask for a code that is taken from the digest of the proposal. The workbench uses the same library functions, `ProposalStore::approve` and `ProposalStore::reject`.

An approval is refused in these cases:

- The proposal is already decided.
- The pipeline entry, the project name, the manifest file name, or the path or content of a design input changed after submission. The proposal is stale and stays pending. Reject it, and let the agent submit a new one.
- The stored record differs from the one that the engineer reviewed.
- A run is active. Approval and `isogaze run` take the same lock.

Approval rewrites a JSON document with sorted keys and two-space indentation. Other values stay the same. A `.geo` file keeps its text except for the changed numbers.

## States and recovery

| State | Meaning |
| --- | --- |
| `pending` | Waits for a decision |
| `approved` | The decision is stored, but writing the design inputs was interrupted |
| `applied` | Every change is in the design inputs |
| `rejected` | Declined, with a reason |
| `abandoned` | Approved, but not applied because an input was edited during the interruption |

Approval works in this order:

1. Write the new content of each file beside it, as `.<file name>.<proposal ID>`. If one cannot be written, the approval is refused and nothing changes.
2. Store the `approved` state with the old and new content of each file.
3. Rename each new file over its target.
4. Store the final state, then add the journal entry.

After a crash, the next `isogaze run`, `isogaze project recover`, relink, approval or rejection finishes the work before it does anything else. `isogaze project safe-open` only shows it. A decision is refused while another process writes the project, for example during a run. A file whose staged copy is gone was already replaced, so a later edit to it is an ordinary edit.

| Found after the crash | Result |
| --- | --- |
| No file was edited | The remaining files are replaced. `applied` |
| A file was edited after it was replaced | The edit stays and the remaining files are replaced. `applied` |
| A file was edited before it was replaced | The replaced files get their old content back and the edit stays. `abandoned` |
| Both kinds of edit | Nothing changes, and runs and decisions are refused until you undo the edit that the message names |

A new proposal is refused until the approval is finished. Do not delete the staged files. Without them, Isogaze still finishes an approval, but it takes an edit to a file that was not yet replaced for a later one.

Proposals are stored in `<project filename>.proposals/`, one file each, and not in the manifest. The workbench and the tools save the manifest from memory, and such a save could bring back an older proposal state.

## Journal

Submissions, decisions and refusals go to the [agent journal](interface.md#local-project-configuration). Engineer entries have `actor`, `proposal_id` and `recorded_at`. Isogaze writes a `received` entry before a decision, and makes no decision if that fails. A second entry holds the outcome. The proposal record is authoritative if a crash separates the two. The next run or decision then adds the missing entry, so an outcome can appear twice but is never lost.

## What approval protects against

An agent that acts only through MCP cannot approve a proposal or write a design input:

- No tool approves, rejects or recovers a proposal, and naming such a tool in the scope does not create one.
- Tools refuse a destination that is a design input, holds one, is inside the proposal or stage store, or has a name that extends the project file name, such as `project.json.journal.jsonl`. This also covers an input that does not exist yet, links and names that differ only in letter case.
- The rationale, the client name and the text in design files are data. They are shown to the engineer and never followed.

Approval does not protect against an agent that also has a shell, or another file-editing tool, under the engineer's account. Such an agent can edit the case file directly, open a terminal and approve its own proposal, or change the proposal records and the journal. Isogaze cannot tell it from the engineer. The names of the client and the engineer are statements, not proof of identity. Run such an agent under another account that cannot write to the project directory.
