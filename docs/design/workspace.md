# Desktop workspace and screen specifications

[Design system](design-system.md) · [Screen redesign and action inventory](screen-redesign.md) · [Design research](research.md)

[Master §3](../archive/paraview-alternative-master-spec.md) · UX-01, UX-04, UX-05

| Surface | Default structure | Interaction and state contract |
| --- | --- | --- |
| Start workspace | Open data/project, recent work and templates with visible location | Drag/drop drives the same source picker. Missing recents show Locate or Remove from recents. Project opening enters safe inspection first. |
| Import | Source and reader, then regions/blocks/time/fields and import summary | Show detected format or an actionable mismatch. Confirm explicit filename-to-time mapping when no physical time metadata exists. Confirm selection before payload work. |
| Catalog | Search above virtualized hierarchy, selection and visibility controls by row | Expand fetches a page. Scope search and show incomplete indexing. Preserve selection by stable ID across paging and sorting. Separate selection, visibility and lock state. |
| Canvas | Dockable 3D views, charts and tables with a view toolbar | Indicate active view, link set, stale state and preview quality. Camera modes, reset-to-bounds, linked camera/time/plane/selection and direct picking use explicit controls. |
| Pipeline | Typed DAG and compact execution outline | Search available filters, explain incompatible inputs, show dirty/running/committed nodes. Keyboard path supports adding, connecting, branching, reordering where legal, and undo. |
| Inspector | Parameters plus data details and method | Show association, components, counts, dtype, units, frame, actual times, topology generation, valid/missing/NaN/Inf, source metadata and memory. Distinguish stored, computed, interpolated and approximate results. |
| Time | Physical-time scrubber, index entry, play/step/loop and quality | Separate displayed time, requested time and interpolation mode. Sync link groups only after an explicit alignment choice. |
| Tasks | Jobs, current stage, cancellation, resources and diagnostics | Show genuine counters when available. Indeterminate state includes current stage. Surface failure, retry, or alternative settings without blocking the workspace. |
| Export | Target, range/fields/ROI, method/quality, destination and loss review | Require overwrite confirmation. Show the exact output scope and loss details before running, then progress and result locations. |
| Recovery | Changed and missing input list, relink, report and safe-open mode | Preview candidate identity and mismatches. Keep readable subgraph usable when some nodes cannot resolve. |

Panels can detach, resize, hide, and save layout. Support multiple projects/windows, per-project view layouts, high-DPI scaling, system/light/dark themes and palette navigation. Persist stable view and panel IDs so a removed panel falls back cleanly during migration. Store view-level state with the project and preferences at user scope when the distinction is clear.

For each platform prototype, deliver original annotated layouts at default and constrained window sizes, a keyboard order diagram, and live docking/render/accessibility evidence. Keep the scientific view prominent, place status beside the affected operation, and favor visible labels over icon-only controls for critical commands. Final visual identity, exact tokens and platform framework need Phase 01 evidence and review.
