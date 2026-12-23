# Interaction states and accessibility

[Master §3](../archive/paraview-alternative-master-spec.md) · UX-01 through UX-05

## First-click results, preview, commit and jobs

- Opening a dataset enters **Results** directly and presents quantitative **Key results** (with units and exact-value tooltips) before detailed settings.
- Adding a filter from the toolbar, model tree, or command search initializes sensible defaults from the active dataset (middle slice, inlet streamlines, fitted box/sphere clip, visible deformation scale) and runs immediately so the user sees a result on the first click without pressing Apply.
- Cheap edits such as camera orbit/zoom, standard views, 3D background, representation, and color map changes apply immediately.
- Dragging a 3D slice or clip-plane handle updates the node offset live (staying synchronized with the numeric field in Properties), runs a labeled **Preview** while dragging, and commits an exact run on pointer release.
- Full resolution is the quiet default and requires no badge. Preview quality, out-of-date edits (`Needs to run`), and software rendering fallback are always stated plainly.
- Cancel (`[X]`) acknowledges immediately, preserves the last committed output while obsolete work drains, and publishes only the latest matching revision.
- Filter discovery in `+ Filter` and `Ctrl/Cmd+K` matches plain-language names and analyst synonyms across all operators (Slice, Clip, Contour, Threshold, Streamlines, Calculator, Gradient/Divergence/Vorticity/Q-criterion, Cell/Point conversion, Integrate, Warp by Vector/Scalar, Probe).

## Words, numbers and units

- Fields display human-readable names with units (for example `Speed (m/s)`, `Pressure (Pa)`), with the raw field name and association in the tooltip.
- Engineering numbers use readable decimal digits in common ranges (`0.01682`, not `1.682e-2`), switch cleanly to scientific notation outside `[1e-3, 1e4)`, carry units wherever known, and expose exact `f64` values in tooltips.
- Model tree items use plain names (`Slice 1`, `Clip 1`, `Streamlines`, `Deformed shape`) instead of internal IDs or generation counters.

## Accessibility acceptance

All critical journeys have keyboard routes with visible focus rings, discoverable shortcuts, explicit AccessKit names/roles/states (including per-row eye visibility buttons, field/component/representation/color-map selectors, time entry, and toolbar menus), and selection states independent of color alone. Dialogs restore focus to their invoker. Text contrast meets WCAG AA (`>= 4.5:1`) and control boundaries meet `>= 3:1` in both Light and Dark themes. Exact numeric values and tables remain available for every 3D pick, legend, and chart.
