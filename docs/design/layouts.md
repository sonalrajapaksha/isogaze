# Layout and workflow wireframes

[Workspace and screen specifications](workspace.md) · [Interaction and accessibility](interaction.md)

The diagram describes a proposed default layout for prototyping. Docking allows users to change it and save alternatives. Phase 01 validates the placement, screen-reader semantics and render integration on the supported desktop platforms.

```text
┌──────────────────────────────────────────────────────────────────┐
│ Project name   Open   Add filter   Undo / Redo   Export   Commands│
├────────────────┬──────────────────────────────┬──────────────────┤
│ Data | Pipeline│ View tabs and linked controls│ Inspector        │
│ Search         │                              │ Parameters | Data│
│ Hierarchy / DAG│ 3D canvas or split views      │                  │
│                │          axes       legend    │ Preview / Run    │
├────────────────┴──────────────────────────────┴──────────────────┤
│ Data time   Play / Step   Scrubber   Requested time   Quality    │
├──────────────────────────────────────────────────────────────────┤
│ Tasks and resources                                  Open drawer │
└──────────────────────────────────────────────────────────────────┘
```

On constrained window sizes keep the active view and its controls in the central region. Dock other views into tabs, collapse inactive panels into labeled controls and keep a keyboard path to each. Inline scientific feedback belongs near its view, field or job. Shared status carries background activity only. Layout and contrast proposals become production defaults after the accessibility and pilot gates.

## CFD operator journey

| Step | Visible controls and data | Done when |
| --- | --- | --- |
| Open | File/case picker, reader/dialect information, detected regions and loading feedback. Show empty, incomplete, malformed and unsupported states with repair actions. | The chosen input appears in the catalog with scope and quality. |
| Choose subset | Region, physical time list/range, stride, arrays and associations. Explain excluded fields and any work outside the subset. | The catalog matches the selected scope and asks for confirmation before payload work as needed. |
| Create slice | Filter search, typed input, widget and numeric plane origin/normal. Review method and preview/commit controls. | Preview and last committed outputs remain distinguishable; exact run creates a visible graph revision. |
| Read data | Color by pressure, show units/range; select a point or cell, inspect source or interpolant, plot physical-time history. | Chart, inspector and picked location agree. Missing and invalid samples are visible. |
| Export | Output kind, reviewed scope, precision, destination, warnings and progress. | Exact output and provenance appear only after commit. On failure, a retry or repair path is available. |

## Keyboard and focus scenarios

- Open → reader selection → subset → catalog focuses the newly added dataset. Escape dismisses the current dialog and returns focus to the command.
- Use command palette to create a filter, tab through only visible parameter controls, and run. If validation fails, focus or link to the first invalid parameter and preserve entered values.
- Toggle the task drawer, cancel a job, and restore focus to the previous working control. Announce cancellation state after acknowledgement and after terminal completion.
- Recover a relocated project from the validation report. Keyboard selection and assistive technology can distinguish verified, changed, ambiguous and missing candidates.
