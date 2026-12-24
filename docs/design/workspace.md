# Desktop workspace and screen specifications

[Design system](design-system.md) · [Layout and workflow wireframes](layouts.md) · [Interaction states and accessibility](interaction.md)

[Master §3](../archive/paraview-alternative-master-spec.md) · UX-01, UX-04, UX-05

## Three work areas

The desktop groups all engineering surfaces into three clear work areas selected from the single top toolbar:

| Work area | Surfaces | Purpose |
| --- | --- | --- |
| **Set up** | Project & Run (`PipelineStatus`), Data & Blocks (`Catalog`), Export (`Analysis`) | Configure project inputs, inspect dataset blocks/catalog, run shared workflows, and export exact artifacts. |
| **Results** (default) | Model tree & Properties (`Pipeline`), 3D Viewport (`Viewport`), optional Chart split (`Plot`) | Inspect results in 3D, add filters, drag slice/clip planes, read key answers, edit color maps, and plot profiles/histories. |
| **Review** | Verification (`VerificationReport`), Comparison (`IterationComparison`), Agent Review (`AgentReview`), Requirements (`Requirements`), Capabilities (`Capabilities`) | Review verification evidence, compare iterations, approve or reject agent proposals, confirm requirements, assumptions and claims, and read the level of each capability. |

In **Results**, the right side is closed by default so the 3D viewport stays as large as possible. Verification, comparison, and agent review can also be opened on the right via the **Evidence** toggle or by clicking the trust status beside the legend.

## Core surfaces

| Surface | Default structure | Interaction and state contract |
| --- | --- | --- |
| Top toolbar | Single non-wrapping row: File, Undo/Redo, work areas, common filters, field/component/representation, View menu (standard views & 3D background), Charts toggle, Evidence drawer toggle, Panels menu, Commands | Most-used actions stay one click away; secondary actions live in menus. No second toolbar sits inside the 3D viewport. |
| Model tree & Properties | Left panel: indented model tree on top with per-item eye visibility toggles and quiet status, selected item's Settings/Details directly below it | Selecting any model or filter updates its properties immediately beside the 3D view. When the model is selected, **Key results** (highest speed, pressure drop, highest stress, max movement with units) appear above color settings; clicking a result marks its 3D location. |
| Color settings | Compact control inside Properties (never an overlay panel covering the model) | Color map list renders a painted gradient preview next to every map name. Supports Data, Visible, All time, and Custom ranges, reverse, log scale, discrete steps, special colors, custom stops, and JSON sharing. |
| 3D Viewport & Chart split | Central 3D view with legend, trust line, axes, and 3D slice/clip drag handles; Charts open in a split below | Empty state explains what the view is for and offers **Open…**. Full resolution is the quiet default; preview quality, stale state, and software fallback are labeled explicitly. |
| Status line & Time bar | One compact bottom status line; time controls appear only when the open dataset has a physical time series | Shows active job progress with Cancel, short file path, preview/stale indicators, and Tasks drawer toggle. Static datasets never show a time bar. |
| Import & Recovery | Open dialog (drag/drop, path entry, OS picker, workspace fixtures, recents with Locate/Remove) and non-blocking health/recovery notices | Safe inspection first; changed/missing inputs and interrupted saves offer explicit recovery without losing open work. |

Panels keep their stable IDs (`isogaze.panel.*`), saved layouts, keyboard shortcuts, command search (`Ctrl/Cmd+K`), high-DPI scaling, and Light/Dark/System themes. Default window size is `1280 × 800`, and layouts adapt cleanly at `1024 × 700` and `1728 × 1080`.

Earlier design history and pilot notes: [Design research](research.md) · [Screen redesign and action inventory](screen-redesign.md) · [Live review 3](live-review-3.md) · [Proposal session merge](proposal-session-merge.md) · [Stage 2 baseline](stage-2-baseline.md) · [Stage 2 plan](stage-2-plan.md) · [Stage 2 results](stage-2-results.md).
