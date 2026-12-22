use std::path::PathBuf;

use eframe::egui;
use isogaze_pipeline::{
    ResultCurrency, StageEntryStatus, StageInspectionState, StageName, StageRun, StageStoreSnapshot,
};

const MAX_DISPLAY_TEXT: usize = 240;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipelineStatusAction {
    None,
    Refresh(PathBuf),
}

#[derive(Debug, Clone, Default)]
pub struct PipelineStatusState {
    pub project_path: Option<PathBuf>,
    pub snapshot: Option<StageStoreSnapshot>,
    pub live_runs: Vec<StageRun>,
    pub unfinished_run: bool,
    pub loading: bool,
    pub error: Option<String>,
    pub selected_stage: usize,
}

impl PipelineStatusState {
    pub fn set_loading(&mut self, path: PathBuf) {
        self.project_path = Some(path);
        self.loading = true;
        self.error = None;
    }

    pub fn apply_snapshot(
        &mut self,
        project_path: PathBuf,
        snapshot: StageStoreSnapshot,
        unfinished_run: bool,
    ) {
        self.project_path = Some(project_path);
        self.snapshot = Some(snapshot);
        self.unfinished_run = unfinished_run;
        self.loading = false;
        self.error = None;
    }

    pub fn apply_error(&mut self, error: String) {
        self.loading = false;
        self.error = Some(sanitize_text(&error));
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) -> PipelineStatusAction {
        let mut action = PipelineStatusAction::None;

        ui.horizontal_wrapped(|ui| {
            ui.heading("Pipeline Status");
            if let Some(path) = &self.project_path {
                let btn = ui.button("Refresh");
                ctx.accesskit_node_builder(btn.id, |node| {
                    node.set_label("Refresh pipeline status");
                });
                if btn.clicked() && !self.loading {
                    action = PipelineStatusAction::Refresh(path.clone());
                }
            }
        });

        if let Some(path) = &self.project_path {
            ui.weak(format!("Project: {}", path.display()));
        } else {
            ui.weak("Open a pipeline project (.isogaze.json) to inspect stage status.");
            return action;
        }

        if self.loading {
            ui.label("[LOADING] Inspecting stage store off the UI thread...");
        }

        if let Some(err) = &self.error {
            ui.colored_label(
                egui::Color32::from_rgb(240, 100, 100),
                format!("[ERROR] {}", sanitize_text(err)),
            );
        }

        if self.unfinished_run {
            ui.colored_label(
                egui::Color32::from_rgb(245, 190, 70),
                "[UNFINISHED] Last pipeline run did not finish; stored verification report is invalidated.",
            );
        }

        let Some(snapshot) = &self.snapshot else {
            return action;
        };

        ui.separator();
        if !snapshot.store_exists {
            ui.label("[--] Stage store has not been created yet (run `isogaze run` to populate).");
        } else if let Some(store_err) = &snapshot.store_error {
            ui.colored_label(
                egui::Color32::from_rgb(240, 100, 100),
                format!("[STORE ERROR] {}", sanitize_text(store_err)),
            );
        } else {
            ui.weak(format!("Stage store: {}", snapshot.store_path.display()));
        }

        match &snapshot.currency {
            ResultCurrency::OutOfDate(reason) => {
                ui.colored_label(
                    egui::Color32::from_rgb(245, 190, 70),
                    format!("[OUT OF DATE] {}", sanitize_text(reason)),
                );
            }
            ResultCurrency::Unknown(reason) => {
                ui.colored_label(
                    egui::Color32::from_rgb(245, 190, 70),
                    format!("[CURRENCY UNKNOWN] {}", sanitize_text(reason)),
                );
            }
            ResultCurrency::Current | ResultCurrency::NoPipeline => {}
        }

        ui.separator();
        egui::ScrollArea::both()
            .id_salt("pipeline_status_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if ui.available_width() >= 520.0 {
                    egui::Grid::new("pipeline_status_grid")
                        .num_columns(6)
                        .striped(true)
                        .spacing([12.0, 6.0])
                        .show(ui, |ui| {
                            ui.strong("Stage");
                            ui.strong("State");
                            ui.strong("Revision");
                            ui.strong("Reuse");
                            ui.strong("Time");
                            ui.strong("Failure Reason");
                            ui.end_row();

                            let is_current = !self.unfinished_run && snapshot.currency.is_current();
                            for (idx, entry) in snapshot.stages.iter().enumerate() {
                                let live = self.live_runs.iter().find(|r| r.stage == entry.stage);
                                let selected = self.selected_stage == idx;
                                let row_btn =
                                    ui.selectable_label(selected, stage_label(entry.stage));
                                ctx.accesskit_node_builder(row_btn.id, |node| {
                                    node.set_label(stage_row_accessible_label(
                                        entry, live, is_current,
                                    ));
                                });
                                if row_btn.clicked() {
                                    self.selected_stage = idx;
                                }

                                let (badge, color) = state_badge(&entry.state, is_current);
                                ui.colored_label(color, badge);

                                let sig_short = entry
                                    .signature
                                    .as_deref()
                                    .map(|s| {
                                        let prefix: String = s.chars().take(8).collect();
                                        format!("v{} ({prefix})", entry.code_revision)
                                    })
                                    .unwrap_or_else(|| format!("v{}", entry.code_revision));
                                ui.label(sig_short);

                                let reuse_text = match live {
                                    Some(run) if run.reused => "Reused",
                                    Some(_) => "Computed",
                                    None => match entry.state {
                                        StageInspectionState::Completed => "Stored",
                                        _ => "—",
                                    },
                                };
                                ui.label(reuse_text);

                                let wall_ms = live.map(|r| r.wall_ms).or(entry.wall_ms);
                                let time_text = wall_ms
                                    .map(|ms| format!("{ms} ms"))
                                    .unwrap_or_else(|| "—".to_string());
                                ui.label(time_text);

                                let reason = entry
                                    .failure_reason
                                    .as_deref()
                                    .or(match &entry.state {
                                        StageInspectionState::OutOfDate(r)
                                        | StageInspectionState::CurrencyUnknown(r)
                                        | StageInspectionState::Damaged(r) => Some(r.as_str()),
                                        _ => None,
                                    })
                                    .map(sanitize_text)
                                    .unwrap_or_else(|| "—".to_string());
                                if entry.failure_reason.is_some()
                                    || matches!(
                                        entry.state,
                                        StageInspectionState::OutOfDate(_)
                                            | StageInspectionState::CurrencyUnknown(_)
                                            | StageInspectionState::Damaged(_)
                                            | StageInspectionState::MissingArtifact
                                    )
                                {
                                    let c = match entry.state {
                                        StageInspectionState::OutOfDate(_)
                                        | StageInspectionState::CurrencyUnknown(_) => {
                                            egui::Color32::from_rgb(245, 190, 70)
                                        }
                                        _ => egui::Color32::from_rgb(240, 100, 100),
                                    };
                                    ui.add(
                                        egui::Label::new(egui::RichText::new(reason).color(c))
                                            .wrap(),
                                    );
                                } else {
                                    ui.weak(reason);
                                }
                                ui.end_row();
                            }
                        });
                } else {
                    let is_current = !self.unfinished_run && snapshot.currency.is_current();
                    for (idx, entry) in snapshot.stages.iter().enumerate() {
                        let live = self.live_runs.iter().find(|r| r.stage == entry.stage);
                        let selected = self.selected_stage == idx;
                        let (badge, color) = state_badge(&entry.state, is_current);
                        ui.horizontal_wrapped(|ui| {
                            ui.strong("Stage:");
                            let row_btn = ui.selectable_label(selected, stage_label(entry.stage));
                            ctx.accesskit_node_builder(row_btn.id, |node| {
                                node.set_label(stage_row_accessible_label(entry, live, is_current));
                            });
                            if row_btn.clicked() {
                                self.selected_stage = idx;
                            }
                            ui.strong("State:");
                            ui.colored_label(color, badge);
                        });
                        let reuse_text = match live {
                            Some(run) if run.reused => "Reused",
                            Some(_) => "Computed",
                            None => match entry.state {
                                StageInspectionState::Completed => "Stored",
                                _ => "—",
                            },
                        };
                        let wall_ms = live.map(|r| r.wall_ms).or(entry.wall_ms);
                        let time_text = wall_ms
                            .map(|ms| format!("{ms} ms"))
                            .unwrap_or_else(|| "—".to_string());
                        ui.label(format!(
                            "Revision: v{} | Reuse: {reuse_text} | Time: {time_text}",
                            entry.code_revision
                        ));
                        ui.separator();
                    }
                }
            });

        action
    }
}

pub fn stage_label(stage: StageName) -> &'static str {
    match stage {
        StageName::Geometry => "Geometry",
        StageName::Mesh => "Mesh",
        StageName::Case => "Case",
        StageName::Solve => "Solve",
        StageName::Verify => "Verify",
    }
}

pub fn state_badge(
    state: &StageInspectionState,
    is_current: bool,
) -> (&'static str, egui::Color32) {
    match state {
        StageInspectionState::Completed => {
            if is_current {
                ("[OK] Completed", egui::Color32::from_rgb(95, 200, 130))
            } else {
                ("[PRIOR] Prior Run", egui::Color32::from_rgb(245, 190, 70))
            }
        }
        StageInspectionState::NotRun => ("[--] Not Run", egui::Color32::from_rgb(160, 165, 175)),
        StageInspectionState::OutOfDate(_) => {
            ("[STALE] Out of Date", egui::Color32::from_rgb(245, 190, 70))
        }
        StageInspectionState::CurrencyUnknown(_) => (
            "[UNKNOWN] Currency Unknown",
            egui::Color32::from_rgb(245, 190, 70),
        ),
        StageInspectionState::Damaged(_) => {
            ("[ERR] Damaged", egui::Color32::from_rgb(240, 100, 100))
        }
        StageInspectionState::MissingArtifact => {
            ("[MISS] Missing", egui::Color32::from_rgb(240, 100, 100))
        }
    }
}

pub fn stage_row_accessible_label(
    entry: &StageEntryStatus,
    live: Option<&StageRun>,
    is_current: bool,
) -> String {
    let (badge, _) = state_badge(&entry.state, is_current);
    let reuse = match live {
        Some(run) if run.reused => "Reused",
        Some(_) => "Computed",
        None => match entry.state {
            StageInspectionState::Completed => "Stored",
            _ => "None",
        },
    };
    let time = live
        .map(|r| r.wall_ms)
        .or(entry.wall_ms)
        .map(|ms| format!("{ms} ms"))
        .unwrap_or_else(|| "no timing".to_string());
    let reason = entry
        .failure_reason
        .as_deref()
        .map(sanitize_text)
        .unwrap_or_else(|| "none".to_string());
    format!(
        "Stage {}, {}, revision {}, reuse {}, time {}, failure {}",
        stage_label(entry.stage),
        badge,
        entry.code_revision,
        reuse,
        time,
        reason
    )
}

fn is_bidi_override(c: char) -> bool {
    matches!(
        c,
        '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}'
    )
}

fn sanitize_text(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .filter(|c| !is_bidi_override(*c))
        .map(|c| if c.is_control() && c != ' ' { ' ' } else { c })
        .collect();
    let total = cleaned.chars().count();
    if total > MAX_DISPLAY_TEXT {
        let mut out: String = cleaned.chars().take(MAX_DISPLAY_TEXT).collect();
        out.push_str(&format!(
            "... [truncated: showing {MAX_DISPLAY_TEXT} of {total} chars]"
        ));
        out
    } else {
        cleaned
    }
}
