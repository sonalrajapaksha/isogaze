mod instrument;
mod review;
mod specimens;
mod workspace;

use eframe::egui::{self, Frame, Margin, Stroke, Ui};
use isogaze_desktop::design::{
    Control, ControlState, Metrics, Palette, Theme, display_shortcut, emphasis_label,
};
use isogaze_desktop::workspace::{PaletteCommand, filter_palette_commands};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Viewport,
    Catalog,
    Pipeline,
    Inspector,
    Plot,
    Analysis,
    Tasks,
    Commands,
    Open,
    Status,
    Report,
    Compare,
    Agent,
    Gallery,
    GallerySurfaces,
    StudySide,
    StudyBench,
    StudyRail,
    Grid,
}

impl Screen {
    pub const ALL: [Self; 15] = [
        Self::Viewport,
        Self::Catalog,
        Self::Pipeline,
        Self::Inspector,
        Self::Plot,
        Self::Analysis,
        Self::Tasks,
        Self::Commands,
        Self::Open,
        Self::Status,
        Self::Report,
        Self::Compare,
        Self::Agent,
        Self::Gallery,
        Self::GallerySurfaces,
    ];

    pub const STUDIES: [Self; 3] = [Self::StudySide, Self::StudyBench, Self::StudyRail];

    pub fn title(self) -> &'static str {
        match self {
            Self::Viewport => "3D Viewport",
            Self::Catalog => "Catalog",
            Self::Pipeline => "Pipeline",
            Self::Inspector => "Inspector",
            Self::Plot => "Plot",
            Self::Analysis => "Analysis & Export",
            Self::Tasks => "Tasks & Diagnostics",
            Self::Commands => "Command Palette",
            Self::Open => "Open Dataset",
            Self::Status => "Pipeline Status",
            Self::Report => "Verification Report",
            Self::Compare => "Iteration Comparison",
            Self::Agent => "Agent Review",
            Self::Gallery => "Component Gallery",
            Self::GallerySurfaces => "Structure Gallery",
            Self::StudySide => "Side bay",
            Self::StudyBench => "Bench console",
            Self::StudyRail => "Retractable rail",
            Self::Grid => "Grid overlay",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::Viewport => "workspace",
            Self::Catalog => "catalog",
            Self::Pipeline => "pipeline",
            Self::Inspector => "inspector",
            Self::Plot => "plot",
            Self::Analysis => "analysis",
            Self::Tasks => "tasks",
            Self::Commands => "commands",
            Self::Open => "open",
            Self::Status => "pipeline-status",
            Self::Report => "verification-report",
            Self::Compare => "iteration-comparison",
            Self::Agent => "agent-review",
            Self::Gallery => "gallery",
            Self::GallerySurfaces => "gallery-surfaces",
            Self::StudySide => "01-side-bay",
            Self::StudyBench => "02-bench-console",
            Self::StudyRail => "03-retractable-rail",
            Self::Grid => "grid-overlay",
        }
    }
}

pub fn draw(ui: &mut Ui, screen: Screen, theme: Theme) {
    let p = theme.palette();
    let compact = ui.available_width() < 1000.0;
    if Screen::STUDIES.contains(&screen) {
        workspace::study(ui, screen, p);
        return;
    }
    if screen == Screen::GallerySurfaces {
        egui::CentralPanel::default().show(ui, |ui| specimens::surfaces(ui, p, compact));
        return;
    }
    if screen == Screen::Gallery {
        egui::CentralPanel::default().show(ui, |ui| specimens::gallery(ui, p, theme, compact));
        return;
    }

    let scene = matches!(
        screen,
        Screen::Viewport | Screen::Tasks | Screen::Open | Screen::Commands
    );
    workspace::command_bar(ui, p, theme, scene, compact);
    if scene {
        workspace::show(ui, p, theme, compact, screen == Screen::Tasks);
    } else {
        egui::CentralPanel::default()
            .frame(strip(p.panel))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_max_width(ui.available_width().min(1152.0));
                        match screen {
                            Screen::Catalog => instrument::catalog(ui, p),
                            Screen::Pipeline => workspace::pipeline_page(ui, p),
                            Screen::Inspector => workspace::inspector_page(ui, p),
                            Screen::Plot => instrument::plot(ui, p, compact),
                            Screen::Analysis => instrument::analysis(ui, p),
                            Screen::Status => review::status(ui, p, compact),
                            Screen::Report | Screen::Grid => {
                                review::report(ui, p, compact, screen == Screen::Grid)
                            }
                            Screen::Compare => review::compare(ui, p, compact),
                            Screen::Agent => review::agent(ui, p, compact),
                            _ => unreachable!(),
                        }
                    });
            });
    }
    if screen == Screen::Commands {
        commands(ui, p);
    }
    if screen == Screen::Open {
        open(ui, p);
    }
}

pub fn select_screen(ui: &Ui, screen: Screen) {
    ui.ctx()
        .data_mut(|data| data.insert_temp(egui::Id::unique("screen_request"), Some(screen)));
}

fn strip(fill: egui::Color32) -> Frame {
    Frame::new()
        .fill(fill)
        .inner_margin(Margin::symmetric(12, 8))
}

fn button(ui: &mut Ui, colors: Palette, label: &str, state: ControlState) -> egui::Response {
    Control { label, state }.show(ui, colors)
}

fn buttons(ui: &mut Ui, colors: Palette, labels: &[&str]) {
    for label in labels {
        button(ui, colors, label, ControlState::Ready);
    }
}

fn group(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    ui.add_space(Metrics::GAP);
    emphasis_label(ui, title, Metrics::SECTION);
    ui.separator();
    add(ui);
}

fn field(ui: &mut Ui, title: &str, initial: &str, width: f32) -> egui::Response {
    let mut value = initial.to_owned();
    ui.horizontal(|ui| {
        let label =
            isogaze_desktop::design::field_label(ui, title, egui::vec2(132.0, Metrics::CONTROL));
        ui.add_sized(
            [width.min(ui.available_width()), Metrics::CONTROL],
            egui::TextEdit::singleline(&mut value),
        )
        .labelled_by(label.id)
    })
    .inner
}

fn overlay(ui: &Ui, colors: Palette, title: &str, width: f32, add: impl FnOnce(&mut Ui)) {
    egui::Window::new(title)
        .fixed_size([width, 240.0])
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .frame(strip(colors.panel).stroke(Stroke::new(1.0, colors.edge)))
        .collapsible(false)
        .show(ui.ctx(), add);
}

fn commands(ui: &Ui, colors: Palette) {
    overlay(ui, colors, "Command Palette", 528.0, |ui| {
        let query_id = egui::Id::unique("preview_command_query");
        let mut query = ui
            .ctx()
            .data(|data| data.get_temp::<String>(query_id))
            .unwrap_or_else(|| "run".to_owned());
        let first_show = !ui
            .ctx()
            .data(|data| data.get_temp::<bool>(query_id.with("opened")))
            .unwrap_or(false);
        let response = ui.add_sized(
            [ui.available_width(), 32.0],
            egui::TextEdit::singleline(&mut query).hint_text("Search commands"),
        );
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_label("Command palette search"));
        if first_show {
            response.request_focus();
        }
        ui.ctx().data_mut(|data| {
            data.insert_temp(query_id, query.clone());
            data.insert_temp(query_id.with("opened"), true);
        });
        let matches = filter_palette_commands(&query);
        let mut chosen = None;
        ui.separator();
        egui::ScrollArea::vertical()
            .max_height(220.0)
            .show(ui, |ui| {
                for (index, item) in matches.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if button(
                            ui,
                            colors,
                            item.label,
                            if index == 0 {
                                ControlState::Selected
                            } else {
                                ControlState::Ready
                            },
                        )
                        .clicked()
                        {
                            chosen = Some(item.command);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.monospace(display_shortcut(ui.ctx(), item.shortcut))
                        });
                    });
                }
                if matches.is_empty() {
                    ui.weak("No matching commands");
                }
            });
        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            chosen = matches.first().map(|item| item.command);
        }
        if let Some(command) = chosen {
            let destination = match command {
                PaletteCommand::OpenDialog | PaletteCommand::OpenNativePicker => Screen::Open,
                PaletteCommand::RunExactWorkflow
                | PaletteCommand::SaveProject
                | PaletteCommand::ReopenProject
                | PaletteCommand::ExportExact => Screen::Analysis,
                PaletteCommand::RunExactGraph
                | PaletteCommand::RunPreviewGraph
                | PaletteCommand::AddSliceFilter
                | PaletteCommand::AddSurfaceFilter
                | PaletteCommand::AddThresholdFilter
                | PaletteCommand::AddProbeFilter
                | PaletteCommand::AddContourFilter => Screen::Pipeline,
                PaletteCommand::ToggleTasksDrawer | PaletteCommand::CancelActiveJob => {
                    Screen::Tasks
                }
                PaletteCommand::FocusPipelineStatus => Screen::Status,
                PaletteCommand::FocusVerificationReport => Screen::Report,
                PaletteCommand::FocusIterationComparison => Screen::Compare,
                PaletteCommand::FocusAgentReview => Screen::Agent,
                _ => Screen::Viewport,
            };
            select_screen(ui, destination);
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            select_screen(ui, Screen::Viewport);
        }
        ui.add_space(Metrics::GAP);
        ui.weak("Enter  Run first match    ·    Esc  Dismiss");
    });
}

fn open(ui: &Ui, colors: Palette) {
    overlay(ui, colors, "Open Dataset", 520.0, |ui| {
        field(ui, "Path", "/cases/elbow/frames.pvd", 315.0).request_focus();
        ui.horizontal_wrapped(|ui| buttons(ui, colors, &["Open", "OS Picker…"]));
        ui.weak("Detected: VTK time series (.pvd)");
        group(ui, "Recent datasets", |ui| {
            buttons(
                ui,
                colors,
                &["/cases/elbow/frames.pvd", "/cases/cantilever/result.vtu"],
            );
        });
        group(ui, "Missing files", |ui| {
            ui.label("/archive/channel/frames.pvd");
            ui.horizontal_wrapped(|ui| buttons(ui, colors, &["Locate…", "Remove"]));
        });
    });
}
