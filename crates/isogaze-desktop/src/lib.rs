//! Native desktop workbench crate for Isogaze Phase 03 (`03A`/`03B` shell + `03C` workflow bridge).
//!
//! Reuses the Phase 01 `eframe` + `wgpu` + `egui_dock` + AccessKit desktop proof and binds every
//! workspace command to shared [`isogaze_core`] datasets, catalogs, graphs, time series,
//! atomic [`isogaze_core::publication::PublicationSink`] publication, project persistence, and
//! exact CSV/SVG/PNG exports.

pub mod app;
pub mod capability_panel;
pub mod catalog;
pub mod comparison_panel;
pub mod convergence_assistant;
pub mod design;
mod graph_room;
pub mod hooks;
pub mod jobs;
pub mod material_panel;
pub mod multiblock_browser;
pub mod native_open;
pub mod notices;
pub mod outline;
pub mod pipeline_status_panel;
pub mod product_panel;
pub mod project_persistence;
pub mod project_review;
pub mod proposal_review_panel;
pub mod quit;
pub use isogaze_render as render;
pub mod review_text;
pub mod session;
mod source_watch;
pub mod structural_outputs;
pub mod studio;
pub mod time;
pub mod verification_panel;
pub mod view_jobs;
pub mod watcher;
pub mod workflow_bridge;
pub mod workspace;

pub use app::{DesktopApp, DesktopConfig, run_desktop};
pub use hooks::{
    DesktopHooks, ExportRequest, HookAction, HookCapabilities, HookContext, NoopHooks,
};
pub use workflow_bridge::CoreWorkflowHooks;

mod solve_resources;
