# Stage 2 behavioral baseline

The baseline is the drawing code in `a830d7f`, merged before the first production design edit. The [Stage 1 action inventory](screen-redesign.md#existing-actions-and-accessible-names) provides the action matrix. The exact pre-refactor strings and key routes remain available with `git show a830d7f:crates/isogaze-desktop/src/<file>`. The additions and precedence below account for the replacement branch.

| Surface | Baseline action and accessibility details |
| --- | --- |
| Project notices | Lock and problem notices present **Check again**. Interrupted recoverable work presents **Recover project**. Autosave offers **Open autosaved version** or **Keep saved version and delete autosave**. Save failures can offer **Try to save again**, **Replace file with my version**, **Open the file on disk**, or **Not now**, depending on the error. Messages expose **Dismiss message {index}**. |
| Unsaved work | **Unsaved changes** is modal. **Save changes**, **Discard changes**, and **Cancel** route through the existing session answer handler. Cancel must leave the session and draft intact. |
| Keyboard and palette | Use the dispatch table in `workspace.rs` and `handle_keyboard` in `app.rs` together. The unsaved prompt intercepts keys before the ordinary workspace routes. Preserve Cmd/Ctrl shortcuts, modifier intent, modal/text shielding, dismissal and focus restoration. Dock panes expose their stable `isogaze.panel.*` IDs. |
| Review panels | The merged branch owns the typed current, outdated, unknown and report-only states. Inventory the checked names and selection routes from the merged tests and the reference extract below. Preserve exact targets, request matching, reasons and complete evidence. Approval requires confirmation; rejection requires a reason. |
| Viewport and time | Keep **Color field**, **Color map**, **Vector component**, **Representation**, **VTK 3D viewport**, and **Physical time**, alongside the existing data and job routing. |
| Catalog and Open | **Catalog filter**, **Dataset file path**, **Command palette search** and item-specific names are part of the baseline. Sort, group expansion, selecting a block, visibility, lock, field binding and open/drop paths stay available. |

## Baseline source extract

These source lines record explicit names, key predicates and literal controls at the merge point. Dynamic names derive from the same selected project, block, row or action as before.

### app.rs

```text
118: fn label_accesskit_node(ctx: &egui::Context, id: egui::Id, label: &str) {
120: node.set_label(label);
1609: if i.key_pressed(egui::Key::Escape) {
1617: if cmd && i.key_pressed(egui::Key::O) {
1621: if cmd && i.key_pressed(egui::Key::K) {
1625: if cmd && i.key_pressed(egui::Key::Enter) {
1629: if cmd && i.key_pressed(egui::Key::Z) {
1641: if i.key_pressed(egui::Key::ArrowLeft) {
1644: if i.key_pressed(egui::Key::ArrowRight) {
1647: if i.key_pressed(egui::Key::ArrowUp) {
1650: if i.key_pressed(egui::Key::ArrowDown) {
1654: if i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals) {
1657: if i.key_pressed(egui::Key::Minus) {
1660: if i.key_pressed(egui::Key::R) {
1662: } else if i.key_pressed(egui::Key::P) {
1664: } else if i.key_pressed(egui::Key::F) {
1666: } else if i.key_pressed(egui::Key::G) {
1668: } else if i.key_pressed(egui::Key::M) {
1670: } else if i.key_pressed(egui::Key::C) {
1672: } else if i.key_pressed(egui::Key::D) {
1674: } else if i.key_pressed(egui::Key::J) {
1676: } else if i.key_pressed(egui::Key::T) {
1678: } else if i.key_pressed(egui::Key::X) {
1680: } else if i.key_pressed(egui::Key::OpenBracket) {
1682: } else if i.key_pressed(egui::Key::CloseBracket) {
1684: } else if allow_space && i.key_pressed(egui::Key::Space) {
1686: } else if i.key_pressed(egui::Key::Q) {
1747: if ui.button("Open... [Ctrl+O]").clicked() {
1750: if ui.button("Native Picker").clicked() {
1757: .button(format!("{} ({})", spec.label, spec.cost_class))
1767: .add_enabled(self.outline.can_undo(), egui::Button::new("Undo"))
1773: .add_enabled(self.outline.can_redo(), egui::Button::new("Redo"))
1782: egui::Button::new("Save"),
1794: egui::Button::new("Reopen"),
1805: ui.add_enabled(self.hook_caps.exact_export, egui::Button::new("Export"));
1815: if ui.button("Commands [Ctrl+K]").clicked() {
1818: let dock_btn = ui.button(format!("Layout: {} [D]", self.layout_preset.label()));
1825: .button(format!("Theme: {} [T]", self.theme.label()))
1847: if ui.button("Cancel [X]").clicked() {
1876: if ui.button(toggle_label).clicked() {
1935: if ui.button("|<").clicked()
1940: if ui.button("< [").clicked()
1946: if ui.button(play_label).clicked() {
1949: if ui.button("> ]").clicked()
1954: ui.checkbox(&mut self.time.looping, "Loop");
2002: label_accesskit_node(ui.ctx(), t_edit.id, "Physical time");
2005: && ui.input(|i| i.key_pressed(egui::Key::Enter)))
2006: || ui.button("Seek").clicked();
2017: let lin_btn = ui.add_enabled(false, egui::Button::new("Linear Interp"));
2024: if ui.button(q_text).clicked() {
2064: node.set_label("Dataset file path");
2071: resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
2072: if (ui.button("Open").clicked() || enter_submit)
2077: if ui.button("OS Picker...").clicked() {
2100: if ui.button(path.display().to_string()).clicked() {
2113: if ui.button(path.display().to_string()).clicked() {
2121: if ui.button("Locate...").clicked() {
2124: if ui.button("Remove").clicked() {
2167: node.set_label("Command palette search");
2175: if ui.input(|i| i.key_pressed(egui::Key::Enter))
2187: if ui.button(entry.label).clicked() {
2845: node.set_label("Catalog filter");
2894: let cb = ui.checkbox(&mut sel, sel_label);
2946: if ui.button("Preview").clicked() {
2949: if ui.button("Run Exact [Ctrl+Enter]").clicked() {
3042: label_accesskit_node(ctx, field_resp.id, "Color field");
3072: label_accesskit_node(ctx, vec_resp.id, "Vector component");
3076: .checkbox(self.show_velocity_glyphs, "Glyphs [G]")
3092: label_accesskit_node(ctx, cm_resp.id, "Color map");
3113: label_accesskit_node(ctx, rep_resp.id, "Representation");
3117: .button(format!("Cam: {} [C]", self.camera.mode.label()))
3126: if ui.button("Reset [R]").clicked() {
3129: if ui.button("Pick [P]").clicked() {
3132: if ui.button("Cancel [X]").clicked() {
3371: if ui.button("Preview").clicked() {
3374: if ui.button("Run Exact").clicked() {
```

### app/persistence.rs

```text
562: if ui.button(action.label()).clicked() {
575: let dismiss = ui.button("Dismiss");
577: node.set_label(format!("Dismiss message {}", index + 1));
608: if ui.button(label).clicked() {
```

### workspace.rs

```text
214: label: "Open Dataset Dialog",
220: label: "Open via Native OS File Picker",
226: label: "Save Project (.isogaze.json)",
232: label: "Reopen Saved Project (.isogaze.json)",
238: label: "Export Exact Artifacts (CSV / SVG / PNG)",
244: label: "Add Filter: Extract Surface",
250: label: "Add Filter: Slice Plane",
256: label: "Add Filter: Isosurface Contour",
262: label: "Add Filter: Cell Threshold",
268: label: "Add Filter: Point Probe",
274: label: "Run Pipeline (Exact)",
280: label: "Run Workflow (Exact)",
286: label: "Run Pipeline (Preview)",
292: label: "Cancel Active Job",
298: label: "Undo Pipeline Edit",
304: label: "Redo Pipeline Edit",
310: label: "Cycle Active Field (Pressure / Velocity)",
316: label: "Toggle Velocity Glyphs",
322: label: "Toggle Quality Mode (Exact / Preview)",
328: label: "Toggle Camera Projection (Perspective / Ortho)",
334: label: "Reset Camera to Bounds",
340: label: "Pick Center Cell (Exact f64 Probe)",
346: label: "Time: Step Backward",
352: label: "Time: Step Forward",
358: label: "Time: Play / Pause",
364: label: "Cycle Dock Layout Preset",
370: label: "Toggle Tasks & Diagnostics Drawer",
376: label: "Cycle Theme (Dark / Light / System)",
382: label: "Show Pipeline Status Panel",
388: label: "Show Verification Report Panel",
394: label: "Show Iteration Comparison Panel",
400: label: "Show Agent Activity & Proposal Review Panel",
```

### multiblock_browser.rs

```text
542: egui::Button::new("Open hierarchy"),
549: .add_enabled(self.active.is_some(), egui::Button::new("Cancel"))
584: if ui.button(format!("{indent}{prefix} {label}")).clicked() {
615: .button(format!("{indent}Load more ({shown}/{total} shown)…"))
```

### workflow_bridge.rs

```text
377: if ui.button("Run Workflow (Exact)").clicked() {
385: if ui.button("Run Workflow (Preview)").clicked() {
444: if ui.button("Save Project Atomic").clicked() {
449: if ui.button("Safe Reopen & Run").clicked() {
467: ui.checkbox(&mut self.export_history_csv, "History CSV");
468: ui.checkbox(&mut self.export_slice_csv, "Slice CSV");
469: ui.checkbox(&mut self.export_history_svg, "Figure SVG");
470: ui.checkbox(&mut self.export_history_png, "Figure PNG");
489: ui.checkbox(
514: .add_enabled(can_export, egui::Button::new("Export Exact Artifacts"))
```

### pipeline_status_panel.rs

```text
47: let btn = ui.button("Refresh");
49: node.set_label("Refresh pipeline status");
103: node.set_label(stage_accessible_label(entry, &inspection.currency));
```

### verification_panel.rs

```text
60: let btn = ui.button("Reload Report");
62: node.set_label("Reload verification report");
116: node.set_label(format!("Overall verification verdict: {}", overall.text));
151: node.set_label(check_accessible_label(check, currency));
```

### comparison_panel.rs

```text
388: let button = ui.button(text);
389: ctx.accesskit_node_builder(button.id, |node| node.set_label(name));
429: let only_changed = ui.checkbox(&mut self.only_changed_inputs, "Show changed inputs only");
431: node.set_label("Show changed inputs only");
490: node.set_label(format!("Iteration {letter} project path"));
492: let load = ui.button(format!("Load {letter}"));
494: node.set_label(format!("Load iteration {letter} project"));
603: node.set_label(format!("Input {}, status {:?}", row.label, row.status));
627: node.set_label(format!("Result {name}, status {:?}", row.status));
```

### proposal_review_panel.rs

```text
146: let btn = ui.button("Refresh");
148: node.set_label("Refresh proposals and agent journal");
230: node.set_label(format!(
336: node.set_label("Engineer name for proposal decision");
349: node.set_label("Decision reason");
376: node.set_label("Confirm proposal approval");
397: ui.add_enabled(approve_enabled, egui::Button::new("Approve Proposal"));
399: node.set_label("Approve selected proposal");
414: ui.add_enabled(reject_enabled, egui::Button::new("Reject Proposal"));
416: node.set_label("Reject selected proposal");
477: node.set_label(line);
```
