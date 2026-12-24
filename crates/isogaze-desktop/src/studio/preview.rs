use std::path::{Path, PathBuf};

use eframe::egui;
use isogaze_pipeline::draft::Part;

use crate::design::{ControlKind, Icon, Metrics, Palette};

use super::agent::{AgentState, comparison_table};
use super::model::CadModel;
use super::panels::{button, heading, help, status};
use super::service::Task;

pub struct Candidate {
    pub base: Option<usize>,
    pub what: String,
    pub part: Part,
}

pub struct Preview {
    candidate: Candidate,
    project: PathBuf,
    draft: String,
    request: String,
    reason: String,
    building: Option<Task<CadModel>>,
    pub shape: Option<Result<CadModel, String>>,
    pub(super) saving: Option<Task<usize>>,
    failed: Option<String>,
}

pub enum PreviewEnd {
    Added(usize),
    Discarded,
}

impl Preview {
    pub fn new(
        candidate: Candidate,
        project: &Path,
        draft: String,
        request: String,
        building: Task<CadModel>,
    ) -> Self {
        Self {
            project: project.to_owned(),
            building: Some(building),
            candidate,
            draft,
            request,
            reason: String::new(),
            shape: None,
            saving: None,
            failed: None,
        }
    }

    pub fn belongs_to(&self, agent: &AgentState) -> bool {
        agent.project() == Some(self.project.as_path())
            && agent.current().is_some_and(|draft| draft.id == self.draft)
    }

    pub fn before(&self, agent: &AgentState) -> Option<(usize, PathBuf)> {
        let at = self.candidate.base?;
        let draft = agent.current()?;
        if !self.belongs_to(agent) {
            return None;
        }
        Some((at, draft.shape_path(at)?))
    }

    pub fn is_saving(&self) -> bool {
        self.saving.is_some()
    }

    pub fn is_busy(&self) -> bool {
        self.building.is_some() || self.saving.is_some()
    }

    pub fn poll(&mut self) -> Option<PreviewEnd> {
        if let Some(built) = self.building.as_ref().and_then(Task::finished) {
            self.building = None;
            self.shape = Some(built);
        }
        let saved = self.saving.as_ref().and_then(Task::finished)?;
        self.saving = None;
        match saved {
            Ok(at) => Some(PreviewEnd::Added(at)),
            Err(error) => {
                self.failed = Some(error);
                None
            }
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        project: &Path,
        before: Option<&CadModel>,
    ) -> Option<PreviewEnd> {
        let palette = Palette::for_ui(ui);
        heading(ui, &format!("Preview: {}", self.candidate.what));
        if self.saving.is_none() {
            help(ui, "Nothing is added to the draft yet.");
        }
        let mut end = None;
        match &self.shape {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Building the shape");
                });
            }
            Some(Err(error)) => status(ui, Icon::Error, palette.fault, error),
            Some(Ok(after)) => {
                let units = after.units();
                let volume = |model: &CadModel| {
                    model
                        .volume_m3()
                        .map_or_else(|| "not closed".into(), |value| units.volume(value))
                };
                let none = || "none".to_owned();
                comparison_table(
                    ui,
                    [
                        (
                            "Volume".into(),
                            before.map_or_else(none, volume),
                            volume(after),
                        ),
                        (
                            "Area".into(),
                            before.map_or_else(none, |model| units.area(model.area_m2())),
                            units.area(after.area_m2()),
                        ),
                    ]
                    .into_iter(),
                );
            }
        }
        if let Some(error) = &self.failed {
            status(ui, Icon::Error, palette.fault, error);
        }
        let is_built = matches!(self.shape, Some(Ok(_)));
        if is_built {
            ui.add_space(Metrics::UNIT);
            let field = ui.add_enabled(
                self.saving.is_none(),
                egui::TextEdit::singleline(&mut self.reason)
                    .desired_width(f32::INFINITY)
                    .hint_text("Why do you change it?"),
            );
            field.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Reason for the change")
            });
        }
        ui.add_space(Metrics::UNIT);
        ui.horizontal(|ui| {
            if button(
                ui,
                "Add to draft",
                ControlKind::Primary,
                project == self.project
                    && is_built
                    && self.saving.is_none()
                    && !self.reason.trim().is_empty(),
            ) {
                self.failed = None;
                self.saving = Some(Task::record(
                    project,
                    &self.draft,
                    &self.request,
                    self.candidate.part.clone(),
                    &self.reason,
                    self.candidate.base,
                ));
            }
            if button(ui, "Discard", ControlKind::Secondary, self.saving.is_none()) {
                end = Some(PreviewEnd::Discarded);
            }
            if self.saving.is_some() {
                ui.spinner();
                ui.label("Adding");
            }
        });
        ui.separator();
        end
    }
}
