use crate::design::{Control, ControlKind, ControlState, Palette};
use eframe::egui;
use isogaze_core::{
    admission::ProductBudgets,
    journal::{ManifestUpdate, settle_pending_edit},
    project::{PreviewProject, sha256_bytes},
    project_lock::ProjectLock,
};
use isogaze_pipeline::{PipelineDocument, Provenance, SolveGrant, WallTime};
use std::{fs, path::Path};

#[derive(Debug, Clone)]
pub struct ResourceEditor {
    baseline: String,
    cores: String,
    memory_bytes: String,
    disk_bytes: String,
    wall_time: String,
    pub(crate) error: Option<String>,
    observed: Option<ResourceUse>,
}

#[derive(Debug, Clone)]
struct ResourceUse {
    wall_ms: u64,
    peak_memory_bytes: Option<u64>,
    sampled_staging_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveResources {
    baseline: String,
    grant: SolveGrant,
    wall_time: WallTime,
}

impl ResourceEditor {
    pub fn new(
        digest: String,
        pipeline: &PipelineDocument,
        provenance: Option<&Provenance>,
    ) -> Self {
        Self {
            baseline: digest,
            cores: pipeline.solve_resources.cores.to_string(),
            memory_bytes: pipeline.solve_resources.memory_bytes.to_string(),
            disk_bytes: pipeline.solve_resources.disk_bytes.to_string(),
            wall_time: u64::from(pipeline.wall_time_s).to_string(),
            error: None,
            observed: provenance.map(|run| ResourceUse {
                wall_ms: run.solver_wall_ms.saturating_add(run.connector_wall_ms),
                peak_memory_bytes: run.container_peak_bytes,
                sampled_staging_bytes: run.staging_peak_bytes,
            }),
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, saving: bool) -> Option<SaveResources> {
        ui.collapsing("Solve Resources", |ui| {
            field(ui, "CPU cores", &mut self.cores);
            field(ui, "Memory in bytes", &mut self.memory_bytes);
            field(ui, "Staging space in bytes", &mut self.disk_bytes);
            field(ui, "Wall time in seconds", &mut self.wall_time);
            let apply = Control {
                label: "Save Solve Resources",
                state: if saving {
                    ControlState::Loading
                } else {
                    ControlState::Ready
                },
            }
            .show_kind(ui, Palette::for_ui(ui), ControlKind::Secondary);
            let mut save = None;
            if !saving && apply.clicked() {
                match self.request() {
                    Ok(request) => {
                        self.error = None;
                        save = Some(request);
                    }
                    Err(error) => self.error = Some(error),
                }
            }
            if let Some(error) = &self.error {
                ui.colored_label(crate::review_text::Tone::Bad.color_for(ui), error);
            }
            if let Some(observed) = &self.observed {
                ui.label(format!(
                    "Last solve wall time {:.3} seconds",
                    observed.wall_ms as f64 / 1000.0
                ));
                if let Some(bytes) = observed.peak_memory_bytes {
                    ui.label(format!("Last solve peak memory {bytes} bytes"));
                } else {
                    ui.label("Last solve peak memory unavailable");
                }
                if let Some(bytes) = observed.sampled_staging_bytes {
                    ui.label(format!("Last solve sampled staging peak {bytes} bytes"));
                }
            }
            save
        })
        .body_returned
        .flatten()
    }

    pub(crate) fn request(&self) -> Result<SaveResources, String> {
        let grant = SolveGrant {
            cores: self
                .cores
                .trim()
                .parse()
                .map_err(|_| "Enter a positive number of CPU cores.")?,
            memory_bytes: self
                .memory_bytes
                .trim()
                .parse()
                .map_err(|_| "Enter a positive byte count for memory.")?,
            disk_bytes: self
                .disk_bytes
                .trim()
                .parse()
                .map_err(|_| "Enter a positive byte count for staging space.")?,
        };
        let seconds = self
            .wall_time
            .trim()
            .parse()
            .map_err(|_| "Enter a positive number of seconds for wall time.")?;
        let wall_time = WallTime::from_seconds(seconds).map_err(|error| error.to_string())?;
        Ok(SaveResources {
            baseline: self.baseline.clone(),
            grant,
            wall_time,
        })
    }
}

fn field(ui: &mut egui::Ui, name: &str, value: &mut String) {
    ui.horizontal(|ui| {
        let label = ui.label(name);
        ui.add(egui::TextEdit::singleline(value).desired_width(125.0))
            .labelled_by(label.id);
    });
}

pub fn save(
    path: &Path,
    request: SaveResources,
    budgets: &ProductBudgets,
) -> Result<(), Box<dyn std::error::Error>> {
    let limits = request.grant.limits(request.wall_time);
    limits.validate_host(&std::env::temp_dir())?;
    let _lease = budgets.reserve(limits.resources(1), "solver and Docker client")?;
    let lock = ProjectLock::try_acquire(path)?;
    let path = lock.project_path();
    settle_pending_edit(path)?;
    let raw = fs::read_to_string(path)?;
    if sha256_bytes(raw.as_bytes()) != request.baseline {
        return Err(
            "The project changed. Refresh Pipeline Status and re-enter the resource limits.".into(),
        );
    }
    let mut project = PreviewProject::from_json(&raw)?;
    let mut pipeline =
        PipelineDocument::of_project(&project)?.ok_or("The project has no pipeline.")?;
    pipeline.wall_time_s = request.wall_time;
    pipeline.solve_resources = request.grant;
    project
        .extensions
        .insert("pipeline", &serde_json::to_string(&pipeline)?)?;
    let update = ManifestUpdate::begin(&lock)?;
    project.save_atomic(path)?;
    update.commit()?;
    Ok(())
}
