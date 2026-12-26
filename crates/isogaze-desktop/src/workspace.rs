//! Dockable workspace layout presets, stable panel IDs, theme preferences, and command palette.
//!
//! Follows `docs/design/workspace.md` and `docs/design/layouts.md`:
//! - Stable panel IDs (`isogaze.panel.*`) persist across layout switches.
//! - Constrained window layout keeps the central 3D viewport prominent and collapses side panels
//!   into labeled tabs.

use egui_dock::{DockState, NodeIndex};

/// Stable dockable surfaces in the Phase 03 desktop shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DockPane {
    Catalog,
    Pipeline,
    PipelineStatus,
    ConvergenceAssistant,
    Viewport,
    Inspector,
    Plot,
    Analysis,
    VerificationReport,
    IterationComparison,
    AgentReview,
    Requirements,
    Capabilities,
}

impl DockPane {
    pub const ALL: [Self; 13] = [
        Self::Catalog,
        Self::Pipeline,
        Self::PipelineStatus,
        Self::ConvergenceAssistant,
        Self::Viewport,
        Self::Inspector,
        Self::Plot,
        Self::Analysis,
        Self::VerificationReport,
        Self::IterationComparison,
        Self::AgentReview,
        Self::Requirements,
        Self::Capabilities,
    ];

    pub fn stable_id(self) -> &'static str {
        match self {
            Self::Catalog => "isogaze.panel.catalog",
            Self::Pipeline => "isogaze.panel.pipeline",
            Self::PipelineStatus => "isogaze.panel.pipeline_status",
            Self::ConvergenceAssistant => "isogaze.panel.convergence_assistant",
            Self::Viewport => "isogaze.panel.viewport",
            Self::Inspector => "isogaze.panel.inspector",
            Self::Plot => "isogaze.panel.plot",
            Self::Analysis => "isogaze.panel.analysis",
            Self::VerificationReport => "isogaze.panel.verification_report",
            Self::IterationComparison => "isogaze.panel.iteration_comparison",
            Self::AgentReview => "isogaze.panel.agent_review",
            Self::Requirements => "isogaze.panel.requirements",
            Self::Capabilities => "isogaze.panel.capabilities",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Catalog => "Catalog",
            Self::Pipeline => "Pipeline",
            Self::PipelineStatus => "Pipeline Status",
            Self::ConvergenceAssistant => "Convergence Assistant",
            Self::Viewport => "3D Viewport",
            Self::Inspector => "Inspector",
            Self::Plot => "Plot",
            Self::Analysis => "Analysis & Export",
            Self::VerificationReport => "Verification Report",
            Self::IterationComparison => "Iteration Comparison",
            Self::AgentReview => "Agent Review",
            Self::Requirements => "Requirements",
            Self::Capabilities => "Capabilities",
        }
    }
}

/// Named docking layouts matching `docs/design/layouts.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutPreset {
    Workstation,
    DefaultSplit,
    BottomInspector,
    CompactConstrained,
}

impl LayoutPreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::Workstation => "Workstation",
            Self::DefaultSplit => "Default 3-Column",
            Self::BottomInspector => "Bottom Inspector",
            Self::CompactConstrained => "Compact Tabbed",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Workstation => Self::DefaultSplit,
            Self::DefaultSplit => Self::BottomInspector,
            Self::BottomInspector => Self::CompactConstrained,
            Self::CompactConstrained => Self::Workstation,
        }
    }
}

/// Builds a [`DockState<DockPane>`] for `preset`.
pub fn build_dock_state(preset: LayoutPreset) -> DockState<DockPane> {
    match preset {
        LayoutPreset::Workstation => {
            let mut ds = DockState::new(vec![DockPane::Viewport]);
            let tree = ds.main_surface_mut();
            let [right, left] = tree.split_left(NodeIndex::root(), 0.21, vec![DockPane::Pipeline]);
            tree[left].set_tab_bar_hidden(true);
            tree[right].set_tab_bar_hidden(true);
            ds
        }
        LayoutPreset::DefaultSplit => {
            let center = vec![
                DockPane::Viewport,
                DockPane::Plot,
                DockPane::PipelineStatus,
                DockPane::ConvergenceAssistant,
                DockPane::VerificationReport,
                DockPane::IterationComparison,
                DockPane::AgentReview,
                DockPane::Requirements,
                DockPane::Capabilities,
            ];
            let mut ds = DockState::new(center);
            let tree = ds.main_surface_mut();
            let [center, _] = tree.split_left(
                NodeIndex::root(),
                0.20,
                vec![DockPane::Catalog, DockPane::Pipeline],
            );
            tree.split_right(center, 0.76, vec![DockPane::Inspector, DockPane::Analysis]);
            ds
        }
        LayoutPreset::BottomInspector => {
            let mut ds = DockState::new(vec![
                DockPane::Viewport,
                DockPane::Plot,
                DockPane::PipelineStatus,
                DockPane::ConvergenceAssistant,
                DockPane::VerificationReport,
                DockPane::IterationComparison,
                DockPane::AgentReview,
                DockPane::Requirements,
                DockPane::Capabilities,
            ]);
            let tree = ds.main_surface_mut();
            let [center, _left] = tree.split_left(
                NodeIndex::root(),
                0.20,
                vec![DockPane::Catalog, DockPane::Pipeline],
            );
            let [_top, _bottom] =
                tree.split_below(center, 0.66, vec![DockPane::Inspector, DockPane::Analysis]);
            ds
        }
        LayoutPreset::CompactConstrained => DockState::new(vec![
            DockPane::Viewport,
            DockPane::Catalog,
            DockPane::Pipeline,
            DockPane::PipelineStatus,
            DockPane::ConvergenceAssistant,
            DockPane::VerificationReport,
            DockPane::IterationComparison,
            DockPane::AgentReview,
            DockPane::Requirements,
            DockPane::Capabilities,
            DockPane::Inspector,
            DockPane::Plot,
            DockPane::Analysis,
        ]),
    }
}

/// User theme preference (`docs/design/workspace.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemePreference {
    Dark,
    Light,
    System,
}

impl ThemePreference {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::System => "System",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::System,
            Self::System => Self::Dark,
        }
    }
}

/// Palette commands executable from the keyboard command palette (`Ctrl/Cmd+K`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteCommand {
    OpenDialog,
    OpenNativePicker,
    SaveProject,
    ReopenProject,
    ExportExact,
    SavePictureOrVideo,
    OpenMacros,
    AddSurfaceFilter,
    AddSliceFilter,
    AddClipFilter,
    AddBoxClipFilter,
    AddSphereClipFilter,
    AddContourFilter,
    AddThresholdFilter,
    AddStreamlinesFilter,
    AddCalculatorFilter,
    AddDerivativeFilter,
    AddDivergenceFilter,
    AddVorticityFilter,
    AddQCriterionFilter,
    AddCellToPointFilter,
    AddPointToCellFilter,
    AddIntegrateFilter,
    AddWarpVectorFilter,
    AddWarpScalarFilter,
    AddProbeFilter,
    RunExactGraph,
    RunExactWorkflow,
    RunPreviewGraph,
    CancelActiveJob,
    UndoGraph,
    RedoGraph,
    CycleActiveField,
    ToggleVelocityGlyphs,
    ToggleQualityMode,
    ToggleCameraMode,
    ResetCamera,
    PickCenterCell,
    StepTimeForward,
    StepTimeBackward,
    TogglePlayback,
    CycleDockLayout,
    ToggleTasksDrawer,
    CycleTheme,
    FocusPipelineStatus,
    FocusConvergenceAssistant,
    FocusVerificationReport,
    FocusIterationComparison,
    FocusAgentReview,
}

#[derive(Debug, Clone, Copy)]
pub struct CommandPaletteEntry {
    pub command: PaletteCommand,
    pub label: &'static str,
    pub shortcut: &'static str,
    pub keywords: &'static str,
}

pub const COMMAND_PALETTE_ENTRIES: &[CommandPaletteEntry] = &[
    CommandPaletteEntry {
        command: PaletteCommand::OpenDialog,
        label: "Open Dataset Dialog",
        shortcut: "Ctrl/Cmd+O",
        keywords: "open file vtu pvd load import",
    },
    CommandPaletteEntry {
        command: PaletteCommand::OpenNativePicker,
        label: "Open via Native OS File Picker",
        shortcut: "",
        keywords: "native picker finder explorer browse",
    },
    CommandPaletteEntry {
        command: PaletteCommand::SaveProject,
        label: "Save Project",
        shortcut: "Ctrl/Cmd+S",
        keywords: "save project json persist atomic",
    },
    CommandPaletteEntry {
        command: PaletteCommand::ReopenProject,
        label: "Reopen Saved Project (.isogaze.json)",
        shortcut: "",
        keywords: "reopen load project json restore",
    },
    CommandPaletteEntry {
        command: PaletteCommand::ExportExact,
        label: "Export Exact Artifacts (CSV / SVG / PNG)",
        shortcut: "",
        keywords: "export exact csv svg png figure",
    },
    CommandPaletteEntry {
        command: PaletteCommand::SavePictureOrVideo,
        label: "Save Picture or Video…",
        shortcut: "",
        keywords: "picture screenshot png video movie gif mp4 export image",
    },
    CommandPaletteEntry {
        command: PaletteCommand::OpenMacros,
        label: "Open Macros",
        shortcut: "",
        keywords: "macro record replay python automation",
    },
    CommandPaletteEntry {
        command: PaletteCommand::AddSurfaceFilter,
        label: "Add Filter: Extract Surface",
        shortcut: "",
        keywords: "filter surface boundary shell",
    },
    CommandPaletteEntry {
        command: PaletteCommand::AddSliceFilter,
        label: "Add Filter: Slice Plane",
        shortcut: "",
        keywords: "filter slice plane cut cross-section",
    },
    CommandPaletteEntry {
        command: PaletteCommand::AddClipFilter,
        label: "Add Filter: Clip Plane",
        shortcut: "",
        keywords: "filter clip cut trim plane",
    },
    CommandPaletteEntry {
        command: PaletteCommand::AddBoxClipFilter,
        label: "Add Filter: Box Clip",
        shortcut: "",
        keywords: "filter clip box region cut",
    },
    CommandPaletteEntry {
        command: PaletteCommand::AddSphereClipFilter,
        label: "Add Filter: Sphere Clip",
        shortcut: "",
        keywords: "filter clip sphere ball cut",
    },
    CommandPaletteEntry {
        command: PaletteCommand::AddContourFilter,
        label: "Add Filter: Isosurface Contour",
        shortcut: "",
        keywords: "filter contour iso level",
    },
    CommandPaletteEntry {
        command: PaletteCommand::AddThresholdFilter,
        label: "Add Filter: Cell Threshold",
        shortcut: "",
        keywords: "filter threshold mask range",
    },
    CommandPaletteEntry {
        command: PaletteCommand::AddStreamlinesFilter,
        label: "Add Filter: Streamlines",
        shortcut: "",
        keywords: "filter streamlines flow velocity trace inlet",
    },
    CommandPaletteEntry {
        command: PaletteCommand::AddCalculatorFilter,
        label: "Add Filter: Field Calculator",
        shortcut: "",
        keywords: "filter calculator formula expression compute math",
    },
    CommandPaletteEntry {
        command: PaletteCommand::AddDerivativeFilter,
        label: "Add Filter: Gradient",
        shortcut: "",
        keywords: "filter derivative gradient slope",
    },
    CommandPaletteEntry {
        command: PaletteCommand::AddDivergenceFilter,
        label: "Add Filter: Divergence",
        shortcut: "",
        keywords: "filter derivative divergence div",
    },
    CommandPaletteEntry {
        command: PaletteCommand::AddVorticityFilter,
        label: "Add Filter: Vorticity",
        shortcut: "",
        keywords: "filter derivative vorticity curl swirl",
    },
    CommandPaletteEntry {
        command: PaletteCommand::AddQCriterionFilter,
        label: "Add Filter: Q-criterion",
        shortcut: "",
        keywords: "filter derivative q-criterion vortex",
    },
    CommandPaletteEntry {
        command: PaletteCommand::AddCellToPointFilter,
        label: "Add Filter: Convert Cell Values to Points",
        shortcut: "",
        keywords: "filter convert cell to point average smooth",
    },
    CommandPaletteEntry {
        command: PaletteCommand::AddPointToCellFilter,
        label: "Add Filter: Convert Point Values to Cells",
        shortcut: "",
        keywords: "filter convert point to cell average",
    },
    CommandPaletteEntry {
        command: PaletteCommand::AddIntegrateFilter,
        label: "Add Filter: Integrate Variables",
        shortcut: "",
        keywords: "filter integrate integral average volume area flux flow",
    },
    CommandPaletteEntry {
        command: PaletteCommand::AddWarpVectorFilter,
        label: "Add Filter: Warp by Vector (Deformed Shape)",
        shortcut: "",
        keywords: "filter warp vector deformed shape displacement bend",
    },
    CommandPaletteEntry {
        command: PaletteCommand::AddWarpScalarFilter,
        label: "Add Filter: Warp by Scalar",
        shortcut: "",
        keywords: "filter warp scalar displace height",
    },
    CommandPaletteEntry {
        command: PaletteCommand::AddProbeFilter,
        label: "Add Filter: Point Probe",
        shortcut: "",
        keywords: "filter probe sample query",
    },
    CommandPaletteEntry {
        command: PaletteCommand::RunExactGraph,
        label: "Run Pipeline (Exact)",
        shortcut: "Ctrl/Cmd+Enter",
        keywords: "run execute commit exact graph",
    },
    CommandPaletteEntry {
        command: PaletteCommand::RunExactWorkflow,
        label: "Run Workflow (Exact)",
        shortcut: "",
        keywords: "run exact workflow shared analysis export",
    },
    CommandPaletteEntry {
        command: PaletteCommand::RunPreviewGraph,
        label: "Run Pipeline (Preview)",
        shortcut: "",
        keywords: "preview fast decimated draft",
    },
    CommandPaletteEntry {
        command: PaletteCommand::CancelActiveJob,
        label: "Cancel Active Job",
        shortcut: "X",
        keywords: "cancel abort stop job task",
    },
    CommandPaletteEntry {
        command: PaletteCommand::UndoGraph,
        label: "Undo Pipeline Edit",
        shortcut: "Ctrl/Cmd+Z",
        keywords: "undo revert pipeline",
    },
    CommandPaletteEntry {
        command: PaletteCommand::RedoGraph,
        label: "Redo Pipeline Edit",
        shortcut: "Ctrl/Cmd+Shift+Z",
        keywords: "redo pipeline",
    },
    CommandPaletteEntry {
        command: PaletteCommand::CycleActiveField,
        label: "Cycle Active Field (Pressure / Velocity)",
        shortcut: "F",
        keywords: "field pressure velocity scalar vector color",
    },
    CommandPaletteEntry {
        command: PaletteCommand::ToggleVelocityGlyphs,
        label: "Toggle Velocity Glyphs",
        shortcut: "G",
        keywords: "glyph arrows vector velocity",
    },
    CommandPaletteEntry {
        command: PaletteCommand::ToggleQualityMode,
        label: "Toggle Quality Mode (Exact / Preview)",
        shortcut: "M",
        keywords: "quality exact preview decimated",
    },
    CommandPaletteEntry {
        command: PaletteCommand::ToggleCameraMode,
        label: "Toggle Camera Projection (Perspective / Ortho)",
        shortcut: "C",
        keywords: "camera perspective orthographic",
    },
    CommandPaletteEntry {
        command: PaletteCommand::ResetCamera,
        label: "Reset Camera to Bounds",
        shortcut: "R",
        keywords: "camera reset fit bounds",
    },
    CommandPaletteEntry {
        command: PaletteCommand::PickCenterCell,
        label: "Pick Center Cell (Exact f64 Probe)",
        shortcut: "P",
        keywords: "pick probe inspect cell",
    },
    CommandPaletteEntry {
        command: PaletteCommand::StepTimeBackward,
        label: "Time: Step Backward",
        shortcut: "[",
        keywords: "time step previous frame",
    },
    CommandPaletteEntry {
        command: PaletteCommand::StepTimeForward,
        label: "Time: Step Forward",
        shortcut: "]",
        keywords: "time step next frame",
    },
    CommandPaletteEntry {
        command: PaletteCommand::TogglePlayback,
        label: "Time: Play / Pause",
        shortcut: "Space",
        keywords: "time play pause animate",
    },
    CommandPaletteEntry {
        command: PaletteCommand::CycleDockLayout,
        label: "Cycle Dock Layout Preset",
        shortcut: "D",
        keywords: "dock layout split panel",
    },
    CommandPaletteEntry {
        command: PaletteCommand::ToggleTasksDrawer,
        label: "Toggle Tasks & Diagnostics Drawer",
        shortcut: "J",
        keywords: "tasks jobs drawer diagnostics",
    },
    CommandPaletteEntry {
        command: PaletteCommand::CycleTheme,
        label: "Cycle Theme (Dark / Light / System)",
        shortcut: "T",
        keywords: "theme dark light system",
    },
    CommandPaletteEntry {
        command: PaletteCommand::FocusPipelineStatus,
        label: "Show Pipeline Status Panel",
        shortcut: "",
        keywords: "pipeline status stage store revision reuse",
    },
    CommandPaletteEntry {
        command: PaletteCommand::FocusConvergenceAssistant,
        label: "Show Convergence Assistant",
        shortcut: "",
        keywords: "convergence assistant nonlinear stop repair dynamic start inertia refined places",
    },
    CommandPaletteEntry {
        command: PaletteCommand::FocusVerificationReport,
        label: "Show Verification Report Panel",
        shortcut: "",
        keywords: "verification report check verdict pass warn fail",
    },
    CommandPaletteEntry {
        command: PaletteCommand::FocusIterationComparison,
        label: "Show Iteration Comparison Panel",
        shortcut: "",
        keywords: "compare iteration diff baseline candidate",
    },
    CommandPaletteEntry {
        command: PaletteCommand::FocusAgentReview,
        label: "Show Agent Activity & Proposal Review Panel",
        shortcut: "",
        keywords: "agent activity proposal approve reject journal",
    },
];

/// Filters [`COMMAND_PALETTE_ENTRIES`] by case-insensitive substring match.
pub fn filter_palette_commands(query: &str) -> Vec<&'static CommandPaletteEntry> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return COMMAND_PALETTE_ENTRIES.iter().collect();
    }
    COMMAND_PALETTE_ENTRIES
        .iter()
        .filter(|entry| {
            entry.label.to_ascii_lowercase().contains(&q)
                || entry.keywords.contains(&q)
                || entry.shortcut.to_ascii_lowercase().contains(&q)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_layout_presets_retain_expected_dock_panes() {
        let ws = build_dock_state(LayoutPreset::Workstation);
        assert_eq!(ws.iter_all_tabs().count(), 2);
        assert!(ws.find_tab(&DockPane::Viewport).is_some());
        assert!(ws.find_tab(&DockPane::Pipeline).is_some());
        for preset in [
            LayoutPreset::DefaultSplit,
            LayoutPreset::BottomInspector,
            LayoutPreset::CompactConstrained,
        ] {
            let ds = build_dock_state(preset);
            assert_eq!(ds.iter_all_tabs().count(), DockPane::ALL.len());
        }
    }

    #[test]
    fn command_palette_matches_pressure_and_slice() {
        assert!(
            filter_palette_commands("velocity")
                .iter()
                .any(|c| c.command == PaletteCommand::CycleActiveField)
        );
        assert!(
            filter_palette_commands("slice")
                .iter()
                .any(|c| c.command == PaletteCommand::AddSliceFilter)
        );
        assert!(
            filter_palette_commands("export")
                .iter()
                .any(|c| c.command == PaletteCommand::ExportExact)
        );
        assert!(
            filter_palette_commands("run exact")
                .iter()
                .any(|c| c.command == PaletteCommand::RunExactWorkflow)
        );
        assert!(
            filter_palette_commands("save")
                .iter()
                .any(|c| c.command == PaletteCommand::SaveProject)
        );
        assert!(
            filter_palette_commands("reopen")
                .iter()
                .any(|c| c.command == PaletteCommand::ReopenProject)
        );
        assert!(
            filter_palette_commands("picture")
                .iter()
                .any(|c| c.command == PaletteCommand::SavePictureOrVideo)
        );
        assert!(
            filter_palette_commands("video")
                .iter()
                .any(|c| c.command == PaletteCommand::SavePictureOrVideo)
        );
    }
}
