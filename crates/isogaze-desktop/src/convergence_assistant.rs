use std::{
    fs,
    path::{Path, PathBuf},
};

use eframe::egui::{self, Sense, Stroke, Ui, vec2};
use isogaze_core::{
    journal::settle_pending_edit, project::PreviewProject, project_lock::ProjectLock,
    sidecar::write_atomic,
};
use isogaze_pipeline::{
    AgentJournal, CaseDocument, ChangeRequest, DesignDocument, Diagnosis, JournalTail, MeshRequest,
    ParameterValue, PipelineDocument, ProjectInspection, ProposalDraft, ProposalState,
    ProposalStore, Provenance, RefinedPlace, Repair, RepairRecord, StageInspectionState, StageName,
    StopCause, Submitter,
    general::{Analysis, DisplacementTheory, Interaction},
};
use serde_json::{Number, json};

use crate::app::wording;
use crate::design::{
    CellKind, Column, Control, ControlKind, ControlState, Icon, Metrics, Palette, ReviewCell,
    emphasis_label, field_label, icon_label_button, paint_icon, review_table,
};
use crate::review_text::{Tone, clean, number};

const MAX_REFINED_PLACES: usize = 2500;
const MIN_DYNAMIC_START_S: f64 = 1e-9;
const MAX_DYNAMIC_START_S: f64 = 1e4;

#[derive(Debug, Clone, PartialEq)]
pub enum ConvergenceAssistantAction {
    None,
    Refresh(PathBuf),
    LocatePoint {
        position: [f64; 3],
        label: String,
    },
    ApplyMeshRefinement {
        project_path: PathBuf,
        place: RefinedPlace,
    },
    ApproveDynamicStart {
        project_path: PathBuf,
        request: DynamicStartApproval,
    },
    OpenAgentReview,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DynamicStartApproval {
    pub step_index: usize,
    pub step_name: String,
    pub current_dynamic_start_s: Option<f64>,
    pub dynamic_start_s: f64,
    pub engineer: String,
    pub reason: String,
    pub apply_immediately: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DynamicStartStep {
    pub index: usize,
    pub name: String,
    pub large_displacement: bool,
    pub current_dynamic_start_s: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CaseRepairContext {
    pub has_contact: bool,
    pub all_materials_have_density: bool,
    pub mesh_is_swept: bool,
    pub has_accuracy_goal: bool,
    pub existing_refined_places: usize,
    pub static_steps: Vec<DynamicStartStep>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepairStepKind {
    SmallerFirstStep,
    SettledContact,
    BetterMesh,
    DynamicStart,
}

impl RepairStepKind {
    pub const ORDER: [Self; 4] = [
        Self::SmallerFirstStep,
        Self::SettledContact,
        Self::BetterMesh,
        Self::DynamicStart,
    ];

    pub const fn order_number(self) -> usize {
        match self {
            Self::SmallerFirstStep => 1,
            Self::SettledContact => 2,
            Self::BetterMesh => 3,
            Self::DynamicStart => 4,
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::SmallerFirstStep => "Smaller first step",
            Self::SettledContact => "Contact settled before load",
            Self::BetterMesh => "Better mesh at stop location",
            Self::DynamicStart => "Start with inertia (dynamic_start_s)",
        }
    }

    pub const fn authority(self) -> &'static str {
        match self {
            Self::SmallerFirstStep | Self::SettledContact => "Automatic (Isogaze)",
            Self::BetterMesh => "Automatic in run / Engineer in solve",
            Self::DynamicStart => "Requires engineer approval",
        }
    }

    pub const fn physics_effect(self) -> &'static str {
        match self {
            Self::SmallerFirstStep => "Unchanged · smaller initial load increment",
            Self::SettledContact => "Unchanged · 1% preload closes contacts first",
            Self::BetterMesh => "Unchanged · halves element size around stop",
            Self::DynamicStart => "Changes physics path · damped inertia ramp before static hold",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepairStepStatus {
    Tried,
    Available,
    NeedsApproval,
    NotApplicable(String),
    Blocked(String),
    NotNeeded,
}

impl RepairStepStatus {
    pub fn label(&self) -> String {
        match self {
            Self::Tried => "Recorded".to_owned(),
            Self::Available => "Allowed".to_owned(),
            Self::NeedsApproval => "Needs approval".to_owned(),
            Self::NotApplicable(_) => "Not applicable".to_owned(),
            Self::Blocked(_) => "Blocked".to_owned(),
            Self::NotNeeded => "Not needed".to_owned(),
        }
    }

    pub fn tone(&self) -> Tone {
        match self {
            Self::Tried => Tone::Info,
            Self::Available => Tone::Good,
            Self::NeedsApproval => Tone::Caution,
            Self::NotApplicable(_) | Self::NotNeeded => Tone::Neutral,
            Self::Blocked(_) => Tone::Bad,
        }
    }

    pub fn detail(&self) -> &str {
        match self {
            Self::Tried => "Isogaze ran this repair and recorded it in solve provenance.",
            Self::Available => "Allowed without changing the physics of the case.",
            Self::NeedsApproval => {
                "Changes the loading path with inertia and damping; requires explicit engineer approval."
            }
            Self::NotApplicable(reason) | Self::Blocked(reason) => reason.as_str(),
            Self::NotNeeded => "The solve finished without requiring this repair.",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairLadderRow {
    pub kind: RepairStepKind,
    pub status: RepairStepStatus,
}

#[derive(Debug, Clone)]
pub struct ConvergenceAssistantState {
    pub project_path: Option<PathBuf>,
    pub solve_finished: bool,
    pub repairs: Vec<RepairRecord>,
    pub active_stop: Option<Diagnosis>,
    pub journal_stop_messages: Vec<String>,
    pub stage_failure: Option<String>,
    pub case_context: CaseRepairContext,
    pub selected_repair: usize,
    pub selected_step_index: usize,
    pub dynamic_start_input: String,
    pub engineer_input: String,
    pub reason_input: String,
    pub confirm_physics_change: bool,
    pub apply_immediately: bool,
    pub action_in_flight: bool,
    pub banner: Option<(String, bool)>,
}

impl Default for ConvergenceAssistantState {
    fn default() -> Self {
        Self {
            project_path: None,
            solve_finished: false,
            repairs: Vec::new(),
            active_stop: None,
            journal_stop_messages: Vec::new(),
            stage_failure: None,
            case_context: CaseRepairContext::default(),
            selected_repair: 0,
            selected_step_index: 0,
            dynamic_start_input: "0.05".to_owned(),
            engineer_input: String::new(),
            reason_input: String::new(),
            confirm_physics_change: false,
            apply_immediately: false,
            action_in_flight: false,
            banner: None,
        }
    }
}

impl ConvergenceAssistantState {
    pub fn set_project(
        &mut self,
        project_path: PathBuf,
        project: &PreviewProject,
        inspection: &ProjectInspection,
        provenance: Option<&Provenance>,
    ) {
        let changed = self.project_path.as_ref() != Some(&project_path);
        if changed {
            self.banner = None;
            self.confirm_physics_change = false;
            self.selected_repair = 0;
            self.journal_stop_messages.clear();
        }
        self.project_path = Some(project_path.clone());
        self.solve_finished = inspection.finished_solution().is_some();
        self.repairs = provenance
            .map(|item| item.repairs.clone())
            .unwrap_or_default();
        self.stage_failure = inspection
            .stages
            .iter()
            .find(|stage| stage.stage == StageName::Solve)
            .and_then(|stage| {
                stage.failure_reason.clone().or_else(|| match &stage.state {
                    StageInspectionState::Damaged(reason)
                    | StageInspectionState::OutOfDate(reason)
                    | StageInspectionState::CurrencyUnknown(reason) => Some(reason.clone()),
                    StageInspectionState::MissingArtifact => {
                        Some("the stored solve files are missing".into())
                    }
                    StageInspectionState::Completed | StageInspectionState::NotRun => None,
                })
            });
        self.active_stop = load_stored_stop(&inspection.store_path);
        self.case_context = inspect_case_context(&project_path, project, provenance);
        if let Some(first_large) = self
            .case_context
            .static_steps
            .iter()
            .position(|step| step.large_displacement)
        {
            self.selected_step_index = first_large;
            if let Some(existing) =
                self.case_context.static_steps[first_large].current_dynamic_start_s
            {
                self.dynamic_start_input = wording::format_number(existing);
            }
        } else {
            self.selected_step_index = 0;
        }
        self.action_in_flight = false;
    }

    pub fn apply_journal(&mut self, project_path: &Path, journal: &JournalTail) {
        if self.project_path.as_deref() != Some(project_path) {
            return;
        }
        self.journal_stop_messages = extract_journal_stop_messages(journal);
    }

    pub fn set_stopped_diagnosis(&mut self, diagnosis: Diagnosis) {
        self.active_stop = Some(diagnosis);
    }

    pub fn apply_action_result(&mut self, message: String, is_error: bool) {
        self.action_in_flight = false;
        self.confirm_physics_change = false;
        self.banner = Some((message, is_error));
    }

    pub fn has_attention(&self) -> bool {
        self.active_stop.is_some()
            || !self.repairs.is_empty()
            || !self.journal_stop_messages.is_empty()
    }

    pub fn primary_diagnosis(&self) -> Option<&Diagnosis> {
        self.active_stop
            .as_ref()
            .or_else(|| self.repairs.last().map(|record| &record.stopped))
    }

    pub fn repair_ladder(&self) -> Vec<RepairLadderRow> {
        build_repair_ladder(
            self.primary_diagnosis(),
            &self.repairs,
            self.solve_finished && self.active_stop.is_none(),
            &self.case_context,
        )
    }

    pub fn suggested_refined_place(&self) -> Option<RefinedPlace> {
        let diagnosis = self.primary_diagnosis()?;
        let already_refined = self
            .repairs
            .iter()
            .any(|record| record.repair == Repair::BetterMesh);
        if already_refined && self.active_stop.is_none() {
            return None;
        }
        finer_place_for(diagnosis)
    }

    pub fn ui(&mut self, ui: &mut Ui, ctx: &egui::Context) -> ConvergenceAssistantAction {
        let mut action = ConvergenceAssistantAction::None;
        let palette = Palette::for_ui(ui);

        ui.horizontal_wrapped(|ui| {
            emphasis_label(ui, "Convergence Assistant", Metrics::HEADING);
            if let Some(path) = &self.project_path {
                let btn = Control {
                    label: "Refresh",
                    state: if self.action_in_flight {
                        ControlState::Loading
                    } else {
                        ControlState::Ready
                    },
                }
                .show_kind(ui, palette, ControlKind::Secondary);
                ctx.accesskit_node_builder(btn.id, |node| {
                    node.set_label("Refresh convergence assistant");
                });
                if btn.clicked() && !self.action_in_flight {
                    action = ConvergenceAssistantAction::Refresh(path.clone());
                }
            }
        });

        let Some(project_path) = self.project_path.clone() else {
            ui.weak(
                "Open a pipeline project (.isogaze.json) to inspect nonlinear stop diagnostics, automatic repairs, and physics-change approvals.",
            );
            return action;
        };

        if let Some((text, is_err)) = &self.banner {
            let color = if *is_err { palette.fault } else { palette.pass };
            ui.colored_label(color, clean(text));
        }

        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("convergence_assistant_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.draw_status_banner(ui, palette);
                ui.add_space(Metrics::GAP);

                if let Some(diagnosis) = self.primary_diagnosis().cloned() {
                    let diag_action = draw_diagnosis_card(
                        ui,
                        ctx,
                        &diagnosis,
                        self.active_stop.is_some(),
                        palette,
                    );
                    if diag_action != ConvergenceAssistantAction::None {
                        action = diag_action;
                    }
                    ui.add_space(Metrics::GAP);
                } else if !self.journal_stop_messages.is_empty() {
                    draw_journal_stops(ui, &self.journal_stop_messages, palette);
                    ui.add_space(Metrics::GAP);
                }

                self.draw_repair_ladder_section(ui, palette);
                ui.add_space(Metrics::GAP);

                let history_action = self.draw_recorded_repairs_section(ui, ctx, palette);
                if history_action != ConvergenceAssistantAction::None {
                    action = history_action;
                }

                if let Some(place) = self.suggested_refined_place() {
                    ui.add_space(Metrics::GAP);
                    let mesh_action =
                        self.draw_mesh_refinement_card(ui, ctx, &project_path, place, palette);
                    if mesh_action != ConvergenceAssistantAction::None {
                        action = mesh_action;
                    }
                }

                ui.add_space(Metrics::GAP);
                let inertia_action =
                    self.draw_dynamic_start_approval_card(ui, ctx, &project_path, palette);
                if inertia_action != ConvergenceAssistantAction::None {
                    action = inertia_action;
                }
            });

        action
    }

    fn draw_status_banner(&self, ui: &mut Ui, palette: Palette) {
        let (icon, color, headline, detail) = if let Some(stop) = &self.active_stop {
            (
                stop_cause_icon(stop.cause),
                stop_cause_tone(stop.cause).color_for(ui),
                format!("Solve stopped · {}", stop_cause_title(stop.cause)),
                stop_guidance(stop, &self.repairs),
            )
        } else if !self.repairs.is_empty() {
            let count = self.repairs.len();
            let names: Vec<_> = self
                .repairs
                .iter()
                .map(|record| record.repair.name())
                .collect();
            (
                Icon::Check,
                palette.pass,
                format!(
                    "Solved after {} automatic {}",
                    count,
                    if count == 1 { "repair" } else { "repairs" }
                ),
                format!(
                    "Recorded in provenance.repairs: {}. The model, loads, and final equilibrium physics stayed unchanged.",
                    names.join(", then ")
                ),
            )
        } else if !self.journal_stop_messages.is_empty() {
            (
                Icon::Warning,
                palette.caution,
                "Nonlinear stop recorded in agent journal".to_owned(),
                "Review the recorded stop message below and choose the next allowed repair."
                    .to_owned(),
            )
        } else if self.solve_finished {
            (
                Icon::Check,
                palette.pass,
                "No convergence repairs needed".to_owned(),
                "The stored solve finished without stopping or invoking automatic repairs."
                    .to_owned(),
            )
        } else {
            (
                Icon::Info,
                palette.secondary,
                "No nonlinear stop recorded".to_owned(),
                self.stage_failure.clone().unwrap_or_else(|| {
                    "Run a nonlinear case to view automatic convergence repairs or stop diagnostics."
                        .to_owned()
                }),
            )
        };

        egui::Frame::new()
            .fill(palette.chassis)
            .corner_radius(Metrics::CORNER)
            .inner_margin(Metrics::PANEL_INSET)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (icon_rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    paint_icon(ui.painter(), icon_rect, icon, color);
                    ui.colored_label(color, egui::RichText::new(headline).size(Metrics::SECTION));
                });
                ui.label(
                    egui::RichText::new(clean(&detail))
                        .small()
                        .color(palette.secondary),
                );
            });
    }

    fn draw_repair_ladder_section(&self, ui: &mut Ui, palette: Palette) {
        emphasis_label(ui, "Allowed repair order", Metrics::SECTION);
        ui.label(
            egui::RichText::new(
                "Repairs run in a fixed order. Only repairs that keep the same physics run automatically; start with inertia requires explicit engineer approval.",
            )
            .small()
            .color(palette.secondary),
        );
        ui.add_space(Metrics::UNIT);
        let ladder = self.repair_ladder();
        let rows: Vec<_> = ladder
            .iter()
            .map(|entry| {
                [
                    ReviewCell::text(entry.kind.order_number().to_string()),
                    ReviewCell::text(entry.kind.title())
                        .detail(entry.kind.physics_effect())
                        .emphasis(),
                    ReviewCell::text(entry.kind.authority()),
                    ReviewCell::text(entry.kind.physics_effect()),
                    ReviewCell::text(entry.status.label())
                        .color(entry.status.tone().color_for(ui))
                        .detail(entry.status.detail()),
                ]
            })
            .collect();
        let columns = [
            Column {
                label: "#",
                fraction: 0.35,
                kind: CellKind::Decimal(0),
            },
            Column {
                label: "Repair",
                fraction: 1.5,
                kind: CellKind::Label,
            },
            Column {
                label: "Authority",
                fraction: 1.3,
                kind: CellKind::Text,
            },
            Column {
                label: "Physics effect",
                fraction: 1.8,
                kind: CellKind::Text,
            },
            Column {
                label: "Status",
                fraction: 0.95,
                kind: CellKind::Text,
            },
        ];
        review_table(ui, &columns, &rows, None, None);
    }

    fn draw_recorded_repairs_section(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        palette: Palette,
    ) -> ConvergenceAssistantAction {
        let mut action = ConvergenceAssistantAction::None;
        emphasis_label(
            ui,
            &format!("Recorded repairs ({})", self.repairs.len()),
            Metrics::SECTION,
        );
        if self.repairs.is_empty() {
            ui.weak("No automatic convergence repairs are recorded in provenance.repairs.");
            return action;
        }
        let rows: Vec<_> = self
            .repairs
            .iter()
            .enumerate()
            .map(|(index, record)| {
                let load_pct = format!(
                    "{}% (step {})",
                    wording::format_number(record.stopped.load_reached * 100.0),
                    record.stopped.solver_step
                );
                [
                    ReviewCell::text(format!("{}", index + 1)),
                    ReviewCell::text(capitalize_first(record.repair.name())).emphasis(),
                    ReviewCell::text(stop_cause_title(record.stopped.cause))
                        .color(stop_cause_tone(record.stopped.cause).color_for(ui)),
                    ReviewCell::text(load_pct).detail(format!(
                        "Load fraction: {}",
                        number(record.stopped.load_reached)
                    )),
                    ReviewCell::text(clean(&record.reason)).detail(clean(&record.reason)),
                ]
            })
            .collect();
        let names: Vec<_> = self
            .repairs
            .iter()
            .enumerate()
            .map(|(index, record)| {
                format!(
                    "Repair {}: {}, after {}",
                    index + 1,
                    record.repair.name(),
                    stop_cause_title(record.stopped.cause)
                )
            })
            .collect();
        let columns = [
            Column {
                label: "#",
                fraction: 0.35,
                kind: CellKind::Decimal(0),
            },
            Column {
                label: "Repair tried",
                fraction: 1.3,
                kind: CellKind::Label,
            },
            Column {
                label: "Prior stop",
                fraction: 1.2,
                kind: CellKind::Text,
            },
            Column {
                label: "Load reached",
                fraction: 0.9,
                kind: CellKind::Text,
            },
            Column {
                label: "Recorded reason",
                fraction: 2.0,
                kind: CellKind::Text,
            },
        ];
        if let Some(chosen) = review_table(
            ui,
            &columns,
            &rows,
            Some(&names),
            Some(self.selected_repair.min(self.repairs.len() - 1)),
        ) {
            self.selected_repair = chosen;
        }
        if let Some(record) = self.repairs.get(self.selected_repair) {
            ui.add_space(Metrics::UNIT);
            let locate = draw_diagnosis_locations(ui, ctx, &record.stopped, palette);
            if locate != ConvergenceAssistantAction::None {
                action = locate;
            }
        }
        action
    }

    fn draw_mesh_refinement_card(
        &self,
        ui: &mut Ui,
        ctx: &egui::Context,
        project_path: &Path,
        place: RefinedPlace,
        palette: Palette,
    ) -> ConvergenceAssistantAction {
        let mut action = ConvergenceAssistantAction::None;
        let blocked = if self.case_context.mesh_is_swept {
            Some("Swept meshes do not accept refined_places.")
        } else if self.case_context.has_accuracy_goal {
            Some("Runs with an automatic accuracy goal manage local refinement themselves.")
        } else if self.case_context.existing_refined_places >= MAX_REFINED_PLACES {
            Some("Mesh request already reached the maximum refined_places count.")
        } else {
            None
        };
        let snippet = serde_json::to_string_pretty(&place).unwrap_or_default();
        egui::Frame::new()
            .fill(palette.panel)
            .stroke(Stroke::new(Metrics::DIVIDER, palette.divider))
            .corner_radius(Metrics::CORNER)
            .inner_margin(Metrics::PANEL_INSET)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                emphasis_label(ui, "Repair 3 · Local mesh refinement at stop", Metrics::BODY);
                ui.label(
                    egui::RichText::new(format!(
                        "Halves local element size to {} within reach {} around ({}, {}, {}) m. Physics and loads stay unchanged.",
                        wording::format_with_unit(place.size_m, Some("m")),
                        wording::format_with_unit(place.reach_m, Some("m")),
                        wording::format_number(place.at_m[0]),
                        wording::format_number(place.at_m[1]),
                        wording::format_number(place.at_m[2]),
                    ))
                    .small()
                    .color(palette.secondary),
                );
                ui.add_space(Metrics::UNIT);
                ui.horizontal_wrapped(|ui| {
                    let apply = Control {
                        label: "Add to mesh refined_places",
                        state: if self.action_in_flight {
                            ControlState::Loading
                        } else if blocked.is_some() {
                            ControlState::Disabled
                        } else {
                            ControlState::Ready
                        },
                    }
                    .show_kind(ui, palette, ControlKind::Secondary);
                    ctx.accesskit_node_builder(apply.id, |node| {
                        node.set_label("Add stop location to mesh refined_places");
                        if let Some(reason) = blocked {
                            node.set_description(reason);
                        }
                    });
                    if apply.clicked() && blocked.is_none() && !self.action_in_flight {
                        action = ConvergenceAssistantAction::ApplyMeshRefinement {
                            project_path: project_path.to_path_buf(),
                            place,
                        };
                    }
                    let copy = Control {
                        label: "Copy refined_places JSON",
                        state: ControlState::Ready,
                    }
                    .show_kind(ui, palette, ControlKind::Quiet);
                    if copy.clicked() {
                        ctx.copy_text(snippet);
                    }
                });
                if let Some(reason) = blocked {
                    ui.colored_label(palette.caution, reason);
                }
            });
        action
    }

    fn draw_dynamic_start_approval_card(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        project_path: &Path,
        palette: Palette,
    ) -> ConvergenceAssistantAction {
        let mut action = ConvergenceAssistantAction::None;
        egui::Frame::new()
            .fill(palette.panel)
            .stroke(Stroke::new(Metrics::DIVIDER, palette.divider))
            .corner_radius(Metrics::CORNER)
            .inner_margin(Metrics::PANEL_INSET)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (icon_rect, _) =
                        ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    paint_icon(ui.painter(), icon_rect, Icon::Warning, palette.caution);
                    emphasis_label(
                        ui,
                        "Repair 4 · Start with inertia (requires engineer approval)",
                        Metrics::BODY,
                    );
                });
                ui.label(
                    egui::RichText::new(
                        "Applies the load over dynamic_start_s with inertia and strong damping, then holds the full load statically. Because this changes the loading path on the way to equilibrium, it requires explicit engineer approval.",
                    )
                    .small()
                    .color(palette.secondary),
                );
                ui.add_space(Metrics::UNIT);

                let eligibility_block = dynamic_start_block_reason(
                    self.primary_diagnosis(),
                    &self.case_context,
                    self.selected_step_index,
                );
                if let Some(reason) = &eligibility_block {
                    ui.colored_label(palette.caution, reason);
                }

                if !self.case_context.static_steps.is_empty() {
                    let selected = self
                        .selected_step_index
                        .min(self.case_context.static_steps.len() - 1);
                    self.selected_step_index = selected;
                    let step = self.case_context.static_steps[selected].clone();
                    ui.horizontal_wrapped(|ui| {
                        let lbl = field_label(ui, "Step", vec2(96.0, Metrics::CONTROL));
                        let combo = egui::ComboBox::from_id_salt("convergence_dynamic_step")
                            .selected_text(format!(
                                "{} ({})",
                                step.name,
                                if step.large_displacement {
                                    "large disp"
                                } else {
                                    "small disp"
                                }
                            ))
                            .show_ui(ui, |ui| {
                                for (idx, item) in self.case_context.static_steps.iter().enumerate() {
                                    ui.selectable_value(
                                        &mut self.selected_step_index,
                                        idx,
                                        format!(
                                            "{} ({})",
                                            item.name,
                                            if item.large_displacement {
                                                "large displacement"
                                            } else {
                                                "small displacement"
                                            }
                                        ),
                                    );
                                }
                            })
                            .response
                            .labelled_by(lbl.id);
                        ctx.accesskit_node_builder(combo.id, |node| {
                            node.set_label("Target static step for start with inertia");
                        });
                    });

                    ui.horizontal_wrapped(|ui| {
                        let lbl = field_label(ui, "Duration (s)", vec2(96.0, Metrics::CONTROL));
                        let edit = ui
                            .add_enabled(
                                !self.action_in_flight,
                                egui::TextEdit::singleline(&mut self.dynamic_start_input)
                                    .desired_width(110.0)
                                    .hint_text("0.05"),
                            )
                            .labelled_by(lbl.id);
                        ctx.accesskit_node_builder(edit.id, |node| {
                            node.set_label("dynamic_start_s duration in seconds");
                        });
                        if let Some(existing) = step.current_dynamic_start_s {
                            ui.weak(format!(
                                "Current: {}",
                                wording::format_with_unit(existing, Some("s"))
                            ));
                        }
                    });

                    ui.horizontal_wrapped(|ui| {
                        let lbl = field_label(ui, "Engineer", vec2(96.0, Metrics::CONTROL));
                        let edit = ui
                            .add_enabled(
                                !self.action_in_flight,
                                egui::TextEdit::singleline(&mut self.engineer_input)
                                    .desired_width(160.0)
                                    .hint_text("engineer name"),
                            )
                            .labelled_by(lbl.id);
                        ctx.accesskit_node_builder(edit.id, |node| {
                            node.set_label("Engineer approving start with inertia");
                        });
                    });

                    ui.horizontal_wrapped(|ui| {
                        let lbl = field_label(ui, "Rationale", vec2(96.0, Metrics::CONTROL));
                        let edit = ui
                            .add_enabled(
                                !self.action_in_flight,
                                egui::TextEdit::singleline(&mut self.reason_input)
                                    .desired_width(240.0)
                                    .hint_text("why an inertial start is acceptable"),
                            )
                            .labelled_by(lbl.id);
                        ctx.accesskit_node_builder(edit.id, |node| {
                            node.set_label("Rationale for approving start with inertia");
                        });
                    });

                    let cb = ui.add_enabled(
                        !self.action_in_flight && eligibility_block.is_none(),
                        egui::Checkbox::new(
                            &mut self.confirm_physics_change,
                            "I understand start with inertia changes the loading path and approve dynamic_start_s",
                        ),
                    );
                    ctx.accesskit_node_builder(cb.id, |node| {
                        node.set_label("Confirm approval of physics-changing dynamic start");
                    });
                    ui.add_enabled(
                        !self.action_in_flight && eligibility_block.is_none(),
                        egui::Checkbox::new(
                            &mut self.apply_immediately,
                            "Approve and apply immediately (otherwise submit pending proposal for Agent Review)",
                        ),
                    );

                    let parsed_duration = parse_dynamic_start(&self.dynamic_start_input);
                    let submit_block = if self.action_in_flight {
                        Some("Waiting for repair update to finish.".to_owned())
                    } else if let Some(reason) = eligibility_block {
                        Some(reason)
                    } else if let Err(err) = &parsed_duration {
                        Some(err.clone())
                    } else if self.engineer_input.trim().is_empty() {
                        Some("Enter the engineer name.".to_owned())
                    } else if !self.confirm_physics_change {
                        Some("Confirm that you approve the physics path change.".to_owned())
                    } else {
                        None
                    };

                    ui.add_space(Metrics::UNIT);
                    ui.horizontal_wrapped(|ui| {
                        let button_label = if self.apply_immediately {
                            "Approve & Apply dynamic_start_s"
                        } else {
                            "Submit dynamic_start_s Proposal"
                        };
                        let btn = Control {
                            label: button_label,
                            state: if self.action_in_flight {
                                ControlState::Loading
                            } else if submit_block.is_none() {
                                ControlState::Ready
                            } else {
                                ControlState::Disabled
                            },
                        }
                        .show_kind(ui, palette, ControlKind::Primary);
                        ctx.accesskit_node_builder(btn.id, |node| {
                            node.set_label(button_label);
                            if let Some(reason) = &submit_block {
                                node.set_description(reason.as_str());
                            }
                        });
                        if btn.clicked()
                            && submit_block.is_none()
                            && let Ok(dynamic_start_s) = parsed_duration
                        {
                            action = ConvergenceAssistantAction::ApproveDynamicStart {
                                project_path: project_path.to_path_buf(),
                                request: DynamicStartApproval {
                                    step_index: step.index,
                                    step_name: step.name.clone(),
                                    current_dynamic_start_s: step.current_dynamic_start_s,
                                    dynamic_start_s,
                                    engineer: self.engineer_input.trim().to_owned(),
                                    reason: if self.reason_input.trim().is_empty() {
                                        format!(
                                            "Approved start with inertia ({dynamic_start_s} s) in Convergence Assistant for step {}",
                                            step.name
                                        )
                                    } else {
                                        self.reason_input.trim().to_owned()
                                    },
                                    apply_immediately: self.apply_immediately,
                                },
                            };
                        }
                        let review_btn = Control {
                            label: "Open Agent Review",
                            state: ControlState::Ready,
                        }
                        .show_kind(ui, palette, ControlKind::Quiet);
                        if review_btn.clicked() {
                            action = ConvergenceAssistantAction::OpenAgentReview;
                        }
                    });
                    if let Some(reason) = submit_block {
                        ui.weak(reason);
                    }
                }
            });
        action
    }
}

pub fn draw_compact_repair_summary(
    ui: &mut Ui,
    ctx: &egui::Context,
    repairs: &[RepairRecord],
    active_stop: Option<&Diagnosis>,
) -> ConvergenceAssistantAction {
    let mut action = ConvergenceAssistantAction::None;
    if repairs.is_empty() && active_stop.is_none() {
        return action;
    }
    let palette = Palette::for_ui(ui);
    let (icon, color, title) = if let Some(stop) = active_stop {
        (
            stop_cause_icon(stop.cause),
            stop_cause_tone(stop.cause).color_for(ui),
            format!("Convergence stop · {}", stop_cause_title(stop.cause)),
        )
    } else {
        let count = repairs.len();
        (
            Icon::Info,
            palette.accent,
            format!(
                "Convergence assistant · {} automatic {} recorded",
                count,
                if count == 1 { "repair" } else { "repairs" }
            ),
        )
    };
    egui::Frame::new()
        .fill(palette.chassis)
        .stroke(Stroke::new(Metrics::DIVIDER, palette.divider))
        .corner_radius(Metrics::CORNER)
        .inner_margin(egui::Margin::same(Metrics::GAP as i8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let (icon_rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                paint_icon(ui.painter(), icon_rect, icon, color);
                ui.colored_label(color, title);
            });
            for (index, record) in repairs.iter().enumerate() {
                ui.label(
                    egui::RichText::new(format!(
                        "{}. {} — {} ({}% of step {})",
                        index + 1,
                        capitalize_first(record.repair.name()),
                        stop_cause_title(record.stopped.cause),
                        wording::format_number(record.stopped.load_reached * 100.0),
                        record.stopped.solver_step,
                    ))
                    .small()
                    .color(palette.secondary),
                );
            }
            if let Some(diagnosis) = active_stop.or_else(|| repairs.last().map(|r| &r.stopped)) {
                let locate = draw_diagnosis_locations(ui, ctx, diagnosis, palette);
                if locate != ConvergenceAssistantAction::None {
                    action = locate;
                }
            }
        });
    action
}

fn draw_diagnosis_card(
    ui: &mut Ui,
    ctx: &egui::Context,
    diagnosis: &Diagnosis,
    is_active: bool,
    palette: Palette,
) -> ConvergenceAssistantAction {
    let mut action = ConvergenceAssistantAction::None;
    let heading = if is_active {
        "Active stop diagnosis"
    } else {
        "Last stop before automatic repair succeeded"
    };
    emphasis_label(ui, heading, Metrics::SECTION);
    ui.add_space(Metrics::UNIT);

    let mut rows = vec![
        [
            ReviewCell::text("Cause").emphasis(),
            ReviewCell::text(stop_cause_title(diagnosis.cause))
                .color(stop_cause_tone(diagnosis.cause).color_for(ui)),
            ReviewCell::text("—"),
        ],
        [
            ReviewCell::text("Solver step").emphasis(),
            ReviewCell::text(diagnosis.solver_step.to_string())
                .detail("With bolts, solver step 1 is bolt tightening."),
            ReviewCell::text("—"),
        ],
        [
            ReviewCell::text("Load reached").emphasis(),
            ReviewCell::text(wording::format_number(diagnosis.load_reached * 100.0))
                .detail(format!("Load fraction: {}", number(diagnosis.load_reached))),
            ReviewCell::text("%"),
        ],
    ];
    if let Some(force) = &diagnosis.remaining_force {
        rows.push([
            ReviewCell::text("Largest unbalanced force").emphasis(),
            ReviewCell::text(wording::format_number(force.force_n))
                .color(palette.fault)
                .detail(format!(
                    "{} along {} at node {} ({}, {}, {}) m",
                    wording::format_exact_with_unit(force.force_n, Some("N")),
                    force.axis,
                    force.node,
                    number(force.at_m[0]),
                    number(force.at_m[1]),
                    number(force.at_m[2]),
                )),
            ReviewCell::text(format!("N ({})", force.axis)),
        ]);
    }
    if let Some(contact) = &diagnosis.changing_contact {
        rows.push([
            ReviewCell::text("Changing contact").emphasis(),
            ReviewCell::text(format!(
                "{} ({}–{} pts)",
                clean(&contact.contact),
                contact.fewest_points,
                contact.most_points
            ))
            .color(palette.caution)
            .detail(format!(
                "Contact {} switched between {} and {} active contact points in the last 12 iterations.",
                clean(&contact.contact),
                contact.fewest_points,
                contact.most_points
            )),
            ReviewCell::text("points"),
        ]);
    }
    if let Some(element) = &diagnosis.folding_element {
        rows.push([
            ReviewCell::text("Folding element").emphasis(),
            ReviewCell::text(format!(
                "#{} ({} → {})",
                element.element,
                wording::format_number(element.shape_before),
                wording::format_number(element.shape_now)
            ))
            .color(palette.fault)
            .detail(format!(
                "Element {} at ({}, {}, {}) m, size {}. Scaled Jacobian fell from {} to {}.",
                element.element,
                number(element.at_m[0]),
                number(element.at_m[1]),
                number(element.at_m[2]),
                wording::format_exact_with_unit(element.size_m, Some("m")),
                number(element.shape_before),
                number(element.shape_now),
            )),
            ReviewCell::text("Jacobian"),
        ]);
    }

    let columns = [
        Column {
            label: "Diagnostic",
            fraction: 1.7,
            kind: CellKind::Label,
        },
        Column {
            label: "Measured",
            fraction: 1.4,
            kind: CellKind::Decimal(4),
        },
        Column {
            label: "Unit",
            fraction: 0.7,
            kind: CellKind::Unit,
        },
    ];
    review_table(ui, &columns, &rows, None, None);

    ui.add_space(Metrics::UNIT);
    let locate = draw_diagnosis_locations(ui, ctx, diagnosis, palette);
    if locate != ConvergenceAssistantAction::None {
        action = locate;
    }
    action
}

fn draw_diagnosis_locations(
    ui: &mut Ui,
    ctx: &egui::Context,
    diagnosis: &Diagnosis,
    palette: Palette,
) -> ConvergenceAssistantAction {
    let mut action = ConvergenceAssistantAction::None;
    ui.horizontal_wrapped(|ui| {
        if let Some(force) = &diagnosis.remaining_force {
            let btn = icon_label_button(
                ui,
                Icon::Probe,
                &format!("Locate unbalanced force (node {})", force.node),
                palette,
                ControlKind::Secondary,
                ControlState::Ready,
            );
            ctx.accesskit_node_builder(btn.id, |node| {
                node.set_label(format!(
                    "Locate largest remaining force at node {} in 3D view",
                    force.node
                ));
            });
            if btn.clicked() {
                action = ConvergenceAssistantAction::LocatePoint {
                    position: force.at_m,
                    label: format!(
                        "Unbalanced force: {} ({})",
                        wording::format_with_unit(force.force_n, Some("N")),
                        force.axis
                    ),
                };
            }
        }
        if let Some(element) = &diagnosis.folding_element {
            let btn = icon_label_button(
                ui,
                Icon::Probe,
                &format!("Locate folding element #{}", element.element),
                palette,
                ControlKind::Secondary,
                ControlState::Ready,
            );
            ctx.accesskit_node_builder(btn.id, |node| {
                node.set_label(format!(
                    "Locate folding element {} in 3D view",
                    element.element
                ));
            });
            if btn.clicked() {
                action = ConvergenceAssistantAction::LocatePoint {
                    position: element.at_m,
                    label: format!("Folding element #{}", element.element),
                };
            }
        }
    });
    action
}

fn draw_journal_stops(ui: &mut Ui, messages: &[String], palette: Palette) {
    emphasis_label(ui, "Recorded stop messages", Metrics::SECTION);
    for msg in messages {
        egui::Frame::new()
            .fill(palette.chassis)
            .corner_radius(Metrics::CORNER)
            .inner_margin(egui::Margin::same(Metrics::GAP as i8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(clean(msg));
            });
        ui.add_space(Metrics::UNIT);
    }
}

pub fn finer_place_for(diagnosis: &Diagnosis) -> Option<RefinedPlace> {
    if matches!(
        diagnosis.cause,
        StopCause::RunsAway | StopCause::OutOfTime | StopCause::SwingsUntilOutOfTime
    ) {
        return None;
    }
    let (at_m, size) = match (&diagnosis.folding_element, &diagnosis.remaining_force) {
        (Some(element), _) => (element.at_m, element.size_m),
        (None, Some(force)) => (force.at_m, force.element_size_m?),
        (None, None) => return None,
    };
    if !size.is_finite() || size <= 0.0 || !at_m.iter().all(|v| v.is_finite()) {
        return None;
    }
    Some(RefinedPlace {
        at_m,
        reach_m: 2.0 * size,
        size_m: size / 2.0,
    })
}

pub fn build_repair_ladder(
    diagnosis: Option<&Diagnosis>,
    tried: &[RepairRecord],
    solved: bool,
    context: &CaseRepairContext,
) -> Vec<RepairLadderRow> {
    let has_tried = |repair: Repair| tried.iter().any(|record| record.repair == repair);
    let blocked_cause = diagnosis.and_then(|item| match item.cause {
        StopCause::RunsAway => Some(
            "A part moves away without limit. Add the missing support, contact, or friction before trying solver repairs."
                .to_owned(),
        ),
        StopCause::OutOfTime => Some(
            "Wall time ran out while the solver still made progress. Raise the wall time limit or coarsen non-critical regions."
                .to_owned(),
        ),
        StopCause::SwingsUntilOutOfTime => Some(
            "Wall time ran out while oscillating. Reduce the first load increment and inspect contact stiffness or load."
                .to_owned(),
        ),
        StopCause::NoEquilibrium | StopCause::TooManyIncrements => None,
    });
    RepairStepKind::ORDER
        .into_iter()
        .map(|kind| {
            let status = match kind {
                RepairStepKind::SmallerFirstStep => {
                    if has_tried(Repair::SmallerFirstStep) {
                        RepairStepStatus::Tried
                    } else if let Some(reason) = &blocked_cause {
                        RepairStepStatus::Blocked(reason.clone())
                    } else if solved {
                        RepairStepStatus::NotNeeded
                    } else {
                        RepairStepStatus::Available
                    }
                }
                RepairStepKind::SettledContact => {
                    if has_tried(Repair::SettledContact) {
                        RepairStepStatus::Tried
                    } else if !context.has_contact {
                        RepairStepStatus::NotApplicable("The case has no contact pairs.".into())
                    } else if let Some(reason) = &blocked_cause {
                        RepairStepStatus::Blocked(reason.clone())
                    } else if solved {
                        RepairStepStatus::NotNeeded
                    } else {
                        RepairStepStatus::Available
                    }
                }
                RepairStepKind::BetterMesh => {
                    if has_tried(Repair::BetterMesh) {
                        RepairStepStatus::Tried
                    } else if context.mesh_is_swept {
                        RepairStepStatus::NotApplicable(
                            "Swept meshes do not accept refined_places.".into(),
                        )
                    } else if context.has_accuracy_goal {
                        RepairStepStatus::NotApplicable(
                            "Runs with an accuracy goal control mesh refinement automatically."
                                .into(),
                        )
                    } else if let Some(reason) = &blocked_cause {
                        RepairStepStatus::Blocked(reason.clone())
                    } else if solved {
                        RepairStepStatus::NotNeeded
                    } else if diagnosis.and_then(finer_place_for).is_some() {
                        RepairStepStatus::Available
                    } else {
                        RepairStepStatus::NotApplicable(
                            "Requires a diagnosed stop location with local element size.".into(),
                        )
                    }
                }
                RepairStepKind::DynamicStart => {
                    let selected_idx = context
                        .static_steps
                        .iter()
                        .position(|step| step.large_displacement)
                        .unwrap_or(0);
                    if let Some(reason) =
                        dynamic_start_block_reason(diagnosis, context, selected_idx)
                    {
                        if context.static_steps.is_empty() {
                            RepairStepStatus::NotApplicable(reason)
                        } else {
                            RepairStepStatus::Blocked(reason)
                        }
                    } else if solved {
                        RepairStepStatus::NotNeeded
                    } else {
                        RepairStepStatus::NeedsApproval
                    }
                }
            };
            RepairLadderRow { kind, status }
        })
        .collect()
}

pub fn apply_mesh_refinement(project_path: &Path, place: RefinedPlace) -> Result<String, String> {
    if !place.at_m.iter().all(|v| v.is_finite())
        || !place.reach_m.is_finite()
        || place.reach_m < 0.0
        || !place.size_m.is_finite()
        || place.size_m <= 0.0
    {
        return Err("Refined place coordinates, reach, and size must be finite and valid.".into());
    }
    let lock = ProjectLock::try_acquire(project_path).map_err(|err| err.to_string())?;
    let locked_path = lock.project_path();
    settle_pending_edit(locked_path).map_err(|err| err.to_string())?;
    let raw_project = fs::read_to_string(locked_path).map_err(|err| err.to_string())?;
    let project = PreviewProject::from_json(&raw_project).map_err(|err| err.to_string())?;
    let pipeline = PipelineDocument::of_project(&project)
        .map_err(|err| err.to_string())?
        .ok_or_else(|| "The project has no pipeline.".to_owned())?;
    if pipeline.accuracy.is_some() {
        return Err("Projects with an accuracy goal manage refined_places automatically.".into());
    }
    let dir = locked_path.parent().unwrap_or(Path::new("."));
    let mesh_path = dir.join(&pipeline.mesh);
    let raw_mesh = fs::read_to_string(&mesh_path)
        .map_err(|err| format!("Failed to read {}: {err}", mesh_path.display()))?;
    let mut request: MeshRequest = serde_json::from_str(&raw_mesh)
        .map_err(|err| format!("Mesh request is not a JSON mesh request: {err}"))?;
    if request.sweep.is_some() {
        return Err("A swept mesh request cannot accept refined_places.".into());
    }
    if request.refined_places.len() >= MAX_REFINED_PLACES {
        return Err(format!(
            "Mesh request already has the maximum of {MAX_REFINED_PLACES} refined_places."
        ));
    }
    let clamped = RefinedPlace {
        size_m: place.size_m.min(request.maximum_size_m),
        ..place
    };
    request.refined_places.push(clamped);
    let serialized = serde_json::to_string_pretty(&request)
        .map(|text| text + "\n")
        .map_err(|err| err.to_string())?;
    write_atomic(&mesh_path, serialized.as_bytes()).map_err(|err| err.to_string())?;
    if let Ok(mut journal) = AgentJournal::open(locked_path) {
        let _ = journal.append(json!({
            "request_id": AgentJournal::next_request_id(),
            "actor": "engineer",
            "tool": "convergence_assistant_refine_mesh",
            "decision": "applied",
            "summary": {
                "repair": "better_mesh",
                "refined_place": clamped,
            }
        }));
    }
    Ok(format!(
        "Added refined_places entry ({} m at ({}, {}, {}) m) to {}. Run the pipeline again to re-mesh and solve.",
        wording::format_number(clamped.size_m),
        wording::format_number(clamped.at_m[0]),
        wording::format_number(clamped.at_m[1]),
        wording::format_number(clamped.at_m[2]),
        pipeline.mesh.display(),
    ))
}

pub fn submit_dynamic_start_approval(
    project_path: &Path,
    request: &DynamicStartApproval,
) -> Result<String, String> {
    if !request.dynamic_start_s.is_finite()
        || !(MIN_DYNAMIC_START_S..=MAX_DYNAMIC_START_S).contains(&request.dynamic_start_s)
    {
        return Err(format!(
            "dynamic_start_s must be between {MIN_DYNAMIC_START_S:e} and {MAX_DYNAMIC_START_S} s."
        ));
    }
    let engineer = request.engineer.trim();
    if engineer.is_empty() {
        return Err("Enter the engineer name before approving start with inertia.".into());
    }
    let new_num = Number::from_f64(request.dynamic_start_s)
        .ok_or_else(|| "dynamic_start_s must be a finite number.".to_owned())?;
    let old_val = match request.current_dynamic_start_s {
        Some(prev) => Number::from_f64(prev)
            .map(ParameterValue::Number)
            .unwrap_or(ParameterValue::Absent),
        None => ParameterValue::Absent,
    };
    let store = ProposalStore::new(project_path).map_err(|err| err.to_string())?;
    let draft = ProposalDraft {
        changes: vec![ChangeRequest {
            document: DesignDocument::Case,
            parameter: format!("/steps/{}/dynamic_start_s", request.step_index),
            old: old_val,
            new: ParameterValue::Number(new_num),
        }],
        rationale: format!(
            "Convergence assistant repair 4 (start with inertia): {}",
            request.reason.trim()
        ),
    };
    let submitter = Submitter::new("convergence-assistant", AgentJournal::next_request_id());
    let proposal = store
        .submit(draft, submitter)
        .map_err(|err| err.to_string())?;
    if !request.apply_immediately {
        return Ok(format!(
            "Submitted proposal {} for dynamic_start_s = {} s on step {}. Review and approve it in Agent Review.",
            proposal.id,
            wording::format_number(request.dynamic_start_s),
            request.step_name
        ));
    }
    let decided = store
        .approve(&proposal, engineer, Some(request.reason.trim()))
        .map_err(|err| err.to_string())?;
    let state = match &decided.proposal.status {
        ProposalState::Applied { .. } => "approved and applied",
        ProposalState::Approved { .. } => {
            "approved, but writing the case file was interrupted before apply finished"
        }
        other => other.name(),
    };
    Ok(format!(
        "Proposal {} (dynamic_start_s = {} s on step {}) {state}. Run the pipeline again to solve.",
        decided.proposal.id,
        wording::format_number(request.dynamic_start_s),
        request.step_name
    ))
}

fn dynamic_start_block_reason(
    diagnosis: Option<&Diagnosis>,
    context: &CaseRepairContext,
    selected_step_index: usize,
) -> Option<String> {
    if let Some(item) = diagnosis
        && item.cause == StopCause::RunsAway
    {
        return Some(
            "Start with inertia cannot fix an unconstrained part that runs away. Add a support, contact, or friction first."
                .to_owned(),
        );
    }
    if context.static_steps.is_empty() {
        return Some("No static step found in a version 3 case document.".to_owned());
    }
    let step = context
        .static_steps
        .get(selected_step_index)
        .or_else(|| context.static_steps.first())?;
    if !step.large_displacement {
        return Some(format!(
            "Step '{}' uses small displacement. dynamic_start_s requires a static step with large displacement.",
            step.name
        ));
    }
    if !context.all_materials_have_density {
        return Some(
            "Every material needs density_kg_m3 before enabling start with inertia.".to_owned(),
        );
    }
    None
}

fn parse_dynamic_start(input: &str) -> Result<f64, String> {
    let value: f64 = input
        .trim()
        .parse()
        .map_err(|_| "Enter a positive number of seconds for dynamic_start_s.".to_owned())?;
    if !value.is_finite() || !(MIN_DYNAMIC_START_S..=MAX_DYNAMIC_START_S).contains(&value) {
        return Err(format!(
            "dynamic_start_s must be between {MIN_DYNAMIC_START_S:e} and {MAX_DYNAMIC_START_S} s."
        ));
    }
    Ok(value)
}

fn inspect_case_context(
    project_path: &Path,
    project: &PreviewProject,
    provenance: Option<&Provenance>,
) -> CaseRepairContext {
    let mut ctx = CaseRepairContext::default();
    let dir = project_path.parent().unwrap_or(Path::new("."));
    let pipeline = PipelineDocument::of_project(project).ok().flatten();
    if let Some(pipeline) = &pipeline {
        ctx.has_accuracy_goal = pipeline.accuracy.is_some();
        let mesh_path = dir.join(&pipeline.mesh);
        if let Ok(raw) = fs::read_to_string(&mesh_path)
            && let Ok(request) = serde_json::from_str::<MeshRequest>(&raw)
        {
            ctx.mesh_is_swept = request.sweep.is_some();
            ctx.existing_refined_places = request.refined_places.len();
        }
    }
    let case_doc = provenance.map(|item| item.case.clone()).or_else(|| {
        pipeline
            .as_ref()
            .and_then(|item| CaseDocument::read(&dir.join(&item.case)).ok())
    });
    if let Some(CaseDocument::General(case)) = case_doc {
        ctx.has_contact = case
            .interactions()
            .iter()
            .any(|item| matches!(item, Interaction::Contact(_)));
        ctx.all_materials_have_density = !case.materials().is_empty()
            && case
                .materials()
                .iter()
                .all(|material| material.density_kg_m3.is_some_and(|d| d > 0.0));
        ctx.static_steps = case
            .steps()
            .iter()
            .enumerate()
            .filter_map(|(index, step)| match &step.analysis {
                Analysis::Static {
                    displacement,
                    dynamic_start_s,
                    ..
                } => Some(DynamicStartStep {
                    index,
                    name: step.name.as_str().to_owned(),
                    large_displacement: *displacement == DisplacementTheory::Large,
                    current_dynamic_start_s: *dynamic_start_s,
                }),
                _ => None,
            })
            .collect();
    }
    ctx
}

fn load_stored_stop(store_path: &Path) -> Option<Diagnosis> {
    let candidate = store_path
        .join(StageName::Solve.directory_name())
        .join("stopped.json");
    let raw = fs::read_to_string(candidate).ok()?;
    serde_json::from_str::<Diagnosis>(&raw).ok()
}

fn extract_journal_stop_messages(journal: &JournalTail) -> Vec<String> {
    let mut found = Vec::new();
    for entry in journal.entries.iter().rev() {
        let Some(summary) = &entry.summary else {
            continue;
        };
        let text = match summary {
            serde_json::Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        if text.contains("the solve stopped.")
            || text.contains("found no equilibrium")
            || text.contains("moves away without limit")
            || text.contains("is about to fold")
            || text.contains("reached its time limit")
        {
            found.push(text);
            if found.len() >= 5 {
                break;
            }
        }
    }
    found
}

fn stop_cause_title(cause: StopCause) -> &'static str {
    match cause {
        StopCause::NoEquilibrium => "No equilibrium reached",
        StopCause::TooManyIncrements => "Maximum increments reached",
        StopCause::RunsAway => "Unconstrained motion (runs away)",
        StopCause::OutOfTime => "Wall time limit reached (still progressing)",
        StopCause::SwingsUntilOutOfTime => "Wall time limit reached (oscillating)",
    }
}

fn stop_cause_icon(cause: StopCause) -> Icon {
    match cause {
        StopCause::OutOfTime => Icon::Warning,
        StopCause::NoEquilibrium
        | StopCause::TooManyIncrements
        | StopCause::RunsAway
        | StopCause::SwingsUntilOutOfTime => Icon::Error,
    }
}

fn stop_cause_tone(cause: StopCause) -> Tone {
    match cause {
        StopCause::OutOfTime => Tone::Caution,
        StopCause::NoEquilibrium
        | StopCause::TooManyIncrements
        | StopCause::RunsAway
        | StopCause::SwingsUntilOutOfTime => Tone::Bad,
    }
}

fn stop_guidance(diagnosis: &Diagnosis, tried: &[RepairRecord]) -> String {
    match diagnosis.cause {
        StopCause::RunsAway => {
            "No automatic repair helps when a part is unconstrained. Add the support, contact, or friction that holds this part."
                .to_owned()
        }
        StopCause::OutOfTime => {
            "The solver still made progress when wall time ended. Raise the wall time limit in Solve Resources, or use coarser elements away from critical places."
                .to_owned()
        }
        StopCause::SwingsUntilOutOfTime => {
            "More time alone will not help. Set a smaller first increment and inspect the contact and loading at the stop location."
                .to_owned()
        }
        StopCause::NoEquilibrium | StopCause::TooManyIncrements => {
            let is_refined = tried.iter().any(|item| item.repair == Repair::BetterMesh);
            match finer_place_for(diagnosis).filter(|_| !is_refined) {
                Some(place) => format!(
                    "Try Repair 3: local refinement to {} around ({}, {}, {}) m. If equilibrium still fails, review and approve Repair 4 (start with inertia).",
                    wording::format_with_unit(place.size_m, Some("m")),
                    wording::format_number(place.at_m[0]),
                    wording::format_number(place.at_m[1]),
                    wording::format_number(place.at_m[2]),
                ),
                None => {
                    "Automatic repairs are exhausted. Review and approve Repair 4 (start with inertia) if an inertial loading path is physically acceptable."
                        .to_owned()
                }
            }
        }
    }
}

fn capitalize_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::{FontSet, Theme};
    use isogaze_pipeline::{ChangingContact, FoldingElement, RemainingForce};

    fn sample_diagnosis(cause: StopCause) -> Diagnosis {
        Diagnosis {
            cause,
            solver_step: 2,
            load_reached: 0.42,
            remaining_force: Some(RemainingForce {
                force_n: 1450.0,
                axis: 'z',
                at_m: [0.12, 0.04, 0.02],
                node: 48,
                element_size_m: Some(0.008),
            }),
            changing_contact: Some(ChangingContact {
                contact: "flange_seat".into(),
                fewest_points: 112,
                most_points: 244,
            }),
            folding_element: Some(FoldingElement {
                element: 19,
                at_m: [0.10, 0.03, 0.01],
                size_m: 0.006,
                shape_before: 0.88,
                shape_now: 0.04,
            }),
        }
    }

    #[test]
    fn finer_place_prefers_folding_element_and_skips_runaway_or_timeout() {
        let diag = sample_diagnosis(StopCause::NoEquilibrium);
        let place = finer_place_for(&diag).expect("folding element gives refined place");
        assert_eq!(place.at_m, [0.10, 0.03, 0.01]);
        assert!((place.reach_m - 0.012).abs() < 1e-12);
        assert!((place.size_m - 0.003).abs() < 1e-12);

        for blocked in [
            StopCause::RunsAway,
            StopCause::OutOfTime,
            StopCause::SwingsUntilOutOfTime,
        ] {
            assert_eq!(finer_place_for(&sample_diagnosis(blocked)), None);
        }
    }

    #[test]
    fn repair_ladder_preserves_fixed_order_and_blocks_physics_change_without_density() {
        let context = CaseRepairContext {
            has_contact: true,
            all_materials_have_density: false,
            mesh_is_swept: false,
            has_accuracy_goal: false,
            existing_refined_places: 0,
            static_steps: vec![DynamicStartStep {
                index: 0,
                name: "press".into(),
                large_displacement: true,
                current_dynamic_start_s: None,
            }],
        };
        let tried = vec![RepairRecord {
            repair: Repair::SmallerFirstStep,
            reason: "Reduced first increment".into(),
            stopped: sample_diagnosis(StopCause::NoEquilibrium),
        }];
        let ladder = build_repair_ladder(
            Some(&sample_diagnosis(StopCause::NoEquilibrium)),
            &tried,
            false,
            &context,
        );
        assert_eq!(ladder.len(), 4);
        assert_eq!(ladder[0].kind, RepairStepKind::SmallerFirstStep);
        assert_eq!(ladder[0].status, RepairStepStatus::Tried);
        assert_eq!(ladder[1].kind, RepairStepKind::SettledContact);
        assert_eq!(ladder[1].status, RepairStepStatus::Available);
        assert_eq!(ladder[2].kind, RepairStepKind::BetterMesh);
        assert_eq!(ladder[2].status, RepairStepStatus::Available);
        assert_eq!(ladder[3].kind, RepairStepKind::DynamicStart);
        assert!(matches!(ladder[3].status, RepairStepStatus::Blocked(_)));

        let with_density = CaseRepairContext {
            all_materials_have_density: true,
            ..context
        };
        let ladder = build_repair_ladder(
            Some(&sample_diagnosis(StopCause::NoEquilibrium)),
            &tried,
            false,
            &with_density,
        );
        assert_eq!(ladder[3].status, RepairStepStatus::NeedsApproval);
    }

    #[test]
    fn convergence_assistant_renders_diagnosis_and_recorded_repairs() {
        let mut state = ConvergenceAssistantState {
            project_path: Some(PathBuf::from("/tmp/demo/project.json")),
            solve_finished: false,
            active_stop: Some(sample_diagnosis(StopCause::NoEquilibrium)),
            repairs: vec![RepairRecord {
                repair: Repair::SmallerFirstStep,
                reason: "Smaller initial increment".into(),
                stopped: sample_diagnosis(StopCause::NoEquilibrium),
            }],
            case_context: CaseRepairContext {
                has_contact: true,
                all_materials_have_density: true,
                static_steps: vec![DynamicStartStep {
                    index: 0,
                    name: "load".into(),
                    large_displacement: true,
                    current_dynamic_start_s: None,
                }],
                ..CaseRepairContext::default()
            },
            ..ConvergenceAssistantState::default()
        };
        let ctx = egui::Context::default();
        Theme::Light.install(&ctx, &FontSet::default());
        let mut texts = Vec::new();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(960.0, 960.0),
                )),
                ..Default::default()
            },
            |ui| {
                let _ = state.ui(ui, &ctx);
            },
        );
        for clipped in &output.shapes {
            if let egui::Shape::Text(text) = &clipped.shape {
                texts.push(text.galley.text().to_owned());
            }
        }
        output.textures_delta.clear();
        let drawn = texts.join("\n");
        assert!(drawn.contains("No equilibrium reached"), "{drawn}");
        assert!(drawn.contains("flange_seat"), "{drawn}");
        assert!(drawn.contains("Locate unbalanced force"), "{drawn}");
        assert!(drawn.contains("Locate folding element"), "{drawn}");
        assert!(drawn.contains("Start with inertia"), "{drawn}");
    }
}
