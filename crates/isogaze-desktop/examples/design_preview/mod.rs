mod instrument;
mod review;
mod specimens;

use eframe::egui::{self, Frame, Margin, RichText, Stroke, Ui};
use isogaze_desktop::design::{Control, ControlState, Metrics, Palette, Theme, measurement};
use isogaze_desktop::workspace::COMMAND_PALETTE_ENTRIES;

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
}

impl Screen {
    pub const ALL: [Self; 14] = [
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
    ];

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
        }
    }
}

pub fn draw(ui: &mut Ui, screen: Screen, theme: Theme) {
    let palette = theme.palette();
    let compact = ui.available_width() < 1000.0;
    if screen == Screen::Gallery {
        egui::CentralPanel::default()
            .show(ui, |ui| specimens::gallery(ui, palette, theme, compact));
        return;
    }
    egui::Panel::top("design_toolbar")
        .frame(strip(palette.chassis))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Isogaze").strong().size(Metrics::HEADING));
                ui.separator();
                ui.label("Elbow flow");
                ui.separator();
                buttons(
                    ui,
                    palette,
                    &["Open…", "Native Picker", "Add Filter", "Undo", "Redo"],
                );
                if compact {
                    ui.menu_button("File…", |ui| {
                        buttons(ui, palette, &["Save", "Reopen", "Export"]);
                    });
                } else {
                    buttons(ui, palette, &["Save", "Reopen", "Export"]);
                }
                buttons(
                    ui,
                    palette,
                    &[
                        "Commands",
                        "Layout",
                        if theme == Theme::Dark {
                            "Dark"
                        } else {
                            "Light"
                        },
                    ],
                );
            });
        });
    egui::Panel::bottom("design_tasks")
        .frame(strip(palette.chassis))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                button(
                    ui,
                    palette,
                    if screen == Screen::Tasks {
                        "Hide Tasks [J]"
                    } else {
                        "Show Tasks [J]"
                    },
                    ControlState::Ready,
                );
                ui.monospace("3 jobs");
                ui.separator();
                ui.label("Running · Solve");
                ui.monospace("rev 012");
                button(ui, palette, "Cancel [X]", ControlState::Ready);
            });
            if screen == Screen::Tasks {
                tasks(ui);
            }
        });
    egui::Panel::bottom("design_time")
        .frame(strip(palette.panel))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.vertical(|ui| {
                    isogaze_desktop::design::time_index(ui, palette, 24, 51, "0.460", "s");
                });
                ui.separator();
                buttons(ui, palette, &["|<", "< [", "Play", "> ]"]);
                let mut looping = true;
                ui.checkbox(&mut looping, "Loop");
                let mut frame = 23;
                ui.scope(|ui| {
                    ui.spacing_mut().slider_width = if compact { 64.0 } else { 100.0 };
                    isogaze_desktop::design::time_slider(
                        ui,
                        palette,
                        egui::Slider::new(&mut frame, 0..=50).show_value(false),
                        true,
                    );
                });
                ui.menu_button("Physical…", |ui| {
                    buttons(ui, palette, &["Physical", "Index"])
                });
                buttons(ui, palette, &["Seek", "Quality: Exact"]);
            });
        });
    egui::Panel::top("design_dock_tabs")
        .frame(strip(palette.chassis))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let active = match screen {
                    Screen::Tasks | Screen::Commands | Screen::Open => Screen::Viewport,
                    _ => screen,
                };
                let primary = [
                    Screen::Viewport,
                    Screen::Catalog,
                    Screen::Pipeline,
                    Screen::Inspector,
                    Screen::Plot,
                    Screen::Analysis,
                ];
                let evidence = [
                    Screen::Status,
                    Screen::Report,
                    Screen::Compare,
                    Screen::Agent,
                ];
                for tab in primary {
                    tab_button(ui, palette, tab, active);
                }
                if compact {
                    let label = if evidence.contains(&active) {
                        active.title()
                    } else {
                        "Evidence"
                    };
                    ui.menu_button(format!("{label}…"), |ui| {
                        for tab in evidence {
                            tab_button(ui, palette, tab, active);
                        }
                    });
                } else {
                    ui.separator();
                    for tab in evidence {
                        tab_button(ui, palette, tab, active);
                    }
                }
            });
        });
    let scene = matches!(
        screen,
        Screen::Viewport | Screen::Tasks | Screen::Commands | Screen::Open
    );
    if scene && !compact {
        egui::Panel::left("design_pipeline")
            .default_size(212.0)
            .frame(strip(palette.panel))
            .show(ui, |ui| {
                instrument::pipeline(ui, palette, true);
            });
        egui::Panel::right("design_inspector")
            .default_size(236.0)
            .frame(strip(palette.panel))
            .show(ui, |ui| {
                instrument::inspector(ui, palette, true);
            });
    }
    egui::CentralPanel::default()
        .frame(strip(palette.panel))
        .show(ui, |ui| {
            if scene {
                instrument::viewport(ui, palette, compact);
                return;
            }
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| match screen {
                    Screen::Catalog => instrument::catalog(ui, palette),
                    Screen::Pipeline => instrument::pipeline(ui, palette, false),
                    Screen::Inspector => instrument::inspector(ui, palette, false),
                    Screen::Plot => instrument::plot(ui, palette, compact),
                    Screen::Analysis => instrument::analysis(ui, palette),
                    Screen::Status => review::status(ui, palette, compact),
                    Screen::Report => review::report(ui, palette, compact),
                    Screen::Compare => review::compare(ui, palette, compact),
                    Screen::Agent => review::agent(ui, palette, compact),
                    _ => unreachable!(),
                });
        });
    if screen == Screen::Commands {
        commands(ui, palette);
    }
    if screen == Screen::Open {
        open(ui, palette);
    }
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

fn tab_button(ui: &mut Ui, colors: Palette, screen: Screen, active: Screen) {
    button(
        ui,
        colors,
        screen.title(),
        if screen == active {
            ControlState::Selected
        } else {
            ControlState::Ready
        },
    );
}

fn group(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    ui.add_space(Metrics::GAP);
    ui.strong(title);
    ui.separator();
    add(ui);
}

fn field(ui: &mut Ui, title: &str, initial: &str, width: f32) -> egui::Response {
    let mut value = initial.to_owned();
    ui.horizontal_wrapped(|ui| {
        let label = ui.label(title);
        ui.add_sized(
            [width.min(ui.available_width().max(108.0)), Metrics::CONTROL],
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
    overlay(ui, colors, "Command Palette", 488.0, |ui| {
        let search = field(ui, "Command", "run", 360.0);
        search.request_focus();
        ui.separator();
        for (index, item) in COMMAND_PALETTE_ENTRIES
            .iter()
            .filter(|item| item.label.starts_with("Run"))
            .enumerate()
        {
            ui.horizontal_wrapped(|ui| {
                button(
                    ui,
                    colors,
                    item.label,
                    if index == 0 {
                        ControlState::Selected
                    } else {
                        ControlState::Ready
                    },
                );
                ui.monospace(item.shortcut);
            });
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

fn tasks(ui: &mut Ui) {
    ui.separator();
    for (job, detail, timing) in [
        ("Solve", "Running · Exact · rev 012", "Elapsed 6.24 s"),
        (
            "Import elbow",
            "Complete · Exact · rev 011",
            "Read 84.0 MiB",
        ),
        (
            "Slice plane",
            "Cancelled · Preview · rev 010",
            "Elapsed 0.19 s",
        ),
    ] {
        ui.horizontal_wrapped(|ui| {
            ui.strong(job);
            ui.label(detail);
            ui.monospace(timing);
        });
    }
    ui.separator();
    measurement(ui, "Memory", "284", "MiB");
    ui.weak("Metal device · retained output rev 011");
}
