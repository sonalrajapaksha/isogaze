# Screen layouts and action inventory

[Stage 2 integration and verification plan](stage-2-plan.md)

## Composition studies

Stage 1 uses an illustrative elbow flow model. The three studies are native 1280 × 800 renders in `design-screenshots/studies/`. The chosen composition is **Side bay** with the wide transport console from **Bench console**.

| Study | What works against the brief | What the study cost |
| --- | --- | --- |
| 01 Side bay | A stable vertical datum and persistent pipeline support Swiss alignment and Rams's preference for self-explanatory operation. The scientific view dominates and controls stay on its perimeter. | The first study leaves its time controls too small and underspecified. The finished version dedicates the full canvas width to a calibrated transport console. |
| 02 Bench console | A reference instrument's time controls and readouts are grouped along a shared horizontal datum, with maximum scene width above. | Pipeline rows spend vertical scene space and compete with transport. At narrow widths the console loses hierarchy. Keep its broad horizontal control grouping. |
| 03 Retractable rail | The largest exposed canvas makes a useful inspection mode. | A floating probe can cover data, the complete reading wraps at the tested rail width, and hidden Pipeline increases the number of steps for an expert. Use the pane menu and docking affordances for optional inspection layouts. |

The final light and dark captures cover 1280 × 800 and 720 × 640 logical points. Each surface has `-{light,dark}-{default,compact}.png` images in `design-screenshots/`. The grid overlay is the report with guides over its actual column edges, decimal anchors and row centerlines. The default scene fills approximately 69% of the window, using the canvas bounds inside the 248-point bay, command bar and console. The preview also asserts a 65% floor for the default composition. Retina files are twice the logical dimensions. The compact target follows the desktop layout test.

## Layout by surface

| Image stem | Default layout | Compact layout |
| --- | --- | --- |
| `workspace` | One command bar. Dockable Pipeline, Catalog and Probe share a left bay, with a persistent probe readout below. Field, Surface, Color range, Slice, Probe, Reset, Camera and View share contextual controls. The calibrated console spans beneath the canvas. | The bay folds into Panels. The canvas uses full width, the transport remains reachable, and View groups camera and glyph options when space is tight. |
| `catalog` | Filter and sort then virtualized dataset/index rows. Multiblock region shows path, status and hierarchy. | Keep sort and row actions in the visible pane, wrapping detail below its row when needed. Keep virtualized row size consistent within each layout mode. |
| `pipeline` | Searchable filter controls above the outline. Draft next to affected node, displayed revision next to Preview and Run Exact. | Full-width dock tab. Order and remove controls stay with the selected graph row. |
| `inspector` | Parameters and Data & Probe share pane. Select a node to set parameter scope. Keep measures and provenance in aligned sections. | Full-width tab, fields continue vertically. Evidence, inputs, units and commits share the vertical scroll path. |
| `plot` | Time series uses the available width, with precision samples directly beneath chart and aggregate values near them. | Shorter chart keeps sample selection visible. Axis labels and exact rows retain units. |
| `analysis` | Operators and execution in the left column, project persistence and exact export in the right column, with committed-output evidence on the workflow side. | The same top-to-bottom order in one vertical scroll area. Export fields wrap into labeled rows. |
| `tasks` | Drawer opens above the persistent job strip without covering the viewport. Stage, quality, revision, time and diagnostics remain legible. | Rows wrap by job. Show/Hide and Cancel stay reachable with drawer open. |
| `commands` | Centered picker, query at top, shortcut text aligned with each result. | Same hierarchy and a single vertical result list. Cmd/Ctrl+K and Escape retain the existing focus return behavior. |
| `open` | Centered source picker with path, reader detection, Open and OS Picker, then recent/missing paths. | Path wraps to a dedicated line when necessary. Recent and missing paths can scroll in the dialog. |
| `pipeline-status` | Ordered stage records with signature, time, reuse and reason, then selected stage evidence. | The same table preserves its column edges. Reason wraps within its cell. State and currency stay ahead of historical details. |
| `verification-report` | Check, Value, Limit, Unit and Reason share one table. Selected check evidence occupies the right column at wide sizes and follows the table at compact sizes. | The five columns remain together. Reason wraps within a vertically centered cell, with no horizontal scroll. |
| `iteration-comparison` | Named baseline and candidate paths, currency above comparison, then two aligned data tables. | Paths and loading controls stay paired. The same columns retain A, B, delta, unit and status. |
| `agent-review` | Proposal and provenance above the complete change table. The engineer decision occupies the right column and the journal follows both. | Full-width rows keep before, after and unit aligned with the rationale. Evidence and decision scroll together. |
| `gallery` | Eight control states side-by-side with notice and numeric specimens below. | Four control state columns per group, with notices wrapping persistently. |

## Existing actions and accessible names

Text-only controls keep their visible label as the fallback accessible name. Preserve explicit names and dynamic patterns below even when the visible label is shortened in production. Keep dock IDs stable and preserve reopening, dragging, resizing and preset switching. Tab moves through visible focusable widgets and Shift+Tab reverses direction. Space and Enter activate focused native controls as applicable. The four evidence commands focus their associated dock panes.

| Surface | Action, current name or role | Target |
| --- | --- | --- |
| Project toolbar | Open... [Ctrl+O], Native Picker, Add Filter (each operator + cost class), Undo, Redo, Save, Reopen, Export, Commands [Ctrl+K], Layout: {preset} [D], Theme: {theme} [T] | Undo and Save are visible workspace keys. Open, native picker, Save, Reopen and Export are in File. Layout and theme live in Panels. Commands stays visible. |
| Open Dataset | Dataset file path, Open, OS Picker..., recent path buttons, Locate..., Remove, drag/drop | Picker path with Enter to submit, grouped recents and missing entries, window drop target. |
| Docking | Catalog, Pipeline, 3D Viewport, Inspector, Plot (03C), Analysis (03C), Pipeline Status, Verification Report, Iteration Compare, Agent & Proposals | Live Pipeline, Catalog and Probe tabs in the workspace bay. Panels opens the named workspaces and evidence views at both sizes. Keep Default 3-Column, Bottom Inspector and Compact Tabbed presets. |
| Time | `\|<` first frame, `< [` previous, Play/Pause, `> ]` next, Loop, Physical / Index seek mode, scrubber, Physical time, Seek, disabled Linear Interp, Quality: {mode} [M] | Shared displayed/requested readout and transport strip, exact entry next to Seek, interpolation state alongside scrubber. |
| Tasks | Open Tasks Drawer [J] / Close Tasks Drawer [J], Cancel [X] with active job, inspect revision/stage/quality/queue/elapsed/bytes and resource/device diagnostic text | Persistent job strip and expandable drawer. |
| Catalog | Catalog filter, ID ↑, ID ↓, Name, row checkbox named for dataset with `[SEL]` prefix when selected, VIS/HID, LOCK/UNL, Color | Filter and sort header, row-scoped selection, visibility, lock and color binding. Preserve search and focus during paging. |
| Multiblock | Path entry, Open hierarchy, Cancel, Filter entry, group expand/collapse button by name, leaf selection by name, Load more ({shown}/{total} shown)… | Catalog hierarchy section with bounded expansion and load-more controls. |
| Pipeline | Filter search, add Extract Surface / Slice Plane / Isosurface Contour / Cell Threshold / Point Probe, Preview, Run Exact [Ctrl+Enter], select node by its summary, ↑ move earlier, ↓ move later, × remove | Search and actions above graph; selected row exposes legal node edits; execution stays visible. |
| 3D Viewport | Color field, Vector component, Glyphs [G], Color map, Representation, Cam: {mode} [C], Reset [R], Pick [P], Cancel [X], VTK 3D viewport | View tool row and overflow where needed. Keep mouse drag and arrows for orbit, scroll and keyboard for zoom, click and center-cell command for pick. Keep legend min/max, component, NaN/Inf, constant field and device fallback labels. |
| Inspector, Parameters | Parameters, Data & Probe, Point scalar field, Normal X/Y/Z, Offset, Linear point field, Isovalue, Cell scalar field, Min/Max, XYZ, Preview, Run Exact | Stable selector and node-scoped forms. Keep graph outputs, source metadata, GPU details, pick details and provenance readable on Data & Probe. |
| Plot | Chart click to seek time, exact sample selection named `t={time}  value={value}  gen={generation}` | Chart and keyboard-selectable exact sample rows. Retain sample mean, time-weighted mean, integral and committed slice detail. |
| Analysis | Slice field, Normal/offset, Contour field and isovalue, Threshold field and min/max, Probe XYZ, History field, Run Workflow (Exact), Run Workflow (Preview) | Operator fields and execution row. |
| Persistence and exports | File, Save Project Atomic, Safe Reopen & Run, Dir, Prefix, History CSV, Slice CSV, Figure SVG, Figure PNG, W/H/DPI, Confirm overwrite of existing export destinations, Export Exact Artifacts | Analysis & Export, next to committed evidence and output hashes. |
| Pipeline Status | Refresh pipeline status, stage selection named `Stage {name}, {state}, revision {revision}, reuse {reuse}, time {time}, failure {reason}` | Refresh in header and selectable ordered records, evidence follows selected stage. |
| Verification Report | Reload verification report, `Overall verification verdict: {display_verdict}`, check selection named `Check {id}, {verdict}, value {value}, limit {limit}, units {unit}, reason {reason}` | Header and state readout, selection in table or wrapped check record. Use displayed currency in accessible verdicts so a historical value cannot be announced as current. |
| Iteration Comparison | Swap baseline and candidate iterations, Set iteration A to current project, Set iteration B to current project, Iteration A project path, Load iteration A project, Iteration B project path, Load iteration B project, Show changed inputs only | Header swap, paired path forms and comparison filter above data. |
| Comparison rows | `Input {label}, status {status}`, `Result {definition and quantity}, status {status}` | Preserve text labels and add existing value/unit/status evidence in the rendered row. |
| Agent Review | Refresh proposals and agent journal, `Proposal {id}, {state}, submitted by {client}`, Show full rationale / Collapse rationale, Engineer name for proposal decision, Decision reason, Confirm proposal approval, Approve selected proposal, Reject selected proposal; journal entries carry the full displayed line as name | Proposal list, complete rationale and changes, decision form and journal in reading order. A reason is optional for approval and required for rejection. Keep blocked actions outlined with a nearby explanation. |

## Keyboard routes

| Key | Existing route and target |
| --- | --- |
| Ctrl/Cmd+O | Open Dataset, focus path field |
| Ctrl/Cmd+K | Toggle Commands, focus query |
| Ctrl/Cmd+Enter | Run Pipeline (Exact) |
| Ctrl/Cmd+Z, Ctrl/Cmd+Shift+Z | Undo and redo pipeline edit |
| Left/Right/Up/Down | Orbit the 3D camera when keyboard focus permits |
| Plus or Equals, Minus | Zoom in/out |
| F, G, M, C, R, P | Cycle field, glyphs, quality, camera projection, reset camera, pick center cell |
| D, J, T, X | Cycle dock layout, toggle tasks, cycle theme, cancel job |
| [, ], Space | Step backward/forward and play/pause when Space is unclaimed |
| Enter | Submit Open path, run first matching command, or seek via time edit |
| Escape, Q | Escape dismisses Open or Commands and restores focus. Outside those dialogs, Escape or Q closes the window under the existing shortcut policy. |

Keep the current focus policy verified by the desktop tests including text edit and menu handling. Verify proposal review by Tab and Space, alongside native button semantics.

All existing command labels below remain searchable in the palette. The last column gives their destination or equivalent UI.

| Palette action | Shortcut | Destination |
| --- | --- | --- |
| Open Dataset Dialog | Ctrl/Cmd+O | Project toolbar and dataset picker |
| Open via Native OS File Picker | — | Project toolbar and dataset picker |
| Save Project (.isogaze.json) | — | File actions and Analysis & Export |
| Reopen Saved Project (.isogaze.json) | — | File actions and Analysis & Export |
| Export Exact Artifacts (CSV / SVG / PNG) | — | File actions and Analysis & Export |
| Add Filter: Extract Surface | — | Pipeline or project toolbar |
| Add Filter: Slice Plane | — | Pipeline or project toolbar |
| Add Filter: Isosurface Contour | — | Pipeline or project toolbar |
| Add Filter: Cell Threshold | — | Pipeline or project toolbar |
| Add Filter: Point Probe | — | Pipeline or project toolbar |
| Run Pipeline (Exact) | Ctrl/Cmd+Enter | Pipeline or project toolbar |
| Run Workflow (Exact) | — | Analysis & Export |
| Run Pipeline (Preview) | — | Pipeline or project toolbar |
| Cancel Active Job | X | Tasks strip and drawer |
| Undo Pipeline Edit | Ctrl/Cmd+Z | Pipeline or project toolbar |
| Redo Pipeline Edit | Ctrl/Cmd+Shift+Z | Pipeline or project toolbar |
| Cycle Active Field (Pressure / Velocity) | F | 3D Viewport toolbar |
| Toggle Velocity Glyphs | G | 3D Viewport toolbar |
| Toggle Quality Mode (Exact / Preview) | M | Time strip |
| Toggle Camera Projection (Perspective / Ortho) | C | 3D Viewport toolbar |
| Reset Camera to Bounds | R | 3D Viewport toolbar |
| Pick Center Cell (Exact f64 Probe) | P | 3D Viewport toolbar |
| Time: Step Backward | [ | Time strip |
| Time: Step Forward | ] | Time strip |
| Time: Play / Pause | Space | Time strip |
| Cycle Dock Layout Preset | D | Project toolbar |
| Toggle Tasks & Diagnostics Drawer | J | Tasks strip and drawer |
| Cycle Theme (Dark / Light / System) | T | Project toolbar |
| Show Pipeline Status Panel | — | Named evidence pane |
| Show Verification Report Panel | — | Named evidence pane |
| Show Iteration Comparison Panel | — | Named evidence pane |
| Show Agent Activity & Proposal Review Panel | — | Named evidence pane |

## Render the previews

Run the `design_gallery` desktop example for an interactive component gallery and a screen selector. Pass an output directory to capture the native frames as PPM files. Convert them to PNG with an installed converter. The screenshot sample uses synthetic values and geometry. The application still uses its existing production screens during Stage 1.

## Visible action placement

The command bar offers File, Panels, Undo, Save, Tasks and Commands. View options sit with the scene. Color range opens map selection and its legend in the viewport reads the current probe mark. Slice and Probe are direct keys. Run Exact, Preview, Add Filter and Slice actions are in Pipeline. Move earlier, move later and remove occupy the selected node's action menu. This keeps the tree's state column stable. At compact width, Pipeline and the other bay tabs open from Panels. Transport is restricted to time-linked views. A report or proposal review never presents playback controls.

The previews carry representative project values and test their composition with bundled fonts. The gallery and mockup widgets only change example state. Production command routing, window persistence and native screen-reader traversal are Stage 2 work.
