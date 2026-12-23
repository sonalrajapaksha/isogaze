use std::path::PathBuf;

use eframe::egui;
use isogaze_pipeline::{JournalTail, Proposal, ProposalId, ProposalState, Staleness};

use crate::project_review::{EngineerDecision, LoadedProposals};
use crate::review_text::{Status, Tone, clean};

const RATIONALE_PREVIEW: usize = 400;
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
    Decide {
        project_path: PathBuf,
        proposal: Box<Proposal>,
        engineer: String,
        decision: EngineerDecision,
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
    pub confirmed_target: Option<(PathBuf, Proposal, bool)>,
    pub show_full_rationale: bool,
    pub loading: bool,
    pub decision_in_flight: bool,
    pub error: Option<String>,
    pub decision_banner: Option<(String, bool)>,
}

impl ProposalReviewState {
    pub fn set_loading(&mut self, path: PathBuf) {
        if self.project_path.as_ref() != Some(&path) {
            self.proposals.clear();
            self.unreadable_proposals.clear();
            self.journal = JournalTail::default();
            self.selected_proposal_id = None;
            self.decision_reason_input.clear();
            self.decision_banner = None;
            self.show_full_rationale = false;
            self.confirmed_target = None;
            self.confirm_approve = false;
        }
        self.project_path = Some(path);
        self.loading = true;
        self.error = None;
    }

    pub fn apply_loaded(&mut self, loaded: LoadedProposals) {
        let project_changed = self.project_path.as_ref() != Some(&loaded.path);
        let prev_selected = self
            .selected_proposal_id
            .as_ref()
            .and_then(|id| self.proposals.iter().find(|v| &v.proposal.id == id))
            .map(|v| (v.proposal.clone(), v.staleness.is_stale()));

        self.project_path = Some(loaded.path);
        self.proposals = loaded.proposals;
        self.unreadable_proposals = loaded.unreadable;
        self.journal = loaded.journal;
        self.loading = false;
        self.error = None;

        if project_changed {
            self.selected_proposal_id = self
                .proposals
                .iter()
                .find(|p| matches!(p.proposal.status, ProposalState::Pending))
                .or_else(|| self.proposals.first())
                .map(|p| p.proposal.id.clone());
            self.confirmed_target = None;
            self.confirm_approve = false;
            self.decision_reason_input.clear();
            self.show_full_rationale = false;
            return;
        }

        if let Some(sel) = &self.selected_proposal_id {
            if let Some(cur) = self.proposals.iter().find(|p| &p.proposal.id == sel) {
                let record_changed = prev_selected
                    .as_ref()
                    .is_none_or(|(p, s)| p != &cur.proposal || *s != cur.staleness.is_stale());
                if record_changed {
                    self.confirmed_target = None;
                    self.confirm_approve = false;
                    self.decision_reason_input.clear();
                }
            } else {
                self.selected_proposal_id = self.proposals.first().map(|p| p.proposal.id.clone());
                self.confirmed_target = None;
                self.confirm_approve = false;
                self.decision_reason_input.clear();
            }
        } else {
            self.selected_proposal_id = self
                .proposals
                .iter()
                .find(|p| matches!(p.proposal.status, ProposalState::Pending))
                .or_else(|| self.proposals.first())
                .map(|p| p.proposal.id.clone());
            self.confirmed_target = None;
            self.confirm_approve = false;
            self.decision_reason_input.clear();
        }
    }

    pub fn apply_load_error(&mut self, error: String) {
        self.loading = false;
        self.confirmed_target = None;
        self.confirm_approve = false;
        self.error = Some(error);
    }

    pub fn apply_decision_result(&mut self, message: String, is_error: bool) {
        self.confirmed_target = None;
        self.confirm_approve = false;
        if !is_error {
            self.decision_reason_input.clear();
        }
        self.decision_banner = Some((message, is_error));
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) -> ProposalReviewAction {
        let mut action = ProposalReviewAction::None;

        ui.horizontal_wrapped(|ui| {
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
            ui.colored_label(Tone::Bad.color(), format!("[ERROR] {}", clean(err)));
        }
        if let Some((msg, is_err)) = &self.decision_banner {
            let color = if *is_err {
                Tone::Bad.color()
            } else {
                Tone::Good.color()
            };
            ui.colored_label(color, clean(msg));
        }

        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("agent_review_main_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.render_proposals_column(ui, ctx, &project_path, &mut action);
                ui.separator();
                self.render_journal_column(ui, ctx);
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
                Tone::Bad.color(),
                format!("[UNREADABLE PROPOSAL] {}", clean(err)),
            );
        }

        if self.proposals.is_empty() {
            ui.weak("No proposals recorded for this project.");
            return;
        }

        for item in &self.proposals {
            let p = &item.proposal;
            let selected = self.selected_proposal_id.as_ref() == Some(&p.id);
            let state = proposal_state(&p.status);
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(state.tone.color(), &state.text);
                if item.staleness.is_stale() && matches!(p.status, ProposalState::Pending) {
                    ui.colored_label(Tone::Caution.color(), "[STALE]");
                }
                let row = ui.selectable_label(
                    selected,
                    format!(
                        "{} · {} (req #{})",
                        p.id,
                        clean(&p.submitted_by.client),
                        p.submitted_by.request_id
                    ),
                );
                ctx.accesskit_node_builder(row.id, |node| {
                    node.set_label(format!(
                        "Proposal {}, {}, submitted by {}",
                        p.id,
                        state.text,
                        clean(&p.submitted_by.client)
                    ));
                });
                if row.clicked() && self.selected_proposal_id.as_ref() != Some(&p.id) {
                    self.selected_proposal_id = Some(p.id.clone());
                    self.confirmed_target = None;
                    self.confirm_approve = false;
                    self.decision_reason_input.clear();
                    self.show_full_rationale = false;
                }
            });
        }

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
        let state = proposal_state(&p.status);
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Proposal {}", p.id));
            ui.colored_label(state.tone.color(), &state.text);
        });
        ui.weak(format!(
            "Submitted by {} (request #{}) at {}",
            clean(&p.submitted_by.client),
            p.submitted_by.request_id,
            clean(&p.submitted_at)
        ));
        if let Some(decision) = p.status.decision() {
            ui.weak(format!(
                "Decision by {} at {}{}",
                clean(&decision.engineer),
                clean(&decision.decided_at),
                decision
                    .reason
                    .as_deref()
                    .map(|r| format!(": {}", clean(r)))
                    .unwrap_or_default()
            ));
        }

        ui.strong("Rationale (untrusted text):");
        let preview = rationale_preview(&p.rationale);
        match &preview {
            Some(preview) if !self.show_full_rationale => ui.label(preview),
            _ => ui.label(clean(&p.rationale)),
        };
        if preview.is_some() {
            let toggle_label = if self.show_full_rationale {
                "Collapse rationale"
            } else {
                "Show full rationale"
            };
            if ui.small_button(toggle_label).clicked() {
                self.show_full_rationale = !self.show_full_rationale;
            }
        }

        ui.strong("Exact Changes:");
        for change in &p.changes {
            ui.separator();
            let unit = change.unit.as_deref().map_or_else(|| "none".into(), clean);
            ui.label(format!("Doc: {}", change.document));
            ui.label(format!("Parameter: {}", clean(&change.label)));
            ui.label(format!("Old: {}", clean(&change.old.to_string())));
            ui.label(format!("New: {}", clean(&change.new.to_string())));
            ui.label(format!("Unit: {unit}"));
        }

        if matches!(p.status, ProposalState::Pending) {
            ui.separator();
            let is_stale = selected_item.staleness.is_stale();
            if is_stale {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!(
                            "[STALE PROPOSAL] Changed since submission: {}. Cannot approve; reject instead.",
                            clean(&selected_item.staleness.to_string())
                        ))
                        .color(Tone::Caution.color()),
                    )
                    .wrap(),
                );
            }

            ui.horizontal_wrapped(|ui| {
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
            ui.horizontal_wrapped(|ui| {
                let lbl = ui.label("Reason:");
                let rsn_edit = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.decision_reason_input)
                            .desired_width(220.0)
                            .hint_text("reason (required to reject)"),
                    )
                    .labelled_by(lbl.id);
                ctx.accesskit_node_builder(rsn_edit.id, |node| {
                    node.set_label("Decision reason");
                });
            });

            let unreadable = !self.unreadable_proposals.is_empty();
            if unreadable {
                ui.colored_label(
                    Tone::Bad.color(),
                    "[DECISIONS BLOCKED] A proposal record cannot be read, so this project may hold an interrupted approval. Restore or repair the file named above, then refresh.",
                );
            }
            if self.decision_in_flight {
                ui.colored_label(Tone::Info.color(), "[WORKING] Recording a decision...");
            }
            let may_decide = !self.loading && !self.decision_in_flight && !unreadable;

            let expected_target = (project_path.to_path_buf(), p.clone(), is_stale);
            let mut checked =
                self.confirm_approve && self.confirmed_target.as_ref() == Some(&expected_target);
            let cb = ui.add_enabled(
                may_decide && !is_stale,
                egui::Checkbox::new(
                    &mut checked,
                    "I have reviewed the exact changes above and confirm approval",
                ),
            );
            ctx.accesskit_node_builder(cb.id, |node| {
                node.set_label("Confirm proposal approval");
            });
            if cb.changed() {
                if checked {
                    self.confirm_approve = true;
                    self.confirmed_target = Some(expected_target.clone());
                } else {
                    self.confirm_approve = false;
                    self.confirmed_target = None;
                }
            }

            let has_engineer = !self.engineer_input.trim().is_empty();
            let reason = (!self.decision_reason_input.trim().is_empty())
                .then(|| self.decision_reason_input.trim().to_string());
            let confirmed_exact =
                self.confirm_approve && self.confirmed_target.as_ref() == Some(&expected_target);

            ui.horizontal_wrapped(|ui| {
                let approve_enabled = has_engineer && confirmed_exact && !is_stale && may_decide;
                let approve_btn =
                    ui.add_enabled(approve_enabled, egui::Button::new("Approve Proposal"));
                ctx.accesskit_node_builder(approve_btn.id, |node| {
                    node.set_label("Approve selected proposal");
                });
                if approve_btn.clicked() {
                    *action = ProposalReviewAction::Decide {
                        project_path: project_path.to_path_buf(),
                        proposal: Box::new(p.clone()),
                        engineer: self.engineer_input.trim().to_string(),
                        decision: EngineerDecision::Approve {
                            reason: reason.clone(),
                        },
                    };
                }

                let reject_enabled = has_engineer && reason.is_some() && may_decide;
                let reject_btn =
                    ui.add_enabled(reject_enabled, egui::Button::new("Reject Proposal"));
                ctx.accesskit_node_builder(reject_btn.id, |node| {
                    node.set_label("Reject selected proposal");
                });
                if let Some(reason) = reason
                    && reject_btn.clicked()
                {
                    *action = ProposalReviewAction::Decide {
                        project_path: project_path.to_path_buf(),
                        proposal: Box::new(p.clone()),
                        engineer: self.engineer_input.trim().to_string(),
                        decision: EngineerDecision::Reject { reason },
                    };
                }
            });
        }
    }

    fn render_journal_column(&self, ui: &mut egui::Ui, ctx: &egui::Context) {
        egui::CollapsingHeader::new(format!(
            "Agent Activity Journal ({} entries)",
            self.journal.entries.len()
        ))
        .default_open(true)
        .show(ui, |ui| {
            if self.journal.older_entries_omitted {
                ui.weak("Older journal entries omitted (showing tail).");
            }
            if self.journal.unreadable_lines > 0 {
                ui.colored_label(
                    Tone::Caution.color(),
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
                    clean(time),
                    clean(actor),
                    clean(tool),
                    clean(&entry.decision),
                    clean(&prop),
                );
                let lbl = ui.add(egui::Label::new(&line).wrap());
                ctx.accesskit_node_builder(lbl.id, |node| {
                    node.set_label(line);
                });
            }
        });
    }
}

pub fn proposal_state(status: &ProposalState) -> Status {
    match status {
        ProposalState::Pending => Status::new("[PENDING] Pending", Tone::Caution),
        ProposalState::Approved { .. } => Status::new(
            "[APPROVED - NOT YET APPLIED] Approved (not yet applied)",
            Tone::Info,
        ),
        ProposalState::Applied { .. } => Status::new("[APPLIED] Applied", Tone::Good),
        ProposalState::Rejected { .. } => Status::new("[REJECTED] Rejected", Tone::Bad),
        ProposalState::Abandoned { .. } => Status::new("[ABANDONED] Abandoned", Tone::Neutral),
    }
}

fn rationale_preview(rationale: &str) -> Option<String> {
    let total = rationale.chars().count();
    (total > RATIONALE_PREVIEW).then(|| {
        let start: String = rationale.chars().take(RATIONALE_PREVIEW).collect();
        format!(
            "{}... [showing {RATIONALE_PREVIEW} of {total} characters]",
            clean(&start)
        )
    })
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
        let approved_txt = proposal_state(&ProposalState::Approved {
            decision: decision.clone(),
        })
        .text;
        let applied_txt = proposal_state(&ProposalState::Applied { decision }).text;
        assert!(approved_txt.contains("NOT YET APPLIED"));
        assert!(!approved_txt.contains("Done"));
        assert_ne!(approved_txt, applied_txt);
    }

    #[test]
    fn a_shortened_rationale_says_so() {
        assert_eq!(rationale_preview("short"), None);
        let preview = rationale_preview(&"x".repeat(RATIONALE_PREVIEW + 50)).unwrap();
        assert!(preview.ends_with("[showing 400 of 450 characters]"));
    }

    #[test]
    fn apply_loaded_clears_confirmation_even_when_id_p0001_matches() {
        let mut state = ProposalReviewState::default();
        let proj_a = PathBuf::from("/tmp/proj-a/project.json");
        let proj_b = PathBuf::from("/tmp/proj-b/project.json");
        let proposal = Proposal {
            id: "p-0001".parse().unwrap(),
            project: isogaze_pipeline::ProjectRevision {
                name: "proj".into(),
                manifest: "project.json".into(),
                pipeline_sha256: "0".repeat(64),
            },
            inputs: vec![],
            changes: vec![],
            rationale: "test".into(),
            submitted_by: isogaze_pipeline::Submitter::new("agent", 1),
            submitted_at: "2026-12-23T00:00:00Z".into(),
            status: ProposalState::Pending,
        };
        state.apply_loaded(LoadedProposals {
            path: proj_a,
            proposals: vec![ProposalView {
                proposal: proposal.clone(),
                staleness: Staleness::default(),
            }],
            ..Default::default()
        });
        state.confirm_approve = true;
        state.decision_reason_input = "prior reason".into();

        state.apply_loaded(LoadedProposals {
            path: proj_b,
            proposals: vec![ProposalView {
                proposal,
                staleness: Staleness::default(),
            }],
            ..Default::default()
        });
        assert!(!state.confirm_approve);
        assert!(state.decision_reason_input.is_empty());
    }
}
