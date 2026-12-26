use eframe::egui;

use super::chrome::{panel_palette, ui_control};
use super::wording;
use super::work_areas::{ReviewTab, SetUpTab, WorkArea};
use super::*;
use crate::design::{Control, ControlKind, ControlState, Metrics, emphasis_label};
use crate::studio::StudioAction;

impl DesktopTabViewer<'_> {
    pub(super) fn ui_model_area(&mut self, ui: &mut egui::Ui, open_project: Option<&Path>) {
        let project = self.shown_project.or(open_project);
        let action = self.studio.ui(ui, *self.viewport_background, project);
        self.area_state.review_tab = match action {
            None => return,
            Some(StudioAction::ReviewProposal) => ReviewTab::Agent,
            Some(StudioAction::ReviewEntry(entry)) => {
                if let Some(project) = project {
                    self.product_panel.show(project.to_path_buf(), entry);
                }
                ReviewTab::Requirements
            }
        };
        self.area_state.active = WorkArea::Review;
    }

    pub(super) fn ui_setup_area(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let palette = panel_palette(ui);
        ui.horizontal(|ui| {
            for tab in SetUpTab::ALL {
                let state = if self.area_state.setup_tab == tab {
                    ControlState::Selected
                } else {
                    ControlState::Ready
                };
                if (Control {
                    label: tab.label(),
                    state,
                })
                .show_kind(ui, palette, ControlKind::Tab)
                .clicked()
                {
                    self.area_state.setup_tab = tab;
                }
            }
        });
        ui.separator();
        match self.area_state.setup_tab {
            SetUpTab::Status => {
                let act = self.pipeline_status.ui(ui, ctx);
                if act != PipelineStatusAction::None {
                    self.actions.pipeline_action = Some(act);
                }
            }
            SetUpTab::Convergence => {
                let act = self.convergence_assistant.ui(ui, ctx);
                if act != ConvergenceAssistantAction::None {
                    self.actions.convergence_action = Some(act);
                }
            }
            SetUpTab::Materials => self.material_panel.ui(ui, palette),
            SetUpTab::Catalog => self.ui_catalog(ui, ctx),
            SetUpTab::Export => self.ui_analysis(ui),
        }
    }

    pub(super) fn ui_review_area(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let palette = panel_palette(ui);
        ui.horizontal(|ui| {
            for tab in ReviewTab::ALL {
                let state = if self.area_state.review_tab == tab {
                    ControlState::Selected
                } else {
                    ControlState::Ready
                };
                if (Control {
                    label: tab.label(),
                    state,
                })
                .show_kind(ui, palette, ControlKind::Tab)
                .clicked()
                {
                    self.area_state.review_tab = tab;
                }
            }
        });
        ui.separator();
        self.ui_review_tab_body(ui, ctx, self.area_state.review_tab, false);
    }

    pub(super) fn ui_right_drawer(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if !self.area_state.right_drawer_open || self.area_state.active == WorkArea::Review {
            return;
        }
        let palette = panel_palette(ui);
        egui::Panel::right("isogaze_right_drawer")
            .resizable(true)
            .default_size(340.0)
            .min_size(260.0)
            .frame(
                egui::Frame::new()
                    .fill(palette.panel)
                    .inner_margin(egui::Margin::same(Metrics::GAP as i8)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for tab in ReviewTab::ALL {
                        let state = if self.area_state.right_drawer_tab == tab {
                            ControlState::Selected
                        } else {
                            ControlState::Ready
                        };
                        if (Control {
                            label: tab.label(),
                            state,
                        })
                        .show_kind(ui, palette, ControlKind::Segment)
                        .clicked()
                        {
                            self.area_state.right_drawer_tab = tab;
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui_control(ui, "Close", ControlKind::Quiet, true)
                            .on_hover_text("Close review panel")
                            .clicked()
                        {
                            self.area_state.right_drawer_open = false;
                        }
                    });
                });
                ui.separator();
                self.ui_review_tab_body(ui, ctx, self.area_state.right_drawer_tab, true);
            });
    }

    fn ui_review_tab_body(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tab: ReviewTab,
        for_viewport: bool,
    ) {
        match tab {
            ReviewTab::Evidence => {
                let report_matches = !for_viewport
                    || self.shown_project.is_some_and(|project| {
                        self.verification_panel.project_path.as_deref() == Some(project)
                    });
                if self.active_dataset.is_some()
                    && (!report_matches
                        || self.verification_panel.shown.is_none()
                            && !self.verification_panel.loading)
                {
                    self.ui_unverified_file_evidence(ui);
                } else {
                    let act = self.verification_panel.ui(ui, ctx);
                    if act != VerificationPanelAction::None {
                        self.actions.verification_action = Some(act);
                    }
                }
            }
            ReviewTab::Comparison => {
                let act = self.comparison_panel.ui(ui, ctx);
                if act != ComparisonPanelAction::None {
                    self.actions.comparison_action = Some(act);
                }
            }
            ReviewTab::Requirements => self.product_panel.ui(ui, ctx),
            ReviewTab::Capabilities => self.capability_panel.ui(ui),
            ReviewTab::Agent => {
                let act = self.proposal_review.ui(ui, ctx);
                if act != ProposalReviewAction::None {
                    self.actions.proposal_action = Some(act);
                }
            }
        }
    }

    fn ui_unverified_file_evidence(&mut self, ui: &mut egui::Ui) {
        let palette = panel_palette(ui);
        egui::ScrollArea::vertical()
            .id_salt("unverified_evidence_scroll")
            .show(ui, |ui| {
                emphasis_label(ui, "What is known", Metrics::SECTION);
                ui.add_space(Metrics::UNIT);

                if let Some(path) = self.source_path {
                    let name = path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Result file");
                    ui.horizontal(|ui| {
                        ui.weak("Source");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(name).on_hover_text(path.display().to_string());
                        });
                    });
                }
                if let Some(kind) = self.source_kind {
                    ui.horizontal(|ui| {
                        ui.weak("Reader");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(kind.label());
                        });
                    });
                }
                if let Some(ds) = self.active_dataset {
                    ui.horizontal(|ui| {
                        ui.weak("Mesh");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.monospace(format!(
                                "{} points · {} cells",
                                ds.points.len(),
                                ds.cells.types.len()
                            ));
                        });
                    });
                    if let Some(bounds) = self.dataset_facts.and_then(|facts| facts.bounds) {
                        ui.horizontal(|ui| {
                            ui.weak("Size");
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.monospace(format!(
                                        "{} × {} × {} m",
                                        wording::format_number(bounds.max[0] - bounds.min[0]),
                                        wording::format_number(bounds.max[1] - bounds.min[1]),
                                        wording::format_number(bounds.max[2] - bounds.min[2]),
                                    ));
                                },
                            );
                        });
                    }
                    ui.add_space(Metrics::GAP);
                    emphasis_label(ui, "Fields and units", Metrics::BODY);
                    ui.add_space(Metrics::UNIT);
                    for field in ds.fields.iter() {
                        let unit = crate::render::field_unit(&field.name).unwrap_or("unit unknown");
                        ui.horizontal(|ui| {
                            ui.label(wording::field_display_name(&field.name))
                                .on_hover_text(wording::field_tooltip(field));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.weak(unit);
                                },
                            );
                        });
                    }
                }

                ui.separator();
                emphasis_label(ui, "Missing for a check", Metrics::BODY);
                ui.add_space(Metrics::UNIT);
                ui.colored_label(
                    palette.secondary,
                    "This file was opened directly without a project manifest, solver case, residuals, or verification report. Isogaze cannot confirm mesh convergence or pass/fail limits from the mesh file alone.",
                );

                ui.add_space(Metrics::GAP);
                emphasis_label(ui, "Next step", Metrics::BODY);
                ui.add_space(Metrics::UNIT);
                ui.weak("Open a project.json that records the case and verification checks.");
                ui.add_space(Metrics::UNIT);
                if ui_control(ui, "Open project…", ControlKind::Primary, true).clicked() {
                    self.actions.open_modal = true;
                }
            });
    }
}
