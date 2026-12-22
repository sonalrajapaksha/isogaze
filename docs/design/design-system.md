# Isogaze design system

The viewport is the working surface. Docked tools sit around it like the controls of an instrument. Keep project, active field, quality and revision discoverable while the engineer changes settings. Use restrained form and precise feedback so repeated work feels quick. See the [research](research.md) and [screen layouts](screen-redesign.md).

## Grid and typography

Use logical points and a 4-point grid. Use 4 between related elements, 8 between controls, 12 at panel edges and 16 before a new group. Keep docking edges and readout columns aligned. Default window composition is 1280 × 800 with roughly 212 and 236 points for flanking docks. At 720 × 640 the active pane occupies the full working width. Dock navigation is still labeled. User-resized panes reflow based on their own available width. Extend rows vertically for long evidence. Preserve the existing virtualization, stable row IDs and bounded fetch sizes.

| Role | Size | Use |
| --- | ---: | --- |
| Caption | 12 | Shortcuts, secondary metadata, axes and frames |
| Body and control | 14 | Labels, fields, table rows and decisions |
| Measurement | 14 mono | Values, times, identifiers and revisions |
| Panel title | 18 | One title per pane or dialog |

Use flush-left labels and right-aligned comparable numbers. Align values on the decimal where precision is shared. Display a unit in the heading or beside each value. Keep significant digits and original units available in evidence. Monospace carries the value, sign and exponent. Prefer sentence case and reserve uppercase for short state readouts.

`FontSet` is the single typography setting. It uses egui's bundled proportional and monospace families. IBM Plex Sans and IBM Plex Mono are candidates for a future approved font package under SIL Open Font License 1.1. [IBM Plex source and licensing](https://github.com/IBM/plex)

## Palette

Light is the intended default. Retain user-selectable Dark and System. Theme selection changes application chrome. Scientific maps, missing-data sentinel colors and plot series use separate data palettes and must carry legends, units, and text/table equivalents.

| Token | Light | Dark | Use |
| --- | --- | --- | --- |
| Chassis | #ECE8DF | #181917 | Toolbar, tabs and task strip |
| Panel | #F8F6EF | #22231F | Work area and widgets |
| Field | #FFFDF8 | #191A17 | Inputs and data canvas |
| Hover | #EEE9DE | #30312C | Pointer target |
| Pressed | #E4DDCF | #383A34 | Momentary depression |
| Selected | #EFE0D0 | #3B3029 | Selected control backing |
| Ink | #22221F | #F1EEE4 | Main text and symbols |
| Secondary | #534E46 | #C1BAAD | Context and metadata |
| Divider | #C4BCAD | #484943 | Optional rules between already grouped regions |
| Edge | #766C61 | #949084 | Required control and dialog outlines |
| Accent | #8B3516 | #FFAB7C | Focus, selected marker and stale/unknown text |
| Pass | #285640 | #9AD4B2 | Confirmed current pass text |
| Fault | #8B2827 | #FFA29B | Failure and field errors |

Measured using the WCAG sRGB relative-luminance formula, with opaque colors and the lowest ratio across chassis, panel, field, hover, pressed and selected fills. The token test checks every listed pairing in both themes. Divider is an optional structural rule. Use Edge if the boundary is required to identify the control.

| Foreground | Light minimum | Dark minimum | Criterion |
| --- | ---: | ---: | --- |
| Ink | 11.80 | 9.92 | 4.5:1 |
| Secondary | 6.10 | 5.98 | 4.5:1 |
| Accent | 5.94 | 6.24 | 4.5:1 text and 3:1 indicator |
| Pass | 6.23 | 6.82 | 4.5:1 |
| Fault | 6.39 | 5.98 | 4.5:1 |
| Edge | 3.80 | 3.61 | 3:1 |

These measurements cover the token pairs. Assess rendered focus, control edges, chart accessibility and native disabled treatment separately. [WCAG 2.2, 1.4.1, 1.4.3 and 1.4.11](https://www.w3.org/TR/WCAG22/)

## Controls

Use 28-point minimum targets with rectangular faces, 2-point corners, 1-point outlines, and flat opaque surfaces. Use 2-point inner focus strokes without layout movement. Use a 1-point keyline to separate an elevated palette or picker. Keep shadows off. Use a concise tooltip or persistent adjacent explanation if the action is unavailable. Loading keeps the last readable content with its currency label and acknowledges Cancel immediately where supported.

| Component | Rest | Hover | Pressed | Focus | Selected or open | Disabled | Loading | Error |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Button/menu trigger | Verb and outline | Hover face | Pressed face | Inner ring | Underline or menu open state | Muted, unavailable in AX | Working label and repeat action blocked | Retry verb and reason nearby |
| Tab/row | Text and optional divider | Hover face | Pressed face | Inner ring | Underline plus selected state | Explain unavailable pane/action | Leave title in place, show state inside | Keep tab available to read details |
| Checkbox/toggle | Outline and label | Highlight face | Pressed face | Ring around control | Checkmark or explicit on/off text, checked state in AX | Muted and unavailable | Retain last value, disable changes | Label the reason beside control |
| Input/number | Persistent label and field outline | Highlight boundary | Caret or drag begins | Ring, insertion and text selection cues | Highlight text range, visible caret | Keep readable or use read-only copyable value | Retain value, indicate pending validation | Inline text beside field, preserve value |
| Select/combobox | Current option, name and disclosure | Hover face | Pressed face | Ring around trigger or active option | Open menu, checked choice | State unavailable reason | Keep previous option visible | Show unavailable value and repair |
| Slider/time scrubber | Track, handle, exact field nearby | Emphasize handle | Drag without relayout | Ring and keyboard stepping | Mark requested tick, display true time separately | Show static dataset or blocked action | Show requested vs displayed time | Report seek failure and keep displayed sample |
| Table/list | Left-aligned headers, bounded rows | Highlight activatable rows | Momentary pressed row | Ring and scroll into view | Marker and selected state | Static evidence stays readable | Preserve rows and show prior revision | Keep available columns and show reason |
| Disclosure and dock separator | Label/chevron or grip boundary | Emphasize target | Pressed face or drag | Focus ring for keyboard path | Arrow orientation and expanded state | Surface layout/panel route in Commands | Retain panel open during load | Show diagnostic within panel |

Actions use click, Space/Enter on native widgets, and existing shortcuts. Readouts, status and empty states are static content and have no activation states. Interactive triggers retain native egui semantics. Reusable gallery specimens show forced visual states for inspection and do not change engineering data. Dialogs restore focus to their invoker. Popups and text editors keep their own keyboard input. Preserve existing quit and camera behavior as documented in the [action inventory](screen-redesign.md).

## Scientific status, feedback and wording

The signature element is the **displayed time index**. A row of precise transport controls sits beside physical time and the frame index. When a seek is pending, place the requested time in an adjacent labeled readout. Immediate button depression, picked-cell evidence and exact readouts provide tactile response without transition delays or staged reveals. Repaint only for active work, visual changes, and existing playback. Avoid animated chrome and intermittent sparks, pulsing, or success flourishes.

Report **PASS** only when the pipeline positively proves the displayed verification document is current, including stage integrity, signatures, override, report identity and no unfinished work or unapplied approvals. Use **OUT OF DATE**, **UNKNOWN** or **REPORT ONLY** with a reason. Historical verdicts, when retained as evidence, must say which run they belong to. Never assign a display role from a verdict color alone. Show words and state/selection geometry. Keep report value, limit, unit and reason together, including at narrow widths.

A proposal shows its complete old and new values, units, target and rationale before the approval controls in both render and focus order. Use one shared vertical scroll region for evidence and decision. Bind confirmation to the exact target and invalidate it when the target changes. Keep rejection and decision error feedback scoped to the proposal and project involved.

Use action and reason phrasing such as “Open a dataset to see fields” and “Mesh request changed. Run the project to update results.” Empty states name the missing input and one next action. Partial states explain what is ready and what remains pending. Errors retain readable evidence and the recovery action. Announce important task transitions through assistive technology without announcing each counter update. Provide exact keyboard-readable values for picks, charts and legends. Verify real keyboard traversal, accessible names and roles, scale and screen-reader output before replacing the existing UI.
