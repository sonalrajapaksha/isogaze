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
isogaze proposal resolve project.json p-0001 --keep current --engineer "A. Engineer" --reason "The restored case is right"
```

`resolve` is only for an interrupted approval that Isogaze cannot finish by itself. [Resolve a conflict](#resolve-a-conflict)

`approve`, `reject` and `resolve` need an interactive terminal. They show the change and ask for a code that is taken from the digest of what they show. The workbench uses the same library functions, `ProposalStore::approve` and `ProposalStore::reject`.

An approval is refused in these cases:

- The proposal is already decided.
- The pipeline entry, the project name, the manifest file name, or the path or content of a design input changed after submission. The proposal is stale and stays pending. Reject it, and let the agent submit a new one.
- The stored record differs from the one that the engineer reviewed.
- A record in the proposal store is unreadable.
- A run is active. Approval and `isogaze run` take the same lock.

Approval rewrites a JSON document with sorted keys and two-space indentation. Other values stay the same. A `.geo` file keeps its text except for the changed numbers.

## States and recovery

| State | Meaning |
| --- | --- |
| `pending` | Waits for a decision |
| `approved` | The decision is stored, but writing the design inputs was interrupted |
| `applied` | Every change is in the design inputs |
| `rejected` | Declined, with a reason |
| `abandoned` | Approved, but not applied because an input was edited during the interruption, or because an engineer kept the current files |

Approval works in this order:

1. Write the new content of each file beside it, as `.<file name>.<proposal ID>`. If one cannot be written, the approval is refused and no input changes.
2. Store the `approved` state with the old and new content of each file. If this reports an error, Isogaze reads the record again. An approval that was stored is reported as interrupted, not as refused.
3. Rename each new file over its target.
4. Store the final state, then add the journal entry. After a crash between the two, recovery adds the missing entry. It first checks that the last 4 MB of the journal do not hold it yet. If more than 4 MB were written after an entry, or the journal was moved away, the entry can appear a second time.

After a crash, the next `isogaze run`, `isogaze project recover`, relink, approval or rejection finishes the work before it uses the design. `isogaze accept-mesh` does the same. `isogaze project safe-open` only shows it. A decision that finishes the work of another proposal says so in its warnings. A decision is refused while another process writes the project, for example during a run. A file whose staged copy is gone counts as replaced. A relink that finished an approval says so under `warnings`, or in the error message if the relink itself is refused.

| Found after the crash | Result |
| --- | --- |
| No file was edited | The remaining files are replaced. `applied` |
| A file was edited after it was replaced, and its content is not the earlier one | The edit stays and the remaining files are replaced. `applied` |
| A file was edited before it was replaced | The replaced files get their old content back and the edit stays. `abandoned` |
| A file holds the earlier content, but its staged copy is gone, and no other file was edited before it was replaced | Conflict. You put the earlier content back, or the staged copy was deleted |
| One file was edited before it was replaced, and another one after | Conflict |

Isogaze compares each file again directly before it replaces it. An edit from another program between that comparison and the replacement is lost. The time between them is very short, but no file system call closes it.

A new proposal is refused until the approval is finished. Do not delete the staged files. Without them, Isogaze cannot tell whether a file was replaced, so most interrupted approvals become a conflict.

### Resolve a conflict

In a conflict, Isogaze overwrites no input. Runs, decisions and recovery stop with exit 6 until you choose. Every version is in a file beside the input:

| Name | Content |
| --- | --- |
| `case.json.p-0001.before` | Before the approval |
| `case.json.p-0001.approved` | As approved |
| `case.json.p-0001.edited` | Your edit, if the current content is neither of the two |

Another edit gets a new name, such as `case.json.p-0001-2.edited`. An input over 16 MiB is not copied while it stays in place. Isogaze never deletes these files.

Continue with one of these commands. Each shows the state of every input and asks for a code.

- `--keep current` changes no input and closes the proposal as `abandoned`.
- `--keep approved` stores the versions, writes the approved content to every input and closes the proposal as `applied`.

The choice `--keep approved` is stored with the content that you reviewed before the first file is written. If the command is interrupted, `isogaze project recover` or the next run finishes that choice. If an input was changed to new content meanwhile, nothing is overwritten and you choose again. An input that was only put back to the content you reviewed is replaced again, and its earlier content stays in the `.before` file.

If an input changes while you decide, the command refuses and you review the conflict again. You can also undo your edits by hand and run `isogaze project recover`.

### An unreadable record

If a record cannot be read, Isogaze cannot know whether an approval was interrupted. Runs, submissions, decisions and recovery stop and name the file. Restore it from a backup. Without a backup, compare the design inputs with their earlier versions, then move the record to another folder. `isogaze proposal list` and `isogaze project safe-open` still work. Files whose name starts with a dot are ignored.

Proposals are stored in `<project filename>.proposals/`, one file each, and not in the manifest. The workbench and the tools save the manifest from memory, and such a save could bring back an older proposal state.

## Journal

Submissions, decisions and refusals go to the [agent journal](interface.md#local-project-configuration). Engineer entries have `actor`, `proposal_id` and `recorded_at`. Isogaze writes a `received` entry before a decision, and makes no decision if that fails. A second entry holds the outcome. The proposal record is authoritative if a crash separates the two. The next run or decision then adds the missing entry, so an outcome can appear twice but is never lost.

## What approval protects against

An agent that acts only through MCP cannot approve a proposal or write a design input:

- No tool approves, rejects, recovers or resolves a proposal, and naming such a tool in the scope does not create one.
- Tools refuse a destination that is a design input, holds one, is inside the proposal or stage store, or has a name that extends the project file name, such as `project.json.journal.jsonl`. This also covers an input that does not exist yet, links and names that differ only in letter case or Unicode form.
- The rationale, the client name and the text in design files are data. They are shown to the engineer and never followed.

Approval does not protect against an agent that also has a shell, or another file-editing tool, under the engineer's account. Such an agent can edit the case file directly, open a terminal and approve its own proposal, or change the proposal records and the journal. Isogaze cannot tell it from the engineer. The names of the client and the engineer are statements, not proof of identity. Run such an agent under another account that cannot write to the project directory.
