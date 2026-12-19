//! Typed integration hooks for Phase 03C (analysis operators, linked plots, exact export, and
//! minimal project save/reopen).
//!
//! The desktop shell owns docking, native open, virtual catalog, pipeline outline, inspector,
//! bounded jobs, keyboard navigation, 3D pressure/velocity rendering, and physical time controls.
//! [`crate::workflow_bridge::CoreWorkflowHooks`] implements [`DesktopHooks`] against the shared
//! `isogaze_core::{workflow, project, export}` APIs for headless/desktop parity.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui;
use isogaze_core::{
    Association, Dataset,
    export::{ExportArtifact, FigureSpec, OverwritePolicy},
    graph::{GraphRevision, Node, NodeId},
    project::PreviewProject,
    publication::{GraphOutputs, PublishedSnapshot},
    vtk_series::TimeSeries,
    workflow::{OpenedSource, WorkflowOutputs},
};

use crate::catalog::CatalogId;
use crate::native_open::SourceKind;
use crate::render::{
    Camera, ColorMap, PickResult, RenderQuality, RepresentationMode, VectorDisplay,
};
use crate::time::{TimeInterpolationMode, TimeSeekMode};
use crate::workspace::{LayoutPreset, ThemePreference};

/// Serializable-ready summary of desktop workspace state handed to a `03C` project hook.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectSnapshot {
    pub project_name: String,
    pub source_path: Option<PathBuf>,
    pub source_kind: Option<SourceKind>,
    pub graph_revision: u64,
    pub graph_nodes: Vec<Node>,
    pub active_field: Option<(Association, String)>,
    pub vector_display: VectorDisplay,
    pub colormap: ColorMap,
    pub representation: RepresentationMode,
    pub show_velocity_glyphs: bool,
    pub render_quality: RenderQuality,
    pub camera: Camera,
    pub requested_time: Option<f64>,
    pub displayed_time: Option<f64>,
    pub seek_mode: TimeSeekMode,
    pub interpolation_mode: TimeInterpolationMode,
    pub layout_preset: LayoutPreset,
    pub theme: ThemePreference,
    pub selected_catalog_ids: BTreeSet<CatalogId>,
    pub hidden_catalog_ids: BTreeSet<CatalogId>,
    pub locked_catalog_ids: BTreeSet<CatalogId>,
}

/// State returned by a `03C` project hook when reopening a saved project.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectRestore {
    pub project_name: String,
    pub source_path: Option<PathBuf>,
    pub graph_nodes: Vec<Node>,
    pub active_field: Option<(Association, String)>,
    pub vector_display: VectorDisplay,
    pub colormap: ColorMap,
    pub representation: RepresentationMode,
    pub show_velocity_glyphs: bool,
    pub render_quality: RenderQuality,
    pub camera: Option<Camera>,
    pub requested_time: Option<f64>,
    pub layout_preset: Option<LayoutPreset>,
    pub theme: Option<ThemePreference>,
}

/// Exact export bundle request executed asynchronously through `isogaze_core::export`.
#[derive(Debug, Clone)]
pub struct ExportRequest {
    pub history_csv: Option<PathBuf>,
    pub slice_csv: Option<PathBuf>,
    pub history_svg: Option<PathBuf>,
    pub history_png: Option<PathBuf>,
    pub figure_spec: FigureSpec,
    pub overwrite: OverwritePolicy,
}

/// Read-only view of committed desktop state supplied to `03C` analysis and plot hooks.
pub struct HookContext<'a> {
    pub source_path: Option<&'a PathBuf>,
    pub opened_source: Option<&'a Arc<OpenedSource>>,
    pub dataset: Option<&'a Arc<Dataset>>,
    pub time_series: Option<&'a Arc<TimeSeries>>,
    pub graph_revision: Option<&'a GraphRevision>,
    pub graph_outputs: Option<&'a Arc<GraphOutputs>>,
    pub workflow_project: Option<&'a PreviewProject>,
    pub workflow_outputs: Option<&'a PublishedSnapshot<WorkflowOutputs>>,
    pub last_export_artifacts: &'a [ExportArtifact],
    pub active_field: Option<(Association, &'a str)>,
    pub last_pick: Option<&'a PickResult>,
    pub displayed_time: Option<f64>,
    pub requested_time: Option<f64>,
    pub is_stale: bool,
    pub quality: RenderQuality,
}

/// Actions a `03C` hook can emit back to the desktop shell without direct mutation.
#[derive(Debug, Clone)]
pub enum HookAction {
    /// Add a node to the pipeline draft (validates on commit/run).
    AddPipelineNode(Node),
    /// Replace parameters on an existing pipeline node in draft.
    UpdatePipelineNode(Node),
    /// Focus a specific node in the pipeline outline and inspector.
    SelectNode(NodeId),
    /// Execute the current pipeline draft at the requested quality.
    RunPipeline { quality: RenderQuality },
    /// Execute the unified shared-core [`PreviewProject`] workflow asynchronously with cancellation.
    RunSharedWorkflow {
        project: PreviewProject,
        quality: RenderQuality,
    },
    /// Execute exact CSV/SVG/PNG exports asynchronously through `isogaze_core::export`.
    RunExactExport(ExportRequest),
    /// Save the active [`PreviewProject`] atomically to disk via `PreviewProject::save_atomic`.
    SaveProjectTo(PathBuf),
    /// Safe-open a saved [`PreviewProject`] from disk via `PreviewProject::load_safe` and run it.
    ReopenProjectFrom(PathBuf),
    /// Select a field for 3D viewport coloring.
    SelectField {
        association: Association,
        name: String,
    },
    /// Seek the physical time controller to the requested physical timestamp.
    SeekPhysicalTime(f64),
    /// Restore a project state loaded by the project hook.
    RestoreProject(ProjectRestore),
    /// Surface a status or diagnostic banner in the workspace.
    Notify { message: String, is_error: bool },
}

/// Capabilities advertised by a [`DesktopHooks`] provider so unsupported UI controls are
/// disabled explicitly with a clear reason (`plans/03-preview.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HookCapabilities {
    pub analysis_panel: bool,
    pub plot_panel: bool,
    pub project_save_reopen: bool,
    pub exact_export: bool,
}

/// Extension point implemented by Phase `03C` to attach analysis tools, linked plots,
/// exact CSV/figure export, and minimal project save/reopen to the desktop shell.
pub trait DesktopHooks: Send {
    /// Declares which `03C` surfaces are active.
    fn capabilities(&self) -> HookCapabilities {
        HookCapabilities::default()
    }

    /// Renders optional `03C` analysis controls inside the Analysis dock tab.
    fn ui_analysis(&mut self, _ui: &mut egui::Ui, _ctx: &HookContext<'_>) -> Vec<HookAction> {
        Vec::new()
    }

    /// Renders optional `03C` linked plots (e.g., physical-time pressure history or slice profile).
    fn ui_plot(&mut self, _ui: &mut egui::Ui, _ctx: &HookContext<'_>) -> Vec<HookAction> {
        Vec::new()
    }

    /// Saves the current desktop snapshot through the `03C` project persistence layer.
    fn save_project(&mut self, _snapshot: &ProjectSnapshot) -> Result<String, String> {
        Err(
            "Project save is disabled in 03A/03B preview until 03C persistence hook is attached"
                .to_string(),
        )
    }

    /// Reopens a saved project through the `03C` project persistence layer.
    fn reopen_project(&mut self) -> Result<Option<ProjectRestore>, String> {
        Err(
            "Project reopen is disabled in 03A/03B preview until 03C persistence hook is attached"
                .to_string(),
        )
    }

    /// Runs exact CSV/figure export through the `03C` export hook.
    fn export_exact(&mut self, _ctx: &HookContext<'_>) -> Result<String, String> {
        Err(
            "Exact CSV/figure export is disabled in 03A/03B preview until 03C export hook is attached"
                .to_string(),
        )
    }

    /// Optional configured [`ExportRequest`] so toolbar/palette Export commands route through the
    /// desktop shell's asynchronous `JobManager` path without duplicating exporter logic.
    fn default_export_request(&self, _ctx: &HookContext<'_>) -> Option<ExportRequest> {
        None
    }

    /// Optional configured project path so toolbar/palette Save and Reopen commands share the
    /// desktop shell's atomic save and safe-reopen workflow path.
    fn default_project_path(&self) -> Option<PathBuf> {
        None
    }
}

/// Default hook implementation used by standalone `03A`/`03B` tests.
#[derive(Debug, Default)]
pub struct NoopHooks;

impl DesktopHooks for NoopHooks {}

#[cfg(test)]
mod tests {
    use super::*;

    struct RecordingHooks {
        saved: Option<ProjectSnapshot>,
    }

    impl DesktopHooks for RecordingHooks {
        fn capabilities(&self) -> HookCapabilities {
            HookCapabilities {
                analysis_panel: true,
                plot_panel: true,
                project_save_reopen: true,
                exact_export: true,
            }
        }

        fn save_project(&mut self, snapshot: &ProjectSnapshot) -> Result<String, String> {
            self.saved = Some(snapshot.clone());
            Ok(format!("saved {}", snapshot.project_name))
        }

        fn reopen_project(&mut self) -> Result<Option<ProjectRestore>, String> {
            Ok(self.saved.as_ref().map(|s| ProjectRestore {
                project_name: s.project_name.clone(),
                source_path: s.source_path.clone(),
                graph_nodes: s.graph_nodes.clone(),
                active_field: s.active_field.clone(),
                vector_display: s.vector_display,
                colormap: s.colormap,
                representation: s.representation,
                show_velocity_glyphs: s.show_velocity_glyphs,
                render_quality: s.render_quality,
                camera: Some(s.camera),
                requested_time: s.requested_time,
                layout_preset: Some(s.layout_preset),
                theme: Some(s.theme),
            }))
        }

        fn export_exact(&mut self, ctx: &HookContext<'_>) -> Result<String, String> {
            let pts = ctx.dataset.map_or(0, |d| d.points.len());
            Ok(format!("exported {pts} points"))
        }
    }

    #[test]
    fn noop_hooks_explicitly_disable_03c_capabilities() {
        let mut hooks = NoopHooks;
        let caps = hooks.capabilities();
        assert!(!caps.analysis_panel);
        assert!(!caps.plot_panel);
        assert!(!caps.project_save_reopen);
        assert!(!caps.exact_export);
        assert!(hooks.reopen_project().is_err());
    }

    #[test]
    fn custom_03c_hooks_roundtrip_project_snapshot() {
        let mut hooks = RecordingHooks { saved: None };
        let snap = ProjectSnapshot {
            project_name: "cavity-preview".into(),
            source_path: Some(PathBuf::from("fixtures/phase-02/f-cube.vtu")),
            source_kind: Some(SourceKind::VtuAscii),
            graph_revision: 2,
            graph_nodes: vec![],
            active_field: Some((Association::Point, "pressure".into())),
            vector_display: VectorDisplay::Magnitude,
            colormap: ColorMap::Viridis,
            representation: RepresentationMode::SurfaceWithEdges,
            show_velocity_glyphs: false,
            render_quality: RenderQuality::Exact,
            camera: Camera::default(),
            requested_time: Some(0.5),
            displayed_time: Some(0.5),
            seek_mode: TimeSeekMode::Physical,
            interpolation_mode: TimeInterpolationMode::NearestSample,
            layout_preset: LayoutPreset::DefaultSplit,
            theme: ThemePreference::Dark,
            selected_catalog_ids: BTreeSet::from([CatalogId(1)]),
            hidden_catalog_ids: BTreeSet::new(),
            locked_catalog_ids: BTreeSet::new(),
        };
        let msg = hooks.save_project(&snap).unwrap();
        assert_eq!(msg, "saved cavity-preview");
        let restored = hooks.reopen_project().unwrap().unwrap();
        assert_eq!(restored.project_name, "cavity-preview");
        assert_eq!(restored.requested_time, Some(0.5));
    }
}
