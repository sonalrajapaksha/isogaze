//! Native desktop workbench crate for Isogaze Phase 03 (`03A`/`03B` shell + `03C` hooks).
//!
//! Reuses the Phase 01 `eframe` + `wgpu` + `egui_dock` + AccessKit desktop proof and binds every
//! workspace command to Phase 02 typed [`isogaze_core`] datasets, catalogs, graphs, time series,
//! and atomic [`isogaze_core::publication::PublicationSink`] publication.

pub mod app;
pub mod catalog;
pub mod hooks;
pub mod jobs;
pub mod native_open;
pub mod outline;
pub mod render;
pub mod time;
pub mod workspace;

pub use app::{DesktopApp, DesktopConfig, run_desktop};
pub use hooks::{
    DesktopHooks, HookAction, HookCapabilities, HookContext, NoopHooks, ProjectRestore,
    ProjectSnapshot,
};
