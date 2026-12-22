use std::path::PathBuf;

use eframe::egui;
use isogaze_pipeline::{JournalTail, Proposal, ProposalId, ProposalState, Staleness};

const MAX_DISPLAY_TEXT: usize = 400;
const MAX_JOURNAL_ROWS: usize = 100;

#[derive(Debug, Clone)]
pub struct ProposalView {
    pub proposal: Proposal,
    pub staleness: Staleness,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ProposalReviewAction {
    None,
    Refresh(PathBuf),
    Approve {
        project_path: PathBuf,
        proposal: Proposal,
        engineer: String,
        reason: Option<String>,
    },
    Reject {
        project_path: PathBuf,
        proposal: Proposal,
        engineer: String,
        reason: Option<String>,
    },
}

#[derive(Debug, Clone, Default)]
pub struct ProposalReviewState {
    pub project_path: Option<PathBuf>,
    pub proposals: Vec<ProposalView>,
    pub unreadable_proposals: Vec<String>,
    pub journal: JournalTail,
    pub selected_proposal_id: Option<ProposalId>,
    pub engineer_input: String,
    pub decision_reason_input: String,
    pub confirm_approve: bool,
    pub loading: bool,
    pub decision_in_flight: bool,
    pub error: Option<String>,
    pub decision_banner: Option<(String, bool)>,
}

impl ProposalReviewState {
    pub fn set_loading(&mut self, path: PathBuf) {
        self.project_path = Some(path);
        self.loading = true;
        self.error = None;
    }

    pub fn apply_loaded(
        &mut self,
        project_path: PathBuf,
        proposals: Vec<ProposalView>,
        unreadable_proposals: Vec<String>,
        journal: JournalTail,
    ) {
        self.project_path = Some(project_path);
        self.proposals = proposals;
        self.unreadable_proposals = unreadable_proposals
            .into_iter()
            .map(|e| sanitize_text(&e))
            .collect();
        self.journal = journal;
        self.loading = false;
        self.error = None;
        if let Some(sel) = &self.selected_proposal_id {
            if !self.proposals.iter().any(|p| &p.proposal.id == sel) {
                self.selected_proposal_id = self.proposals.first().map(|p| p.proposal.id.clone());
                self.confirm_approve = false;
            }
        } else {
            self.selected_proposal_id = self
                .proposals
                .iter()
                .find(|p| matches!(p.proposal.status, ProposalState::Pending))
                .or_else(|| self.proposals.first())
                .map(|p| p.proposal.id.clone());
            self.confirm_approve = false;
        }
    }

    pub fn apply_load_error(&mut self, error: String) {
        self.loading = false;
        self.error = Some(sanitize_text(&error));
    }

    pub fn apply_decision_result(&mut self, message: String, is_error: bool) {
        self.decision_in_flight = false;
        self.confirm_approve = false;
        self.decision_banner = Some((sanitize_text(&message), is_error));
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) -> ProposalReviewAction {
        let mut action = ProposalReviewAction::None;

        ui.horizontal(|ui| {
            ui.heading("Agent Activity & Proposal Review");
            if let Some(path) = &self.project_path {
                let btn = ui.button("Refresh");
                ctx.accesskit_node_builder(btn.id, |node| {
                    node.set_label("Refresh proposals and agent journal");
                });
                if btn.clicked() && !self.loading {
                    action = ProposalReviewAction::Refresh(path.clone());
                }
            }
        });

        let Some(project_path) = self.project_path.clone() else {
            ui.weak(
                "Open a pipeline project (.isogaze.json) to review agent activity and proposals.",
            );
            return action;
        };

        if self.loading {
            ui.label("[LOADING] Reading proposals and agent journal...");
        }
        if let Some(err) = &self.error {
            ui.colored_label(
                egui::Color32::from_rgb(240, 100, 100),
                format!("[ERROR] {}", sanitize_text(err)),
            );
        }
        if let Some((msg, is_err)) = &self.decision_banner {
            let color = if *is_err {
                egui::Color32::from_rgb(240, 100, 100)
            } else {
                egui::Color32::from_rgb(95, 200, 130)
            };
            ui.colored_label(color, sanitize_text(msg));
        }

        ui.separator();
        ui.columns(2, |cols| {
            self.render_proposals_column(&mut cols[0], ctx, &project_path, &mut action);
            self.render_journal_column(&mut cols[1], ctx);
        });

        action
    }

    fn render_proposals_column(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        project_path: &std::path::Path,
        action: &mut ProposalReviewAction,
    ) {
        ui.strong(format!("Proposals ({})", self.proposals.len()));
        for err in &self.unreadable_proposals {
            ui.colored_label(
                egui::Color32::from_rgb(240, 100, 100),
                format!("[UNREADABLE PROPOSAL] {}", sanitize_text(err)),
            );
        }

        if self.proposals.is_empty() {
            ui.weak("No proposals recorded for this project.");
            return;
        }

        egui::ScrollArea::vertical()
            .id_salt("proposal_list_scroll")
            .max_height(150.0)
            .show(ui, |ui| {
                for item in &self.proposals {
                    let p = &item.proposal;
                    let selected = self.selected_proposal_id.as_ref() == Some(&p.id);
                    let (badge, color) = proposal_state_badge(&p.status);
                    ui.horizontal(|ui| {
                        ui.colored_label(color, badge);
                        if item.staleness.is_stale() && matches!(p.status, ProposalState::Pending) {
                            ui.colored_label(egui::Color32::from_rgb(245, 190, 70), "[STALE]");
                        }
                        let row = ui.selectable_label(
                            selected,
                            format!(
                                "{} · {} (req #{})",
                                p.id,
                                sanitize_text(&p.submitted_by.client),
                                p.submitted_by.request_id
                            ),
                        );
                        ctx.accesskit_node_builder(row.id, |node| {
                            node.set_label(format!(
                                "Proposal {}, {}, submitted by {}",
                                p.id,
                                badge,
                                sanitize_text(&p.submitted_by.client)
                            ));
                        });
                        if row.clicked() {
                            self.selected_proposal_id = Some(p.id.clone());
                            self.confirm_approve = false;
                        }
                    });
                }
            });

        let Some(selected_item) = self
            .selected_proposal_id
            .as_ref()
            .and_then(|id| self.proposals.iter().find(|v| &v.proposal.id == id))
            .cloned()
        else {
            return;
        };

        ui.separator();
        let p = &selected_item.proposal;
        let (badge, color) = proposal_state_badge(&p.status);
        ui.horizontal(|ui| {
            ui.strong(format!("Proposal {}", p.id));
            ui.colored_label(color, badge);
        });
        ui.weak(format!(
            "Submitted by {} (request #{}) at {}",
            sanitize_text(&p.submitted_by.client),
            p.submitted_by.request_id,
            sanitize_text(&p.submitted_at)
        ));
        if let Some(decision) = p.status.decision() {
            ui.weak(format!(
                "Decision by {} at {}{}",
                sanitize_text(&decision.engineer),
                sanitize_text(&decision.decided_at),
                decision
                    .reason
                    .as_deref()
                    .map(|r| format!(": {}", sanitize_text(r)))
                    .unwrap_or_default()
            ));
        }

        ui.strong("Rationale (untrusted text):");
        ui.label(sanitize_text(&p.rationale));

        ui.strong("Exact Changes:");
        egui::Grid::new("proposal_changes_grid")
            .num_columns(5)
            .striped(true)
            .spacing([8.0, 4.0])
            .show(ui, |ui| {
                ui.strong("Doc");
                ui.strong("Parameter");
                ui.strong("Old");
                ui.strong("New");
                ui.strong("Unit");
                ui.end_row();

                for ch in &p.changes {
                    ui.label(ch.document.to_string());
                    ui.label(sanitize_text(&ch.label));
                    ui.label(sanitize_text(&ch.old.to_string()));
                    ui.label(sanitize_text(&ch.new.to_string()));
                    ui.label(
                        ch.unit
                            .as_deref()
                            .map(sanitize_text)
                            .unwrap_or_else(|| "—".into()),
                    );
                    ui.end_row();
                }
            });

        if matches!(p.status, ProposalState::Pending) {
            ui.separator();
            let is_stale = selected_item.staleness.is_stale();
            if is_stale {
                ui.colored_label(
                    egui::Color32::from_rgb(245, 190, 70),
                    format!(
                        "[STALE PROPOSAL] Changed since submission: {}. Cannot approve; reject instead.",
                        sanitize_text(&selected_item.staleness.to_string())
                    ),
                );
            }

            ui.horizontal(|ui| {
                let lbl = ui.label("Engineer:");
                let eng_edit = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.engineer_input)
                            .desired_width(140.0)
                            .hint_text("engineer name"),
                    )
                    .labelled_by(lbl.id);
                ctx.accesskit_node_builder(eng_edit.id, |node| {
                    node.set_label("Engineer name for proposal decision");
                });
            });
            ui.horizontal(|ui| {
                let lbl = ui.label("Reason:");
                let rsn_edit = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.decision_reason_input)
                            .desired_width(220.0)
                            .hint_text("optional reason"),
                    )
                    .labelled_by(lbl.id);
                ctx.accesskit_node_builder(rsn_edit.id, |node| {
                    node.set_label("Decision reason");
                });
            });

            let cb = ui.checkbox(
                &mut self.confirm_approve,
                "I have reviewed the exact changes above and confirm approval",
            );
            ctx.accesskit_node_builder(cb.id, |node| {
                node.set_label("Confirm proposal approval");
            });

            let has_engineer = !self.engineer_input.trim().is_empty();
            let reason = (!self.decision_reason_input.trim().is_empty())
                .then(|| self.decision_reason_input.trim().to_string());

            ui.horizontal(|ui| {
                let approve_enabled =
                    has_engineer && self.confirm_approve && !is_stale && !self.decision_in_flight;
                let approve_btn =
                    ui.add_enabled(approve_enabled, egui::Button::new("Approve Proposal"));
                ctx.accesskit_node_builder(approve_btn.id, |node| {
                    node.set_label("Approve selected proposal");
                });
                if approve_btn.clicked() {
                    *action = ProposalReviewAction::Approve {
                        project_path: project_path.to_path_buf(),
                        proposal: p.clone(),
                        engineer: self.engineer_input.trim().to_string(),
                        reason: reason.clone(),
                    };
                }

                let reject_enabled = has_engineer && !self.decision_in_flight;
                let reject_btn =
                    ui.add_enabled(reject_enabled, egui::Button::new("Reject Proposal"));
                ctx.accesskit_node_builder(reject_btn.id, |node| {
                    node.set_label("Reject selected proposal");
                });
                if reject_btn.clicked() {
                    *action = ProposalReviewAction::Reject {
                        project_path: project_path.to_path_buf(),
                        proposal: p.clone(),
                        engineer: self.engineer_input.trim().to_string(),
                        reason,
                    };
                }
            });
        }
    }

    fn render_journal_column(&self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.strong(format!(
            "Agent Activity Journal ({} entries)",
            self.journal.entries.len()
        ));
        if self.journal.older_entries_omitted {
            ui.weak("Older journal entries omitted (showing tail).");
        }
        if self.journal.unreadable_lines > 0 {
            ui.colored_label(
                egui::Color32::from_rgb(245, 190, 70),
                format!(
                    "[WARN] {} unreadable journal line(s)",
                    self.journal.unreadable_lines
                ),
            );
        }

        if self.journal.entries.is_empty() {
            ui.weak("No agent journal entries recorded.");
            return;
        }

        egui::ScrollArea::vertical()
            .id_salt("agent_journal_scroll")
            .show(ui, |ui| {
                for entry in self.journal.entries.iter().rev().take(MAX_JOURNAL_ROWS) {
                    let tool = entry.tool.as_deref().unwrap_or("unknown");
                    let actor = entry.actor.as_deref().unwrap_or("agent");
                    let time = entry.recorded_at.as_deref().unwrap_or("—");
                    let prop = entry
                        .proposal_id
                        .as_deref()
                        .map(|id| format!(" [{id}]"))
                        .unwrap_or_default();
                    let line = format!(
                        "#{} {} · {} · {} -> {}{}",
                        entry.request_id,
                        sanitize_text(time),
                        sanitize_text(actor),
                        sanitize_text(tool),
                        sanitize_text(&entry.decision),
                        sanitize_text(&prop),
                    );
                    let lbl = ui.label(&line);
                    ctx.accesskit_node_builder(lbl.id, |node| {
                        node.set_label(line);
                    });
                }
            });
    }
}

pub fn proposal_state_badge(status: &ProposalState) -> (&'static str, egui::Color32) {
    match status {
        ProposalState::Pending => ("[PENDING] Pending", egui::Color32::from_rgb(245, 190, 70)),
        ProposalState::Approved { .. } => (
            "[APPROVED - NOT YET APPLIED] Approved (not yet applied)",
            egui::Color32::from_rgb(100, 185, 250),
        ),
        ProposalState::Applied { .. } => {
            ("[APPLIED] Applied", egui::Color32::from_rgb(95, 200, 130))
        }
        ProposalState::Rejected { .. } => (
            "[REJECTED] Rejected",
            egui::Color32::from_rgb(240, 100, 100),
        ),
        ProposalState::Abandoned { .. } => (
            "[ABANDONED] Abandoned",
            egui::Color32::from_rgb(160, 165, 175),
        ),
    }
}

fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

fn sanitize_text(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().take(MAX_DISPLAY_TEXT) {
        if is_bidi_control(c) {
            out.push_str(&format!("\\u{{{:04X}}}", c as u32));
        } else if c.is_control() && c != ' ' {
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use isogaze_pipeline::Decision;

    #[test]
    fn approved_state_is_never_shown_as_applied_or_done() {
        let decision = Decision {
            engineer: "ada".into(),
            reason: None,
            decided_at: "2026-12-23T00:00:00Z".into(),
        };
        let (approved_txt, _) = proposal_state_badge(&ProposalState::Approved {
            decision: decision.clone(),
        });
        let (applied_txt, _) = proposal_state_badge(&ProposalState::Applied { decision });
        assert!(approved_txt.contains("NOT YET APPLIED"));
        assert!(!approved_txt.contains("Done"));
        assert_ne!(approved_txt, applied_txt);
    }

    #[test]
    fn untrusted_rationale_control_chars_are_sanitized_and_bounded() {
        let dirty = format!("ok\n\x1b[31m{}", "a".repeat(600));
        let clean = sanitize_text(&dirty);
        assert_eq!(clean.chars().count(), MAX_DISPLAY_TEXT);
        assert!(!clean.contains('\n'));
        assert!(!clean.contains('\x1b'));
    }

    #[test]
    fn bidi_control_characters_are_escaped_in_rationale_and_client_name() {
        let bidi = "safe\u{202E}evil\u{2066}text\u{200F}";
        let clean = sanitize_text(bidi);
        assert!(clean.contains("\\u{202E}"));
        assert!(clean.contains("\\u{2066}"));
        assert!(clean.contains("\\u{200F}"));
        assert!(!clean.chars().any(is_bidi_control));
    }
}
