//! Main `eframe` + `wgpu` + `egui_dock` + AccessKit desktop workbench application.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc::Receiver};
use std::time::{Duration, Instant};

use eframe::egui;
use egui_dock::{DockArea, DockState, TabViewer};
use isogaze_core::{
    Association, Dataset,
    catalog::VtuCatalog,
    execution::ExecutionOutput,
    export::{ExportArtifact, ExportError, FigureSpec, OverwritePolicy},
    graph::{CancellationToken, Node, NodeId, Operation},
    project::{PreviewProject, QualityMode},
    publication::{GraphOutputs, PublishedSnapshot},
    vtk_series::TimeSeries,
    workflow::{OpenedSource, WorkflowOutputs, default_project_for_source},
};

use crate::catalog::{CatalogId, SortOrder, VirtualCatalog};
use crate::comparison_panel::{
    ComparisonPanelAction, ComparisonPanelState, ComparisonSlot, IterationSnapshot,
};
use crate::convergence_assistant::{
    ConvergenceAssistantAction, ConvergenceAssistantState, DynamicStartApproval,
    apply_mesh_refinement, submit_dynamic_start_approval,
};
use crate::hooks::{DesktopHooks, ExportRequest, HookAction, HookCapabilities, HookContext};
use crate::jobs::{JobEvent, JobManager, JobState};
use crate::native_open::{
    NativeOpenResult, RecentSources, SourceKind, classify_source_path, discover_workspace_fixtures,
    open_dataset_dialog_async,
};
use crate::notices::Message;
use crate::outline::{
    FILTER_CATALOG, NodeStatus, PipelineOutline, gives_dataset, node_summary, replaces_input,
    search_filters,
};
use crate::pipeline_status_panel::{PipelineStatusAction, PipelineStatusState};
use crate::project_persistence::ProjectFile;
use crate::project_review::{EngineerDecision, ReviewedProject};
use crate::proposal_review_panel::{ProposalReviewAction, ProposalReviewState};
use crate::render::{
    Camera, CameraMode, ColorTransfer, Framebuffer, OutlineCache, PickResult, RenderQuality,
    RenderSnapshot, RepresentationMode, VectorDisplay, dataset_bounds, default_field_choice,
    field_stats, thinnest_axis,
};
use crate::review_text::{Tone, clean};
use crate::time::{TimeController, TimeInterpolationMode, TimeSeekMode};
use crate::verification_panel::{VerificationPanelAction, VerificationPanelState};
use crate::workflow_bridge::{from_core_quality, run_export_bundle, to_core_quality};
use crate::workspace::{
    DockPane, LayoutPreset, PaletteCommand, ThemePreference, build_dock_state,
    filter_palette_commands,
};

mod arrivals;
mod catalog_view;
mod charts;
mod chrome;
mod color_controls;
mod color_swatch;
mod dataset_facts;
mod dialogs;
mod filter_chain;
mod filter_forms;
mod flow_view;
mod hold_audit;
mod inside;
mod inspector;
mod key_answers;
mod macros;
#[cfg(test)]
mod memory_tests;
mod model_tree;
mod persistence;
mod picture_export;
#[cfg(test)]
mod picture_timing;
mod picture_view;
mod picture_work;
mod pipeline_view;
mod project_notices;
mod relink_source;
mod right_drawer;
mod saved_look;
mod scene;
mod shown_run;
mod slice_handle;
mod smoke_capture;
mod solve_resources;
mod steady_flow;
mod streamlines;
mod toolbar;
mod transport;
mod viewport;
mod viewport_raster;
mod watching;
pub(crate) mod wording;
mod work_areas;
mod workflow_views;

use persistence::{OpeningProject, ProjectSession, UnsavedChoice};
use picture_work::CameraFit;

#[derive(Debug, Clone)]
pub struct DesktopConfig {
    pub title: String,
    pub initial_source: Option<PathBuf>,
    pub compare_a: Option<PathBuf>,
    pub compare_b: Option<PathBuf>,
    pub focus_pane: Option<DockPane>,
    pub virtual_catalog_entries: usize,
    pub viewport_size: [f32; 2],
    pub initial_theme: Option<ThemePreference>,
    pub smoke_mode: bool,
    pub audit_events: bool,
}

impl Default for DesktopConfig {
    fn default() -> Self {
        Self {
            title: "Isogaze".to_string(),
            initial_source: None,
            compare_a: None,
            compare_b: None,
            focus_pane: None,
            virtual_catalog_entries: 50_000,
            viewport_size: [1280.0, 800.0],
            initial_theme: None,
            smoke_mode: false,
            audit_events: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InspectorTab {
    Parameters,
    Data,
}

#[derive(Default, Clone, Debug)]
struct A11yAudit {
    filter_node: String,
    time_entry_node: String,
    checkbox_node: String,
    dock_button_node: String,
    viewport_image_node: String,
    field_combo_node: String,
    colormap_combo_node: String,
    rep_combo_node: String,
    focused_widget_observed: bool,
    dock_button_id: Option<egui::Id>,
}

fn describe_accesskit_node(ctx: &egui::Context, id: egui::Id) -> String {
    ctx.accesskit_node_builder(id, |node| {
        format!(
            "{:?}(label={:?}, labelled_by={:?})",
            node.role(),
            node.label(),
            node.labelled_by()
        )
    })
    .unwrap_or_else(|| "None".to_string())
}

fn label_accesskit_node(ctx: &egui::Context, id: egui::Id, label: &str) {
    ctx.accesskit_node_builder(id, |node| {
        node.set_label(label);
    });
}

/// Returns `(allow_shortcuts, allow_arrows, allow_space)` for the current focus/modal state.
///
/// Editable text fields and modal dialogs own all typing; focused non-text controls (such as
/// toolbar buttons) still allow single-letter and arrow shortcuts while preserving `Space`
/// for button/checkbox activation and arrows for open popup menus.
fn keyboard_shortcut_policy(
    text_edit_focused: bool,
    any_widget_focused: bool,
    popup_open: bool,
    modal_open: bool,
) -> (bool, bool, bool) {
    if text_edit_focused || modal_open {
        return (false, false, false);
    }
    (true, !popup_open, !any_widget_focused && !popup_open)
}

/// Launches the native `eframe` + `wgpu` desktop workbench with caller-supplied `03C` hooks.
pub fn run_desktop(config: DesktopConfig, hooks: Box<dyn DesktopHooks>) -> eframe::Result {
    let title = config.title.clone();
    let smoke_mode = config.smoke_mode;
    let smoke_failure: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let app_smoke_failure = Arc::clone(&smoke_failure);
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration {
            wgpu_setup: eframe::egui_wgpu::WgpuSetup::CreateNew(
                eframe::egui_wgpu::WgpuSetupCreateNew {
                    device_descriptor: Arc::new(crate::render::gpu::device_descriptor),
                    native_adapter_selector: smoke_capture::software_adapter_selector(),
                    ..eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle()
                },
            ),
            ..Default::default()
        },
        viewport: egui::ViewportBuilder::default()
            .with_title(&title)
            .with_inner_size(config.viewport_size)
            .with_min_inner_size(crate::design::Metrics::COMPACT_SIZE),
        ..Default::default()
    };

    eframe::run_native(
        &title,
        options,
        Box::new(move |cc| {
            let mut app = DesktopApp::with_hooks(cc, config, hooks);
            app.smoke_failure = Some(app_smoke_failure);
            Ok(Box::new(app))
        }),
    )?;

    if smoke_mode
        && let Ok(guard) = smoke_failure.lock()
        && let Some(reason) = guard.as_ref()
    {
        return Err(eframe::Error::AppCreation(Box::<
            dyn std::error::Error + Send + Sync,
        >::from(format!(
            "desktop smoke failed: {reason}"
        ))));
    }
    Ok(())
}

/// Stateful Isogaze Phase 03 desktop shell implementing [`eframe::App`].
pub struct DesktopApp {
    project_name: String,
    hooks: Box<dyn DesktopHooks>,
    hook_caps: HookCapabilities,
    dock_state: DockState<DockPane>,
    layout_preset: LayoutPreset,
    area_state: work_areas::AreaState,
    review_sidebar_active: bool,
    review_sidebar_auto: bool,
    review_sidebar_fraction: Option<f32>,
    theme: ThemePreference,

    jobs: JobManager,
    catalog: VirtualCatalog,
    multiblock_browser: crate::multiblock_browser::MultiblockBrowser,
    catalog_filter: String,
    catalog_sort: SortOrder,
    catalog_visible_rows_rendered: usize,
    outline: PipelineOutline,
    filter_search: String,
    inspector_tab: InspectorTab,
    pipeline_status: PipelineStatusState,
    convergence_assistant: ConvergenceAssistantState,
    material_panel: crate::material_panel::MaterialPanelState,
    studio: crate::studio::StudioState,
    verification_panel: VerificationPanelState,
    comparison_panel: ComparisonPanelState,
    proposal_review: ProposalReviewState,
    product_panel: crate::product_panel::ProductPanelState,
    capability_panel: crate::capability_panel::CapabilityPanelState,
    active_review_project: Option<PathBuf>,
    latest_inspect_job_id: Option<u64>,
    latest_proposals_job_id: Option<u64>,
    pending_decisions: BTreeMap<u64, PathBuf>,
    viewer_job_id: Option<u64>,
    messages: Vec<Message>,

    time: TimeController,
    time_input_text: String,

    source_path: Option<PathBuf>,
    macro_state: macros::MacroState,
    source_kind: Option<SourceKind>,
    opened_source: Option<Arc<OpenedSource>>,
    active_admission: Option<Arc<isogaze_core::admission::SourceAdmission>>,
    pending_catalog: Option<VtuCatalog>,
    active_dataset: Option<Arc<Dataset>>,
    boundary_flow: Option<Arc<isogaze_core::flow::BoundaryFlow>>,
    requested: Option<Arc<isogaze_pipeline::GeneralEvidence>>,
    committed_outputs: Option<PublishedSnapshot<GraphOutputs>>,
    workflow_project: Option<PreviewProject>,
    committed_workflow: Option<PublishedSnapshot<WorkflowOutputs>>,
    session: ProjectSession,
    watching: watching::Watching,
    last_export_artifacts: Vec<ExportArtifact>,
    committed_quality: RenderQuality,
    requested_quality: RenderQuality,
    recent_sources: RecentSources,
    bundled_fixtures: Vec<PathBuf>,

    camera: Camera,
    fitted_camera: Option<Camera>,
    camera_undo: Vec<key_answers::CameraChange>,
    active_field: Option<(Association, String)>,
    pending_field: Option<filter_chain::PendingField>,
    vector_display: VectorDisplay,
    colormap: ColorTransfer,
    color_editor: color_controls::ColorEditor,
    inside: inside::InsideView,
    picture_view: picture_view::PictureView,
    picture_export: picture_export::PictureExport,
    chart_panel: charts::ChartPanel,
    flow_view: flow_view::FlowView,
    steady_playback: steady_flow::SteadyPlayback,
    representation: RepresentationMode,
    viewport_background: crate::design::ViewportBackground,
    show_velocity_glyphs: bool,
    cut_open: bool,
    contours_inside: bool,
    streamlines_inside: bool,
    outline_cache: Arc<Mutex<OutlineCache>>,
    picture_work: picture_work::PictureWork,
    dataset_facts: Option<Arc<dataset_facts::DatasetFacts>>,
    undeformed: BTreeMap<NodeId, Arc<Dataset>>,
    fit_next_picture: bool,
    shown_run: Option<shown_run::ShownRun>,
    opening_run: Option<shown_run::OpeningRun>,
    waiting_run: Option<shown_run::WaitingRun>,
    keep_view: bool,
    render_snapshot: Option<Arc<RenderSnapshot>>,
    render_dirty: bool,
    fb: Framebuffer,
    texture: Option<egui::TextureHandle>,
    last_fb_hash: u64,
    viewport_raster: viewport_raster::ViewportRaster,
    last_pick: Option<PickResult>,
    focus_marker: Option<key_answers::FocusMarker>,
    key_answers_cache: key_answers::AnswersCache,
    slice_drag: slice_handle::SliceDragState,
    wgpu_adapter_summary: String,
    wgpu_available: bool,

    tasks_drawer_open: bool,
    open_modal_open: bool,
    open_modal_needs_focus: bool,
    open_path_input: String,
    native_open_rx: Option<Receiver<NativeOpenResult>>,
    palette_open: bool,
    palette_needs_focus: bool,
    palette_query: String,
    return_focus_id: Option<egui::Id>,
    status_banner: Option<(String, bool)>,
    opening_path: Option<PathBuf>,
    open_error: Option<transport::OpenError>,
    retry_source: Option<arrivals::RetrySource>,

    a11y: A11yAudit,
    startup_instant: Instant,
    first_frame_ms: Option<f64>,
    last_frame_instant: Option<Instant>,
    frame_times_ms: Vec<f64>,
    smoke_mode: bool,
    audit_events: bool,
    hold_audit: Option<hold_audit::HoldAudit>,
    smoke_step: usize,
    smoke_step_started: Instant,
    smoke_log: Vec<String>,
    smoke_pressure_hash: u64,
    smoke_velocity_hash: u64,
    smoke_temp_dir: Option<PathBuf>,
    smoke_saved_sig: u64,
    smoke_saving: Option<PathBuf>,
    smoke_exact_rev: u64,
    smoke_finished: bool,
    smoke_failure: Option<Arc<Mutex<Option<String>>>>,
}

impl DesktopApp {
    /// Constructs a desktop workbench with custom [`DesktopHooks`] (e.g. from Phase 03C).
    pub fn with_hooks(
        cc: &eframe::CreationContext<'_>,
        config: DesktopConfig,
        hooks: Box<dyn DesktopHooks>,
    ) -> Self {
        cc.egui_ctx.enable_accesskit();
        crate::quit::install(&cc.egui_ctx);

        let (wgpu_available, wgpu_adapter_summary) = match &cc.wgpu_render_state {
            Some(rs) => {
                let info = rs.adapter.get_info();
                (
                    true,
                    format!(
                        "{} ({:?}, {:?}, driver='{}')",
                        info.name, info.backend, info.device_type, info.driver
                    ),
                )
            }
            None => (
                false,
                "FALLBACK (wgpu render state unavailable; lower-feature display)".to_string(),
            ),
        };

        let mut app = Self::new_internal(config, hooks, wgpu_available, wgpu_adapter_summary, true);
        if let Some(window) = &cc.wgpu_render_state {
            app.start_graphics_card(window.clone(), cc.egui_ctx.clone());
        }
        app
    }

    fn new_internal(
        config: DesktopConfig,
        hooks: Box<dyn DesktopHooks>,
        wgpu_available: bool,
        wgpu_adapter_summary: String,
        auto_open: bool,
    ) -> Self {
        let hook_caps = hooks.capabilities();
        let bundled_fixtures = discover_workspace_fixtures();
        let jobs = JobManager::new(16).expect("bounded desktop job queue");
        let mut multiblock_browser = crate::multiblock_browser::MultiblockBrowser::default();
        multiblock_browser.set_budgets(jobs.budgets_result());
        let layout_preset = if config.viewport_size[0] < 1000.0 {
            LayoutPreset::CompactConstrained
        } else {
            LayoutPreset::Workstation
        };

        let mut app = Self {
            project_name: "Isogaze Preview".to_string(),
            hooks,
            hook_caps,
            dock_state: build_dock_state(layout_preset),
            layout_preset,
            area_state: work_areas::AreaState::default(),
            review_sidebar_active: false,
            review_sidebar_auto: false,
            review_sidebar_fraction: None,
            theme: config.initial_theme.unwrap_or(ThemePreference::Light),

            jobs,
            catalog: VirtualCatalog::new(
                config.virtual_catalog_entries,
                config.virtual_catalog_entries,
            ),
            multiblock_browser,
            catalog_filter: String::new(),
            catalog_sort: SortOrder::IdAsc,
            catalog_visible_rows_rendered: 0,
            outline: PipelineOutline::new(),
            filter_search: String::new(),
            inspector_tab: InspectorTab::Parameters,
            pipeline_status: PipelineStatusState::default(),
            convergence_assistant: ConvergenceAssistantState::default(),
            material_panel: crate::material_panel::MaterialPanelState::default(),
            studio: crate::studio::StudioState::default(),
            verification_panel: VerificationPanelState::default(),
            comparison_panel: ComparisonPanelState::default(),
            proposal_review: ProposalReviewState::default(),
            product_panel: Default::default(),
            capability_panel: Default::default(),
            active_review_project: None,
            latest_inspect_job_id: None,
            latest_proposals_job_id: None,
            pending_decisions: BTreeMap::new(),
            viewer_job_id: None,
            messages: Vec::new(),

            time: TimeController::default(),
            time_input_text: "0.0".to_string(),

            source_path: None,
            macro_state: macros::MacroState::default(),
            source_kind: None,
            opened_source: None,
            active_admission: None,
            pending_catalog: None,
            active_dataset: None,
            boundary_flow: None,
            requested: None,
            committed_outputs: None,
            workflow_project: None,
            committed_workflow: None,
            session: ProjectSession::default(),
            watching: watching::Watching::default(),
            last_export_artifacts: Vec::new(),
            committed_quality: RenderQuality::Exact,
            requested_quality: RenderQuality::Exact,
            recent_sources: RecentSources::default(),
            bundled_fixtures,

            camera: Camera::default(),
            fitted_camera: None,
            camera_undo: Vec::new(),
            active_field: None,
            pending_field: None,
            vector_display: VectorDisplay::Magnitude,
            colormap: ColorTransfer::default(),
            color_editor: color_controls::ColorEditor::default(),
            inside: inside::InsideView::default(),
            picture_view: picture_view::PictureView::default(),
            picture_export: picture_export::PictureExport::default(),
            chart_panel: charts::ChartPanel::default(),
            flow_view: flow_view::FlowView::default(),
            steady_playback: steady_flow::SteadyPlayback::default(),
            representation: RepresentationMode::SurfaceWithEdges,
            viewport_background: crate::design::ViewportBackground::load_saved(),
            show_velocity_glyphs: false,
            cut_open: true,
            contours_inside: true,
            streamlines_inside: true,
            outline_cache: Arc::default(),
            picture_work: picture_work::PictureWork::default(),
            dataset_facts: None,
            undeformed: BTreeMap::new(),
            fit_next_picture: false,
            shown_run: None,
            opening_run: None,
            waiting_run: None,
            keep_view: false,
            render_snapshot: None,
            render_dirty: true,
            fb: Framebuffer::new(560, 400),
            texture: None,
            last_fb_hash: 0,
            viewport_raster: viewport_raster::ViewportRaster::default(),
            last_pick: None,
            focus_marker: None,
            key_answers_cache: key_answers::AnswersCache::default(),
            slice_drag: slice_handle::SliceDragState::default(),
            wgpu_adapter_summary,
            wgpu_available,

            tasks_drawer_open: false,
            open_modal_open: false,
            open_modal_needs_focus: false,
            open_path_input: String::new(),
            native_open_rx: None,
            palette_open: false,
            palette_needs_focus: false,
            palette_query: String::new(),
            return_focus_id: None,
            status_banner: None,
            opening_path: None,
            open_error: None,
            retry_source: None,

            a11y: A11yAudit::default(),
            startup_instant: Instant::now(),
            first_frame_ms: None,
            last_frame_instant: None,
            frame_times_ms: Vec::new(),
            smoke_mode: config.smoke_mode,
            audit_events: config.audit_events,
            hold_audit: config.audit_events.then(hold_audit::HoldAudit::new),
            smoke_step: 0,
            smoke_step_started: Instant::now(),
            smoke_log: Vec::new(),
            smoke_pressure_hash: 0,
            smoke_velocity_hash: 0,
            smoke_temp_dir: None,
            smoke_saved_sig: 0,
            smoke_saving: None,
            smoke_exact_rev: 0,
            smoke_finished: false,
            smoke_failure: None,
        };

        let focus_pane = config.focus_pane;
        let compare_a = config.compare_a.clone();
        let compare_b = config.compare_b.clone();

        if auto_open {
            let startup_path = config
                .initial_source
                .or_else(|| app.bundled_fixtures.first().cloned());
            if let Some(path) = startup_path {
                app.open_path(path, Duration::ZERO);
            }
        }
        if let Some(a) = compare_a {
            app.load_comparison_iteration(ComparisonSlot::Baseline, a);
        }
        if let Some(b) = compare_b {
            app.load_comparison_iteration(ComparisonSlot::Candidate, b);
        }
        if config.smoke_mode {
            app.focus_dock_pane(DockPane::Catalog);
            app.focus_dock_pane(DockPane::Viewport);
        }
        if let Some(pane) = focus_pane {
            app.focus_dock_pane(pane);
        }
        app
    }

    fn is_view_stale(&self) -> bool {
        self.jobs.has_active_job()
            || self.outline.is_draft_dirty()
            || self.time.display_state().is_time_stale
            || self.requested_quality != self.committed_quality
    }

    fn open_path(&mut self, path: PathBuf, delay: Duration) {
        if crate::studio::is_shape_file(&path) {
            self.area_state.active = work_areas::WorkArea::Model;
            self.studio.open(path);
            return;
        }
        if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            && !isogaze_pipeline::is_solver_result(&path)
        {
            self.open_pipeline_project(path);
            return;
        }
        self.open_path_input = path.display().to_string();
        self.load_source(path, delay, None);
    }

    fn open_pipeline_project(&mut self, path: PathBuf) {
        self.retry_source = None;
        self.session.reopening_solver_autosave = None;
        if self.active_dataset.is_none() {
            self.catalog = VirtualCatalog::new(0, 0);
        }
        self.open_path_input = path.display().to_string();
        self.status_banner = Some((format!("Inspecting project {}...", path.display()), false));
        self.review_project(path);
        self.viewer_job_id = self.latest_inspect_job_id;
    }

    fn review_project(&mut self, path: PathBuf) {
        self.waiting_run = None;
        self.active_review_project = Some(path.clone());
        self.pipeline_status.set_loading(path.clone());
        self.verification_panel.set_loading(path.clone());
        self.proposal_review.set_loading(path.clone());
        self.product_panel.set_project(path.clone());
        self.latest_inspect_job_id = None;
        self.latest_proposals_job_id = None;
        match self.jobs.submit_review_project(path.clone()) {
            Ok(job_id) => self.latest_inspect_job_id = Some(job_id),
            Err(error) => self.show_review_error(path.clone(), error),
        }
        match self.jobs.submit_load_proposals(path.clone()) {
            Ok(job_id) => self.latest_proposals_job_id = Some(job_id),
            Err(error) => self.proposal_review.apply_load_error(error),
        }
        self.reload_comparison_slots(&path);
        self.check_health();
    }

    fn show_review_error(&mut self, path: PathBuf, error: String) {
        self.pipeline_status
            .apply_inspection(path.clone(), Err(error.clone()));
        self.verification_panel.apply_report(
            path,
            Err(error.clone()),
            isogaze_pipeline::ResultCurrency::Unknown(error.clone()),
        );
        self.status_banner = Some((error, true));
    }

    fn show_reviewed_project(&mut self, project: ReviewedProject, open_in_viewer: bool) {
        let has_pipeline = project.loaded.project.extensions.get("pipeline").is_some();
        self.pipeline_status.resource_editor =
            isogaze_pipeline::PipelineDocument::of_project(&project.loaded.project)
                .ok()
                .flatten()
                .map(|pipeline| {
                    crate::solve_resources::ResourceEditor::new(
                        project.digest.clone(),
                        &pipeline,
                        project.solve_provenance.as_ref(),
                    )
                });
        self.active_review_project = Some(project.path.clone());
        self.status_banner = Some((
            format!("Inspected project {}", project.path.display()),
            false,
        ));
        self.verification_panel.apply_report(
            project.path.clone(),
            project.report,
            project.inspection.currency.clone(),
        );
        self.convergence_assistant.set_project(
            project.path.clone(),
            &project.loaded.project,
            &project.inspection,
            project.solve_provenance.as_ref(),
        );
        self.verification_panel.set_convergence_context(
            self.convergence_assistant.repairs.clone(),
            self.convergence_assistant.active_stop.clone(),
        );
        self.pipeline_status.set_convergence_summary(
            self.convergence_assistant.repairs.len(),
            self.convergence_assistant.active_stop.is_some(),
        );
        let solution = project.inspection.finished_solution();
        self.pipeline_status
            .apply_inspection(project.path.clone(), Ok(project.inspection));
        let loaded = project.loaded;
        let opening = OpeningProject {
            project: loaded.project,
            file: Some(ProjectFile {
                path: loaded.project_path,
                digest: project.digest,
            }),
            autosave: None,
        };
        if has_pipeline {
            let opening = if open_in_viewer {
                self.opening_solver_project(opening)
            } else {
                opening
            };
            self.show_run(&project.path, solution, open_in_viewer, Some(opening));
        } else if open_in_viewer {
            self.open_path_input = loaded.resolved_source_path.display().to_string();
            self.load_source(loaded.resolved_source_path, Duration::ZERO, Some(opening));
        }
    }

    fn reload_comparison_slots(&mut self, path: &Path) {
        for slot in self.comparison_panel.slots_showing(path) {
            self.load_comparison_iteration(slot, path.to_path_buf());
        }
    }

    fn load_comparison_iteration(&mut self, slot: ComparisonSlot, path: PathBuf) {
        match self
            .jobs
            .submit_load_comparison_iteration(slot, path.clone())
        {
            Ok(job_id) => self.comparison_panel.set_loading(slot, &path, job_id),
            Err(error) => self
                .comparison_panel
                .set_snapshot(slot, IterationSnapshot::unreadable(path, error)),
        }
    }

    fn decide_proposal(
        &mut self,
        project_path: PathBuf,
        proposal: isogaze_pipeline::Proposal,
        engineer: String,
        decision: EngineerDecision,
    ) {
        match self
            .jobs
            .submit_decide_proposal(project_path.clone(), proposal, engineer, decision)
        {
            Ok(job_id) => {
                self.pending_decisions.insert(job_id, project_path);
            }
            Err(error) => self.proposal_review.apply_decision_result(error, true),
        }
        self.show_pending_decision();
    }

    fn locate_world_point(&mut self, position: [f64; 3], label: String) {
        self.focus_marker = Some(key_answers::FocusMarker { position, label });
        self.area_state.active = work_areas::WorkArea::Results;
        self.focus_camera_on_point(position);
    }

    fn apply_convergence_mesh_refinement(
        &mut self,
        project_path: PathBuf,
        place: isogaze_pipeline::RefinedPlace,
    ) {
        let task_path = project_path.clone();
        match self
            .jobs
            .submit_project_task("Apply Mesh Refinement".into(), move |job_id| {
                let result = apply_mesh_refinement(&task_path, place);
                JobEvent::ConvergenceActionCompleted {
                    job_id,
                    project_path: task_path,
                    result,
                }
            }) {
            Ok(_) => {
                self.convergence_assistant.action_in_flight = true;
            }
            Err(error) => {
                self.convergence_assistant
                    .apply_action_result(error.clone(), true);
                self.status_banner = Some((error, true));
            }
        }
    }

    fn submit_convergence_dynamic_start(
        &mut self,
        project_path: PathBuf,
        request: DynamicStartApproval,
    ) {
        let task_path = project_path.clone();
        match self
            .jobs
            .submit_project_task("Submit dynamic_start_s".into(), move |job_id| {
                let result = submit_dynamic_start_approval(&task_path, &request);
                JobEvent::ConvergenceActionCompleted {
                    job_id,
                    project_path: task_path,
                    result,
                }
            }) {
            Ok(_) => {
                self.convergence_assistant.action_in_flight = true;
            }
            Err(error) => {
                self.convergence_assistant
                    .apply_action_result(error.clone(), true);
                self.status_banner = Some((error, true));
            }
        }
    }

    fn show_pending_decision(&mut self) {
        self.proposal_review.decision_in_flight = self
            .pending_decisions
            .values()
            .any(|path| Some(path) == self.proposal_review.project_path.as_ref());
        self.proposal_review.recovery_in_flight = self
            .proposal_review
            .project_path
            .as_deref()
            .is_some_and(|path| self.recovery_is_in_flight(path));
    }

    fn finish_decision(
        &mut self,
        job_id: u64,
        project_path: PathBuf,
        result: Result<String, String>,
    ) {
        self.pending_decisions.remove(&job_id);
        let (message, is_error) = match result {
            Ok(message) => (message, false),
            Err(error) => (error, true),
        };
        if self.proposal_review.project_path.as_ref() == Some(&project_path) {
            self.review_project(project_path);
            self.proposal_review
                .apply_decision_result(message, is_error);
        } else {
            self.reload_comparison_slots(&project_path);
            self.messages.push(Message {
                text: format!("{}: {message}", project_path.display()),
                is_error,
            });
        }
    }

    pub fn set_theme_preference(&mut self, theme: ThemePreference) {
        self.theme = theme;
    }

    pub fn focus_dock_pane(&mut self, pane: DockPane) {
        self.area_state.focus_pane(pane, &mut self.dock_state);
        if let Some(tab_path) = self.dock_state.find_tab(&pane) {
            let _ = self.dock_state.set_active_tab(tab_path);
            self.dock_state
                .set_focused_node_and_surface(tab_path.node_path());
        }
    }

    fn trigger_native_open(&mut self) {
        if self.native_open_rx.is_some() {
            return;
        }
        let initial_dir = self
            .source_path
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .or_else(|| {
                self.bundled_fixtures
                    .first()
                    .and_then(|p| p.parent())
                    .map(Path::to_path_buf)
            });
        self.native_open_rx = Some(open_dataset_dialog_async(initial_dir));
        self.status_banner = Some(("Opened native OS file picker...".to_string(), false));
    }

    fn poll_native_open(&mut self) {
        let Some(rx) = &self.native_open_rx else {
            return;
        };
        match rx.try_recv() {
            Ok(NativeOpenResult::Selected(path)) => {
                self.native_open_rx = None;
                self.open_modal_open = false;
                self.request_open(path);
            }
            Ok(NativeOpenResult::Cancelled) => {
                self.native_open_rx = None;
                self.status_banner = Some(("File open cancelled".to_string(), false));
            }
            Ok(NativeOpenResult::Unavailable(reason)) => {
                self.native_open_rx = None;
                self.open_modal_open = true;
                self.status_banner = Some((reason, true));
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.native_open_rx = None;
            }
        }
    }

    fn poll_job_events(&mut self) {
        self.poll_multiblock_leaf();
        while let Some(ev) = self.next_event() {
            match ev {
                JobEvent::Stage { .. } | JobEvent::ReadProgress { .. } => {}
                JobEvent::CatalogDiscovered { path, catalog, .. } => {
                    let label = file_label(&path);
                    self.catalog.set_from_vtu_catalog(&label, &catalog);
                    self.pending_catalog = Some(catalog);
                }
                JobEvent::SourceLoaded {
                    path,
                    kind,
                    opened_source,
                    source_watch,
                    mut default_project,
                    dataset,
                    time_series,
                    boundary_flow,
                    requested,
                    admission,
                    ..
                } => {
                    let label = file_label(&path);
                    if kind == SourceKind::VtmMultiblock {
                        self.multiblock_browser.open_path(path.clone());
                        if let Some(source) = &opened_source {
                            self.multiblock_browser.note_shown_leaf(source);
                        }
                    } else {
                        self.multiblock_browser.reset();
                    }
                    self.source_path = Some(path.clone());
                    self.opening_path = None;
                    self.open_error = None;
                    self.source_kind = Some(kind);
                    self.boundary_flow = boundary_flow;
                    self.requested = requested;
                    self.verification_panel
                        .set_structural_evidence(self.requested.clone());
                    self.opened_source = opened_source.clone();
                    self.watch_source(source_watch);
                    self.active_admission = admission;
                    self.recent_sources.push(path.clone());
                    self.replace_display_dataset(dataset.clone());
                    self.committed_outputs = None;
                    self.undeformed.clear();
                    self.outline_cache = Arc::default();
                    let keeps_view = std::mem::take(&mut self.keep_view);
                    self.fit_next_picture |= !keeps_view;
                    self.active_field = self
                        .active_field
                        .clone()
                        .filter(|(a, n)| dataset.field(*a, n).is_some())
                        .or_else(|| default_field_choice(&dataset));
                    if let Some(series) = time_series {
                        let count = series.frames.len();
                        let t0 = series.frames.first().map_or(0.0, |f| f.time);
                        self.time.set_series(series);
                        self.time_input_text = format!("{t0:.3}");
                        self.catalog
                            .set_from_dataset(&label, &dataset, Some((0, count, t0)));
                    } else {
                        self.time.clear_series();
                        self.catalog.set_from_dataset(&label, &dataset, None);
                    }
                    self.pending_field = None;
                    if !keeps_view {
                        self.outline = PipelineOutline::new();
                        self.forget_filter_opacities();
                    }
                    self.outline
                        .sync_source_generation(dataset.source_generation);
                    self.outline.clear_edit_history();

                    if self.resume_macro_source(
                        &path,
                        dataset.source_generation,
                        &mut default_project,
                    ) {
                        continue;
                    }
                    if let Some(project) = self.source_loaded(default_project, keeps_view) {
                        if kind == SourceKind::SolverResult {
                            self.restore_solver_outline(&project, dataset.source_generation);
                            self.wait_for_field((
                                project.display_association,
                                project.display_field.clone(),
                            ));
                            self.take_baseline();
                        } else {
                            let time_frame = project
                                .selected_time
                                .and_then(|t| self.time.request_physical_time(t))
                                .map(|(idx, _, req_id)| (idx, req_id));
                            self.run_shared_workflow(
                                project,
                                time_frame,
                                Duration::ZERO,
                                format!("Reopen workflow {label}"),
                            );
                            continue;
                        }
                    }
                    self.run_pipeline_with_options(
                        self.requested_quality,
                        None,
                        Duration::ZERO,
                        format!("Commit {label}"),
                    );
                }
                JobEvent::WorkflowCommitted {
                    project,
                    snapshot,
                    undeformed,
                    quality,
                    time_frame,
                    ..
                } => {
                    let project = *project;
                    let frame_idx = snapshot.output.frame_index;
                    let wf_ds = self
                        .opened_source
                        .as_ref()
                        .and_then(|s| s.frame_dataset(frame_idx))
                        .or_else(|| self.active_dataset.clone());
                    let fits = std::mem::take(&mut self.fit_next_picture);

                    self.workflow_project = Some(project.clone());
                    self.committed_workflow = Some(snapshot.clone());
                    self.undeformed = undeformed;
                    self.committed_quality = quality;
                    self.requested_quality = quality;

                    // Mirror shared-core workflow outputs into GraphOutputs so 3D slice/contour
                    // overlays and Inspector reflect the exact committed workflow revision.
                    if let Some(ds) = wf_ds {
                        let mirrored = snapshot.output.graph_outputs(Arc::clone(&ds));
                        self.committed_outputs = Some(PublishedSnapshot {
                            revision: snapshot.revision,
                            graph_signature: snapshot.graph_signature,
                            output: Arc::new(mirrored),
                        });
                        self.restore_outline(&project, ds.source_generation, snapshot.revision);
                        self.replace_display_dataset(ds);
                    }

                    if let Some((fi, req_id)) = time_frame
                        && self.time.commit_frame(fi, req_id)
                        && let Some(series) = self.time.series()
                        && let Some(frame) = series.frames.get(fi)
                    {
                        self.time_input_text = format!("{:.3}", frame.time);
                        if let Some(path) = &self.source_path {
                            self.catalog.set_from_dataset(
                                &file_label(path),
                                &frame.dataset,
                                Some((fi, series.frames.len(), frame.time)),
                            );
                        }
                    }

                    self.view_committed();
                    self.keep_listed_opacities();
                    self.show_pending_field();
                    self.order_picture(CameraFit {
                        wanted: fits,
                        if_first: true,
                        keeps_saved_camera: true,
                    });
                    self.status_banner = Some((
                        format!(
                            "Committed workflow rev {} ({})",
                            snapshot.revision,
                            quality.label()
                        ),
                        false,
                    ));
                }
                JobEvent::VolumeSampled { job_id, result } => self.receive_volume(job_id, result),
                JobEvent::PictureSaved { job_id, result } => self.picture_saved(job_id, result),
                JobEvent::ExportCompleted { artifacts, .. } => {
                    let count = artifacts.len();
                    self.last_export_artifacts = artifacts;
                    self.status_banner = Some((
                        format!("Exported {count} verified exact artifact(s)"),
                        false,
                    ));
                }
                JobEvent::SolveResourcesRefused { job_id, error } => {
                    if self.latest_inspect_job_id == Some(job_id) {
                        self.show_resource_refusal(error);
                    }
                }
                JobEvent::ProjectReviewed {
                    job_id,
                    project_path,
                    result,
                } if self.latest_inspect_job_id == Some(job_id) => match *result {
                    Ok(project) => {
                        let open_in_viewer = self.viewer_job_id == Some(job_id);
                        self.show_reviewed_project(project, open_in_viewer);
                    }
                    Err(unreadable) => {
                        if self.viewer_job_id == Some(job_id)
                            && let Some(missing) = unreadable.missing_source
                        {
                            self.offer_source_relink(project_path.clone(), &missing);
                        }
                        self.show_review_error(project_path, unreadable.error);
                    }
                },
                JobEvent::ProjectReviewed { .. } => {}
                JobEvent::ComparisonIterationLoaded {
                    job_id, iteration, ..
                } => {
                    self.comparison_panel.apply_loaded(job_id, *iteration);
                }
                JobEvent::ProposalsLoaded { job_id, result, .. }
                    if self.latest_proposals_job_id == Some(job_id) =>
                {
                    match result {
                        Ok(loaded) => {
                            self.convergence_assistant
                                .apply_journal(&loaded.path, &loaded.journal);
                            self.pipeline_status.set_convergence_summary(
                                self.convergence_assistant.repairs.len(),
                                self.convergence_assistant.active_stop.is_some()
                                    || !self.convergence_assistant.journal_stop_messages.is_empty(),
                            );
                            self.proposal_review.apply_loaded(loaded);
                        }
                        Err(error) => self.proposal_review.apply_load_error(error),
                    }
                }
                JobEvent::ProposalsLoaded { .. } => {}
                JobEvent::ProposalDecided {
                    job_id,
                    project_path,
                    result,
                } => self.finish_decision(job_id, project_path, result),
                JobEvent::ConvergenceActionCompleted {
                    project_path,
                    result,
                    ..
                } => match result {
                    Ok(message) => {
                        self.convergence_assistant
                            .apply_action_result(message.clone(), false);
                        self.status_banner = Some((message, false));
                        self.review_project(project_path);
                    }
                    Err(error) => {
                        self.convergence_assistant
                            .apply_action_result(error.clone(), true);
                        self.status_banner = Some((error, true));
                    }
                },
                JobEvent::ProjectSaved { job_id, result } => self.finish_save(job_id, *result),
                JobEvent::Autosaved { job_id, result, .. } => self.finish_autosave(job_id, result),
                JobEvent::AutosaveDeleted { job_id, result } => {
                    self.finish_delete_autosave(job_id, result);
                }
                JobEvent::HealthInspected { job_id, health } => {
                    self.apply_health(job_id, *health);
                }
                JobEvent::RecentSourcesChecked { missing, .. } => {
                    self.watching.missing_sources = missing;
                }
                JobEvent::SourceRelinked {
                    job_id,
                    project_path,
                    result,
                } => {
                    self.finish_source_relink(job_id, project_path, result);
                }
                JobEvent::ProjectRecovered {
                    project_path,
                    result,
                    ..
                } => self.finish_recovery(project_path, result),
                JobEvent::GraphCommitted {
                    graph,
                    snapshot,
                    workflow,
                    undeformed,
                    quality,
                    time_frame,
                    ..
                } => {
                    let committed_ds = snapshot
                        .output
                        .values()
                        .find_map(|o| match o {
                            ExecutionOutput::Source(ds) => Some(Arc::clone(ds)),
                            _ => None,
                        })
                        .or_else(|| self.active_dataset.clone());

                    let fits = std::mem::take(&mut self.fit_next_picture);
                    if let Some((project, _)) = workflow
                        && let Some(dataset) = &committed_ds
                    {
                        self.restore_outline(
                            &project,
                            dataset.source_generation,
                            snapshot.revision,
                        );
                        self.workflow_project = Some(*project);
                        self.committed_workflow = None;
                    }
                    self.outline.mark_committed(graph);
                    let failures = self.outline.mark_node_failures(&snapshot.output);
                    self.committed_outputs = Some(snapshot.clone());
                    self.undeformed = undeformed;
                    self.committed_quality = quality;
                    if let Some((frame_idx, req_id)) = time_frame
                        && self.time.commit_frame(frame_idx, req_id)
                        && let Some(series) = self.time.series()
                        && let Some(frame) = series.frames.get(frame_idx)
                    {
                        self.time_input_text = format!("{:.3}", frame.time);
                        if let Some(path) = &self.source_path {
                            self.catalog.set_from_dataset(
                                &file_label(path),
                                &frame.dataset,
                                Some((frame_idx, series.frames.len(), frame.time)),
                            );
                        }
                    }
                    self.keep_listed_opacities();
                    if let Some(ds) = committed_ds {
                        self.replace_display_dataset(ds);
                        self.show_pending_field();
                        self.order_picture(CameraFit {
                            wanted: fits,
                            if_first: true,
                            keeps_saved_camera: true,
                        });
                    }
                    self.advance_macro();
                    self.view_committed();
                    self.status_banner = Some((
                        if failures == 0 {
                            format!("Committed rev {} ({})", snapshot.revision, quality.label())
                        } else {
                            format!(
                                "{failures} filters failed or were skipped. Select a filter to see why."
                            )
                        },
                        failures != 0,
                    ));
                    self.record_macro_step();
                }
                JobEvent::Cancelled { revision, .. } => {
                    self.macro_state.stop_replay();
                    self.outline.mark_cancelled(revision);
                    self.status_banner = Some((
                        format!(
                            "Cancelled rev {revision}; preserved committed rev {}",
                            self.committed_outputs.as_ref().map_or(0, |s| s.revision)
                        ),
                        false,
                    ));
                    self.show_model_without_filters();
                }
                JobEvent::Failed {
                    revision, error, ..
                } => {
                    self.macro_state.stop_replay();
                    self.outline.mark_failed(revision, error.clone());
                    self.status_banner = Some((error, true));
                    self.show_model_without_filters();
                }
            }
        }
        self.show_pending_decision();
    }

    fn run_pipeline_with_options(
        &mut self,
        quality: RenderQuality,
        time_frame: Option<(usize, u64)>,
        delay: Duration,
        label: String,
    ) {
        let Some(dataset) = self.active_dataset.clone() else {
            self.status_banner = Some(("Open a .vtu or .pvd dataset before running".into(), true));
            return;
        };
        self.requested_quality = quality;
        self.outline
            .sync_source_generation(dataset.source_generation);
        let graph = match self
            .outline
            .build_next_revision_after(self.jobs.authoritative_revision())
        {
            Ok(g) => g,
            Err(err) => {
                self.status_banner = Some((format!("Graph validation failed: {err}"), true));
                self.show_model_without_filters();
                return;
            }
        };
        let revision = graph.revision;
        if let Err(err) = self
            .jobs
            .submit_graph_run(label, graph, dataset, quality, time_frame, delay)
        {
            self.outline.mark_failed(revision, err.to_string());
            self.status_banner = Some((format!("Failed to queue graph job: {err}"), true));
            self.show_model_without_filters();
        }
    }

    fn show_model_without_filters(&mut self) {
        if !self.jobs.has_active_job() {
            self.pending_field = None;
        }
        if self.committed_outputs.is_some() || self.active_dataset.is_none() {
            return;
        }
        let fits = std::mem::take(&mut self.fit_next_picture);
        self.order_picture(CameraFit {
            wanted: fits,
            ..CameraFit::default()
        });
    }

    pub(super) fn fit_camera(&mut self) {
        let start = Camera::default();
        self.look_from(start.yaw, start.pitch);
    }

    pub(super) fn look_from(&mut self, yaw: f32, pitch: f32) {
        let Some(snapshot) = &self.render_snapshot else {
            return;
        };
        self.camera.yaw = yaw;
        self.camera.pitch = pitch;
        self.camera
            .frame_model(snapshot, self.viewport_raster.physical_size);
        self.fitted_camera = Some(self.camera);
        self.render_dirty = true;
    }

    fn resize_view(&mut self, pixels: [usize; 2]) {
        self.viewport_raster.physical_size = pixels;
        if self.fitted_camera == Some(self.camera) {
            self.look_from(self.camera.yaw, self.camera.pitch);
        }
    }

    fn replace_display_dataset(&mut self, dataset: Arc<Dataset>) {
        if self
            .active_dataset
            .as_ref()
            .is_none_or(|prior| !Arc::ptr_eq(prior, &dataset))
        {
            self.last_pick = None;
            self.focus_marker = None;
            self.camera_undo.clear();
        }
        self.active_dataset = Some(dataset);
    }

    fn seek_to_time_frame(
        &mut self,
        frame_idx: usize,
        resolved_time: f64,
        req_id: u64,
        delay: Duration,
    ) {
        let Some(series) = self.time.series().cloned() else {
            return;
        };
        let Some(frame) = series.frames.get(frame_idx) else {
            return;
        };
        let ds = Arc::clone(&frame.dataset);
        self.replace_display_dataset(ds);
        self.run_pipeline_with_options(
            self.requested_quality,
            Some((frame_idx, req_id)),
            delay,
            format!("Seek t={resolved_time:.3} (frame {})", frame_idx + 1),
        );
    }

    fn cycle_active_field(&mut self) {
        let Some(ds) = self.render_snapshot.as_ref().map(|shown| &shown.dataset) else {
            return;
        };
        if ds.fields.is_empty() {
            return;
        }
        let current_idx = self
            .active_field
            .as_ref()
            .and_then(|(assoc, name)| {
                ds.fields
                    .iter()
                    .position(|f| f.association == *assoc && f.name == *name)
            })
            .unwrap_or(0);
        let next = &ds.fields[(current_idx + 1) % ds.fields.len()];
        self.active_field = Some((next.association, next.name.clone()));
        self.rebuild_render_snapshot();
    }

    fn cycle_layout_preset(&mut self) {
        self.layout_preset = self.layout_preset.next();
        self.dock_state = build_dock_state(self.layout_preset);
        self.review_sidebar_active = false;
        self.review_sidebar_auto = false;
        self.review_sidebar_fraction = None;
    }

    fn run_shared_workflow(
        &mut self,
        project: PreviewProject,
        time_frame: Option<(usize, u64)>,
        delay: Duration,
        label: String,
    ) {
        let Some(source) = self.opened_source.clone() else {
            self.status_banner = Some(("Open a .vtu or .pvd dataset first".into(), true));
            return;
        };
        self.requested_quality = from_core_quality(project.quality);
        if let Err(err) = self
            .jobs
            .submit_workflow_run(label, project, source, time_frame, delay)
        {
            self.status_banner = Some((format!("Workflow rejected: {err}"), true));
        }
    }

    fn run_exact_export(&mut self, mut request: ExportRequest, delay: Duration, label: String) {
        if request.slice_csv.is_some()
            && let Some(node) = self.outline.selected_node_ref()
            && matches!(node.operation, Operation::Slice { .. })
        {
            request.slice_node = Some(node.id);
        }
        if request.history_csv.is_none()
            && request.slice_csv.is_none()
            && request.history_svg.is_none()
            && request.history_png.is_none()
        {
            self.status_banner = Some((
                "Enable at least one export artifact (CSV, SVG, or PNG) before exporting".into(),
                true,
            ));
            return;
        }
        let Some(wf_snap) = self.committed_workflow.clone() else {
            self.status_banner = Some(("Run the shared workflow before exporting".into(), true));
            return;
        };
        if wf_snap.output.quality != QualityMode::Exact {
            self.status_banner = Some((
                "Preview outputs cannot be exported as exact; run Exact workflow first".into(),
                true,
            ));
            return;
        }
        let Some(project) = self.workflow_project.clone() else {
            self.status_banner = Some(("No PreviewProject available for export".into(), true));
            return;
        };
        let Some(source) = self.opened_source.clone() else {
            self.status_banner = Some(("No opened source available for export".into(), true));
            return;
        };
        if let Err(err) = self.jobs.submit_export(
            label,
            Arc::clone(&wf_snap.output),
            project,
            source.sha256().to_string(),
            request,
            delay,
        ) {
            self.status_banner = Some((format!("Failed to queue export: {err}"), true));
        }
    }

    fn trigger_save_project(&mut self) {
        if let Some(reason) = self.save_unavailable_reason() {
            self.status_banner = Some((reason.into(), true));
        } else if let Some(path) = self.save_target() {
            self.save_project_to(path, None, None);
        }
    }

    fn trigger_reopen_project(&mut self) {
        if !self.hook_caps.project_save_reopen {
            self.status_banner = Some((
                "Project reopen is disabled until 03C persistence hook is attached".into(),
                true,
            ));
            return;
        }
        match self.save_target() {
            Some(path) => self.request_open(path),
            None => {
                self.status_banner = Some((
                    "Enter a project file in the Analysis panel, then reopen it".into(),
                    true,
                ));
            }
        }
    }

    fn trigger_exact_export(&mut self) {
        if !self.hook_caps.exact_export {
            self.status_banner = Some((
                "Exact CSV/figure export is disabled until 03C export hook is attached".into(),
                true,
            ));
            return;
        }
        let ts = self.time.display_state();
        let is_stale = self.jobs.has_active_job()
            || self.outline.is_draft_dirty()
            || ts.is_time_stale
            || self.requested_quality != self.committed_quality;
        let async_request = {
            let hook_ctx = HookContext {
                source_path: self.source_path.as_ref(),
                opened_source: self.opened_source.as_ref(),
                dataset: self.active_dataset.as_ref(),
                time_series: self.time.series(),
                graph_revision: self.outline.committed_revision(),
                graph_outputs: self.committed_outputs.as_ref().map(|s| &s.output),
                workflow_project: self.workflow_project.as_ref(),
                workflow_outputs: self.committed_workflow.as_ref(),
                last_export_artifacts: &self.last_export_artifacts,
                active_field: self.active_field.as_ref().map(|(a, n)| (*a, n.as_str())),
                last_pick: self.last_pick.as_ref(),
                displayed_time: ts.displayed_time,
                requested_time: ts.requested_time,
                is_stale,
                quality: self.committed_quality,
            };
            self.hooks.default_export_request(&hook_ctx)
        };
        if let Some(request) = async_request {
            self.run_exact_export(request, Duration::ZERO, "Exact Export".to_string());
        } else {
            self.status_banner = Some(("There is nothing to export yet".into(), true));
        }
    }

    fn apply_hook_actions(&mut self, actions: Vec<HookAction>) {
        for action in actions {
            match action {
                HookAction::AddPipelineNode(node) => {
                    if let Err(err) = self.outline.add_node(node) {
                        self.status_banner = Some((err.to_string(), true));
                    }
                }
                HookAction::UpdatePipelineNode(node) => {
                    if let Err(err) = self.outline.update_node(node) {
                        self.status_banner = Some((err.to_string(), true));
                    }
                }
                HookAction::SelectNode(id) => self.outline.select_node(id),
                HookAction::RunPipeline { quality } => {
                    self.run_pipeline_with_options(
                        quality,
                        None,
                        Duration::ZERO,
                        "Run via 03C hook".to_string(),
                    );
                }
                HookAction::RunSharedWorkflow {
                    mut project,
                    quality,
                } => {
                    project.quality = to_core_quality(quality);
                    let time_frame = self.time.display_state().displayed_index.map(|i| (i, 0));
                    if let Some(t) = self.time.display_state().displayed_time {
                        project.selected_time = Some(t);
                    }
                    if let Some(i) = self.time.display_state().displayed_index {
                        project.selected_frame_index = i;
                    }
                    if let Err(error) = self.keep_added_filters(&mut project) {
                        self.status_banner = Some((error, true));
                        continue;
                    }
                    self.run_shared_workflow(
                        project,
                        time_frame,
                        Duration::ZERO,
                        format!("Shared workflow ({})", quality.label()),
                    );
                }
                HookAction::RunExactExport(request) => {
                    self.run_exact_export(request, Duration::ZERO, "Exact Export".to_string());
                }
                HookAction::SaveProjectTo(path) => {
                    if path.as_os_str().is_empty() {
                        self.trigger_save_project();
                    } else {
                        self.save_project_to(path, None, None);
                    }
                }
                HookAction::ReopenProjectFrom(path) => self.request_open(path),
                HookAction::SelectField { association, name } => {
                    self.active_field = Some((association, name));
                    self.rebuild_render_snapshot();
                }
                HookAction::SeekPhysicalTime(t) => {
                    if let Some((idx, resolved, req_id)) = self.time.request_physical_time(t) {
                        self.seek_to_time_frame(idx, resolved, req_id, Duration::ZERO);
                    }
                }
                HookAction::Notify { message, is_error } => {
                    self.status_banner = Some((message, is_error));
                }
            }
        }
    }

    fn restore_modal_focus(&mut self, ctx: &egui::Context) {
        if let Some(prev) = self.return_focus_id.take() {
            ctx.memory_mut(|m| m.request_focus(prev));
        }
    }

    fn open_open_modal(&mut self, ctx: &egui::Context) {
        if self.return_focus_id.is_none() {
            self.return_focus_id = ctx.memory(|m| m.focused());
        }
        self.palette_open = false;
        self.palette_needs_focus = false;
        self.open_modal_open = true;
        self.open_modal_needs_focus = true;
    }

    fn toggle_command_palette(&mut self, ctx: &egui::Context) {
        if self.palette_open {
            self.palette_open = false;
            self.palette_needs_focus = false;
            self.palette_query.clear();
            self.restore_modal_focus(ctx);
        } else {
            if self.return_focus_id.is_none() {
                self.return_focus_id = ctx.memory(|m| m.focused());
            }
            self.open_modal_open = false;
            self.open_modal_needs_focus = false;
            self.palette_open = true;
            self.palette_needs_focus = true;
        }
    }

    fn execute_palette_command(&mut self, cmd: PaletteCommand, ctx: &egui::Context) {
        match cmd {
            PaletteCommand::OpenDialog => self.open_open_modal(ctx),
            PaletteCommand::OpenNativePicker => self.trigger_native_open(),
            PaletteCommand::SaveProject => self.trigger_save_project(),
            PaletteCommand::ReopenProject => self.trigger_reopen_project(),
            PaletteCommand::ExportExact => self.trigger_exact_export(),
            PaletteCommand::SavePictureOrVideo => {
                if self.render_snapshot.is_some() {
                    self.picture_export.is_open = true;
                }
            }
            PaletteCommand::OpenMacros => self.toggle_macros(),
            PaletteCommand::AddSurfaceFilter => self.add_default_filter("surface"),
            PaletteCommand::AddSliceFilter => self.add_default_filter("slice"),
            PaletteCommand::AddClipFilter => self.add_default_filter("clip"),
            PaletteCommand::AddBoxClipFilter => self.add_default_filter("clip_box"),
            PaletteCommand::AddSphereClipFilter => self.add_default_filter("clip_sphere"),
            PaletteCommand::AddContourFilter => self.add_default_filter("contour"),
            PaletteCommand::AddThresholdFilter => self.add_default_filter("threshold"),
            PaletteCommand::AddStreamlinesFilter => self.add_default_filter("streamlines"),
            PaletteCommand::AddCalculatorFilter => self.add_default_filter("calculator"),
            PaletteCommand::AddDerivativeFilter => self.add_default_filter("derivative"),
            PaletteCommand::AddDivergenceFilter => self.add_default_filter("divergence"),
            PaletteCommand::AddVorticityFilter => self.add_default_filter("vorticity"),
            PaletteCommand::AddQCriterionFilter => self.add_default_filter("q_criterion"),
            PaletteCommand::AddCellToPointFilter => self.add_default_filter("cell_to_point"),
            PaletteCommand::AddPointToCellFilter => self.add_default_filter("point_to_cell"),
            PaletteCommand::AddIntegrateFilter => self.add_default_filter("integrate"),
            PaletteCommand::AddWarpVectorFilter => self.add_default_filter("warp"),
            PaletteCommand::AddWarpScalarFilter => self.add_default_filter("warp_scalar"),
            PaletteCommand::AddProbeFilter => self.add_default_filter("probe"),
            PaletteCommand::RunExactGraph => self.run_pipeline_with_options(
                RenderQuality::Exact,
                None,
                Duration::ZERO,
                "Run Exact".to_string(),
            ),
            PaletteCommand::RunExactWorkflow => {
                let Some(source) = self.opened_source.as_ref() else {
                    self.status_banner = Some(("Open a .vtu or .pvd dataset first".into(), true));
                    return;
                };
                let mut project = match self.workflow_project.clone() {
                    Some(project) => project,
                    None => {
                        let path = source
                            .path()
                            .with_file_name("isogaze-desktop-preview.isogaze.json");
                        match default_project_for_source(source, path) {
                            Ok(project) => project,
                            Err(err) => {
                                self.status_banner = Some((err.to_string(), true));
                                return;
                            }
                        }
                    }
                };
                project.quality = QualityMode::Exact;
                let time_frame = self.time.display_state().displayed_index.map(|i| (i, 0));
                if let Some(time) = self.time.display_state().displayed_time {
                    project.selected_time = Some(time);
                }
                if let Some(index) = self.time.display_state().displayed_index {
                    project.selected_frame_index = index;
                }
                self.run_shared_workflow(
                    project,
                    time_frame,
                    Duration::ZERO,
                    "Shared workflow (Exact)".to_string(),
                );
            }
            PaletteCommand::RunPreviewGraph => self.run_pipeline_with_options(
                RenderQuality::Preview,
                None,
                Duration::ZERO,
                "Run Preview".to_string(),
            ),
            PaletteCommand::CancelActiveJob => {
                self.picture_work.cancel();
                self.jobs.request_cancel();
            }
            PaletteCommand::UndoGraph => {
                self.perform_undo();
            }
            PaletteCommand::RedoGraph => {
                self.perform_redo();
            }
            PaletteCommand::CycleActiveField => self.cycle_active_field(),
            PaletteCommand::ToggleVelocityGlyphs => {
                self.show_velocity_glyphs = !self.show_velocity_glyphs;
                self.rebuild_render_snapshot();
            }
            PaletteCommand::ToggleQualityMode => {
                let next = match self.requested_quality {
                    RenderQuality::Exact => RenderQuality::Preview,
                    RenderQuality::Preview => RenderQuality::Exact,
                };
                self.run_pipeline_with_options(
                    next,
                    None,
                    Duration::ZERO,
                    format!("Quality {}", next.label()),
                );
            }
            PaletteCommand::ToggleCameraMode => {
                self.camera.mode = match self.camera.mode {
                    CameraMode::Perspective => CameraMode::Orthographic,
                    CameraMode::Orthographic => CameraMode::Perspective,
                };
                self.render_dirty = true;
            }
            PaletteCommand::ResetCamera => {
                self.fit_camera();
            }
            PaletteCommand::PickCenterCell => self.pick_viewport(ctx, [0.5, 0.5]),
            PaletteCommand::StepTimeBackward => {
                if let Some((idx, resolved, req_id)) = self.time.step(-1) {
                    self.seek_to_time_frame(idx, resolved, req_id, Duration::ZERO);
                }
            }
            PaletteCommand::StepTimeForward => {
                if let Some((idx, resolved, req_id)) = self.time.step(1) {
                    self.seek_to_time_frame(idx, resolved, req_id, Duration::ZERO);
                }
            }
            PaletteCommand::TogglePlayback => {
                self.time.playing = !self.time.playing;
            }
            PaletteCommand::CycleDockLayout => self.cycle_layout_preset(),
            PaletteCommand::ToggleTasksDrawer => {
                self.tasks_drawer_open = !self.tasks_drawer_open;
            }
            PaletteCommand::CycleTheme => {
                self.theme = self.theme.next();
            }
            PaletteCommand::FocusPipelineStatus => {
                self.focus_dock_pane(DockPane::PipelineStatus);
            }
            PaletteCommand::FocusConvergenceAssistant => {
                self.focus_dock_pane(DockPane::ConvergenceAssistant);
            }
            PaletteCommand::FocusVerificationReport => {
                self.focus_dock_pane(DockPane::VerificationReport);
            }
            PaletteCommand::FocusIterationComparison => {
                self.focus_dock_pane(DockPane::IterationComparison);
            }
            PaletteCommand::FocusAgentReview => {
                self.focus_dock_pane(DockPane::AgentReview);
            }
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        self.open_dropped(dropped);
    }

    fn handle_keyboard(&mut self, ctx: &egui::Context) {
        let (allow_shortcuts, allow_arrows, allow_space) = keyboard_shortcut_policy(
            ctx.text_edit_focused(),
            ctx.egui_wants_keyboard_input(),
            ctx.any_popup_open(),
            self.palette_open || self.open_modal_open || self.session.question.is_some(),
        );
        let mut command_to_run: Option<PaletteCommand> = None;
        let mut orbit_delta = (0.0_f32, 0.0_f32);
        let mut zoom_factor: Option<f32> = None;
        let mut do_quit = false;
        let mut dismiss_modal = false;
        let mut toggle_palette = false;

        ctx.input(|i| {
            let command_key = |wanted| {
                i.events.iter().find_map(|event| match event {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } if *key == wanted && modifiers.command => Some(*modifiers),
                    _ => None,
                })
            };
            if i.key_pressed(egui::Key::Escape) {
                if self.palette_open || self.open_modal_open || self.session.question.is_some() {
                    dismiss_modal = true;
                } else {
                    do_quit = true;
                }
                return;
            }
            if command_key(egui::Key::O).is_some() {
                command_to_run = Some(PaletteCommand::OpenDialog);
                return;
            }
            if self.session.question.is_none()
                && !self.open_modal_open
                && !self.palette_open
                && i.events.iter().any(|event| {
                    matches!(event, egui::Event::Key {
                        key: egui::Key::S, pressed: true, repeat: false, modifiers, ..
                    } if modifiers.matches_exact(egui::Modifiers::COMMAND))
                })
            {
                command_to_run = Some(PaletteCommand::SaveProject);
                return;
            }
            if command_key(egui::Key::K).is_some() {
                toggle_palette = true;
                return;
            }
            if command_key(egui::Key::Enter).is_some() {
                command_to_run = Some(PaletteCommand::RunExactGraph);
                return;
            }
            if let Some(modifiers) = command_key(egui::Key::Z) {
                command_to_run = Some(if modifiers.shift {
                    PaletteCommand::RedoGraph
                } else {
                    PaletteCommand::UndoGraph
                });
                return;
            }
            if !allow_shortcuts {
                return;
            }
            if allow_arrows {
                if i.key_pressed(egui::Key::ArrowLeft) {
                    orbit_delta.0 -= 0.22;
                }
                if i.key_pressed(egui::Key::ArrowRight) {
                    orbit_delta.0 += 0.22;
                }
                if i.key_pressed(egui::Key::ArrowUp) {
                    orbit_delta.1 += 0.16;
                }
                if i.key_pressed(egui::Key::ArrowDown) {
                    orbit_delta.1 -= 0.16;
                }
            }
            if i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals) {
                zoom_factor = Some(0.88);
            }
            if i.key_pressed(egui::Key::Minus) {
                zoom_factor = Some(1.14);
            }
            if i.key_pressed(egui::Key::R) {
                command_to_run = Some(PaletteCommand::ResetCamera);
            } else if i.key_pressed(egui::Key::P) {
                command_to_run = Some(PaletteCommand::PickCenterCell);
            } else if i.key_pressed(egui::Key::F) {
                command_to_run = Some(PaletteCommand::CycleActiveField);
            } else if i.key_pressed(egui::Key::G) {
                command_to_run = Some(PaletteCommand::ToggleVelocityGlyphs);
            } else if i.key_pressed(egui::Key::M) {
                command_to_run = Some(PaletteCommand::ToggleQualityMode);
            } else if i.key_pressed(egui::Key::C) {
                command_to_run = Some(PaletteCommand::ToggleCameraMode);
            } else if i.key_pressed(egui::Key::D) {
                command_to_run = Some(PaletteCommand::CycleDockLayout);
            } else if i.key_pressed(egui::Key::J) {
                command_to_run = Some(PaletteCommand::ToggleTasksDrawer);
            } else if i.key_pressed(egui::Key::T) {
                command_to_run = Some(PaletteCommand::CycleTheme);
            } else if i.key_pressed(egui::Key::X) {
                command_to_run = Some(PaletteCommand::CancelActiveJob);
            } else if i.key_pressed(egui::Key::OpenBracket) {
                command_to_run = Some(PaletteCommand::StepTimeBackward);
            } else if i.key_pressed(egui::Key::CloseBracket) {
                command_to_run = Some(PaletteCommand::StepTimeForward);
            } else if allow_space && i.key_pressed(egui::Key::Space) {
                command_to_run = Some(PaletteCommand::TogglePlayback);
            } else if i.key_pressed(egui::Key::Q) {
                do_quit = true;
            }
        });

        if dismiss_modal {
            self.answer(UnsavedChoice::Cancel);
            self.palette_open = false;
            self.palette_needs_focus = false;
            self.palette_query.clear();
            self.open_modal_open = false;
            self.open_modal_needs_focus = false;
            self.restore_modal_focus(ctx);
        }
        if toggle_palette {
            self.toggle_command_palette(ctx);
            if self.audit_events {
                println!(
                    "[OS_KEY] command=ToggleCommandPalette open={}",
                    self.palette_open
                );
            }
        }
        if orbit_delta != (0.0, 0.0) {
            self.camera.orbit(orbit_delta.0, orbit_delta.1);
            self.viewport_raster.last_motion = Some(Instant::now());
            self.render_dirty = true;
            if self.audit_events {
                println!(
                    "[OS_KEY] orbit yaw={:.2} pitch={:.2}",
                    self.camera.yaw, self.camera.pitch
                );
            }
        }
        if let Some(f) = zoom_factor {
            let radius = self
                .render_snapshot
                .as_ref()
                .map_or(1.0, |snap| snap.radius);
            self.camera.zoom(f, radius);
            self.viewport_raster.last_motion = Some(Instant::now());
            self.render_dirty = true;
            if self.audit_events {
                println!("[OS_KEY] zoom dist={:.2}", self.camera.distance);
            }
        }
        if let Some(cmd) = command_to_run {
            self.execute_palette_command(cmd, ctx);
            if self.audit_events {
                println!("[OS_KEY] command={cmd:?}");
            }
        }
        if do_quit {
            if self.audit_events {
                println!("[OS_KEY] quit");
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn fail_smoke(&mut self, ctx: &egui::Context, reason: String) {
        if self.smoke_finished {
            return;
        }
        self.smoke_finished = true;
        self.smoke_log.push(format!("SMOKE_FAILED: {reason}"));
        if let Some(slot) = &self.smoke_failure
            && let Ok(mut guard) = slot.lock()
        {
            *guard = Some(reason);
        }
        if let Some(tmp) = &self.smoke_temp_dir {
            let _ = std::fs::remove_dir_all(tmp);
        }
        self.print_smoke_report(None);
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn advance_smoke(&mut self, ctx: &egui::Context) {
        if !self.smoke_mode || self.smoke_finished {
            return;
        }
        ctx.request_repaint();
        if !crate::quit::is_installed() {
            self.fail_smoke(ctx, "quitting does not ask about unsaved work".into());
            return;
        }

        if self.startup_instant.elapsed() > Duration::from_secs(30) {
            self.fail_smoke(
                ctx,
                format!(
                    "timeout at step {}: active_job={} status={:?}",
                    self.smoke_step,
                    self.jobs.has_active_job(),
                    self.status_banner
                ),
            );
            return;
        }

        let channel_pvd = self
            .bundled_fixtures
            .iter()
            .find(|p| p.ends_with("channel.pvd"))
            .cloned();

        match self.smoke_step {
            // Step 0: wait for initial channel.pvd commit with pressure coloring, verify focus & pick.
            0 => {
                if self.committed_outputs.is_some()
                    && self.viewport_raster.shown.is_some()
                    && self.opened_source.is_some()
                    && !self.jobs.has_active_job()
                    && !self.picture_work.is_busy()
                {
                    if let Some(btn_id) = self.a11y.dock_button_id {
                        ctx.memory_mut(|m| m.request_focus(btn_id));
                    }
                    let p_name = if self
                        .active_dataset
                        .as_ref()
                        .is_some_and(|d| d.field(Association::Point, "p").is_some())
                    {
                        "p"
                    } else {
                        "pressure"
                    };
                    self.active_field = Some((Association::Point, p_name.to_string()));
                    self.rebuild_render_snapshot();
                    self.wait_for_the_picture();
                    self.refresh_texture(ctx);
                    self.smoke_pressure_hash = self.last_fb_hash;
                    if self.render_snapshot.is_some() {
                        self.pick_viewport(ctx, [0.5, 0.5]);
                    }
                    self.smoke_log.push(format!(
                        "step0_open_pressure: source={} rev={} hash={:#018x} pixels={} virtual_rows_drawn={} pick={:?}",
                        self.source_path
                            .as_deref()
                            .map(file_label)
                            .unwrap_or_default(),
                        self.committed_outputs.as_ref().map_or(0, |s| s.revision),
                        self.smoke_pressure_hash,
                        self.viewport_raster.drawn_pixels,
                        self.catalog_visible_rows_rendered,
                        self.last_pick.as_ref().map(|p| (p.cell_id, p.field_value_f64))
                    ));
                    self.smoke_step = 1;
                    self.smoke_step_started = Instant::now();
                }
            }
            // Step 1: switch to velocity field (U / velocity) + glyphs + orbit + check focus & distinct hash.
            1 => {
                if let Some(btn_id) = self.a11y.dock_button_id {
                    self.a11y.focused_widget_observed = ctx.memory(|m| m.has_focus(btn_id));
                }
                let u_name = if self
                    .active_dataset
                    .as_ref()
                    .is_some_and(|d| d.field(Association::Point, "U").is_some())
                {
                    "U"
                } else {
                    "velocity"
                };
                self.active_field = Some((Association::Point, u_name.to_string()));
                self.show_velocity_glyphs = true;
                self.rebuild_render_snapshot();
                self.wait_for_the_picture();
                self.refresh_texture(ctx);
                self.smoke_velocity_hash = self.last_fb_hash;
                self.camera.orbit(0.35, 0.14);
                self.render_dirty = true;
                self.refresh_texture(ctx);
                let hash_after_orbit = self.last_fb_hash;
                self.smoke_log.push(format!(
                    "step1_velocity_orbit_focus: field={} focus_verified={} pressure_vs_velocity_diff={} orbit_diff={} glyphs={} vel_hash={:#018x}",
                    u_name,
                    self.a11y.focused_widget_observed,
                    self.smoke_pressure_hash != self.smoke_velocity_hash,
                    hash_after_orbit != self.smoke_velocity_hash,
                    self.render_snapshot.as_ref().map_or(0, |s| s.glyphs.len()),
                    self.smoke_velocity_hash
                ));
                self.smoke_step = 2;
                self.smoke_step_started = Instant::now();
            }
            // Step 2: test dock layout cycle + virtual catalog filter/selection + seek t=0.75 & run shared-core workflow.
            2 => {
                let tabs_before = self.dock_state.iter_all_tabs().count();
                self.cycle_layout_preset();
                let tabs_after = self.dock_state.iter_all_tabs().count();
                self.catalog.set_selected(CatalogId(1_000_004), true);
                self.catalog_filter = "fluid_core".to_string();
                self.smoke_log.push(format!(
                    "step2_dock_catalog: layout={} tabs={}->{} selected_ids={}",
                    self.layout_preset.label(),
                    tabs_before,
                    tabs_after,
                    self.catalog.selected_ids().len()
                ));

                let Some(channel_path) = channel_pvd.as_deref() else {
                    self.fail_smoke(
                        ctx,
                        "the bundled OpenFOAM channel fixture is missing".into(),
                    );
                    return;
                };
                let already_loaded = self.source_path.as_deref().is_some_and(|source| {
                    std::fs::canonicalize(source)
                        .ok()
                        .zip(std::fs::canonicalize(channel_path).ok())
                        .is_some_and(|(source, channel)| source == channel)
                });
                if !already_loaded {
                    self.smoke_log.push(format!(
                        "step2_reference_fixture: {}",
                        file_label(channel_path)
                    ));
                    self.take_baseline();
                    self.open_path(channel_path.to_path_buf(), Duration::ZERO);
                }
                self.smoke_step = 25;
                self.smoke_step_started = Instant::now();
            }
            25 if !self.jobs.has_active_job() && !self.another_open_is_pending() => {
                let reference_loaded = self
                    .source_path
                    .as_deref()
                    .zip(channel_pvd.as_deref())
                    .is_some_and(|(source, channel)| {
                        std::fs::canonicalize(source)
                            .ok()
                            .zip(std::fs::canonicalize(channel).ok())
                            .is_some_and(|(source, channel)| source == channel)
                    });
                if !reference_loaded {
                    self.fail_smoke(
                        ctx,
                        "the bundled OpenFOAM channel fixture could not be opened".into(),
                    );
                    return;
                }
                if let Some(mut proj) = self.workflow_project.clone() {
                    proj.selected_frame_index = 2;
                    proj.selected_time = Some(0.75);
                    proj.quality = QualityMode::Exact;
                    proj.slice.normal = [0.0, 0.0, 1.0];
                    proj.slice.offset = 0.5;
                    proj.contour.isovalue = 128.0;
                    proj.threshold.minimum = 120.0;
                    proj.threshold.maximum = 140.0;
                    proj.probe_point = [2.0, 0.5, 0.5];
                    let time_frame = self
                        .time
                        .request_physical_time(0.75)
                        .map(|(idx, _, req_id)| (idx, req_id));
                    self.run_shared_workflow(
                        proj,
                        time_frame,
                        Duration::ZERO,
                        "Smoke OpenFOAM channel exact workflow".to_string(),
                    );
                    self.smoke_step = 3;
                } else {
                    self.fail_smoke(ctx, "the OpenFOAM channel workflow is unavailable".into());
                    return;
                }
                self.smoke_step_started = Instant::now();
            }
            // Step 3: verify shared-core OpenFOAM outputs (slice/contour/threshold/probe/plot history),
            // then launch delayed Preview workflow to verify stale state + cancellation.
            3 => {
                if !self.jobs.has_active_job()
                    && let Some(wf) = self.committed_workflow.clone()
                {
                    let o = &wf.output;
                    let (Some(surface), Some(slice), Some(contour), Some(threshold)) =
                        (&o.surface, &o.slice, &o.contour, &o.threshold)
                    else {
                        self.fail_smoke(ctx, "A standard filter gave no result".to_string());
                        return;
                    };
                    self.smoke_saved_sig = wf.graph_signature;
                    self.smoke_exact_rev = wf.revision;
                    self.smoke_log.push(format!(
                        "step3_openfoam_workflow_exact: rev={} sig={:#018x} t={:?} surface_area={:.3} slice_polys={} slice_area={:.3} slice_mean={:?} contour_area={:.3} threshold_cells={} history_time_mean={:?}",
                        wf.revision,
                        wf.graph_signature,
                        o.physical_time,
                        surface.total_area,
                        slice.polygons.len(),
                        slice.area,
                        slice.area_weighted_mean(),
                        contour.area,
                        threshold.selected_cell_indices.len(),
                        o.history.time_weighted_mean(),
                    ));
                    if (surface.total_area - 18.0).abs() > 1e-9
                        || slice.polygons.len() != 8
                        || (slice.area - 4.0).abs() > 1e-9
                        || slice
                            .area_weighted_mean()
                            .is_none_or(|m| (m - 128.0).abs() > 1e-9)
                        || (contour.area - 1.0).abs() > 1e-9
                        || threshold.selected_cell_indices.len() != 8
                        || o.history
                            .time_weighted_mean()
                            .is_none_or(|m| (m - 121.75).abs() > 1e-9)
                    {
                        self.fail_smoke(
                            ctx,
                            "OpenFOAM exact workflow outputs deviated from analytic reference"
                                .to_string(),
                        );
                        return;
                    }
                    if let Some(mut preview_proj) = self.workflow_project.clone() {
                        preview_proj.quality = QualityMode::Preview;
                        // Generous bounded cancellable delay (wakes within 5ms on cancel) so slow
                        // software Vulkan (~200ms/frame Lavapipe) still observes Running -> Cancel.
                        self.run_shared_workflow(
                            preview_proj,
                            None,
                            Duration::from_millis(1500),
                            "Smoke delayed preview workflow".to_string(),
                        );
                    }
                    self.smoke_step = 4;
                    self.smoke_step_started = Instant::now();
                }
            }
            // Step 4: wait until the delayed Preview job is genuinely Running, then cancel and verify.
            4 => {
                let job_is_running = smoke_cancel_ready(self.jobs.active_job().map(|j| &j.state));
                if job_is_running {
                    let stale_while_running = self.is_view_stale();
                    let acked = self.jobs.request_cancel();
                    let preserved = self
                        .committed_workflow
                        .as_ref()
                        .map(|s| (s.revision, s.output.quality.as_str()));
                    self.smoke_log.push(format!(
                        "step4_cancel_preserves_exact: stale_while_running={} cancel_acked={} preserved={:?}",
                        stale_while_running, acked, preserved
                    ));
                    if !stale_while_running || !acked {
                        self.fail_smoke(
                            ctx,
                            format!(
                                "cancel check failed: stale_while_running={stale_while_running} cancel_acked={acked}"
                            ),
                        );
                        return;
                    }
                    self.smoke_step = 5;
                    self.smoke_step_started = Instant::now();
                } else if !self.jobs.has_active_job() {
                    self.fail_smoke(
                        ctx,
                        "delayed preview job terminated before cancel could be requested"
                            .to_string(),
                    );
                }
            }
            // Step 5: wait for cancel drain, assert exact rev preserved, save project atomically, then safe-reopen.
            5 => {
                if !self.jobs.has_active_job() {
                    let exact_preserved = smoke_exact_commit_preserved(
                        self.committed_workflow.as_ref(),
                        self.smoke_exact_rev,
                    );
                    if !exact_preserved {
                        self.fail_smoke(
                            ctx,
                            format!(
                                "cancelled preview job did not preserve exact rev {}; observed={:?}",
                                self.smoke_exact_rev,
                                self.committed_workflow
                                    .as_ref()
                                    .map(|s| (s.revision, s.output.quality))
                            ),
                        );
                        return;
                    }
                    let opened_path = self.opened_source.as_ref().map(|s| s.path());
                    let tmp = match create_smoke_scratch_dir(opened_path) {
                        Ok(dir) => dir,
                        Err(err) => {
                            self.fail_smoke(
                                ctx,
                                format!("failed to create smoke scratch dir: {err}"),
                            );
                            return;
                        }
                    };
                    let proj_file = tmp.join("channel-smoke.isogaze.json");
                    self.smoke_temp_dir = Some(tmp);

                    self.save_project_to(proj_file.clone(), None, None);
                    self.smoke_saving = Some(proj_file);
                    self.smoke_step = 55;
                    self.smoke_step_started = Instant::now();
                }
            }
            55 => {
                if !self.jobs.has_active_job()
                    && let Some(proj_file) = self.smoke_saving.take()
                {
                    let saved = self
                        .session
                        .file
                        .as_ref()
                        .is_some_and(|file| file.path.ends_with("channel-smoke.isogaze.json"));
                    self.smoke_log.push(format!(
                        "step5_save_and_safe_reopen: saved={saved} path={}",
                        proj_file.display()
                    ));
                    if !saved {
                        self.fail_smoke(
                            ctx,
                            format!("save failed: {:?}", self.session.save_problem),
                        );
                        return;
                    }
                    self.open_path(proj_file, Duration::ZERO);
                    self.smoke_step = 6;
                    self.smoke_step_started = Instant::now();
                }
            }
            // Step 6: wait for reopened workflow commit, verify graph_signature parity, test preview refusal,
            // and kick off async exact CSV/SVG/PNG export.
            6 => {
                if !self.jobs.has_active_job()
                    && let Some(wf) = self.committed_workflow.clone()
                    && wf.revision >= 3
                {
                    let parity = wf.graph_signature == self.smoke_saved_sig;
                    let tmp = self
                        .smoke_temp_dir
                        .clone()
                        .unwrap_or_else(std::env::temp_dir);

                    // Verify preview substitution is refused on exact export.
                    let mut preview_outputs = (*wf.output).clone();
                    preview_outputs.quality = QualityMode::Preview;
                    let probe_req = ExportRequest {
                        history_csv: Some(tmp.join("refused.csv")),
                        slice_csv: None,
                        slice_node: None,
                        history_svg: None,
                        history_png: None,
                        figure_spec: FigureSpec::default_history("p"),
                        overwrite: OverwritePolicy::FailIfExists,
                    };
                    let preview_refused = matches!(
                        run_export_bundle(
                            &preview_outputs,
                            self.workflow_project.as_ref().unwrap(),
                            self.opened_source.as_ref().unwrap().sha256(),
                            &probe_req,
                            &CancellationToken::default(),
                        ),
                        Err(ExportError::PreviewSubstitutionForbidden)
                    );

                    self.smoke_log.push(format!(
                        "step6_reopen_parity_and_preview_guard: rev={} sig_parity={} slice_mean={:?} preview_export_refused={}",
                        wf.revision,
                        parity,
                        wf.output.slice.as_ref().and_then(|slice| slice.area_weighted_mean()),
                        preview_refused
                    ));
                    if !parity || !preview_refused || wf.output.quality != QualityMode::Exact {
                        self.fail_smoke(
                            ctx,
                            format!(
                                "reopen parity or preview guard failed: parity={parity} preview_refused={preview_refused} quality={:?}",
                                wf.output.quality
                            ),
                        );
                        return;
                    }

                    let export_req = ExportRequest {
                        history_csv: Some(tmp.join("channel-history.csv")),
                        slice_csv: Some(tmp.join("channel-slice.csv")),
                        slice_node: None,
                        history_svg: Some(tmp.join("channel-history.svg")),
                        history_png: Some(tmp.join("channel-history.png")),
                        figure_spec: FigureSpec::default_history("p"),
                        overwrite: OverwritePolicy::FailIfExists,
                    };
                    self.run_exact_export(
                        export_req,
                        Duration::ZERO,
                        "Smoke exact CSV/SVG/PNG export".to_string(),
                    );
                    self.smoke_step = 7;
                    self.smoke_step_started = Instant::now();
                }
            }
            // Step 7: verify all 4 exact exports + verify cancelled export leaves existing CSV intact, then close.
            7 if !self.jobs.has_active_job() => {
                if self.last_export_artifacts.len() != 4 {
                    self.fail_smoke(
                        ctx,
                        format!(
                            "expected 4 exact export artifacts, got {} (status={:?})",
                            self.last_export_artifacts.len(),
                            self.status_banner
                        ),
                    );
                    return;
                }
                let summary: Vec<String> = self
                    .last_export_artifacts
                    .iter()
                    .map(|a| {
                        format!(
                            "{}={}B(sha256={})",
                            a.format.as_str(),
                            a.bytes,
                            &a.sha256[..12.min(a.sha256.len())]
                        )
                    })
                    .collect();

                // B09 check: cancelled export preserves existing CSV bytes intact.
                let existing_csv = self.last_export_artifacts[0].path.clone();
                let before_bytes = std::fs::read(&existing_csv).unwrap_or_default();
                let cancelled = CancellationToken::default();
                cancelled.cancel();
                let cancel_req = ExportRequest {
                    history_csv: Some(existing_csv.clone()),
                    slice_csv: None,
                    slice_node: None,
                    history_svg: None,
                    history_png: None,
                    figure_spec: FigureSpec::default_history("p"),
                    overwrite: OverwritePolicy::Overwrite,
                };
                let export_cancel_preserved = matches!(
                    run_export_bundle(
                        &self.committed_workflow.as_ref().unwrap().output,
                        self.workflow_project.as_ref().unwrap(),
                        self.opened_source.as_ref().unwrap().sha256(),
                        &cancel_req,
                        &cancelled,
                    ),
                    Err(ExportError::Cancelled)
                ) && std::fs::read(&existing_csv).unwrap_or_default()
                    == before_bytes;

                self.smoke_log.push(format!(
                    "step7_exact_exports_and_cancel: artifacts=[{}] export_cancel_preserved={}",
                    summary.join(", "),
                    export_cancel_preserved
                ));
                if !export_cancel_preserved {
                    self.fail_smoke(
                        ctx,
                        "cancelled export did not preserve existing destination".to_string(),
                    );
                    return;
                }
                if let Some(tmp) = &self.smoke_temp_dir {
                    let _ = std::fs::remove_dir_all(tmp);
                }
                self.smoke_step = 8;
                self.print_smoke_report(channel_pvd.as_deref());
                if !self.capture_smoke_picture(ctx) {
                    self.smoke_finished = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            _ => {}
        }
    }

    fn print_smoke_report(&self, _first_fixture: Option<&Path>) {
        let mut sorted = self.frame_times_ms.clone();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let p50 = if sorted.is_empty() {
            0.0
        } else {
            sorted[(sorted.len() - 1) / 2]
        };
        let p95 = if sorted.is_empty() {
            0.0
        } else {
            sorted[((sorted.len() - 1) as f64 * 0.95).round() as usize]
        };
        println!(
            "=== Isogaze Phase 03 Desktop Smoke Report (eframe + wgpu + egui_dock + AccessKit) ==="
        );
        println!("wgpu_adapter={}", self.wgpu_adapter_summary);
        println!(
            "viewport_renderer={}",
            if self.viewport_raster.gpu.is_some() {
                "wgpu"
            } else {
                self.viewport_raster
                    .software_reason
                    .as_deref()
                    .unwrap_or("processor")
            }
        );
        println!(
            "startup_to_first_frame_ms={:.2}",
            self.first_frame_ms.unwrap_or(0.0)
        );
        println!(
            "frames_observed={} frame_dt_p50_ms={:.2} frame_dt_p95_ms={:.2}",
            sorted.len(),
            p50,
            p95
        );
        println!(
            "accesskit_nodes: filter={} time_entry={} checkbox={} dock_button={} viewport_image={} field_combo={} colormap_combo={} rep_combo={} keyboard_focus_verified={}",
            self.a11y.filter_node,
            self.a11y.time_entry_node,
            self.a11y.checkbox_node,
            self.a11y.dock_button_node,
            self.a11y.viewport_image_node,
            self.a11y.field_combo_node,
            self.a11y.colormap_combo_node,
            self.a11y.rep_combo_node,
            self.a11y.focused_widget_observed
        );
        println!(
            "catalog_virtual_rows_rendered_last_frame={} (out of {} logical entries)",
            self.catalog_visible_rows_rendered,
            self.catalog.total_entries()
        );
        for line in &self.smoke_log {
            println!("  {line}");
        }
    }
}

#[derive(Default)]
struct PendingUiActions {
    add_filter: Option<&'static str>,
    run_quality: Option<RenderQuality>,
    derivative_field: Option<(Association, String)>,
    open_modal: bool,
    retry_open: bool,
    cancel_job: bool,
    reset_camera: bool,
    focus_world_point: Option<[f64; 3]>,
    pick_position: Option<[f32; 2]>,
    view_pixels: Option<[usize; 2]>,
    camera_moving: bool,
    rebuild_snapshot: bool,
    mark_render_dirty: bool,
    open_evidence: bool,
    hook_actions: Vec<HookAction>,
    pipeline_action: Option<PipelineStatusAction>,
    convergence_action: Option<ConvergenceAssistantAction>,
    verification_action: Option<VerificationPanelAction>,
    comparison_action: Option<ComparisonPanelAction>,
    proposal_action: Option<ProposalReviewAction>,
}

struct DesktopTabViewer<'a> {
    catalog: &'a mut VirtualCatalog,
    multiblock_browser: &'a mut crate::multiblock_browser::MultiblockBrowser,
    catalog_filter: &'a mut String,
    catalog_sort: &'a mut SortOrder,
    catalog_visible_rows_rendered: &'a mut usize,
    outline: &'a mut PipelineOutline,
    filter_search: &'a mut String,
    inspector_tab: &'a mut InspectorTab,
    area_state: &'a mut work_areas::AreaState,
    pipeline_status: &'a mut PipelineStatusState,
    convergence_assistant: &'a mut ConvergenceAssistantState,
    material_panel: &'a mut crate::material_panel::MaterialPanelState,
    studio: &'a mut crate::studio::StudioState,
    verification_panel: &'a mut VerificationPanelState,
    shown_project: Option<&'a Path>,
    comparison_panel: &'a mut ComparisonPanelState,
    proposal_review: &'a mut ProposalReviewState,
    product_panel: &'a mut crate::product_panel::ProductPanelState,
    capability_panel: &'a mut crate::capability_panel::CapabilityPanelState,
    source_path: Option<&'a PathBuf>,
    source_kind: Option<SourceKind>,
    opened_source: Option<&'a Arc<OpenedSource>>,
    pending_catalog: Option<&'a VtuCatalog>,
    active_dataset: Option<&'a Arc<Dataset>>,
    boundary_flow: Option<&'a isogaze_core::flow::BoundaryFlow>,
    requested: Option<&'a isogaze_pipeline::GeneralEvidence>,
    time_series: Option<&'a Arc<TimeSeries>>,
    time_display: crate::time::TimeDisplayState,
    committed_outputs: Option<&'a PublishedSnapshot<GraphOutputs>>,
    workflow_project: Option<&'a PreviewProject>,
    committed_workflow: Option<&'a PublishedSnapshot<WorkflowOutputs>>,
    last_export_artifacts: &'a [ExportArtifact],
    committed_quality: RenderQuality,
    is_stale: bool,
    showing_last_completed: bool,
    camera: &'a mut Camera,
    active_field: &'a mut Option<(Association, String)>,
    colormap: &'a mut ColorTransfer,
    color_editor: &'a mut color_controls::ColorEditor,
    inside: &'a mut inside::InsideView,
    picture_view: &'a mut picture_view::PictureView,
    picture_state: Option<picture_work::PictureState>,
    dataset_facts: Option<&'a dataset_facts::DatasetFacts>,
    chart_panel: &'a mut charts::ChartPanel,
    flow_view: &'a mut flow_view::FlowView,
    steady_playback: &'a mut steady_flow::SteadyPlayback,
    budgets: Result<Arc<isogaze_core::admission::ProductBudgets>, String>,
    viewport_background: &'a mut crate::design::ViewportBackground,
    cut_open: &'a mut bool,
    render_snapshot: Option<&'a Arc<RenderSnapshot>>,
    open_error: Option<&'a transport::OpenError>,
    can_retry_open: bool,
    texture: Option<viewport_raster::ViewTexture>,
    last_pick: &'a mut Option<PickResult>,
    focus_marker: &'a mut Option<key_answers::FocusMarker>,
    key_answers_cache: &'a mut key_answers::AnswersCache,
    slice_drag: &'a mut slice_handle::SliceDragState,
    wgpu_adapter_summary: &'a str,
    a11y: &'a mut A11yAudit,
    hooks: &'a mut dyn DesktopHooks,
    hook_caps: HookCapabilities,
    actions: &'a mut PendingUiActions,
}

impl TabViewer for DesktopTabViewer<'_> {
    type Tab = DockPane;

    fn id(&mut self, tab: &mut Self::Tab) -> egui::Id {
        egui::Id::unique(tab.stable_id())
    }

    fn title(&mut self, tab: &mut Self::Tab) -> egui::WidgetText {
        tab.title().into()
    }

    fn tab_style_override(
        &self,
        tab: &Self::Tab,
        global_style: &egui_dock::TabStyle,
    ) -> Option<egui_dock::TabStyle> {
        if *tab != DockPane::Viewport {
            return None;
        }
        let mut style = global_style.clone();
        style.tab_body.inner_margin = egui::Margin {
            left: 2,
            right: 2,
            top: 0,
            bottom: 0,
        };
        Some(style)
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Self::Tab) {
        let ctx = ui.ctx().clone();
        match tab {
            DockPane::Catalog => self.ui_catalog(ui, &ctx),
            DockPane::Pipeline => self.ui_model_tree_and_properties(ui),
            DockPane::PipelineStatus => {
                let act = self.pipeline_status.ui(ui, &ctx);
                if act != PipelineStatusAction::None {
                    self.actions.pipeline_action = Some(act);
                }
            }
            DockPane::ConvergenceAssistant => {
                let act = self.convergence_assistant.ui(ui, &ctx);
                if act != ConvergenceAssistantAction::None {
                    self.actions.convergence_action = Some(act);
                }
            }
            DockPane::Viewport => self.ui_viewport(ui, &ctx),
            DockPane::Inspector => self.ui_inspector(ui),
            DockPane::Plot => self.ui_plot(ui),
            DockPane::Analysis => self.ui_analysis(ui),
            DockPane::VerificationReport => {
                let act = self.verification_panel.ui(ui, &ctx);
                if act != VerificationPanelAction::None {
                    self.actions.verification_action = Some(act);
                }
            }
            DockPane::IterationComparison => {
                let act = self.comparison_panel.ui(ui, &ctx);
                if act != ComparisonPanelAction::None {
                    self.actions.comparison_action = Some(act);
                }
            }
            DockPane::Requirements => self.product_panel.ui(ui, &ctx),
            DockPane::Capabilities => self.capability_panel.ui(ui),
            DockPane::AgentReview => {
                let act = self.proposal_review.ui(ui, &ctx);
                if act != ProposalReviewAction::None {
                    self.actions.proposal_action = Some(act);
                }
            }
        }
    }
}

impl eframe::App for DesktopApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = Instant::now();
        if self.first_frame_ms.is_none() {
            self.first_frame_ms = Some(self.startup_instant.elapsed().as_secs_f64() * 1000.0);
        }
        let dt = self
            .last_frame_instant
            .map(|prev| now.duration_since(prev))
            .unwrap_or(Duration::ZERO);
        if self.last_frame_instant.is_some() {
            self.frame_times_ms.push(dt.as_secs_f64() * 1000.0);
        }
        self.last_frame_instant = Some(now);

        self.apply_theme(&ctx);
        self.handle_dropped_files(&ctx);
        self.poll_native_open();
        self.receive_graphics_card();
        self.poll_job_events();
        self.receive_picture();
        self.audit_holds(&ctx);
        self.settle_volume();
        self.settle_picture();
        self.ui_picture_export(&ctx);
        self.poll_color_range(&ctx);
        self.tick_autosave(now);
        self.watch_projects(&ctx);
        self.guard_close(&ctx);

        if !self.picture_work.is_busy()
            && let Some((idx, resolved, req_id)) = self.time.tick_playback(dt)
        {
            self.seek_to_time_frame(idx, resolved, req_id, Duration::ZERO);
        }

        self.handle_keyboard(&ctx);
        self.refresh_texture(&ctx);

        self.update_review_sidebar();
        self.show_single_toolbar(ui);
        self.show_macro_panel(&ctx);
        self.show_notices(ui);
        let time_visible = self.area_state.active == work_areas::WorkArea::Results
            && self.dock_state.iter_all_nodes().any(|(_, node)| {
                node.get_leaf()
                    .and_then(|leaf| leaf.tabs.get(leaf.active.0))
                    .is_some_and(|tab| matches!(tab, DockPane::Viewport | DockPane::Plot))
            });
        self.show_time_and_tasks_bars(ui, time_visible);

        let is_stale = self.is_view_stale();
        let time_display = self.time.display_state();
        let mut actions = PendingUiActions::default();

        {
            let view_texture = self.picture_view.shown().or(self.viewport_raster.shown);
            let mut viewer = DesktopTabViewer {
                catalog: &mut self.catalog,
                multiblock_browser: &mut self.multiblock_browser,
                catalog_filter: &mut self.catalog_filter,
                catalog_sort: &mut self.catalog_sort,
                catalog_visible_rows_rendered: &mut self.catalog_visible_rows_rendered,
                outline: &mut self.outline,
                filter_search: &mut self.filter_search,
                inspector_tab: &mut self.inspector_tab,
                area_state: &mut self.area_state,
                pipeline_status: &mut self.pipeline_status,
                convergence_assistant: &mut self.convergence_assistant,
                material_panel: &mut self.material_panel,
                studio: &mut self.studio,
                verification_panel: &mut self.verification_panel,
                shown_project: self.shown_run.as_ref().map(shown_run::ShownRun::project),
                comparison_panel: &mut self.comparison_panel,
                proposal_review: &mut self.proposal_review,
                product_panel: &mut self.product_panel,
                capability_panel: &mut self.capability_panel,
                source_path: self.source_path.as_ref(),
                source_kind: self.source_kind,
                opened_source: self.opened_source.as_ref(),
                pending_catalog: self.pending_catalog.as_ref(),
                active_dataset: self.active_dataset.as_ref(),
                boundary_flow: self.boundary_flow.as_deref(),
                requested: self.requested.as_deref(),
                time_series: self.time.series(),
                time_display,
                committed_outputs: self.committed_outputs.as_ref(),
                workflow_project: self.workflow_project.as_ref(),
                committed_workflow: self.committed_workflow.as_ref(),
                last_export_artifacts: &self.last_export_artifacts,
                committed_quality: self.committed_quality,
                is_stale,
                showing_last_completed: self.committed_outputs.is_some()
                    && self.status_banner.as_ref().is_some_and(|(message, error)| {
                        *error
                            && message.starts_with(
                                "Isogaze stopped this job because of an internal error:",
                            )
                    }),
                camera: &mut self.camera,
                active_field: &mut self.active_field,
                colormap: &mut self.colormap,
                color_editor: &mut self.color_editor,
                chart_panel: &mut self.chart_panel,
                flow_view: &mut self.flow_view,
                steady_playback: &mut self.steady_playback,
                budgets: self.jobs.budgets_result(),
                viewport_background: &mut self.viewport_background,
                cut_open: &mut self.cut_open,
                render_snapshot: self.render_snapshot.as_ref(),
                open_error: self.open_error.as_ref(),
                can_retry_open: self.retry_source.is_some(),
                texture: view_texture,
                inside: &mut self.inside,
                picture_view: &mut self.picture_view,
                picture_state: self.picture_work.state(),
                dataset_facts: self.active_dataset.as_ref().and_then(|dataset| {
                    self.dataset_facts
                        .as_deref()
                        .filter(|facts| facts.is_about(dataset))
                }),
                last_pick: &mut self.last_pick,
                focus_marker: &mut self.focus_marker,
                key_answers_cache: &mut self.key_answers_cache,
                slice_drag: &mut self.slice_drag,
                wgpu_adapter_summary: &self.wgpu_adapter_summary,
                a11y: &mut self.a11y,
                hooks: self.hooks.as_mut(),
                hook_caps: self.hook_caps,
                actions: &mut actions,
            };

            viewer.ui_right_drawer(ui, &ctx);

            let active_area = viewer.area_state.active;
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(crate::design::Palette::for_ui(ui).panel))
                .show(ui, |ui| match active_area {
                    work_areas::WorkArea::Model => {
                        viewer.ui_model_area(ui, self.active_review_project.as_deref())
                    }
                    work_areas::WorkArea::SetUp => viewer.ui_setup_area(ui, &ctx),
                    work_areas::WorkArea::Review => viewer.ui_review_area(ui, &ctx),
                    work_areas::WorkArea::Results => {
                        let theme = if ui.visuals().dark_mode {
                            crate::design::Theme::Dark
                        } else {
                            crate::design::Theme::Light
                        };
                        let mut dock_style = theme.dock_style(ui.style());
                        let all_leaves_single = self.layout_preset == LayoutPreset::Workstation
                            && self.dock_state.iter_all_nodes().all(|(_, node)| {
                                node.get_leaf().is_none_or(|leaf| leaf.tabs.len() <= 1)
                            });
                        if all_leaves_single {
                            dock_style.tab_bar.height = 0.0;
                            dock_style.tab_bar.hline_color = egui::Color32::TRANSPARENT;
                        }
                        let folded_bay = self.review_sidebar_fraction.is_some();
                        if folded_bay {
                            dock_style.separator.extra = 20.0;
                        }
                        if self.layout_preset == LayoutPreset::Workstation {
                            let avail_w = ui.available_width().max(1.0);
                            let min_frac = (268.0 / avail_w).min(0.45);
                            if let egui_dock::Node::Horizontal(split) =
                                &mut self.dock_state[egui_dock::NodePath::MAIN_ROOT]
                                && split.fraction < min_frac
                            {
                                split.fraction = min_frac;
                            }
                        }
                        let dock_id = egui::Id::unique("egui_dock::DockArea");
                        DockArea::new(&mut self.dock_state)
                            .id(dock_id)
                            .style(dock_style)
                            .show_leaf_close_all_buttons(false)
                            .show_leaf_collapse_buttons(false)
                            .show_close_buttons(false)
                            .show_inside(ui, &mut viewer);
                    }
                });
        }
        if self.area_state.active == work_areas::WorkArea::Results {
            let dock_id = egui::Id::unique("egui_dock::DockArea");
            self.reveal_active_dock_tabs(ui, dock_id, false);
        }

        self.show_modals(&ctx);
        self.show_source_relink(&ctx);
        self.show_unsaved_question(&ctx);

        if actions.open_modal {
            self.open_open_modal(&ctx);
        }
        if actions.retry_open {
            self.retry_failed_open();
        }
        if actions.open_evidence {
            self.area_state.right_drawer_open = true;
            self.area_state.right_drawer_tab = work_areas::ReviewTab::Evidence;
        }

        if let Some(id) = actions.add_filter {
            self.add_default_filter(id);
        }
        if let Some(field) = actions.derivative_field {
            self.run_filter_edit(Some(field));
        } else if let Some(quality) = actions.run_quality {
            self.run_pipeline_with_options(
                quality,
                None,
                Duration::ZERO,
                format!("Run {}", quality.label()),
            );
        }
        if actions.cancel_job {
            self.picture_work.cancel();
            self.jobs.request_cancel();
        }
        if actions.reset_camera {
            self.fit_camera();
        }
        if let Some(world) = actions.focus_world_point {
            self.focus_camera_on_point(world);
        }
        if let Some(pixels) = actions.view_pixels
            && self.viewport_raster.physical_size != pixels
        {
            self.resize_view(pixels);
            ctx.request_repaint();
        }
        if actions.camera_moving {
            self.viewport_raster.last_motion = Some(now);
        }
        if let Some(position) = actions.pick_position {
            self.pick_viewport(&ctx, position);
        }
        match actions.pipeline_action {
            Some(PipelineStatusAction::Refresh(path)) => self.review_project(path),
            Some(PipelineStatusAction::SaveResources(path, request)) => {
                self.save_solve_resources(path, request);
            }
            Some(PipelineStatusAction::OpenConvergenceAssistant) => {
                self.focus_dock_pane(DockPane::ConvergenceAssistant);
            }
            _ => {}
        }
        match actions.convergence_action {
            None | Some(ConvergenceAssistantAction::None) => {}
            Some(ConvergenceAssistantAction::Refresh(path)) => self.review_project(path),
            Some(ConvergenceAssistantAction::LocatePoint { position, label }) => {
                self.locate_world_point(position, label);
            }
            Some(ConvergenceAssistantAction::ApplyMeshRefinement {
                project_path,
                place,
            }) => self.apply_convergence_mesh_refinement(project_path, place),
            Some(ConvergenceAssistantAction::ApproveDynamicStart {
                project_path,
                request,
            }) => self.submit_convergence_dynamic_start(project_path, request),
            Some(ConvergenceAssistantAction::OpenAgentReview) => {
                self.focus_dock_pane(DockPane::AgentReview);
            }
        }
        match actions.verification_action {
            None | Some(VerificationPanelAction::None) => {}
            Some(VerificationPanelAction::Refresh(path)) => self.review_project(path),
            Some(VerificationPanelAction::LocatePoint { position, label }) => {
                self.locate_world_point(position, label);
            }
            Some(VerificationPanelAction::SelectField(assoc, name)) => {
                if self
                    .active_dataset
                    .as_ref()
                    .is_some_and(|ds| ds.field(assoc, &name).is_some())
                {
                    self.active_field = Some((assoc, name));
                    self.area_state.active = work_areas::WorkArea::Results;
                    self.rebuild_render_snapshot();
                }
            }
            Some(VerificationPanelAction::OpenConvergenceAssistant) => {
                self.focus_dock_pane(DockPane::ConvergenceAssistant);
            }
        }
        match actions.comparison_action {
            None | Some(ComparisonPanelAction::None) => {}
            Some(ComparisonPanelAction::Swap) => self.comparison_panel.swap(),
            Some(ComparisonPanelAction::UseCurrentProject(slot)) => {
                match self.active_review_project.clone() {
                    Some(path) => self.load_comparison_iteration(slot, path),
                    None => {
                        self.status_banner =
                            Some(("Open a project before you compare it".into(), true));
                    }
                }
            }
            Some(ComparisonPanelAction::LoadProjectFile(slot, path)) => {
                self.load_comparison_iteration(slot, path);
            }
        }
        match actions.proposal_action {
            None | Some(ProposalReviewAction::None) => {}
            Some(ProposalReviewAction::Refresh(path)) => self.review_project(path),
            Some(ProposalReviewAction::Decide {
                project_path,
                proposal,
                engineer,
                decision,
            }) => self.decide_proposal(project_path, *proposal, engineer, decision),
        }
        if actions.rebuild_snapshot {
            self.rebuild_render_snapshot();
        } else if actions.mark_render_dirty {
            self.render_dirty = true;
        }
        if !actions.hook_actions.is_empty() {
            self.apply_hook_actions(actions.hook_actions);
        }

        if self.jobs.has_active_job()
            || self.picture_work.is_busy()
            || self.time.playing
            || self.native_open_rx.is_some()
        {
            ctx.request_repaint_after(Duration::from_millis(12));
        } else if self.session.file.is_some() {
            ctx.request_repaint_after(Duration::from_secs(1));
        }

        self.advance_smoke(&ctx);
    }
}

fn smoke_cancel_ready(active_state: Option<&JobState>) -> bool {
    matches!(active_state, Some(JobState::Running { .. }))
}

fn smoke_exact_commit_preserved(
    committed: Option<&PublishedSnapshot<WorkflowOutputs>>,
    expected_rev: u64,
) -> bool {
    committed.is_some_and(|s| s.revision == expected_rev && s.output.quality == QualityMode::Exact)
}

/// Extracts a normalized uppercase Windows drive prefix (`"C:"`) or UNC share prefix (`"\\server\share"`)
/// if present, working lexically across platforms so cross-drive selection is unit-testable anywhere.
fn path_volume_prefix(path: &Path) -> Option<String> {
    let raw = path.to_string_lossy();
    let trimmed = raw
        .strip_prefix(r"\\?\UNC\")
        .map(|rest| format!(r"\\{rest}"))
        .or_else(|| raw.strip_prefix(r"\\?\").map(str::to_string))
        .unwrap_or_else(|| raw.into_owned());
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Some(format!("{}:", (bytes[0] as char).to_ascii_uppercase()));
    }
    if let Some(rest) = trimmed.strip_prefix(r"\\") {
        let mut parts = rest.split(['\\', '/']).filter(|s| !s.is_empty());
        if let (Some(server), Some(share)) = (parts.next(), parts.next()) {
            return Some(format!(
                r"\\{}\{}",
                server.to_ascii_lowercase(),
                share.to_ascii_lowercase()
            ));
        }
    }
    None
}

fn paths_share_volume(candidate: &Path, source: &Path) -> bool {
    match (path_volume_prefix(candidate), path_volume_prefix(source)) {
        (Some(a), Some(b)) => a == b,
        (None, None) => true,
        _ => false,
    }
}

/// Returns ordered unique scratch directory candidates on the same volume as `source_path`.
///
/// Prefers the executable/package root (e.g., unpacked preview directory or `target/debug`) and
/// the directory adjacent to `source_path` before falling back to `temp_dir` when on the same
/// volume, avoiding Windows cross-drive failures in `portable_relative_source_path`.
fn smoke_scratch_candidates(
    source_path: Option<&Path>,
    exe_path: Option<&Path>,
    temp_dir: &Path,
    unique_name: &str,
) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(exe_dir) = exe_path.and_then(Path::parent) {
        let pkg_root = if exe_dir
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("bin"))
        {
            exe_dir.parent().unwrap_or(exe_dir)
        } else {
            exe_dir
        };
        if source_path.is_none_or(|src| paths_share_volume(pkg_root, src)) {
            roots.push(pkg_root.to_path_buf());
        }
    }
    if let Some(src_dir) = source_path.and_then(Path::parent)
        && !src_dir.as_os_str().is_empty()
        && !roots.iter().any(|r| r == src_dir)
    {
        roots.push(src_dir.to_path_buf());
    }
    if source_path.is_none_or(|src| paths_share_volume(temp_dir, src))
        && !roots.iter().any(|r| r == temp_dir)
    {
        roots.push(temp_dir.to_path_buf());
    }
    roots.into_iter().map(|r| r.join(unique_name)).collect()
}

fn create_smoke_scratch_dir(source_path: Option<&Path>) -> Result<PathBuf, String> {
    let unique_name = format!(".isogaze-phase03-desktop-smoke-{}", std::process::id());
    let exe_path = std::env::current_exe().ok();
    let temp_dir = std::env::temp_dir();
    let candidates =
        smoke_scratch_candidates(source_path, exe_path.as_deref(), &temp_dir, &unique_name);

    let mut last_err = String::from("no same-volume scratch candidate available");
    for candidate in candidates {
        let _ = std::fs::remove_dir_all(&candidate);
        if let Err(err) = std::fs::create_dir_all(&candidate) {
            last_err = format!("{}: {err}", candidate.display());
            continue;
        }
        if let Some(src) = source_path {
            let probe_project = candidate.join("channel-smoke.isogaze.json");
            if let Err(err) =
                isogaze_core::project::portable_relative_source_path(&probe_project, src)
            {
                let _ = std::fs::remove_dir_all(&candidate);
                last_err = format!("{}: {err}", candidate.display());
                continue;
            }
        }
        return Ok(candidate);
    }
    Err(last_err)
}

fn file_label(path: &Path) -> String {
    path.file_name()
        .and_then(|s| s.to_str())
        .map(str::to_string)
        .unwrap_or_else(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::JobStage;
    use crate::project_review::{LoadedProposals, read_inputs};

    fn run_headless_pass(ctx: &egui::Context, f: impl FnMut(&mut egui::Ui)) -> egui::FullOutput {
        let mut output = ctx.run_ui(egui::RawInput::default(), f);
        output.textures_delta.clear();
        output
    }

    #[test]
    fn keyboard_shortcuts_stay_active_on_focused_button_and_yield_to_text_edit() {
        let ctx = egui::Context::default();
        let mut text = String::from("0.75");
        let mut button_id = None;
        let mut edit_id = None;

        // Pass 1: create widgets so egui registers their state.
        run_headless_pass(&ctx, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                button_id = Some(ui.button("Add Filter").id);
                edit_id = Some(ui.text_edit_singleline(&mut text).id);
            });
        });

        // Focus the button and verify single-letter + arrow shortcuts remain enabled while Space yields.
        ctx.memory_mut(|m| m.request_focus(button_id.unwrap()));
        run_headless_pass(&ctx, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = ui.button("Add Filter");
                let _ = ui.text_edit_singleline(&mut text);
            });
        });
        assert!(ctx.egui_wants_keyboard_input());
        assert!(!ctx.text_edit_focused());
        assert_eq!(
            keyboard_shortcut_policy(
                ctx.text_edit_focused(),
                ctx.egui_wants_keyboard_input(),
                ctx.any_popup_open(),
                false,
            ),
            (true, true, false)
        );

        // Focus the text edit and verify it owns all typing (shortcuts, arrows, and Space disabled).
        ctx.memory_mut(|m| m.request_focus(edit_id.unwrap()));
        run_headless_pass(&ctx, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = ui.button("Add Filter");
                let _ = ui.text_edit_singleline(&mut text);
            });
        });
        assert!(ctx.text_edit_focused());
        assert_eq!(
            keyboard_shortcut_policy(
                ctx.text_edit_focused(),
                ctx.egui_wants_keyboard_input(),
                ctx.any_popup_open(),
                false,
            ),
            (false, false, false)
        );

        // Open popups suppress arrows/Space while modals suppress all shortcuts.
        assert_eq!(
            keyboard_shortcut_policy(false, false, true, false),
            (true, false, false)
        );
        assert_eq!(
            keyboard_shortcut_policy(false, false, false, true),
            (false, false, false)
        );
    }

    #[test]
    fn time_entry_and_viewport_combos_expose_explicit_accesskit_labels() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut time_str = String::from("0.000");
        let mut time_id = None;
        let mut field_id = None;
        let mut vec_id = None;
        let mut cm_id = None;
        let mut rep_id = None;

        let output = run_headless_pass(&ctx, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let lbl = ui.label("t=");
                let t_resp = ui
                    .add(egui::TextEdit::singleline(&mut time_str).desired_width(64.0))
                    .labelled_by(lbl.id);
                label_accesskit_node(ui.ctx(), t_resp.id, "Physical time");
                time_id = Some(t_resp.id);

                let f_resp = egui::ComboBox::from_id_salt("viewport_field_combo")
                    .selected_text("p (Point)")
                    .show_ui(ui, |_| {})
                    .response;
                label_accesskit_node(ui.ctx(), f_resp.id, "Color field");
                field_id = Some(f_resp.id);

                let v_resp = egui::ComboBox::from_id_salt("vector_display_combo")
                    .selected_text("Magnitude |v|")
                    .show_ui(ui, |_| {})
                    .response;
                label_accesskit_node(ui.ctx(), v_resp.id, "Vector component");
                vec_id = Some(v_resp.id);

                let c_resp = egui::ComboBox::from_id_salt("colormap_combo")
                    .selected_text("Viridis (Perceptual)")
                    .show_ui(ui, |_| {})
                    .response;
                label_accesskit_node(ui.ctx(), c_resp.id, "Color map");
                cm_id = Some(c_resp.id);

                let r_resp = egui::ComboBox::from_id_salt("rep_combo")
                    .selected_text("Surface + Edges")
                    .show_ui(ui, |_| {})
                    .response;
                label_accesskit_node(ui.ctx(), r_resp.id, "Representation");
                rep_id = Some(r_resp.id);
            });
        });

        let update = output
            .platform_output
            .accesskit_update
            .expect("AccessKit tree update emitted");
        for (id, expected) in [
            (time_id.unwrap(), "Physical time"),
            (field_id.unwrap(), "Color field"),
            (vec_id.unwrap(), "Vector component"),
            (cm_id.unwrap(), "Color map"),
            (rep_id.unwrap(), "Representation"),
        ] {
            let ak_id = id.accesskit_id();
            let node = update
                .nodes
                .iter()
                .find_map(|(nid, node)| (*nid == ak_id).then_some(node))
                .expect("AccessKit node present in TreeUpdate");
            assert_eq!(node.label(), Some(expected));
        }
    }

    #[test]
    fn smoke_cancel_readiness_requires_running_state_and_exact_preservation() {
        assert!(!smoke_cancel_ready(None));
        assert!(!smoke_cancel_ready(Some(&JobState::Queued)));
        assert!(smoke_cancel_ready(Some(&JobState::Running {
            stage: JobStage::Computing,
        })));
        assert!(!smoke_cancel_ready(Some(&JobState::CancelRequested {
            stage: JobStage::Computing,
        })));
        assert!(!smoke_exact_commit_preserved(None, 1));
    }

    #[test]
    fn smoke_scratch_prefers_same_volume_over_cross_drive_temp_and_cleans_exact_dir() {
        assert_eq!(
            path_volume_prefix(Path::new(r"D:\preview\channel.pvd")).as_deref(),
            Some("D:")
        );
        assert_eq!(
            path_volume_prefix(Path::new(r"\\?\c:\Temp")).as_deref(),
            Some("C:")
        );
        assert_eq!(
            path_volume_prefix(Path::new(r"\\fileserver\cfd\cases")).as_deref(),
            Some(r"\\fileserver\cfd")
        );

        let source = Path::new("D:/preview/fixtures/phase-03/openfoam-channel/channel.pvd");
        let exe = Path::new("D:/preview/bin/isogaze-desktop.exe");
        let temp = Path::new("C:/Users/runneradmin/AppData/Local/Temp");
        let candidates = smoke_scratch_candidates(
            Some(source),
            Some(exe),
            temp,
            ".isogaze-phase03-desktop-smoke-42",
        );
        assert_eq!(candidates.len(), 2);
        assert_eq!(
            candidates[0],
            PathBuf::from("D:/preview").join(".isogaze-phase03-desktop-smoke-42")
        );
        assert_eq!(
            candidates[1],
            PathBuf::from("D:/preview/fixtures/phase-03/openfoam-channel")
                .join(".isogaze-phase03-desktop-smoke-42")
        );
        assert!(
            !candidates
                .iter()
                .any(|p| p.to_string_lossy().starts_with("C:"))
        );

        // Real filesystem test against the repo's Phase 03 fixture.
        let pvd = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/phase-03/openfoam-channel/channel.pvd");
        let scratch = create_smoke_scratch_dir(Some(&pvd)).unwrap();
        assert!(scratch.is_dir());
        assert!(
            isogaze_core::project::portable_relative_source_path(
                scratch.join("channel-smoke.isogaze.json"),
                &pvd,
            )
            .is_ok()
        );
        std::fs::remove_dir_all(&scratch).unwrap();
        assert!(!scratch.exists());
    }

    #[test]
    fn toolbar_export_routes_through_async_job_manager_and_enforces_exact_only() {
        let pvd = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/phase-03/openfoam-channel/channel.pvd");
        let source = Arc::new(isogaze_core::workflow::open_source(&pvd).unwrap());
        let scratch = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .join(format!(
                "isogaze-desktop-export-route-test-{}",
                std::process::id()
            ));
        let _ = std::fs::remove_dir_all(&scratch);
        std::fs::create_dir_all(&scratch).unwrap();

        let proj_path = scratch.join("route.isogaze.json");
        let project = crate::workflow_bridge::default_preview_project(&source, &proj_path).unwrap();
        let exact_out = isogaze_core::workflow::execute_workflow(
            &project,
            &source,
            1,
            &CancellationToken::default(),
        )
        .unwrap();

        let mut hooks = crate::CoreWorkflowHooks::default();
        hooks.export_dir = scratch.join("exports").display().to_string();
        hooks.export_prefix = "toolbar".to_string();
        hooks.project_path = proj_path.display().to_string();

        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(hooks),
            false,
            "test".to_string(),
            false,
        );
        app.opened_source = Some(Arc::clone(&source));
        app.source_path = Some(pvd.clone());
        app.workflow_project = Some(project.clone());

        // Preview committed output must be refused before queuing an exact export job.
        let mut preview_out = exact_out.clone();
        preview_out.quality = QualityMode::Preview;
        app.committed_workflow = Some(PublishedSnapshot {
            revision: 1,
            graph_signature: 1,
            output: Arc::new(preview_out),
        });
        app.trigger_exact_export();
        assert!(!app.jobs.has_active_job());
        assert!(
            app.status_banner
                .as_ref()
                .is_some_and(|(m, is_err)| *is_err && m.contains("Preview outputs"))
        );

        // Exact committed output queues async JobManager export and populates last_export_artifacts.
        app.committed_workflow = Some(PublishedSnapshot {
            revision: 2,
            graph_signature: 2,
            output: Arc::new(exact_out),
        });
        app.trigger_exact_export();
        assert!(app.jobs.has_active_job());
        let deadline = Instant::now() + Duration::from_secs(10);
        while app.jobs.has_active_job() && Instant::now() < deadline {
            app.poll_job_events();
            std::thread::sleep(Duration::from_millis(10));
        }
        app.poll_job_events();
        assert!(!app.jobs.has_active_job());
        assert_eq!(app.last_export_artifacts.len(), 4);
        assert!(app.last_export_artifacts.iter().all(|a| a.path.is_file()));

        let _ = std::fs::remove_dir_all(&scratch);
    }

    #[test]
    fn open_modal_and_command_palette_initial_focus_return_focus_and_no_deadlock() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "test".to_string(),
            false,
        );

        let mut origin_btn_id = None;
        run_headless_pass(&ctx, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                origin_btn_id = Some(ui.button("Origin Button").id);
            });
        });
        let origin_id = origin_btn_id.unwrap();
        ctx.memory_mut(|m| m.request_focus(origin_id));
        run_headless_pass(&ctx, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = ui.button("Origin Button");
            });
        });
        assert_eq!(ctx.memory(|m| m.focused()), Some(origin_id));

        // 1) Cmd+K must NOT deadlock egui Context RwLock, must open palette, focus search input, and restore focus on Escape.
        let mut cmd_k = egui::RawInput::default();
        cmd_k
            .events
            .push(egui::Event::ModifiersChanged(egui::Modifiers::COMMAND));
        cmd_k.events.push(egui::Event::Key {
            key: egui::Key::K,
            physical_key: Some(egui::Key::K),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        });
        cmd_k.events.push(egui::Event::Key {
            key: egui::Key::K,
            physical_key: Some(egui::Key::K),
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        });
        cmd_k
            .events
            .push(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        let mut out = ctx.run_ui(cmd_k, |ui| {
            let c = ui.ctx().clone();
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = ui.button("Origin Button");
            });
            app.handle_keyboard(&c);
            app.show_modals(&c);
        });
        out.textures_delta.clear();
        assert!(app.palette_open);
        assert_eq!(app.return_focus_id, Some(origin_id));
        assert_ne!(ctx.memory(|m| m.focused()), Some(origin_id));

        let mut esc = egui::RawInput::default();
        esc.events
            .push(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        esc.events.push(egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: Some(egui::Key::Escape),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mut out = ctx.run_ui(esc.clone(), |ui| {
            let c = ui.ctx().clone();
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = ui.button("Origin Button");
            });
            app.handle_keyboard(&c);
            app.show_modals(&c);
        });
        out.textures_delta.clear();
        assert!(!app.palette_open);
        assert_eq!(ctx.memory(|m| m.focused()), Some(origin_id));

        // 2) Cmd+O must open Open Dataset modal, initially focus Dataset file path, and restore focus on Escape.
        let mut cmd_o = egui::RawInput::default();
        cmd_o
            .events
            .push(egui::Event::ModifiersChanged(egui::Modifiers::COMMAND));
        cmd_o.events.push(egui::Event::Key {
            key: egui::Key::O,
            physical_key: Some(egui::Key::O),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        });
        let mut out = ctx.run_ui(cmd_o, |ui| {
            let c = ui.ctx().clone();
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = ui.button("Origin Button");
            });
            app.handle_keyboard(&c);
            app.show_modals(&c);
        });
        out.textures_delta.clear();
        assert!(app.open_modal_open);
        assert_eq!(app.return_focus_id, Some(origin_id));
        let path_focus_id = ctx.memory(|m| m.focused()).expect("path field focused");
        assert_ne!(path_focus_id, origin_id);
        // Second frame renders the newly-sized egui::Window so AccessKit emits its full node tree.
        let out2 = run_headless_pass(&ctx, |ui| {
            let c = ui.ctx().clone();
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = ui.button("Origin Button");
            });
            app.show_modals(&c);
        });
        assert_eq!(ctx.memory(|m| m.focused()), Some(path_focus_id));
        let update = out2
            .platform_output
            .accesskit_update
            .expect("accesskit update emitted");
        let focused_ak = update
            .nodes
            .iter()
            .find_map(|(id, node)| (*id == path_focus_id.accesskit_id()).then_some(node))
            .expect("focused path field node present");
        assert_eq!(focused_ak.label(), Some("Dataset file path"));

        let mut out = ctx.run_ui(esc.clone(), |ui| {
            let c = ui.ctx().clone();
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = ui.button("Origin Button");
            });
            app.handle_keyboard(&c);
            app.show_modals(&c);
        });
        out.textures_delta.clear();
        assert!(!app.open_modal_open);
        assert_eq!(ctx.memory(|m| m.focused()), Some(origin_id));

        // 3) Opening the Open modal from inside Command Palette must preserve the originating toolbar
        // focus (not overwrite it with the hidden palette search input) and restore it on Escape.
        let mut cmd_k_again = egui::RawInput::default();
        cmd_k_again
            .events
            .push(egui::Event::ModifiersChanged(egui::Modifiers::COMMAND));
        cmd_k_again.events.push(egui::Event::Key {
            key: egui::Key::K,
            physical_key: Some(egui::Key::K),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        });
        let mut out = ctx.run_ui(cmd_k_again, |ui| {
            let c = ui.ctx().clone();
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = ui.button("Origin Button");
            });
            app.handle_keyboard(&c);
            app.show_modals(&c);
        });
        out.textures_delta.clear();
        assert!(app.palette_open);
        let palette_input_id = ctx.memory(|m| m.focused()).expect("palette search focused");
        assert_ne!(palette_input_id, origin_id);

        // Press Enter in Command Palette (first entry is OpenDialog) to transition Palette -> Open modal.
        let mut enter = egui::RawInput::default();
        enter
            .events
            .push(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        enter.events.push(egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mut out = ctx.run_ui(enter, |ui| {
            let c = ui.ctx().clone();
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = ui.button("Origin Button");
            });
            app.handle_keyboard(&c);
            app.show_modals(&c);
        });
        out.textures_delta.clear();
        assert!(!app.palette_open);
        assert!(app.open_modal_open);
        assert_eq!(app.return_focus_id, Some(origin_id));

        let mut out = ctx.run_ui(esc, |ui| {
            let c = ui.ctx().clone();
            egui::CentralPanel::default().show(ui, |ui| {
                let _ = ui.button("Origin Button");
            });
            app.handle_keyboard(&c);
            app.show_modals(&c);
        });
        out.textures_delta.clear();
        assert!(!app.open_modal_open);
        assert_eq!(ctx.memory(|m| m.focused()), Some(origin_id));
    }

    pub(super) fn wait_desktop_idle(app: &mut DesktopApp, timeout_secs: u64) {
        let deadline = Instant::now() + Duration::from_secs(timeout_secs);
        loop {
            app.poll_job_events();
            app.receive_picture();
            if !(app.jobs.has_active_job()
                || app.multiblock_browser.is_busy()
                || app.picture_work.is_busy())
            {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "desktop jobs did not settle within {timeout_secs}s"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn desktop_normal_open_supports_vtm_and_preserves_prior_on_unsupported() {
        let dir = std::env::temp_dir().join(format!(
            "isogaze-desktop-vtm-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        std::fs::copy(
            root.join("fixtures/phase-02/f-cube.vtu"),
            dir.join("cube.vtu"),
        )
        .unwrap();
        std::fs::copy(
            root.join("fixtures/phase-02/f-mesh.vtu"),
            dir.join("mesh.vtu"),
        )
        .unwrap();
        let vtm = dir.join("scene.vtm");
        std::fs::write(
            &vtm,
            r#"<VTKFile type="vtkMultiBlockDataSet"><vtkMultiBlockDataSet><Block index="0"><DataSet index="0" name="cube" file="cube.vtu"/><DataSet index="1" name="mesh" file="mesh.vtu"/></Block></vtkMultiBlockDataSet></VTKFile>"#,
        )
        .unwrap();

        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".to_string(),
            false,
        );
        app.open_path(vtm.clone(), Duration::ZERO);
        wait_desktop_idle(&mut app, 10);

        assert_eq!(app.source_kind, Some(SourceKind::VtmMultiblock));
        assert_eq!(app.active_dataset.as_ref().unwrap().cells.types.len(), 1);
        assert!(app.render_snapshot.is_some());
        assert_eq!(app.multiblock_browser.leaf_count(), 2);
        assert_eq!(app.save_target(), Some(vtm.with_extension("isogaze.json")));

        app.multiblock_browser.select(vec![0, 1]);
        wait_desktop_idle(&mut app, 10);
        let second_cells = app.active_dataset.as_ref().unwrap().cells.types.len();
        assert!(
            second_cells > 1,
            "expected multi-cell f-mesh leaf, got {second_cells}"
        );
        app.add_default_filter("clip");
        let saved_filters = app.outline.saved_filters();
        let project = vtm.with_extension("isogaze.json");
        app.trigger_save_project();
        wait_desktop_idle(&mut app, 10);
        assert!(project.exists(), "{:?}", app.status_banner);
        app.request_open(project);
        wait_desktop_idle(&mut app, 10);
        assert_eq!(
            app.active_dataset.as_ref().unwrap().cells.types.len(),
            second_cells
        );
        assert_eq!(app.outline.saved_filters(), saved_filters);
        let committed_rev = app.committed_outputs.as_ref().unwrap().revision;

        app.open_path(dir.join("unsupported.unknown"), Duration::ZERO);
        assert!(
            app.status_banner
                .as_ref()
                .is_some_and(|(_, is_err)| *is_err)
        );
        assert_eq!(
            app.committed_outputs.as_ref().unwrap().revision,
            committed_rev
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn retry_reopens_the_refused_source_in_the_same_window() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("retry.vtu");
        let fixture =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
        std::fs::copy(&fixture, &source).unwrap();
        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".to_string(),
            false,
        );
        let budgets = |memory| {
            Arc::new(isogaze_core::admission::ProductBudgets::with_limits(
                isogaze_core::resources::Resources {
                    memory,
                    disk: 1 << 30,
                    shared: 1 << 30,
                },
            ))
        };
        app.jobs = JobManager::with_budgets(16, Ok(budgets(16))).unwrap();
        app.open_path(source.clone(), Duration::ZERO);
        wait_desktop_idle(&mut app, 10);
        assert!(app.status_banner.as_ref().unwrap().0.contains("needs"));
        assert!(app.retry_source.is_some());
        assert!(app.active_dataset.is_none());

        app.jobs = JobManager::with_budgets(16, Ok(budgets(1 << 30))).unwrap();
        app.retry_failed_open();
        wait_desktop_idle(&mut app, 10);
        assert!(app.retry_source.is_none());
        assert_eq!(app.source_path.as_ref(), Some(&source));
        assert_eq!(app.active_dataset.as_ref().unwrap().cells.types.len(), 1);
    }

    #[test]
    fn desktop_vtm_browser_follows_admitted_source_and_releases_leaf_leases() {
        let dir = std::env::temp_dir().join(format!(
            "isogaze-desktop-vtm-life-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        std::fs::copy(
            root.join("fixtures/phase-02/f-cube.vtu"),
            dir.join("cube.vtu"),
        )
        .unwrap();
        std::fs::copy(
            root.join("fixtures/phase-02/f-mesh.vtu"),
            dir.join("mesh.vtu"),
        )
        .unwrap();
        let vtm = dir.join("scene.vtm");
        std::fs::write(
            &vtm,
            r#"<VTKFile type="vtkMultiBlockDataSet"><vtkMultiBlockDataSet><Block index="0"><DataSet index="0" name="cube" file="cube.vtu"/><DataSet index="1" name="mesh" file="mesh.vtu"/></Block></vtkMultiBlockDataSet></VTKFile>"#,
        )
        .unwrap();
        let budgets = Arc::new(isogaze_core::admission::ProductBudgets::with_limits(
            isogaze_core::resources::Resources {
                memory: 2 << 30,
                disk: 1 << 30,
                shared: 1 << 30,
            },
        ));
        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".to_string(),
            false,
        );
        app.jobs = JobManager::with_budgets(16, Ok(Arc::clone(&budgets))).unwrap();
        app.multiblock_browser.set_budgets(Ok(Arc::clone(&budgets)));

        app.open_path(vtm.clone(), Duration::ZERO);
        wait_desktop_idle(&mut app, 10);
        assert_eq!(app.multiblock_browser.leaf_count(), 2);

        app.open_path(dir.join("missing.vtm"), Duration::ZERO);
        wait_desktop_idle(&mut app, 10);
        assert_eq!(app.source_path.as_deref(), Some(vtm.as_path()));
        assert_eq!(app.multiblock_browser.catalog_path(), Some(vtm.as_path()));
        assert_eq!(app.multiblock_browser.leaf_count(), 2);

        app.multiblock_browser.select(vec![0, 1]);
        app.open_path(dir.join("cube.vtu"), Duration::ZERO);
        wait_desktop_idle(&mut app, 10);
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            app.poll_job_events();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(app.source_kind, Some(SourceKind::VtuAscii));
        assert_eq!(app.active_dataset.as_ref().unwrap().cells.types.len(), 1);
        assert_eq!(app.multiblock_browser.leaf_count(), 0);
        assert!(app.multiblock_browser.snapshot().is_none());
        let held_by_source = app.active_admission.as_ref().unwrap().holds();
        assert_eq!(budgets.held(), held_by_source);

        app.open_path(vtm.clone(), Duration::ZERO);
        wait_desktop_idle(&mut app, 10);
        app.multiblock_browser.select(vec![0, 1]);
        wait_desktop_idle(&mut app, 10);
        assert!(app.active_dataset.as_ref().unwrap().cells.types.len() > 1);
        let leaf_reserved = app.active_admission.as_ref().unwrap().holds();
        assert_eq!(budgets.held(), leaf_reserved);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_solver_result_opens_in_the_viewer_and_a_slice_opens_the_model() {
        let folder =
            std::env::temp_dir().join(format!("isogaze-solver-result-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("result.json");
        let case = include_str!("../../../fixtures/phase06/pipe.json");
        std::fs::write(
            &path,
            format!(
                r#"{{"schema_version": 1, "provenance": {{"solver": "open_foam", "case": {case}}},
                "dataset": {{"schema_version": 1, "source_generation": 9940885449638813150,
                "points": [[0,0,0],[4,0,0],[4,2,0],[0,2,0],[0,0,1],[4,0,1],[4,2,1],[0,2,1]],
                "cells": {{"types": [13, 13], "offsets": [6, 12],
                "connectivity": [0,1,2,4,5,6,0,2,3,4,6,7]}},
                "fields": [
                {{"name": "p", "association": "cell", "components": 1, "values": [1, 2]}},
                {{"name": "U", "association": "cell", "components": 3, "values": [1,0,0,2,0,0]}}
                ]}}}}"#
            ),
        )
        .unwrap();
        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".to_string(),
            false,
        );
        let cube =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
        app.open_path(cube, Duration::ZERO);
        wait_desktop_idle(&mut app, 15);
        app.open_path(path.clone(), Duration::ZERO);
        wait_desktop_idle(&mut app, 15);
        assert_eq!(
            app.source_path.as_ref(),
            Some(&path),
            "{:?}",
            app.status_banner
        );
        assert_eq!(app.source_kind, Some(SourceKind::SolverResult));
        assert_eq!(
            app.active_field,
            Some((Association::Point, "speed_m_s".to_string()))
        );
        let snapshot = app.render_snapshot.clone().unwrap();
        for size in [app.viewport_raster.physical_size, [1900, 500], [500, 1200]] {
            app.resize_view(size);
            assert!(app.camera.shows_model(&snapshot, size), "{size:?}");
        }
        app.camera.zoom(0.5, snapshot.radius);
        let zoomed = app.camera;
        app.resize_view([700, 700]);
        assert_eq!(app.camera, zoomed);

        app.add_default_filter("slice");
        app.run_pipeline_with_options(
            RenderQuality::Exact,
            None,
            Duration::ZERO,
            "Slice".to_string(),
        );
        wait_desktop_idle(&mut app, 15);
        let slice = app
            .committed_outputs
            .as_ref()
            .unwrap()
            .output
            .values()
            .find_map(|output| match output {
                ExecutionOutput::Slice(slice) => Some(slice.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no slice: {:?}", app.status_banner));
        assert_eq!(slice.unit_normal, [0.0, 0.0, 1.0]);
        assert!((slice.area - 8.0).abs() < 1e-9);
        let opened = app.render_snapshot.clone().unwrap();
        assert_ne!(opened.triangles.len(), snapshot.triangles.len());

        app.cut_open = false;
        app.rebuild_render_snapshot();
        app.wait_for_the_picture();
        let whole = app.render_snapshot.clone().unwrap();
        assert_eq!(whole.triangles.len(), snapshot.triangles.len());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn desktop_normal_open_supports_openfoam_vtkhdf_and_exodus_via_adapter() {
        if std::env::var_os("ISOGAZE_VTK_PYTHON").is_none() {
            isogaze_test_support::skip("the desktop VTK adapter test: set ISOGAZE_VTK_PYTHON");
            return;
        }
        let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-04");
        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".to_string(),
            false,
        );
        let budgets = Arc::new(isogaze_core::admission::ProductBudgets::with_limits(
            isogaze_core::resources::Resources {
                memory: 2 << 30,
                disk: 4 << 30,
                shared: 1 << 30,
            },
        ));
        app.jobs = JobManager::with_budgets(16, Ok(Arc::clone(&budgets))).unwrap();
        app.multiblock_browser.set_budgets(Ok(budgets));

        for (rel, expected_kind, expected_cells) in [
            ("openfoam-cube/case.foam", SourceKind::OpenFoam, 1),
            ("openfoam-binary/case.foam", SourceKind::OpenFoam, 1),
            ("openfoam-decomposed/case.foam", SourceKind::OpenFoam, 2),
            ("cube.vtkhdf", SourceKind::VtkHdf, 1),
            ("cube-time.e", SourceKind::Exodus, 1),
        ] {
            let path = fixtures.join(rel);
            app.open_path(path.clone(), Duration::ZERO);
            wait_desktop_idle(&mut app, 15);
            assert_eq!(
                app.source_path.as_deref(),
                Some(path.as_path()),
                "source did not open for {rel}; status={:?}",
                app.status_banner
            );
            assert_eq!(
                app.source_kind,
                Some(expected_kind),
                "unexpected source_kind for {rel}; status={:?}",
                app.status_banner
            );
            let ds = app.active_dataset.as_ref().unwrap_or_else(|| {
                panic!(
                    "no dataset loaded for {rel}; status={:?}",
                    app.status_banner
                )
            });
            assert_eq!(
                ds.cells.types.len(),
                expected_cells,
                "cell count mismatch for {rel}"
            );
            assert!(
                app.active_admission
                    .as_ref()
                    .is_some_and(|admission| admission.reserved.memory > 0),
                "missing adapter host-memory admission for {rel}"
            );
            assert!(
                app.render_snapshot.is_some(),
                "missing render snapshot for {rel}"
            );
        }
    }

    #[test]
    fn phase08_review_panels_expose_accesskit_names_and_keyboard_route() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".to_string(),
            false,
        );

        app.execute_palette_command(PaletteCommand::FocusPipelineStatus, &ctx);
        app.pipeline_status
            .apply_inspection(PathBuf::from("project.json"), Err("No project".into()));
        app.verification_panel.apply_report(
            PathBuf::from("project.json"),
            Err("No report".to_string()),
            isogaze_pipeline::ResultCurrency::NoPipeline,
        );
        app.proposal_review.apply_loaded(LoadedProposals {
            path: PathBuf::from("project.json"),
            ..Default::default()
        });

        let mut labels: Vec<String> = Vec::new();
        for pane in [
            DockPane::PipelineStatus,
            DockPane::VerificationReport,
            DockPane::IterationComparison,
            DockPane::AgentReview,
        ] {
            app.focus_dock_pane(pane);
            let output = run_headless_pass(&ctx, |ui| {
                let c = ui.ctx().clone();
                match pane {
                    DockPane::PipelineStatus => {
                        let _ = app.pipeline_status.ui(ui, &c);
                    }
                    DockPane::VerificationReport => {
                        let _ = app.verification_panel.ui(ui, &c);
                    }
                    DockPane::IterationComparison => {
                        let _ = app.comparison_panel.ui(ui, &c);
                    }
                    DockPane::AgentReview => {
                        let _ = app.proposal_review.ui(ui, &c);
                    }
                    _ => {}
                }
            });
            if let Some(update) = output.platform_output.accesskit_update {
                for (_, node) in update.nodes {
                    if let Some(lbl) = node.label() {
                        labels.push(lbl.to_string());
                    }
                }
            }
        }

        assert!(
            labels.iter().any(|l| l == "Refresh pipeline status"),
            "missing pipeline refresh AccessKit label in {labels:?}"
        );
        assert!(
            labels.iter().any(|l| l == "Reload verification report"),
            "missing verification reload AccessKit label in {labels:?}"
        );
        assert!(
            labels
                .iter()
                .any(|l| l == "Swap baseline and candidate iterations"),
            "missing comparison swap AccessKit label in {labels:?}"
        );
        assert!(
            labels.iter().any(|l| l == "Iteration A project path"),
            "missing comparison A input AccessKit label in {labels:?}"
        );
        assert!(
            labels.iter().any(|l| l == "Iteration B project path"),
            "missing comparison B input AccessKit label in {labels:?}"
        );
        assert!(
            labels
                .iter()
                .any(|l| l == "Refresh proposals and agent journal"),
            "missing agent review refresh AccessKit label in {labels:?}"
        );
    }

    #[test]
    fn phase08_pipeline_project_inspection_runs_off_ui_thread_and_flags_unfinished() {
        let dir = std::env::temp_dir().join(format!(
            "isogaze-desktop-phase08-inspect-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let proj_path = dir.join("beam.isogaze.json");
        let cube = dir.join("f-cube.vtu");
        std::fs::copy(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu"),
            &cube,
        )
        .unwrap();
        let project = isogaze_core::workflow::default_project_for_source(
            &isogaze_core::workflow::open_source(&cube).unwrap(),
            &proj_path,
        )
        .unwrap();
        project.save_atomic(&proj_path).unwrap();

        isogaze_verify::VerificationReport::mark_unfinished_run(project, &proj_path).unwrap();

        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".to_string(),
            false,
        );
        app.open_path(proj_path.clone(), Duration::ZERO);
        wait_desktop_idle(&mut app, 15);

        let shown = app.verification_panel.shown.as_ref().unwrap();
        assert!(!shown.currency.is_current());
        let error = shown.report.as_ref().unwrap_err();
        assert!(error.contains("did not finish"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn phase08_proposal_review_loads_approves_and_handles_stale_off_ui_thread() {
        let dir = std::env::temp_dir().join(format!(
            "isogaze-desktop-phase08-proposals-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let phase07 = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/phase07/mesh")
            .canonicalize()
            .unwrap();
        let cube = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/phase-02/f-cube.vtu")
            .canonicalize()
            .unwrap();
        std::fs::copy(&cube, dir.join("cube.vtu")).unwrap();
        std::fs::copy(phase07.join("cantilever.step"), dir.join("cantilever.step")).unwrap();
        std::fs::copy(phase07.join("cantilever.json"), dir.join("mesh.json")).unwrap();
        std::fs::write(
            dir.join("case.json"),
            isogaze_pipeline::Template::LinearCantilever.document(),
        )
        .unwrap();

        let proj_path = dir.join("project.json");
        let mut project = isogaze_core::workflow::default_project_for_source(
            &isogaze_core::workflow::open_source(dir.join("cube.vtu")).unwrap(),
            &proj_path,
        )
        .unwrap();
        project
            .extensions
            .insert(
                "pipeline",
                &serde_json::to_string(&serde_json::json!({
                    "version": 1,
                    "mesh": "mesh.json",
                    "case": "case.json",
                    "wall_time_s": 120
                }))
                .unwrap(),
            )
            .unwrap();
        project.save_atomic(&proj_path).unwrap();

        let store = isogaze_pipeline::ProposalStore::new(&proj_path).unwrap();
        let draft = isogaze_pipeline::ProposalDraft {
            changes: vec![isogaze_pipeline::ChangeRequest {
                document: isogaze_pipeline::DesignDocument::Mesh,
                parameter: "/maximum_size_m".into(),
                old: isogaze_pipeline::ParameterValue::Number(
                    serde_json::Number::from_f64(0.02).unwrap(),
                ),
                new: isogaze_pipeline::ParameterValue::Number(
                    serde_json::Number::from_f64(0.015).unwrap(),
                ),
            }],
            rationale: "Refine cantilever mesh\nfor accuracy".into(),
        };
        let p1 = store
            .submit(draft, isogaze_pipeline::Submitter::new("claude-test", 1))
            .unwrap();

        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".to_string(),
            false,
        );
        app.open_path(proj_path.clone(), Duration::ZERO);
        wait_desktop_idle(&mut app, 15);

        assert_eq!(app.proposal_review.proposals.len(), 1);
        assert_eq!(app.proposal_review.proposals[0].proposal.id, p1.id);
        assert!(!app.proposal_review.proposals[0].staleness.is_stale());

        app.decide_proposal(
            app.proposal_review.project_path.clone().unwrap(),
            p1,
            "ada".into(),
            EngineerDecision::Approve {
                reason: Some("Looks good".into()),
            },
        );
        assert!(app.proposal_review.decision_in_flight);
        wait_desktop_idle(&mut app, 15);
        assert!(
            matches!(
                app.proposal_review.proposals[0].proposal.status,
                isogaze_pipeline::ProposalState::Applied { .. }
            ),
            "expected Applied state after approval"
        );
        assert!(!app.proposal_review.decision_in_flight);
        assert!(!app.proposal_review.loading);
        let (banner, is_error) = app.proposal_review.decision_banner.as_ref().unwrap();
        assert!(!is_error && banner.contains("approved and applied"));
        assert!(!app.proposal_review.journal.entries.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn phase08_review_item2_extract_inputs_includes_boundaries_arrays_and_geometry_digest() {
        let dir = std::env::temp_dir().join(format!(
            "isogaze-desktop-phase08-item2-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let phase07 = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/phase07/mesh")
            .canonicalize()
            .unwrap();
        let cube = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/phase-02/f-cube.vtu")
            .canonicalize()
            .unwrap();
        std::fs::copy(&cube, dir.join("cube.vtu")).unwrap();
        std::fs::copy(phase07.join("pipe.step"), dir.join("pipe.step")).unwrap();
        std::fs::copy(phase07.join("pipe.json"), dir.join("mesh.json")).unwrap();
        std::fs::write(
            dir.join("case.json"),
            isogaze_pipeline::Template::LaminarPipe.document(),
        )
        .unwrap();

        let proj_path = dir.join("project.json");
        let mut project = isogaze_core::workflow::default_project_for_source(
            &isogaze_core::workflow::open_source(dir.join("cube.vtu")).unwrap(),
            &proj_path,
        )
        .unwrap();
        project
            .extensions
            .insert(
                "pipeline",
                &serde_json::to_string(&serde_json::json!({
                    "version": 1,
                    "mesh": "mesh.json",
                    "case": "case.json",
                    "wall_time_s": 120
                }))
                .unwrap(),
            )
            .unwrap();
        project.save_atomic(&proj_path).unwrap();

        let params = read_inputs(&project, &proj_path).unwrap();
        assert!(
            params.iter().any(|p| p.key.contains("mean_velocity_m_s")),
            "expected inlet mean_velocity_m_s in {params:?}"
        );
        assert!(
            params
                .iter()
                .any(|p| p.key.contains("geometry") && p.key.contains("sha256")),
            "expected geometry sha256 in {params:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn phase08_review_item1_changed_case_marks_stages_report_and_comparison_out_of_date() {
        let dir = std::env::temp_dir().join(format!(
            "isogaze-desktop-phase08-item1-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let phase07 = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/phase07/mesh")
            .canonicalize()
            .unwrap();
        let cube = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/phase-02/f-cube.vtu")
            .canonicalize()
            .unwrap();
        std::fs::copy(&cube, dir.join("cube.vtu")).unwrap();
        std::fs::copy(phase07.join("cantilever.step"), dir.join("cantilever.step")).unwrap();
        std::fs::copy(phase07.join("cantilever.json"), dir.join("mesh.json")).unwrap();
        std::fs::write(
            dir.join("case.json"),
            isogaze_pipeline::Template::LinearCantilever.document(),
        )
        .unwrap();

        let proj_path = dir.join("project.json");
        let mut project = isogaze_core::workflow::default_project_for_source(
            &isogaze_core::workflow::open_source(dir.join("cube.vtu")).unwrap(),
            &proj_path,
        )
        .unwrap();
        project
            .extensions
            .insert(
                "pipeline",
                &serde_json::to_string(&serde_json::json!({
                    "version": 1,
                    "mesh": "mesh.json",
                    "case": "case.json",
                    "wall_time_s": 120
                }))
                .unwrap(),
            )
            .unwrap();
        project.save_atomic(&proj_path).unwrap();

        let store_dir = isogaze_pipeline::StageStore::path_for(&proj_path);
        std::fs::create_dir_all(store_dir.join("geometry")).unwrap();
        std::fs::write(
            store_dir.join("record.json"),
            serde_json::json!({
                "version": 1,
                "stages": [
                    {
                        "stage": "geometry",
                        "signature": "0000000000000000000000000000000000000000000000000000000000000000",
                        "artifact_sha256": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
                    }
                ]
            })
            .to_string(),
        )
        .unwrap();

        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".to_string(),
            false,
        );
        app.open_path(proj_path.clone(), Duration::ZERO);
        wait_desktop_idle(&mut app, 15);

        let inspection = app.pipeline_status.inspection.as_ref().unwrap();
        let inspection = inspection.as_ref().unwrap();
        assert!(matches!(
            inspection.currency,
            isogaze_pipeline::ResultCurrency::OutOfDate(_)
        ));
        assert!(matches!(
            inspection.stages[0].state,
            isogaze_pipeline::StageInspectionState::OutOfDate(_)
        ));
        let shown = app.verification_panel.shown.as_ref().unwrap();
        assert_eq!(shown.currency, inspection.currency);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn phase08_review_item8_normal_saved_project_without_pipeline_still_opens() {
        let dir = std::env::temp_dir().join(format!(
            "isogaze-desktop-phase08-item8-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let cube = dir.join("f-cube.vtu");
        std::fs::copy(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu"),
            &cube,
        )
        .unwrap();
        let proj_path = dir.join("plain.isogaze.json");
        let project = isogaze_core::workflow::default_project_for_source(
            &isogaze_core::workflow::open_source(&cube).unwrap(),
            &proj_path,
        )
        .unwrap();
        project.save_atomic(&proj_path).unwrap();

        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".to_string(),
            false,
        );
        app.open_path(proj_path.clone(), Duration::ZERO);
        wait_desktop_idle(&mut app, 15);

        assert!(app.active_dataset.is_some());
        assert!(app.render_snapshot.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    pub(super) fn pending_proposal() -> isogaze_pipeline::Proposal {
        isogaze_pipeline::Proposal {
            id: "p-0001".parse().unwrap(),
            project: isogaze_pipeline::ProjectRevision {
                name: "kbd".into(),
                manifest: "project.json".into(),
                pipeline_sha256: "0".repeat(64),
            },
            inputs: vec![],
            changes: vec![],
            rationale: "Keyboard route test".into(),
            submitted_by: isogaze_pipeline::Submitter::new("agent", 1),
            submitted_at: "2026-12-23T00:00:00Z".into(),
            status: isogaze_pipeline::ProposalState::Pending,
        }
    }

    #[test]
    fn the_keyboard_moves_between_several_proposals() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let ids = ["p-0001", "p-0002", "p-0003"];
        let mut panel = ProposalReviewState::default();
        panel.apply_loaded(LoadedProposals {
            path: "/p/project.json".into(),
            proposals: ids
                .map(|id| crate::proposal_review_panel::ProposalView {
                    proposal: isogaze_pipeline::Proposal {
                        id: id.parse().unwrap(),
                        rationale: format!("rationale of {id}"),
                        ..pending_proposal()
                    },
                    staleness: isogaze_pipeline::Staleness::default(),
                })
                .to_vec(),
            ..Default::default()
        });
        panel.engineer_input = "ada".into();
        let frame = |panel: &mut ProposalReviewState, pressed: Option<(egui::Key, bool)>| {
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(720.0, 2000.0),
                )),
                ..Default::default()
            };
            raw.events
                .extend(pressed.map(|(key, backwards)| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: if backwards {
                        egui::Modifiers::SHIFT
                    } else {
                        egui::Modifiers::NONE
                    },
                }));
            let mut output = ctx.run_ui(raw, |ui| {
                let ctx = ui.ctx().clone();
                let action = panel.ui(ui, &ctx);
                assert_eq!(action, ProposalReviewAction::None);
            });
            output.textures_delta.clear();
            let update = output.platform_output.accesskit_update.unwrap();
            let focused = update
                .nodes
                .iter()
                .find(|(id, _)| *id == update.focus)
                .and_then(|(_, node)| node.label())
                .unwrap_or_default()
                .to_owned();
            let text: String = collect_text_rects(&output.shapes)
                .into_iter()
                .map(|(text, _)| text + "\n")
                .collect();
            (focused, text)
        };
        frame(&mut panel, None);
        for (target, backwards, key) in [
            ("p-0002", false, egui::Key::Space),
            ("p-0003", false, egui::Key::Enter),
            ("p-0002", true, egui::Key::Enter),
            ("p-0001", true, egui::Key::Space),
        ] {
            panel.confirm_approve = true;
            panel.confirmed_target = Some(("/p/project.json".into(), pending_proposal(), false));
            panel.decision_reason_input = "reason for another proposal".into();
            let steps = (0..30).position(|_| {
                frame(&mut panel, Some((egui::Key::Tab, backwards)));
                let (focused, _) = frame(&mut panel, None);
                focused.starts_with(&format!("Proposal {target}"))
            });
            assert!(steps.is_some(), "the keyboard never reached {target}");
            frame(&mut panel, Some((key, false)));
            let (_, text) = frame(&mut panel, None);
            assert_eq!(panel.selected_proposal_id, Some(target.parse().unwrap()));
            for id in ids {
                let shown = text.contains(&format!("rationale of {id}"));
                assert_eq!(shown, id == target, "{text}");
            }
            assert!(!panel.confirm_approve && panel.confirmed_target.is_none());
            assert!(panel.decision_reason_input.is_empty());
        }
    }

    #[test]
    fn phase08_review_item10_keyboard_tab_and_space_drive_proposal_review() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".to_string(),
            false,
        );
        let proj_path = PathBuf::from("/tmp/kbd-test/project.json");
        let proposal = pending_proposal();
        let proposal_2 = isogaze_pipeline::Proposal {
            id: "p-0002".parse().unwrap(),
            ..proposal.clone()
        };
        app.proposal_review.apply_loaded(LoadedProposals {
            path: proj_path.clone(),
            proposals: vec![
                crate::proposal_review_panel::ProposalView {
                    proposal: proposal.clone(),
                    staleness: isogaze_pipeline::Staleness::default(),
                },
                crate::proposal_review_panel::ProposalView {
                    proposal: proposal_2,
                    staleness: isogaze_pipeline::Staleness::default(),
                },
            ],
            ..Default::default()
        });
        app.proposal_review.engineer_input = "ada".into();

        let mut confirm_id = None;
        let mut approve_id = None;
        let mut reject_id = None;
        let mut select_row_id = None;
        let mut select_row_2_id = None;
        let mut find_ids = |output: &egui::FullOutput| {
            if let Some(update) = &output.platform_output.accesskit_update {
                for (nid, node) in &update.nodes {
                    match node.label() {
                        Some("Confirm proposal approval") => confirm_id = Some(*nid),
                        Some("Approve selected proposal") => approve_id = Some(*nid),
                        Some("Reject selected proposal") => reject_id = Some(*nid),
                        Some(l) if l.starts_with("Proposal p-0001") => select_row_id = Some(*nid),
                        Some(l) if l.starts_with("Proposal p-0002") => select_row_2_id = Some(*nid),
                        _ => {}
                    }
                }
            }
        };

        let out1 = run_headless_pass(&ctx, |ui| {
            let c = ui.ctx().clone();
            let _ = app.proposal_review.ui(ui, &c);
        });
        find_ids(&out1);
        assert!(select_row_id.is_some());
        assert!(select_row_2_id.is_some());
        assert!(confirm_id.is_some());
        assert!(approve_id.is_some());
        assert!(reject_id.is_some());

        let press_key = |key: egui::Key| {
            let mut inp = egui::RawInput::default();
            inp.events.push(egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            });
            inp
        };

        let mut saw_selected_second = false;
        let mut saw_approve = false;
        let mut saw_reject = false;
        app.proposal_review.decision_reason_input = "needs refinement".into();
        for _ in 0..40 {
            let mut out_tab = ctx.run_ui(press_key(egui::Key::Tab), |ui| {
                let c = ui.ctx().clone();
                let _ = app.proposal_review.ui(ui, &c);
            });
            out_tab.textures_delta.clear();
            if ctx.text_edit_focused() {
                continue;
            }
            let mut action = crate::proposal_review_panel::ProposalReviewAction::None;
            let mut out_space = ctx.run_ui(press_key(egui::Key::Space), |ui| {
                let c = ui.ctx().clone();
                action = app.proposal_review.ui(ui, &c);
            });
            out_space.textures_delta.clear();
            if app
                .proposal_review
                .selected_proposal_id
                .as_ref()
                .map(|id| id.as_str())
                == Some("p-0002")
            {
                saw_selected_second = true;
                if app.proposal_review.decision_reason_input.is_empty() {
                    app.proposal_review.decision_reason_input = "needs refinement".into();
                }
            }
            match action {
                ProposalReviewAction::Decide {
                    decision: EngineerDecision::Approve { .. },
                    ..
                } => saw_approve = true,
                ProposalReviewAction::Decide {
                    decision: EngineerDecision::Reject { .. },
                    ..
                } => saw_reject = true,
                _ => {}
            }
            if saw_selected_second && saw_approve && saw_reject {
                break;
            }
        }
        assert!(
            saw_selected_second,
            "Tab+Space should select between multiple proposals"
        );
        assert!(
            app.proposal_review.confirm_approve,
            "Tab+Space should toggle confirm"
        );
        assert!(saw_approve, "Tab+Space should trigger Approve");
        assert!(saw_reject, "Tab+Space should trigger Reject");
    }

    #[test]
    fn refused_resources_keep_the_inspection_and_verification() {
        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".to_string(),
            false,
        );
        let path = std::env::temp_dir().join(format!(
            "isogaze-refused-resources-{}.json",
            std::process::id()
        ));
        let mut pipeline: isogaze_pipeline::PipelineDocument =
            serde_json::from_str(r#"{"version":1,"mesh":"mesh.json","case":"case.json"}"#).unwrap();
        pipeline.solve_resources.cores = std::num::NonZeroU32::MAX;
        let editor = crate::solve_resources::ResourceEditor::new(String::new(), &pipeline, None);
        let request = editor.request().unwrap();
        app.pipeline_status.resource_editor = Some(editor);
        app.pipeline_status.apply_inspection(
            path.clone(),
            Ok(isogaze_pipeline::ProjectInspection {
                store_path: path.clone(),
                currency: isogaze_pipeline::ResultCurrency::NoPipeline,
                stages: vec![],
            }),
        );
        app.verification_panel.apply_report(
            path.clone(),
            Err("previous report".into()),
            isogaze_pipeline::ResultCurrency::NoPipeline,
        );
        app.save_solve_resources(path, request);
        wait_desktop_idle(&mut app, 15);
        assert!(
            matches!(app.pipeline_status.inspection, Some(Ok(_))),
            "{:?}",
            app.pipeline_status.inspection
        );
        assert_eq!(
            app.verification_panel.shown.unwrap().report.unwrap_err(),
            "previous report"
        );
        assert!(!app.pipeline_status.saving_resources);
        assert!(app.pipeline_status.resource_editor.unwrap().error.is_some());
    }

    #[test]
    fn phase08_review_item5_failed_inspect_job_clears_loading_state() {
        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".to_string(),
            false,
        );
        app.open_path(
            PathBuf::from("/nonexistent/phase08-missing/project.json"),
            Duration::ZERO,
        );
        wait_desktop_idle(&mut app, 15);
        assert!(!app.pipeline_status.loading);
        assert!(!app.verification_panel.loading);
        assert!(!app.proposal_review.loading);
    }

    fn collect_text_rects_from_shape(
        shape: &egui::epaint::Shape,
        out: &mut Vec<(String, egui::Rect)>,
    ) {
        match shape {
            egui::epaint::Shape::Text(ts) => {
                let text = ts.galley.text().to_string();
                if !text.trim().is_empty() {
                    let rect = ts.visual_bounding_rect();
                    if rect.width() > 0.5 && rect.height() > 0.5 {
                        out.push((text, rect));
                    }
                }
            }
            egui::epaint::Shape::Vec(children) => {
                for ch in children {
                    collect_text_rects_from_shape(ch, out);
                }
            }
            _ => {}
        }
    }

    pub(super) fn collect_text_rects(
        shapes: &[egui::epaint::ClippedShape],
    ) -> Vec<(String, egui::Rect)> {
        let mut out = Vec::new();
        for cs in shapes {
            collect_text_rects_from_shape(&cs.shape, &mut out);
        }
        let mut unique: Vec<(String, egui::Rect)> = Vec::new();
        for (text, rect) in out {
            if let Some((_, painted)) = unique.iter_mut().find(|(earlier, painted)| {
                earlier == &text
                    && (painted.top() - rect.top()).abs() < 0.01
                    && ((painted.left() - rect.left()).abs() - 0.29).abs() < 0.03
            }) {
                *painted = painted.union(rect);
            } else {
                unique.push((text, rect));
            }
        }
        unique
    }

    fn assert_no_text_overlaps(rects: &[(String, egui::Rect)], label: &str) {
        for i in 0..rects.len() {
            for j in (i + 1)..rects.len() {
                let (a, left) = &rects[i];
                let (b, right) = &rects[j];
                let inter = left.intersect(*right);
                assert!(
                    inter.width() <= 1.5 || inter.height() <= 1.5,
                    "{label}: overlapping text {:?} ({:?}) and {:?} ({:?})",
                    a,
                    left,
                    b,
                    right
                );
            }
        }
    }

    #[test]
    #[should_panic(expected = "overlapping text")]
    fn layout_check_detects_distinct_overlapping_labels() {
        let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(40.0, 20.0));
        assert_no_text_overlaps(&[("value".into(), rect), ("limit".into(), rect)], "fixture");
    }

    #[test]
    fn phase08_layout_panels_have_no_text_overlap_at_default_and_min_sizes() {
        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".to_string(),
            false,
        );
        let proj = PathBuf::from("/tmp/layout-test/project.json");
        app.pipeline_status.apply_inspection(
            proj.clone(),
            Ok(isogaze_pipeline::ProjectInspection {
                store_path: PathBuf::from("/tmp/layout-test/project.json.stages"),
                currency: isogaze_pipeline::ResultCurrency::OutOfDate("the case changed".into()),
                stages: isogaze_pipeline::StageName::ALL
                    .map(|stage| isogaze_pipeline::StageEntryStatus {
                        stage,
                        code_revision: 1,
                        state: isogaze_pipeline::StageInspectionState::OutOfDate(
                            "the inputs of the case stage changed since the last run".into(),
                        ),
                        signature: None,
                        wall_ms: Some(1200),
                        failure_reason: None,
                    })
                    .to_vec(),
            }),
        );
        let check = isogaze_verify::ReportCheck {
            id: "fea.convergence".into(),
            version: 3,
            method: "Equilibrium residual over unconstrained degrees of freedom".into(),
            thresholds: serde_json::json!({"residual_to_load_max": 0.00001}),
            outcome: isogaze_verify::CheckOutcome {
                verdict: isogaze_verify::Verdict::Pass,
                reason: "The solver completed and the equilibrium residual computed by Isogaze is within the declared tolerance limit.".into(),
                evidence: vec![
                    isogaze_verify::Evidence {
                        quantity: "equilibrium_residual_norm".into(),
                        unit: "N".into(),
                        value: Some(1.7612345678e-6),
                    },
                    isogaze_verify::Evidence {
                        quantity: "largest_unconstrained_nodal_residual_component".into(),
                        unit: "N".into(),
                        value: Some(0.12345678901234567),
                    },
                ],
            },
        };
        let report = isogaze_verify::VerificationReport {
            schema_version: 1,
            kind: isogaze_verify::ResultKind::CalculixLinearCantilever,
            result: isogaze_verify::ResultIdentity {
                id: "res-1".into(),
                source_sha256: "0".repeat(64),
                source_generation: 1,
                supporting_sha256: Default::default(),
            },
            provenance: isogaze_verify::SolverProvenance {
                case_id: "case-1".into(),
                solver_version: "2.23".into(),
            },
            verdict: isogaze_verify::Verdict::Pass,
            checks: vec![check],
            coverage: isogaze_verify::Coverage {
                not_applicable_checks: vec![],
                limitations: vec!["Physical validation is outside coverage.".into()],
            },
            plots: vec![],
            mesh_quality_override: None,
            capability: None,
        };
        app.verification_panel.apply_report(
            proj.clone(),
            Ok(report.clone()),
            isogaze_pipeline::ResultCurrency::Current,
        );

        let iteration = |name: &str, young_modulus_pa| IterationSnapshot {
            project_path: PathBuf::from(format!("/tmp/layout-test/{name}/project.json")),
            inputs: Ok(vec![crate::comparison_panel::InputParam {
                key: "materials.beam.young_modulus_pa".into(),
                label: "materials.beam.young_modulus_pa".into(),
                value: crate::comparison_panel::InputValue::Number(young_modulus_pa),
                unit: "Pa".into(),
            }]),
            report: Ok(report.clone()),
            currency: isogaze_pipeline::ResultCurrency::Current,
        };
        app.comparison_panel
            .set_snapshot(ComparisonSlot::Baseline, iteration("before", 210e9));
        app.comparison_panel
            .set_snapshot(ComparisonSlot::Candidate, iteration("after", 180e9));

        let proposal = isogaze_pipeline::Proposal {
            id: "p-0001".parse().unwrap(),
            project: isogaze_pipeline::ProjectRevision {
                name: "cantilever".into(),
                manifest: "project.json".into(),
                pipeline_sha256: "0".repeat(64),
            },
            inputs: vec![],
            changes: vec![isogaze_pipeline::ProposedChange {
                document: isogaze_pipeline::DesignDocument::Mesh,
                parameter: "/maximum_size_m".into(),
                label: "maximum_size_m".into(),
                unit: Some("m".into()),
                old: isogaze_pipeline::ParameterValue::Number(
                    serde_json::Number::from_f64(0.02).unwrap(),
                ),
                new: isogaze_pipeline::ParameterValue::Number(
                    serde_json::Number::from_f64(0.015).unwrap(),
                ),
            }],
            rationale: "Refine cantilever mesh size to 0.015 m for tighter discretization check across the full span of the beam.".into(),
            submitted_by: isogaze_pipeline::Submitter::new("demo-agent", 1),
            submitted_at: "2026-12-23T00:00:00Z".into(),
            status: isogaze_pipeline::ProposalState::Pending,
        };
        app.proposal_review.apply_loaded(LoadedProposals {
            path: proj,
            proposals: vec![crate::proposal_review_panel::ProposalView {
                proposal,
                staleness: isogaze_pipeline::Staleness {
                    project: false,
                    documents: vec![isogaze_pipeline::DesignDocument::Case],
                },
            }],
            unreadable: vec![],
            journal: isogaze_pipeline::JournalTail {
                entries: vec![isogaze_pipeline::JournalEntry {
                    request_id: 42,
                    decision: "accepted".into(),
                    recorded_at: Some("2026-12-23T00:00:01Z".into()),
                    actor: Some("agent".into()),
                    tool: Some("proposal_submit".into()),
                    proposal_id: Some("p-0001".into()),
                    arguments: None,
                    duration_ms: Some(12),
                    summary: None,
                }],
                unreadable_lines: 0,
                older_entries_omitted: false,
            },
        });

        for (size_name, screen_rect) in [
            (
                "default-center-720x640",
                egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(720.0, 640.0)),
            ),
            (
                "smallest-420x440",
                egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(420.0, 440.0)),
            ),
        ] {
            for pane in [
                DockPane::PipelineStatus,
                DockPane::VerificationReport,
                DockPane::IterationComparison,
                DockPane::AgentReview,
            ] {
                let ctx = egui::Context::default();
                ctx.enable_accesskit();
                let raw = egui::RawInput {
                    screen_rect: Some(screen_rect),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(raw, |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        let c = ui.ctx().clone();
                        match pane {
                            DockPane::PipelineStatus => {
                                let _ = app.pipeline_status.ui(ui, &c);
                            }
                            DockPane::VerificationReport => {
                                let _ = app.verification_panel.ui(ui, &c);
                            }
                            DockPane::IterationComparison => {
                                let _ = app.comparison_panel.ui(ui, &c);
                            }
                            DockPane::AgentReview => {
                                let _ = app.proposal_review.ui(ui, &c);
                            }
                            _ => {}
                        }
                    });
                });
                out.textures_delta.clear();
                let rects = collect_text_rects(&out.shapes);
                assert_no_text_overlaps(&rects, &format!("{size_name}/{pane:?}"));
                for (text, rect) in &rects {
                    assert!(
                        rect.max.x <= screen_rect.max.x,
                        "{size_name}/{pane:?} cuts {text:?} at {rect:?}"
                    );
                }
                let texts: Vec<&str> = rects.iter().map(|(t, _)| t.as_str()).collect();
                match pane {
                    DockPane::PipelineStatus => {
                        for req in ["Refresh", "Stage", "State", "Revision", "Reuse", "Time"] {
                            assert!(
                                texts.iter().any(|t| t.contains(req)),
                                "{size_name}/{pane:?} missing {req} in {texts:?}"
                            );
                        }
                    }
                    DockPane::VerificationReport => {
                        for req in ["Reload Report", "Check", "Pass", "Value", "Limit", "Reason"] {
                            let found = rects.iter().find(|(t, _)| t.contains(req));
                            assert!(
                                found.is_some(),
                                "{size_name}/{pane:?} missing {req} in {texts:?}"
                            );
                            if size_name == "default-center-720x640" {
                                let (_, r) = found.unwrap();
                                assert!(
                                    r.max.x <= 720.0,
                                    "{size_name}/{pane:?} column {req} overflows 720px: {r:?}"
                                );
                            }
                        }
                    }
                    DockPane::IterationComparison => {
                        for req in [
                            "Swap A <-> B",
                            "Load A",
                            "Load B",
                            "Parameter",
                            "Old (A)",
                            "New (B)",
                            "Delta",
                            "Status",
                        ] {
                            let found = rects.iter().find(|(t, _)| t.contains(req));
                            assert!(
                                found.is_some(),
                                "{size_name}/{pane:?} missing {req} in {texts:?}"
                            );
                            if size_name == "default-center-720x640" {
                                let (_, r) = found.unwrap();
                                assert!(
                                    r.max.x <= 720.0,
                                    "{size_name}/{pane:?} column {req} overflows 720px: {r:?}"
                                );
                            }
                        }
                    }
                    DockPane::AgentReview => {
                        for req in [
                            "Refresh",
                            "Input",
                            "Before",
                            "After",
                            "Unit",
                            "Approve Proposal",
                            "Reject Proposal",
                        ] {
                            assert!(
                                texts.iter().any(|t| t.contains(req)),
                                "{size_name}/{pane:?} missing {req} in {texts:?}"
                            );
                        }
                        assert!(
                            out.platform_output
                                .accesskit_update
                                .unwrap()
                                .nodes
                                .iter()
                                .any(|(_, node)| node.label()
                                    == Some("Maximum size\nmesh · maximum_size_m")
                                    && node.description()
                                        == Some("Parameter: maximum_size_m · Doc: mesh"))
                        );
                    }
                    _ => {}
                }
            }
        }
    }

    fn beam_report() -> isogaze_verify::VerificationReport {
        let checks = [
            (
                "fea.convergence",
                r#"{"residual_to_load_max":0.00001}"#,
                "solver_converged:1 allowed_residual_norm:N equilibrium_residual_norm:N maximum_nodal_residual:N output_rounding_norm:N free_degrees_of_freedom:1",
            ),
            (
                "fea.mesh-quality",
                r#"{"maximum_aspect_ratio":20,"maximum_distortion":0.75,"minimum_scaled_jacobian":0.2}"#,
                "minimum_scaled_jacobian:1 maximum_aspect_ratio:1 maximum_distortion:1",
            ),
            (
                "fea.force-balance",
                r#"{"relative":0.000101}"#,
                "net_force_norm:N allowed_net_force_norm:N reaction.x:N applied_load.x:N net_force.x:N reaction.y:N applied_load.y:N net_force.y:N reaction.z:N applied_load.z:N net_force.z:N",
            ),
            (
                "fea.physical-bounds",
                r#"{"maximum_displacement_ratio":0.01}"#,
                "maximum_displacement:m displacement_to_length:1 maximum_absolute_stress_component:Pa",
            ),
        ]
        .map(|(id, thresholds, evidence)| isogaze_verify::ReportCheck {
            id: id.into(),
            version: 3,
            method: "method".into(),
            thresholds: serde_json::from_str(thresholds).unwrap(),
            outcome: isogaze_verify::CheckOutcome {
                verdict: isogaze_verify::Verdict::Pass,
                reason: "The solver completed and the equilibrium residual computed by Isogaze is within the declared tolerance limit.".into(),
                evidence: evidence
                    .split(' ')
                    .map(|item| item.split_once(':').unwrap())
                    .map(|(quantity, unit)| isogaze_verify::Evidence {
                        quantity: quantity.into(),
                        unit: unit.into(),
                        value: Some(-0.0001390625),
                    })
                    .collect(),
            },
        });
        isogaze_verify::VerificationReport {
            schema_version: 1,
            kind: isogaze_verify::ResultKind::CalculixLinearCantilever,
            result: isogaze_verify::ResultIdentity {
                id: "result".into(),
                source_sha256: "0".repeat(64),
                source_generation: 1,
                supporting_sha256: Default::default(),
            },
            provenance: isogaze_verify::SolverProvenance {
                case_id: "46d7914cfca74f8d".repeat(4),
                solver_version: "2.23".into(),
            },
            verdict: isogaze_verify::Verdict::Pass,
            checks: checks.to_vec(),
            coverage: isogaze_verify::Coverage {
                not_applicable_checks: vec![],
                limitations: vec!["Physical validation is outside coverage.".into()],
            },
            plots: vec![],
            mesh_quality_override: None,
            capability: None,
        }
    }

    #[test]
    fn a_whole_beam_report_has_no_overlapping_or_cut_text() {
        let mut panel = VerificationPanelState::default();
        panel.apply_report(
            "/p/project.json".into(),
            Ok(beam_report()),
            isogaze_pipeline::ResultCurrency::Current,
        );
        let mut overlapping = Vec::new();
        let mut cut = Vec::new();
        for width in [420.0, 560.0, 720.0, 1100.0] {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 6000.0));
            let ctx = egui::Context::default();
            let mut texts = Vec::new();
            for _ in 0..3 {
                let raw = egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(raw, |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        let ctx = ui.ctx().clone();
                        let _ = panel.ui(ui, &ctx);
                    });
                });
                output.textures_delta.clear();
                texts = collect_text_rects(&output.shapes);
            }
            for (index, (text, rect)) in texts.iter().enumerate() {
                if rect.max.x > screen.max.x {
                    cut.push(format!("{width}: {text}"));
                }
                for (other, found) in &texts[index + 1..] {
                    let shared = rect.intersect(*found);
                    if shared.width() > 1.5 && shared.height() > 1.5 {
                        overlapping.push(format!("{width}: {text} / {other}"));
                    }
                }
            }
            let (details, table): (Vec<_>, Vec<_>) = texts
                .iter()
                .filter(|(text, _)| text.contains("within the declared tolerance limit"))
                .partition(|(text, _)| text.starts_with("Reason: "));
            if table.len() != 4 || details.len() != 1 {
                cut.push(format!(
                    "{width}: {} of 4 row reasons and {} of 1 detail reasons are visible",
                    table.len(),
                    details.len()
                ));
            }
        }
        assert!(
            overlapping.is_empty() && cut.is_empty(),
            "overlapping: {overlapping:#?}\ncut: {cut:#?}"
        );
    }

    pub(super) fn drawn_text(draw: impl FnMut(&mut egui::Ui)) -> String {
        let mut draw = draw;
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(720.0, 6000.0),
            )),
            ..Default::default()
        };
        let mut output = egui::Context::default().run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| draw(ui));
        });
        output.textures_delta.clear();
        collect_text_rects(&output.shapes)
            .into_iter()
            .map(|(text, _)| text)
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub(super) fn passing_report() -> isogaze_verify::VerificationReport {
        let long_reason = format!("{} the end of the reason", "word ".repeat(200));
        serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "kind": "calculix-linear-cantilever",
            "result": {
                "id": "result",
                "source_sha256": "0".repeat(64),
                "source_generation": 1,
                "supporting_sha256": {},
            },
            "provenance": {"case_id": "case", "solver_version": "2.23"},
            "verdict": "pass",
            "checks": [{
                "id": "fea.convergence",
                "version": 3,
                "method": "residual",
                "thresholds": {"areas_m2": [1, 2, 3, 4, 5, 6]},
                "verdict": "pass",
                "reason": long_reason,
                "evidence": [{"quantity": "residual", "unit": "N", "value": 1.5}],
            }],
            "coverage": {
                "not_applicable_checks": [],
                "limitations": (1..=20).map(|n| format!("limitation {n}.")).collect::<Vec<_>>(),
            },
            "plots": [],
        }))
        .unwrap()
    }

    #[test]
    fn only_a_current_project_draws_a_plain_pass() {
        use isogaze_pipeline::ResultCurrency;
        for (currency, plain) in [
            (ResultCurrency::Current, true),
            (ResultCurrency::OutOfDate("the case changed".into()), false),
            (ResultCurrency::Unknown("the case is gone".into()), false),
            (ResultCurrency::NoPipeline, false),
        ] {
            let mut report_panel = VerificationPanelState::default();
            report_panel.apply_report(
                "/p/project.json".into(),
                Ok(passing_report()),
                currency.clone(),
            );
            let mut comparison = ComparisonPanelState::default();
            for slot in [ComparisonSlot::Baseline, ComparisonSlot::Candidate] {
                comparison.set_snapshot(
                    slot,
                    IterationSnapshot {
                        project_path: "/p/project.json".into(),
                        inputs: Ok(vec![]),
                        report: Ok(passing_report()),
                        currency: currency.clone(),
                    },
                );
            }
            let report_text = drawn_text(|ui| {
                let ctx = ui.ctx().clone();
                report_panel.ui(ui, &ctx);
            });
            assert_eq!(
                report_text.contains("Checked, all checks passed"),
                plain,
                "{currency:?}: {report_text}"
            );
            let comparison_text = drawn_text(|ui| {
                let ctx = ui.ctx().clone();
                comparison.ui(ui, &ctx);
            });
            assert_eq!(
                comparison_text.contains("PASS"),
                plain,
                "{currency:?}: {comparison_text}"
            );
        }
    }

    #[test]
    fn a_report_is_drawn_whole() {
        let mut panel = VerificationPanelState::default();
        panel.apply_report(
            "/p/project.json".into(),
            Ok(passing_report()),
            isogaze_pipeline::ResultCurrency::Current,
        );
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(720.0, 6000.0),
                )),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    panel.ui(ui, &ctx);
                });
            },
        );
        output.textures_delta.clear();
        let rects = collect_text_rects(&output.shapes);
        let (_, residual) = rects.iter().find(|(text, _)| text == "Residual").unwrap();
        let (_, value) = rects
            .iter()
            .find(|(text, rect)| {
                text == "1.5"
                    && (rect.center().y - residual.center().y).abs() <= 3.0
                    && rect.left() > residual.right()
            })
            .expect("1.5 on the residual row");
        assert!(rects.iter().any(|(text, rect)| {
            text == "N"
                && (rect.center().y - residual.center().y).abs() <= 3.0
                && rect.left() > value.right()
        }));
        assert!(
            output
                .platform_output
                .accesskit_update
                .unwrap()
                .nodes
                .iter()
                .any(|(_, node)| {
                    [node.label(), node.value(), node.description()]
                        .into_iter()
                        .flatten()
                        .any(|text| text.contains("residual = 1.5 N"))
                })
        );
        let text = rects
            .into_iter()
            .map(|(text, _)| text)
            .collect::<Vec<_>>()
            .join("\n");
        for shown in [
            "the end of the reason",
            "[1, 2, 3, 4, 5, 6]",
            "limitation 20.",
        ] {
            assert!(text.contains(shown), "{shown} is missing in {text}");
        }
    }

    #[test]
    fn a_dense_report_keeps_extreme_values_units_and_reasons_across_themes() {
        use crate::design::{FontSet, Theme};
        let mut report = passing_report();
        let outcome = &mut report.checks[0].outcome;
        outcome
            .evidence
            .extend((0..24).map(|index| isogaze_verify::Evidence {
                quantity: format!("Unconstrained degree of freedom {index}"),
                unit: "N".into(),
                value: Some(if index == 23 { 1e11 } else { 1e-12 }),
            }));
        for theme in [Theme::Light, Theme::Dark] {
            for width in [720.0, 1040.0] {
                let mut panel = VerificationPanelState::default();
                panel.apply_report(
                    "/projects/engineering-review/beam/project.json".into(),
                    Ok(report.clone()),
                    isogaze_pipeline::ResultCurrency::Current,
                );
                let ctx = egui::Context::default();
                theme.install(&ctx, &FontSet::default());
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 6000.0),
                    )),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(raw, |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        panel.ui(ui, &ctx);
                    });
                });
                output.textures_delta.clear();
                let rects = collect_text_rects(&output.shapes);
                assert_no_text_overlaps(&rects, &format!("report/{theme:?}/{width}"));
                for required in [
                    "1e11",
                    "1e-12",
                    "freedom 23",
                    "the end of the reason",
                    "areas_m2",
                ] {
                    assert!(
                        rects
                            .iter()
                            .any(|(text, bound)| text.contains(required) && bound.right() <= width),
                        "{theme:?}/{width}: {required} is missing or clipped"
                    );
                }
            }
        }
    }

    #[test]
    fn approval_draws_distinct_named_inputs_and_documents_for_both_studies() {
        use crate::project_persistence::tests::Folder;
        use isogaze_pipeline::{DesignDocument, ProposalStore, ProposedChange};
        use std::collections::BTreeSet;

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../studies");
        for study in ["cantilever", "pipe"] {
            let folder = Folder::new(study);
            for entry in std::fs::read_dir(root.join(study)).unwrap() {
                let entry = entry.unwrap();
                std::fs::copy(entry.path(), folder.0.join(entry.file_name())).unwrap();
            }
            let mut project = folder.project(study);
            project
                .extensions
                .insert(
                    "pipeline",
                    r#"{"version":1,"mesh":"mesh.json","case":"case.json","wall_time_s":120}"#,
                )
                .unwrap();
            let path = folder.manifest();
            project.save_atomic(&path).unwrap();
            let store = ProposalStore::new(&path).unwrap();
            let parameters = store.parameters().unwrap();
            for document in [
                DesignDocument::Geometry,
                DesignDocument::Mesh,
                DesignDocument::Case,
            ] {
                assert!(
                    parameters.iter().any(|item| item.document == document),
                    "{study}: {document}"
                );
            }
            let mut proposal = pending_proposal();
            proposal.changes = parameters
                .into_iter()
                .map(|item| ProposedChange {
                    document: item.document,
                    parameter: item.parameter,
                    label: item.label,
                    unit: item.unit,
                    old: item.value,
                    new: isogaze_pipeline::ParameterValue::Number(2.into()),
                })
                .collect();
            if study == "pipe" {
                let example = proposal
                    .changes
                    .iter()
                    .find(|change| change.label.contains("mean_velocity"))
                    .unwrap()
                    .clone();
                for name in ["inlet_hot", "inlet_cold"] {
                    proposal.changes.push(ProposedChange {
                        label: format!("boundaries.{name}.mean_velocity_m_s"),
                        parameter: format!("/boundaries/{name}/mean_velocity_m_s"),
                        ..example.clone()
                    });
                }
            }

            let mut panel = ProposalReviewState::default();
            panel.apply_loaded(LoadedProposals {
                path,
                proposals: vec![crate::proposal_review_panel::ProposalView {
                    proposal: proposal.clone(),
                    staleness: isogaze_pipeline::Staleness::default(),
                }],
                ..Default::default()
            });
            for (width, height) in [(720.0, 640.0), (1280.0, 800.0)] {
                let ctx = egui::Context::default();
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, height),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            panel.ui(ui, &ctx);
                        });
                    },
                );
                output.textures_delta.clear();
                let rects = collect_text_rects(&output.shapes);
                let mut visible = BTreeSet::new();
                for change in &proposal.changes {
                    let identity = crate::review_text::parameter_identity(
                        &change.document.to_string(),
                        &change.label,
                        change.unit.as_deref(),
                    );
                    let duplicate = proposal
                        .changes
                        .iter()
                        .filter(|other| {
                            other.document == change.document && other.label == change.label
                        })
                        .count()
                        > 1;
                    let expected = if duplicate {
                        format!("{identity}\n{}", change.parameter)
                    } else {
                        identity
                    };
                    assert!(
                        visible.insert(expected.clone()),
                        "{study}/{width}: {expected}"
                    );
                    assert!(
                        output.shapes.iter().any(|shape| {
                            if let egui::Shape::Text(text) = &shape.shape {
                                let bounds = text.visual_bounding_rect();
                                text.galley.text() == expected
                                    && bounds.left() >= shape.clip_rect.left() - 0.5
                                    && bounds.right() <= shape.clip_rect.right() + 0.5
                            } else {
                                false
                            }
                        }),
                        "{study}/{width}×{height}: {expected} missing or clipped"
                    );
                }
                assert!(
                    rects
                        .iter()
                        .any(|(text, _)| text == "Agent rationale · not checked")
                );
            }
            panel.recovery_in_flight = true;
            let text = drawn_text(|ui| {
                let ctx = ui.ctx().clone();
                panel.ui(ui, &ctx);
            });
            assert!(text.contains("Recovering project"));
            assert!(text.contains("Wait for project recovery to finish."));
        }
    }

    #[test]
    fn dataset_replacement_withdraws_the_exact_pick() {
        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".into(),
            false,
        );
        let folder = crate::project_persistence::tests::Folder::new("pick");
        app.open_path(folder.0.join("cube.vtu"), Duration::ZERO);
        wait_desktop_idle(&mut app, 15);
        let snapshot = app.render_snapshot.as_ref().unwrap();
        let mut framebuffer = Framebuffer::new(320, 240);
        crate::render::render_snapshot(
            snapshot,
            &app.camera,
            RepresentationMode::Surface,
            &mut framebuffer,
        );
        app.last_pick = framebuffer.pick(snapshot, 160, 120);
        assert!(app.last_pick.is_some());
        app.open_path(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-mesh.vtu"),
            Duration::ZERO,
        );
        wait_desktop_idle(&mut app, 15);
        assert!(app.last_pick.is_none());
    }

    #[test]
    fn save_and_load_messages_are_visible_without_opening_tasks() {
        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".into(),
            false,
        );
        for (message, shown) in [
            (
                "Saved project to /work/design/cantilever/project.json",
                "Saved project to …/cantilever/project.json",
            ),
            (
                "Inspected project /work/design/pipe/project.json",
                "Inspected project …/pipe/project.json",
            ),
            (
                "Loading /work/design/pipe/frames.pvd...",
                "Loading …/pipe/frames.pvd…",
            ),
            (
                "The project is already being saved",
                "The project is already being saved",
            ),
        ] {
            app.status_banner = Some((message.into(), false));
            app.tasks_drawer_open = false;
            let text = drawn_text(|ui| app.show_time_and_tasks_bars(ui, false));
            assert!(text.contains(shown), "{text}");
            assert!(!text.contains("/work/design/"));
        }
        let refused = "Run Exact: its result is not shown, because it was computed from another dataset than the open one. Run it again";
        app.report(refused.into(), true);
        let text = drawn_text(|ui| app.show_notices(ui));
        assert!(text.contains(refused), "{text}");
    }

    #[test]
    fn evidence_and_comparison_show_distinct_measurements_limits_and_verdicts() {
        let mut report = passing_report();
        let outcome = &mut report.checks[0].outcome;
        outcome.verdict = isogaze_verify::Verdict::Fail;
        outcome.evidence = [
            ("reaction.x", 0.0010000001),
            ("applied_load.x", 0.001),
            ("net_force.x", 0.002),
        ]
        .map(|(quantity, value)| isogaze_verify::Evidence {
            quantity: quantity.into(),
            unit: "N".into(),
            value: Some(value),
        })
        .into();
        let mut panel = VerificationPanelState::default();
        panel.apply_report(
            "/p/a.json".into(),
            Ok(report.clone()),
            isogaze_pipeline::ResultCurrency::Current,
        );
        let text = drawn_text(|ui| {
            let ctx = ui.ctx().clone();
            panel.ui(ui, &ctx);
        });
        for shown in [
            "reaction.x",
            "applied_load.x",
            "net_force.x",
            "0.0010000001",
            "0.001",
        ] {
            assert!(text.lines().any(|line| line.ends_with(shown)), "{text}");
        }
        let mut verdict_only = report.clone();
        verdict_only.checks[0].id = "fea.boundary-consistency".into();
        verdict_only.checks[0].outcome.evidence.clear();
        report.checks.push(verdict_only.checks.remove(0));
        let mut older = report.clone();
        older.checks[1].outcome.verdict = isogaze_verify::Verdict::Pass;
        let mut comparison = ComparisonPanelState::default();
        for (slot, value) in [
            (ComparisonSlot::Baseline, older),
            (ComparisonSlot::Candidate, report),
        ] {
            comparison.set_snapshot(
                slot,
                IterationSnapshot {
                    project_path: PathBuf::from(slot.label()),
                    inputs: Ok(Vec::new()),
                    report: Ok(value),
                    currency: isogaze_pipeline::ResultCurrency::Current,
                },
            );
        }
        let compared = drawn_text(|ui| {
            let ctx = ui.ctx().clone();
            comparison.ui(ui, &ctx);
        });
        for shown in ["reaction.x", "applied_load.x", "net_force.x"] {
            assert!(compared.contains(shown), "{compared}");
        }
        assert!(
            compared.contains("Verdict\nfea.boundary-consistency\nPASS\nFAIL"),
            "{compared}"
        );
    }

    #[test]
    fn an_older_result_does_not_replace_a_newer_one() {
        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".to_string(),
            false,
        );
        app.open_path("/nonexistent/first/project.json".into(), Duration::ZERO);
        app.open_path("/nonexistent/second/project.json".into(), Duration::ZERO);
        wait_desktop_idle(&mut app, 15);
        let shown = |path: &Option<PathBuf>| path.as_ref().unwrap().display().to_string();
        assert!(shown(&app.pipeline_status.project_path).contains("second"));
        assert!(shown(&app.verification_panel.project_path).contains("second"));
        let error = app.pipeline_status.inspection.as_ref().unwrap();
        assert!(error.as_ref().unwrap_err().contains("second"));
        assert!(
            app.proposal_review
                .error
                .as_ref()
                .unwrap()
                .contains("second")
        );
    }

    #[test]
    fn an_unreadable_proposal_record_blocks_decisions() {
        let mut panel = ProposalReviewState::default();
        panel.apply_loaded(LoadedProposals {
            path: "/p/project.json".into(),
            proposals: vec![crate::proposal_review_panel::ProposalView {
                proposal: pending_proposal(),
                staleness: isogaze_pipeline::Staleness::default(),
            }],
            unreadable: vec!["p-0002.json: expected value at line 1".into()],
            ..Default::default()
        });
        let text = drawn_text(|ui| {
            let ctx = ui.ctx().clone();
            panel.ui(ui, &ctx);
        });
        assert!(text.contains("p-0002.json"), "{text}");
        assert!(text.contains("[DECISIONS BLOCKED]"), "{text}");
    }

    #[test]
    fn phase08_review_item7_and_item8_no_duplicate_young_modulus_and_no_sample_catalog() {
        let dir = std::env::temp_dir().join(format!(
            "isogaze-desktop-phase08-item78-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let phase07 = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/phase07/mesh")
            .canonicalize()
            .unwrap();
        let cube = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/phase-02/f-cube.vtu")
            .canonicalize()
            .unwrap();
        std::fs::copy(&cube, dir.join("cube.vtu")).unwrap();
        std::fs::copy(phase07.join("cantilever.step"), dir.join("cantilever.step")).unwrap();
        std::fs::copy(phase07.join("cantilever.json"), dir.join("mesh.json")).unwrap();
        std::fs::write(
            dir.join("case.json"),
            isogaze_pipeline::Template::LinearCantilever.document(),
        )
        .unwrap();

        let proj_path = dir.join("project.json");
        let mut project = isogaze_core::workflow::default_project_for_source(
            &isogaze_core::workflow::open_source(dir.join("cube.vtu")).unwrap(),
            &proj_path,
        )
        .unwrap();
        project
            .extensions
            .insert(
                "pipeline",
                &serde_json::to_string(&serde_json::json!({
                    "version": 1,
                    "mesh": "mesh.json",
                    "case": "case.json",
                    "wall_time_s": 120
                }))
                .unwrap(),
            )
            .unwrap();
        project.save_atomic(&proj_path).unwrap();

        let params = read_inputs(&project, &proj_path).unwrap();
        let ym_count = params
            .iter()
            .filter(|p| p.key.contains("young_modulus_pa") || p.label.contains("young_modulus_pa"))
            .count();
        assert_eq!(
            ym_count, 1,
            "expected young_modulus_pa once, got {params:?}"
        );

        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".to_string(),
            false,
        );
        assert_eq!(
            app.catalog
                .fetch_page("", SortOrder::IdAsc, 0, 1)
                .total_entries,
            50_000
        );
        app.open_path(proj_path, Duration::ZERO);
        wait_desktop_idle(&mut app, 15);
        assert_eq!(
            app.catalog
                .fetch_page("", SortOrder::IdAsc, 0, 1)
                .total_entries,
            0,
            "sample catalog should be hidden when a real pipeline project is open"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn neon_finding1_damaged_stage_does_not_show_unqualified_pass() {
        let dir =
            std::env::temp_dir().join(format!("isogaze-desktop-neon-f1-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let phase07 = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/phase07/mesh")
            .canonicalize()
            .unwrap();
        let cube = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/phase-02/f-cube.vtu")
            .canonicalize()
            .unwrap();
        std::fs::copy(&cube, dir.join("cube.vtu")).unwrap();
        std::fs::copy(phase07.join("cantilever.step"), dir.join("cantilever.step")).unwrap();
        std::fs::copy(phase07.join("cantilever.json"), dir.join("mesh.json")).unwrap();
        std::fs::write(
            dir.join("case.json"),
            isogaze_pipeline::Template::LinearCantilever.document(),
        )
        .unwrap();

        let proj_path = dir.join("project.json");
        let mut project = isogaze_core::workflow::default_project_for_source(
            &isogaze_core::workflow::open_source(dir.join("cube.vtu")).unwrap(),
            &proj_path,
        )
        .unwrap();
        project
            .extensions
            .insert(
                "pipeline",
                &serde_json::to_string(&serde_json::json!({
                    "version": 1,
                    "mesh": "mesh.json",
                    "case": "case.json",
                    "wall_time_s": 120
                }))
                .unwrap(),
            )
            .unwrap();
        project.save_atomic(&proj_path).unwrap();

        let store_dir = isogaze_pipeline::StageStore::path_for(&proj_path);
        std::fs::create_dir_all(store_dir.join("geometry")).unwrap();
        std::fs::write(store_dir.join("geometry/extra"), "corrupt").unwrap();
        std::fs::write(
            store_dir.join("record.json"),
            serde_json::json!({
                "version": 1,
                "stages": [
                    {
                        "stage": "geometry",
                        "signature": "0000000000000000000000000000000000000000000000000000000000000000",
                        "artifact_sha256": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
                    }
                ]
            })
            .to_string(),
        )
        .unwrap();

        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".to_string(),
            false,
        );
        app.open_path(proj_path, Duration::ZERO);
        wait_desktop_idle(&mut app, 15);

        let shown = app.verification_panel.shown.as_ref().unwrap();
        assert!(!shown.currency.is_current());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn neon_finding4_switching_project_during_decision_does_not_lock_decision_in_flight() {
        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".to_string(),
            false,
        );
        let decided = PathBuf::from("/projects/decided/project.json");
        app.proposal_review.set_loading(decided.clone());
        app.pending_decisions.insert(900, decided.clone());
        app.show_pending_decision();
        assert!(app.proposal_review.decision_in_flight);

        app.open_path(
            PathBuf::from("/nonexistent/other-project/project.json"),
            Duration::ZERO,
        );
        wait_desktop_idle(&mut app, 15);
        assert!(!app.proposal_review.decision_in_flight);

        app.proposal_review.set_loading(decided.clone());
        app.show_pending_decision();
        assert!(app.proposal_review.decision_in_flight);

        app.proposal_review
            .set_loading(PathBuf::from("/projects/open/project.json"));
        app.finish_decision(900, decided.clone(), Ok("Proposal p-0001 rejected".into()));
        assert_eq!(app.messages.len(), 1);
        assert!(app.messages[0].text.contains("/projects/decided"));
        assert!(app.messages[0].text.contains("p-0001 rejected"));
        assert!(app.proposal_review.decision_banner.is_none());

        app.proposal_review.set_loading(decided);
        app.show_pending_decision();
        assert!(!app.proposal_review.decision_in_flight);
    }

    #[test]
    fn neon_finding6_reordered_boundaries_do_not_misalign_in_compare_inputs() {
        let dir =
            std::env::temp_dir().join(format!("isogaze-desktop-neon-f6-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (name, reverse) in [("a", false), ("b", true)] {
            let sub = dir.join(name);
            std::fs::create_dir_all(&sub).unwrap();
            let phase07 = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/phase07/mesh")
                .canonicalize()
                .unwrap();
            let cube = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/phase-02/f-cube.vtu")
                .canonicalize()
                .unwrap();
            std::fs::copy(&cube, sub.join("cube.vtu")).unwrap();
            std::fs::copy(phase07.join("pipe.step"), sub.join("pipe.step")).unwrap();
            std::fs::copy(phase07.join("pipe.json"), sub.join("mesh.json")).unwrap();
            let mut case_val: serde_json::Value =
                serde_json::from_str(isogaze_pipeline::Template::LaminarPipe.document()).unwrap();
            if reverse {
                case_val["boundaries"].as_array_mut().unwrap().reverse();
            }
            std::fs::write(
                sub.join("case.json"),
                serde_json::to_vec(&case_val).unwrap(),
            )
            .unwrap();
            let proj_path = sub.join("project.json");
            let mut project = isogaze_core::workflow::default_project_for_source(
                &isogaze_core::workflow::open_source(sub.join("cube.vtu")).unwrap(),
                &proj_path,
            )
            .unwrap();
            project
                .extensions
                .insert(
                    "pipeline",
                    &serde_json::to_string(&serde_json::json!({
                        "version": 1,
                        "mesh": "mesh.json",
                        "case": "case.json",
                        "wall_time_s": 120
                    }))
                    .unwrap(),
                )
                .unwrap();
            project.save_atomic(&proj_path).unwrap();
        }
        let pa = dir.join("a/project.json");
        let pb = dir.join("b/project.json");
        let la = isogaze_core::project::PreviewProject::load_safe(&pa).unwrap();
        let lb = isogaze_core::project::PreviewProject::load_safe(&pb).unwrap();
        let ia = read_inputs(&la.project, &pa).unwrap();
        let ib = read_inputs(&lb.project, &pb).unwrap();
        let diffs = crate::comparison_panel::compare_inputs(&ia, &ib, true);
        assert!(
            diffs.is_empty(),
            "reordering identical boundaries should produce 0 changed inputs, got {diffs:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
