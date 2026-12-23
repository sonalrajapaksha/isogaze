use eframe::egui;

use super::chrome::{panel_palette, ui_control};
use super::work_areas::{ReviewTab, SetUpTab, WorkArea};
use super::*;
use crate::design::{Control, ControlKind, ControlState, Metrics};

impl DesktopTabViewer<'_> {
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
        self.ui_review_tab_body(ui, ctx, self.area_state.review_tab);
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
                self.ui_review_tab_body(ui, ctx, self.area_state.right_drawer_tab);
            });
    }

    fn ui_review_tab_body(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, tab: ReviewTab) {
        match tab {
            ReviewTab::Evidence => {
                let act = self.verification_panel.ui(ui, ctx);
                if act != VerificationPanelAction::None {
                    self.actions.verification_action = Some(act);
                }
            }
            ReviewTab::Comparison => {
                let act = self.comparison_panel.ui(ui, ctx);
                if act != ComparisonPanelAction::None {
                    self.actions.comparison_action = Some(act);
                }
            }
            ReviewTab::Agent => {
                let act = self.proposal_review.ui(ui, ctx);
                if act != ProposalReviewAction::None {
                    self.actions.proposal_action = Some(act);
                }
            }
        }
    }
}
