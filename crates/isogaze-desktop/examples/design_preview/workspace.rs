use eframe::egui::{self, Align, Frame, Layout, Margin, RichText, Stroke, Ui};
use isogaze_desktop::design::Palette;

use super::{Screen, instrument};

pub fn study(ui: &mut Ui, screen: Screen, p: Palette) {
    egui::Panel::top("study_header")
        .frame(
            Frame::new()
                .fill(p.chassis)
                .inner_margin(Margin::symmetric(16, 8)),
        )
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Isogaze").size(22.0).strong());
                ui.separator();
                ui.label("Elbow flow");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(format!(
                        "Commands   {}",
                        isogaze_desktop::design::display_shortcut(ui.ctx(), "Ctrl/Cmd+K")
                    ));
                    ui.separator();
                    ui.label("Workspace");
                });
            });
        });
    match screen {
        Screen::StudySide => {
            egui::Panel::left("study_bay")
                .exact_size(232.0)
                .frame(bay(p))
                .show(ui, |ui| {
                    ui.strong("Pipeline       Probe");
                    ui.separator();
                    ui.add_space(16.0);
                    tree(ui);
                    ui.add_space(32.0);
                    probe(ui, p);
                });
            egui::Panel::bottom("study_transport")
                .frame(bay(p))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("0.460 s").monospace().size(24.0));
                        ui.separator();
                        ui.monospace("FRAME 24 / 51");
                        ui.label("Play");
                        ui.add(egui::Slider::new(&mut 24, 1..=51).show_value(false));
                    });
                });
        }
        Screen::StudyBench => {
            egui::Panel::bottom("study_bench")
                .exact_size(154.0)
                .frame(bay(p))
                .show(ui, |ui| {
                    ui.columns(3, |cols| {
                        cols[0].strong("Pipeline");
                        cols[0].separator();
                        tree(&mut cols[0]);
                        cols[1].strong("Time");
                        cols[1].separator();
                        cols[1].label(RichText::new("0.460 s").monospace().size(30.0));
                        cols[1].add(egui::Slider::new(&mut 24, 1..=51).show_value(false));
                        cols[2].strong("Probe");
                        cols[2].separator();
                        probe(&mut cols[2], p);
                    });
                });
        }
        Screen::StudyRail => {}
        _ => unreachable!(),
    }
    egui::CentralPanel::default()
        .frame(Frame::new().fill(p.field))
        .show(ui, |ui| {
            let rect = instrument::scene(ui, p);
            let header = egui::Rect::from_min_size(
                rect.min + egui::vec2(24.0, 20.0),
                egui::vec2(240.0, 70.0),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(header), |ui| {
                ui.label(RichText::new("Pressure").size(26.0).strong());
                ui.monospace("POINT FIELD / Pa");
            });
            if screen == Screen::StudyRail {
                let rail = egui::Rect::from_min_size(
                    rect.right_top() + egui::vec2(-208.0, 32.0),
                    egui::vec2(176.0, 240.0),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(rail), |ui| {
                    Frame::new()
                        .fill(p.panel)
                        .inner_margin(12.0)
                        .stroke(Stroke::new(1.0, p.divider))
                        .show(ui, |ui| {
                            ui.set_width(152.0);
                            ui.strong("Probe");
                            ui.separator();
                            probe(ui, p);
                            ui.separator();
                            ui.label("Pipeline  /  Open");
                        });
                });
            }
        });
}

fn bay(p: Palette) -> Frame {
    Frame::new()
        .fill(p.panel)
        .inner_margin(16.0)
        .stroke(Stroke::new(1.0, p.divider))
}

fn tree(ui: &mut Ui) {
    for (node, state) in [
        ("frames.pvd", "Current"),
        ("Surface", "Current"),
        ("Slice Plane", "Draft"),
        ("Point Probe", "Current"),
    ] {
        ui.horizontal(|ui| {
            ui.label(node);
            ui.weak(state);
        });
    }
}

fn probe(ui: &mut Ui, p: Palette) {
    ui.weak("POINT PRESSURE");
    ui.label(
        RichText::new("101824.204")
            .monospace()
            .size(26.0)
            .color(p.ink),
    );
    ui.monospace("Pa  /  Exact");
}

use eframe::egui::{Id, Rect, Sense, pos2, vec2};
use egui_dock::{DockArea, DockState, TabViewer};
use isogaze_desktop::design::{
    Calibration, CellKind, Column, Control, ControlKind, ControlState, Metrics, Theme, data_table,
    display_shortcut, emphasis_label, field_label, focus_ring, section,
};

use super::{field, group, select_screen};

fn control(
    ui: &mut Ui,
    p: Palette,
    label: &str,
    kind: ControlKind,
    state: ControlState,
) -> egui::Response {
    Control { label, state }.show_kind(ui, p, kind)
}

fn key(ui: &mut Ui, p: Palette, label: &str) -> egui::Response {
    control(ui, p, label, ControlKind::Key, ControlState::Ready)
}

pub fn command_bar(ui: &mut Ui, p: Palette, theme: Theme, scene: bool, compact: bool) {
    egui::Panel::top("command_bar")
        .exact_size(Metrics::COMMAND_BAR)
        .frame(
            Frame::new()
                .fill(p.chassis)
                .inner_margin(Margin::symmetric(16, 0)),
        )
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.label(RichText::new("Isogaze").size(22.0).strong());
                ui.separator();
                ui.label("Elbow flow");
                ui.menu_button("File", |ui| {
                    for action in ["Open Dataset", "Native Picker", "Save", "Reopen", "Export"] {
                        if ui.button(action).clicked() && action == "Open Dataset" {
                            select_screen(ui, Screen::Open);
                            ui.close();
                        }
                    }
                });
                ui.menu_button("Panels", |ui| {
                    for pane in Screen::ALL.into_iter().filter(|pane| {
                        !matches!(
                            pane,
                            Screen::Commands
                                | Screen::Open
                                | Screen::Gallery
                                | Screen::GallerySurfaces
                                | Screen::Tasks
                        )
                    }) {
                        if ui.button(pane.title()).clicked() {
                            select_screen(ui, pane);
                            ui.close();
                        }
                    }
                    ui.separator();
                    ui.weak("Layout presets");
                    for preset in ["Default 3-Column", "Bottom Inspector", "Compact Tabbed"] {
                        let _ = ui.button(preset);
                    }
                    ui.weak(if theme == Theme::Light {
                        "Theme · Light"
                    } else {
                        "Theme · Dark"
                    });
                });
                if scene {
                    ui.separator();
                    key(ui, p, "Undo").on_hover_text(format!(
                        "Undo pipeline edit · {}",
                        display_shortcut(ui.ctx(), "Ctrl/Cmd+Z")
                    ));
                    key(ui, p, "Save").on_hover_text("Save project");
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let shortcut = display_shortcut(ui.ctx(), "Ctrl/Cmd+K");
                    let command_label = format!("Commands  {shortcut}");
                    if control(
                        ui,
                        p,
                        &command_label,
                        ControlKind::Quiet,
                        ControlState::Ready,
                    )
                    .clicked()
                    {
                        select_screen(ui, Screen::Commands);
                    }
                    ui.separator();
                    if control(ui, p, "Tasks [J]", ControlKind::Quiet, ControlState::Ready)
                        .clicked()
                    {
                        select_screen(ui, Screen::Tasks);
                    }
                    if !compact {
                        ui.label(
                            RichText::new("1 running")
                                .monospace()
                                .small()
                                .color(p.secondary),
                        );
                    }
                });
            });
        });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum BayTab {
    Pipeline,
    Catalog,
    Probe,
}

struct BayViewer {
    p: Palette,
}

impl TabViewer for BayViewer {
    type Tab = BayTab;

    fn id(&mut self, tab: &mut BayTab) -> Id {
        Id::unique(("instrument_bay_tab", *tab))
    }

    fn title(&mut self, tab: &mut BayTab) -> egui::WidgetText {
        match tab {
            BayTab::Pipeline => "Pipeline",
            BayTab::Catalog => "Catalog",
            BayTab::Probe => "Probe",
        }
        .into()
    }

    fn ui(&mut self, ui: &mut Ui, tab: &mut BayTab) {
        match tab {
            BayTab::Pipeline => pipeline_controls(ui, self.p, true),
            BayTab::Catalog => {
                ui.strong("frames.pvd");
                ui.weak("4 fields · Indexed");
                for name in ["Pressure", "Velocity", "Cell volume", "Mesh points"] {
                    control(
                        ui,
                        self.p,
                        name,
                        ControlKind::Tree,
                        if name == "Pressure" {
                            ControlState::Selected
                        } else {
                            ControlState::Ready
                        },
                    );
                }
            }
            BayTab::Probe => probe_readout(ui, self.p),
        }
    }

    fn closeable(&mut self, _: &mut BayTab) -> bool {
        false
    }
}

pub fn show(ui: &mut Ui, p: Palette, theme: Theme, compact: bool, show_tasks: bool) {
    if !compact {
        egui::Panel::left("instrument_bay")
            .default_size(Metrics::BAY)
            .min_size(232.0)
            .resizable(true)
            .frame(
                Frame::new()
                    .fill(p.panel)
                    .stroke(Stroke::new(1.0, p.divider)),
            )
            .show(ui, |ui| {
                let (dock_rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 344.0), Sense::hover());
                let id = Id::unique("instrument_docks");
                let mut dock = ui
                    .ctx()
                    .data_mut(|data| data.get_temp::<DockState<BayTab>>(id))
                    .unwrap_or_else(|| {
                        DockState::new(vec![BayTab::Pipeline, BayTab::Catalog, BayTab::Probe])
                    });
                ui.scope_builder(egui::UiBuilder::new().max_rect(dock_rect), |ui| {
                    ui.set_clip_rect(dock_rect);
                    let mut style = theme.dock_style(ui.style());
                    style.tab_bar.height = 32.0;
                    style.tab_bar.hline_color = p.divider;
                    DockArea::new(&mut dock)
                        .id(id)
                        .style(style)
                        .show_close_buttons(false)
                        .show_leaf_close_all_buttons(false)
                        .show_leaf_collapse_buttons(false)
                        .show_inside(ui, &mut BayViewer { p });
                });
                ui.ctx().data_mut(|data| data.insert_temp(id, dock));
                ui.add_space(8.0);
                ui.separator();
                ui.scope_builder(egui::UiBuilder::new(), |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    Frame::new().inner_margin(16.0).show(ui, |ui| {
                        probe_readout(ui, p);
                    });
                });
            });
    }
    if show_tasks {
        egui::Panel::bottom("tasks_drawer")
            .frame(bay(p))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Tasks & Diagnostics").size(20.0).strong());
                    if control(
                        ui,
                        p,
                        "Hide Tasks [J]",
                        ControlKind::Quiet,
                        ControlState::Ready,
                    )
                    .clicked()
                    {
                        select_screen(ui, Screen::Viewport);
                    }
                    control(ui, p, "Cancel [X]", ControlKind::Key, ControlState::Ready);
                });
                data_table(
                    ui,
                    p,
                    &[
                        Column {
                            label: "Job",
                            fraction: 172.0,
                            kind: CellKind::Label,
                        },
                        Column {
                            label: "State",
                            fraction: 126.0,
                            kind: CellKind::Text,
                        },
                        Column {
                            label: "Quality",
                            fraction: 120.0,
                            kind: CellKind::Text,
                        },
                        Column {
                            label: "Elapsed",
                            fraction: 120.0,
                            kind: CellKind::Decimal(2),
                        },
                        Column {
                            label: "Unit",
                            fraction: 75.0,
                            kind: CellKind::Unit,
                        },
                    ],
                    &[
                        &["Solve", "Running", "Exact", "6.24", "s"],
                        &["Import elbow", "Complete", "Exact", "0.54", "s"],
                        &["Slice plane", "Cancelled", "Preview", "0.19", "s"],
                    ],
                    false,
                );
                ui.weak("Metal device · 284 MiB · retained output rev 011");
            });
    }
    egui::Panel::bottom("instrument_console")
        .exact_size(Metrics::TRANSPORT)
        .frame(
            Frame::new()
                .fill(p.chassis)
                .stroke(Stroke::new(1.0, p.divider))
                .inner_margin(Margin::symmetric(16, 5)),
        )
        .show(ui, |ui| transport(ui, p, compact));
    egui::CentralPanel::default()
        .frame(Frame::new().fill(p.field))
        .show(ui, |ui| {
            let rect = instrument::scene(ui, p);
            if !(compact || show_tasks) && (ui.ctx().content_rect().width() - 1280.0).abs() < 2.0 {
                debug_assert!(
                    rect.area() / ui.ctx().content_rect().area() >= 0.65,
                    "default canvas {rect:?}"
                );
            }
            let top = Rect::from_min_max(
                rect.min + vec2(20.0, 11.0),
                pos2(rect.right() - 16.0, rect.top() + 110.0),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(top), |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Pressure").size(24.0).strong());
                        ui.label(
                            RichText::new("POINT FIELD · Pa")
                                .monospace()
                                .small()
                                .color(p.secondary),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new("EXACT / REV 011")
                                .monospace()
                                .small()
                                .color(p.secondary),
                        );
                    });
                });
                ui.add_space(5.0);
                ui.horizontal_wrapped(|ui| {
                    tool_group(ui, p, |ui| {
                        choice(ui, "Field", "Pressure", &["Pressure", "Velocity"]);
                        ui.separator();
                        choice(
                            ui,
                            "Representation",
                            "Surface",
                            &["Surface", "Wireframe", "Points"],
                        );
                        ui.separator();
                        choice(
                            ui,
                            "Color map",
                            "Color range",
                            &["Viridis", "Grayscale", "Cool to warm"],
                        );
                    });
                    tool_group(ui, p, |ui| {
                        tool_key(ui, p, "Slice").on_hover_text("Add Filter: Slice Plane");
                        ui.separator();
                        tool_key(ui, p, "Probe [P]")
                            .on_hover_text("Pick Center Cell (Exact f64 Probe)");
                    });
                    tool_group(ui, p, |ui| {
                        tool_key(ui, p, "Reset [R]").on_hover_text("Reset Camera to Bounds");
                        ui.separator();
                        if !compact {
                            tool_key(ui, p, "Ortho [C]").on_hover_text("Toggle Camera Projection");
                            ui.separator();
                        }
                        ui.menu_button("View", |ui| view_options(ui, p));
                    });
                    if compact {
                        control(
                            ui,
                            p,
                            "Run Exact",
                            ControlKind::Primary,
                            ControlState::Ready,
                        )
                        .on_hover_text(display_shortcut(ui.ctx(), "Ctrl/Cmd+Enter"));
                    }
                });
            });
        });
}

fn tool_group(ui: &mut Ui, p: Palette, tools: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(p.field)
        .stroke(Stroke::new(1.0, p.edge))
        .corner_radius(Metrics::CORNER)
        .show(ui, |ui| {
            let widgets = &mut ui.visuals_mut().widgets;
            widgets.inactive.weak_bg_fill = p.field;
            widgets.inactive.bg_stroke = Stroke::NONE;
            widgets.hovered.bg_stroke = Stroke::NONE;
            widgets.active.bg_stroke = Stroke::NONE;
            widgets.open.bg_stroke = Stroke::NONE;
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.horizontal(tools);
        });
}

fn tool_key(ui: &mut Ui, p: Palette, title: &str) -> egui::Response {
    control(ui, p, title, ControlKind::Quiet, ControlState::Ready)
}

fn view_options(ui: &mut Ui, p: Palette) {
    ui.checkbox(&mut false, "Glyphs [G]");
    choice(
        ui,
        "Vector component",
        "Magnitude",
        &["Magnitude", "X", "Y", "Z"],
    );
    key(ui, p, "Camera [C]");
    key(ui, p, "Cancel [X]");
}

fn choice(ui: &mut Ui, id: &str, text: &str, items: &[&str]) {
    let response = egui::ComboBox::from_id_salt(id)
        .width(76.0)
        .selected_text(text)
        .show_ui(ui, |ui| {
            for item in items {
                let _ = ui.selectable_label(*item == text, *item);
            }
        })
        .response;
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_label(id));
}

fn transport(ui: &mut Ui, p: Palette, compact: bool) {
    let ctx = ui.ctx().clone();
    let id = Id::unique("console_frame");
    let mut frame = ctx.data(|data| data.get_temp::<usize>(id)).unwrap_or(24);
    let mut playing = ctx
        .data(|data| data.get_temp::<bool>(id.with("playing")))
        .unwrap_or(false);
    ui.horizontal_centered(|ui| {
        ui.vertical(|ui| {
            ui.label(
                RichText::new(format!("{:.3} s", (frame - 1) as f64 * 0.02))
                    .monospace()
                    .size(24.0),
            );
            ui.label(
                RichText::new(format!("FRAME {frame:02} / 51"))
                    .monospace()
                    .small()
                    .color(p.secondary),
            );
        });
        ui.separator();
        if key(ui, p, "|<").on_hover_text("First frame").clicked() {
            frame = 1;
        }
        if key(ui, p, "<").on_hover_text("Previous frame [").clicked() {
            frame = frame.saturating_sub(1).max(1);
        }
        if key(ui, p, if playing { "Pause" } else { "Play" })
            .on_hover_text("Space")
            .clicked()
        {
            playing = !playing;
        }
        if key(ui, p, ">").on_hover_text("Next frame ]").clicked() {
            frame = (frame + 1).min(51);
        }

        let rail_width = (ui.available_width() - if compact { 68.0 } else { 140.0 }).max(80.0);
        ui.scope_builder(egui::UiBuilder::new(), |ui| {
            ui.set_width(rail_width);
            frame_fader(ui, p, &mut frame, rail_width - 8.0, compact);
        });
        ui.menu_button(if compact { "Time" } else { "Time settings" }, |ui| {
            ui.checkbox(&mut true, "Loop");
            choice(ui, "Seek mode", "Physical", &["Physical", "Index"]);
            field(ui, "Physical time", "0.460", 108.0);
            key(ui, p, "Seek");
            key(ui, p, "Quality [M]");
            ui.add_enabled(false, egui::Button::new("Linear Interp"));
        });
    });
    ctx.data_mut(|data| {
        data.insert_temp(id, frame);
        data.insert_temp(id.with("playing"), playing);
    });
}

pub fn frame_fader(ui: &mut Ui, p: Palette, frame: &mut usize, width: f32, compact: bool) {
    let mut response = ui.allocate_response(vec2(width, 42.0), Sense::click_and_drag());
    let tick_rect = Rect::from_min_size(
        response.rect.min + vec2(5.0, 13.0),
        vec2(response.rect.width() - 10.0, 25.0),
    );
    if (response.clicked() || response.dragged())
        && let Some(pointer) = response.interact_pointer_pos()
    {
        *frame = (((pointer.x - tick_rect.left()) / tick_rect.width()).clamp(0.0, 1.0) * 50.0)
            .round() as usize
            + 1;
        response.mark_changed();
    }
    if response.has_focus() {
        let step = ui.input(|i| {
            i.key_pressed(egui::Key::ArrowRight) as isize
                - i.key_pressed(egui::Key::ArrowLeft) as isize
        });
        if step != 0 {
            *frame = frame.saturating_add_signed(step).clamp(1, 51);
            response.mark_changed();
        }
    }
    use egui::accesskit::{Action, ActionData};
    let request = ui.input(|i| {
        if let Some(request) = i
            .accesskit_action_requests(response.id, Action::SetValue)
            .last()
            && let Some(ActionData::NumericValue(value)) = request.data
            && value.is_finite()
        {
            return Some(value.round().clamp(1.0, 51.0) as usize);
        }
        let increase = i
            .accesskit_action_requests(response.id, Action::Increment)
            .count() as isize;
        let decrease = i
            .accesskit_action_requests(response.id, Action::Decrement)
            .count() as isize;
        if increase != decrease {
            Some(
                frame
                    .saturating_add_signed(increase - decrease)
                    .clamp(1, 51),
            )
        } else {
            None
        }
    });
    if let Some(request) = request {
        *frame = request;
        response.mark_changed();
    }
    response.widget_info(|| egui::WidgetInfo::slider(true, *frame as f64, "Physical time frame"));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_min_numeric_value(1.0);
        node.set_max_numeric_value(51.0);
        node.set_numeric_value_step(1.0);
        node.add_action(Action::SetValue);
        if *frame < 51 {
            node.add_action(Action::Increment);
        }
        if *frame > 1 {
            node.add_action(Action::Decrement);
        }
    });
    let spec = Calibration::new(
        if compact { 2 } else { 5 },
        if compact { 25 } else { 10 },
        (*frame - 1) as f32 / 50.0,
    );
    let ticks: &[&str] = if compact {
        &["0.00", "0.50", "1.00 s"]
    } else {
        &["0.00", "0.20", "0.40", "0.60", "0.80", "1.00 s"]
    };
    spec.paint(
        ui.painter(),
        tick_rect,
        p,
        ticks,
        egui::TextStyle::Monospace.resolve(ui.style()),
    );
    let x = spec.marker_x(tick_rect);
    ui.painter().rect_filled(
        Rect::from_center_size(pos2(x, tick_rect.top() - 4.0), vec2(10.0, 12.0)),
        1,
        p.accent,
    );
    focus_ring(ui, &response, p);
}

fn pipeline_controls(ui: &mut Ui, p: Palette, narrow: bool) {
    ui.horizontal(|ui| {
        emphasis_label(ui, "Execution", Metrics::BODY);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new("REV 011")
                    .monospace()
                    .small()
                    .color(p.secondary),
            )
        });
    });
    ui.separator();
    for (i, (node, state)) in [
        ("frames.pvd", "Current"),
        ("Extract Surface", "Current"),
        ("Slice Plane", "Draft"),
        ("Point Probe", "Current"),
    ]
    .into_iter()
    .enumerate()
    {
        tree_row(ui, p, node, state, i == 2, i != 0);
    }
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        ui.menu_button("Slice actions", |ui| {
            for action in ["Move earlier", "Move later", "Remove"] {
                let _ = ui.button(action);
            }
        });
        ui.menu_button("Add filter", |ui| {
            for action in [
                "Extract Surface",
                "Slice Plane",
                "Isosurface Contour",
                "Cell Threshold",
                "Point Probe",
            ] {
                let _ = ui.button(action);
            }
        });
    });
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        control(
            ui,
            p,
            "Run Exact",
            ControlKind::Primary,
            ControlState::Ready,
        )
        .on_hover_text(display_shortcut(ui.ctx(), "Ctrl/Cmd+Enter"));
        control(ui, p, "Preview", ControlKind::Quiet, ControlState::Ready);
    });
    if !narrow {
        ui.weak("Draft edits are excluded from the displayed revision.");
    }
}

pub fn tree_row(ui: &mut Ui, p: Palette, label: &str, state: &str, selected: bool, indent: bool) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), Metrics::ROW), Sense::hover());
    if selected {
        ui.painter().rect_filled(row, 0, p.selected);
        ui.painter()
            .vline(row.left() + 1.0, row.y_range(), Stroke::new(2.0, p.accent));
    }
    let text = row.shrink2(vec2(5.0, 1.0));
    let name_rect = Rect::from_min_max(
        text.min + vec2(if indent { 11.0 } else { 0.0 }, 0.0),
        pos2(text.right() - 70.0, text.bottom()),
    );
    let response = ui
        .scope_builder(
            egui::UiBuilder::new()
                .max_rect(name_rect)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.add(
                    egui::Button::new(RichText::new(label).color(p.ink))
                        .frame(false)
                        .selected(selected),
                )
            },
        )
        .inner;
    focus_ring(ui, &response, p);
    let mark = pos2(text.right() - 58.0, text.center().y);
    if state == "Draft" {
        ui.painter().add(egui::Shape::convex_polygon(
            vec![
                mark - vec2(0.0, 4.0),
                mark + vec2(4.0, 0.0),
                mark + vec2(0.0, 4.0),
                mark - vec2(4.0, 0.0),
            ],
            p.accent,
            Stroke::NONE,
        ));
    } else {
        ui.painter()
            .circle_stroke(mark, 3.2, Stroke::new(1.0, p.secondary));
    }
    ui.put(
        Rect::from_min_max(pos2(mark.x + 9.0, text.top()), text.max),
        egui::Label::new(
            RichText::new(state)
                .monospace()
                .small()
                .color(if state == "Draft" {
                    p.accent
                } else {
                    p.secondary
                }),
        )
        .halign(Align::Min),
    );
}

fn probe_readout(ui: &mut Ui, p: Palette) {
    ui.label(
        RichText::new("PROBE / POINT PRESSURE")
            .monospace()
            .small()
            .color(p.secondary),
    );
    ui.horizontal(|ui| {
        ui.add(
            egui::Label::new(
                RichText::new(format!("{:.3}", instrument::PROBE_VALUE_PA))
                    .monospace()
                    .size(27.0)
                    .strong(),
            )
            .extend(),
        );
        ui.label(RichText::new("Pa").monospace());
    });
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
    Calibration::new(2, 6, instrument::PROBE_FRACTION).paint(
        ui.painter(),
        rect.shrink2(vec2(2.0, 4.0)),
        p,
        &["101200", "101800", "102400"],
        egui::TextStyle::Monospace.resolve(ui.style()),
    );
    ui.add_space(8.0);
    aligned_values(
        ui,
        [
            ("Sample", "048 271"),
            ("Quality", "Exact"),
            ("Source", "f64 / rev 011"),
        ],
    );
}

fn aligned_values<const N: usize>(ui: &mut Ui, values: [(&str, &str); N]) {
    for (key, value) in values {
        ui.horizontal(|ui| {
            if !key.is_empty() {
                field_label(ui, key, vec2(74.0, 20.0));
            }
            ui.monospace(value);
        });
    }
}

pub fn pipeline_page(ui: &mut Ui, p: Palette) {
    section(ui, "Pipeline");
    field(ui, "Filter search", "", 220.0);
    ui.add_space(12.0);
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(Rect::from_min_size(ui.cursor().min, vec2(540.0, 260.0))),
        |ui| {
            ui.set_width(540.0);
            pipeline_controls(ui, p, false);
        },
    );
}

pub fn inspector_page(ui: &mut Ui, p: Palette) {
    section(ui, "Inspector");
    ui.horizontal(|ui| {
        control(
            ui,
            p,
            "Parameters",
            ControlKind::Segment,
            ControlState::Ready,
        );
        control(
            ui,
            p,
            "Data & Probe",
            ControlKind::Segment,
            ControlState::Selected,
        );
    });
    ui.columns(2, |cols| {
        group(&mut cols[0], "Quantitative pick", |ui| {
            probe_readout(ui, p);
            aligned_values(ui, [("X", "0.421 m"), ("Y", "0.280 m"), ("Z", "0.135 m")]);
        });
        group(&mut cols[1], "Dataset metadata", |ui| {
            aligned_values(
                ui,
                [
                    ("Format", "VTK time series"),
                    ("Points", "254 160"),
                    ("Cells", "247 996"),
                ],
            );
            ui.weak("Stored source arrays");
        });
    });
    group(ui, "Parameters · Slice Plane", |ui| {
        field(ui, "Point scalar field", "pressure", 216.0);
        field(ui, "Normal", "1.000   0.000   0.000", 216.0);
        field(ui, "Offset (m)", "0.420", 216.0);
        ui.horizontal(|ui| {
            control(
                ui,
                p,
                "Run Exact",
                ControlKind::Primary,
                ControlState::Ready,
            );
            control(ui, p, "Preview", ControlKind::Quiet, ControlState::Ready);
        });
    });
    ui.weak("Runtime & GPU · Metal");
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::accesskit::{Action, ActionData, ActionRequest};
    use isogaze_desktop::design::FontSet;

    #[test]
    fn fader_reports_bounds_and_snaps_accessibility_requests() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        Theme::Light.install(&ctx, &FontSet::default());
        let mut frame = 24;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            frame_fader(ui, Theme::Light.palette(), &mut frame, 400.0, false);
        });
        output.textures_delta.clear();
        let update = output
            .platform_output
            .accesskit_update
            .expect("fader semantics");
        let (id, node) = update
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some("Physical time frame"))
            .expect("named frame fader");
        assert_eq!(node.numeric_value(), Some(24.0));
        assert_eq!(node.min_numeric_value(), Some(1.0));
        assert_eq!(node.max_numeric_value(), Some(51.0));
        assert_eq!(node.numeric_value_step(), Some(1.0));
        let input = egui::RawInput {
            events: vec![egui::Event::AccessKitActionRequest(ActionRequest {
                action: Action::SetValue,
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node: *id,
                data: Some(ActionData::NumericValue(27.6)),
            })],
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            frame_fader(ui, Theme::Light.palette(), &mut frame, 400.0, false);
        });
        output.textures_delta.clear();
        assert_eq!(frame, 28);
    }
}
