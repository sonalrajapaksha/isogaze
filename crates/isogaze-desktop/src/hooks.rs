//! Typed integration hooks for Phase 03C (analysis operators, linked plots, exact export, and
//! minimal project save/reopen).
//!
//! The desktop shell owns docking, native open, virtual catalog, pipeline outline, inspector,
//! bounded jobs, keyboard navigation, 3D pressure/velocity rendering, and physical time controls.
//! [`crate::workflow_bridge::CoreWorkflowHooks`] implements [`DesktopHooks`] against the shared
//! `isogaze_core::{workflow, project, export}` APIs for headless/desktop parity.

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

use crate::render::{PickResult, RenderQuality};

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

    fn draft_project(&self) -> Option<&PreviewProject> {
        None
    }

    fn reset_draft(&mut self) {}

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

    #[test]
    fn noop_hooks_explicitly_disable_03c_capabilities() {
        let hooks = NoopHooks;
        let caps = hooks.capabilities();
        assert!(!caps.analysis_panel);
        assert!(!caps.plot_panel);
        assert!(!caps.project_save_reopen);
        assert!(!caps.exact_export);
        assert!(hooks.draft_project().is_none());
    }
}
