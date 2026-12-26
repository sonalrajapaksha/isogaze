use egui_dock::{DockState, NodeIndex};

use crate::workspace::DockPane;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum WorkArea {
    Model,
    SetUp,
    #[default]
    Results,
    Review,
}

impl WorkArea {
    pub(crate) const ALL: [Self; 4] = [Self::Model, Self::SetUp, Self::Results, Self::Review];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Model => "Model",
            Self::SetUp => "Set up",
            Self::Results => "Results",
            Self::Review => "Review",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SetUpTab {
    #[default]
    Status,
    Convergence,
    Materials,
    Catalog,
    Export,
}

impl SetUpTab {
    pub(crate) const ALL: [Self; 5] = [
        Self::Status,
        Self::Convergence,
        Self::Materials,
        Self::Catalog,
        Self::Export,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Status => "Project & Run",
            Self::Convergence => "Convergence",
            Self::Materials => "Materials",
            Self::Catalog => "Data & Blocks",
            Self::Export => "Export",
        }
    }

    pub(crate) fn from_pane(pane: DockPane) -> Option<Self> {
        match pane {
            DockPane::PipelineStatus => Some(Self::Status),
            DockPane::ConvergenceAssistant => Some(Self::Convergence),
            DockPane::Catalog => Some(Self::Catalog),
            DockPane::Analysis => Some(Self::Export),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ReviewTab {
    #[default]
    Evidence,
    Comparison,
    Agent,
    Requirements,
    Capabilities,
}

impl ReviewTab {
    pub(crate) const ALL: [Self; 5] = [
        Self::Evidence,
        Self::Comparison,
        Self::Agent,
        Self::Requirements,
        Self::Capabilities,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Evidence => "Verification",
            Self::Comparison => "Comparison",
            Self::Agent => "Agent Review",
            Self::Requirements => "Requirements",
            Self::Capabilities => "Capabilities",
        }
    }

    pub(crate) fn from_pane(pane: DockPane) -> Option<Self> {
        match pane {
            DockPane::VerificationReport => Some(Self::Evidence),
            DockPane::IterationComparison => Some(Self::Comparison),
            DockPane::AgentReview => Some(Self::Agent),
            DockPane::Requirements => Some(Self::Requirements),
            DockPane::Capabilities => Some(Self::Capabilities),
            _ => None,
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct AreaState {
    pub(crate) active: WorkArea,
    pub(crate) setup_tab: SetUpTab,
    pub(crate) review_tab: ReviewTab,
    pub(crate) right_drawer_open: bool,
    pub(crate) right_drawer_tab: ReviewTab,
}

impl AreaState {
    pub(crate) fn focus_pane(&mut self, pane: DockPane, dock_state: &mut DockState<DockPane>) {
        match pane {
            DockPane::PipelineStatus
            | DockPane::ConvergenceAssistant
            | DockPane::Catalog
            | DockPane::Analysis => {
                self.active = WorkArea::SetUp;
                if let Some(tab) = SetUpTab::from_pane(pane) {
                    self.setup_tab = tab;
                }
            }
            DockPane::VerificationReport
            | DockPane::IterationComparison
            | DockPane::AgentReview
            | DockPane::Requirements
            | DockPane::Capabilities => {
                self.active = WorkArea::Review;
                if let Some(tab) = ReviewTab::from_pane(pane) {
                    self.review_tab = tab;
                }
            }
            DockPane::Plot => {
                self.active = WorkArea::Results;
                open_chart_split(dock_state);
            }
            DockPane::Viewport => {
                self.active = WorkArea::Results;
                if let Some(path) = dock_state.find_tab(&DockPane::Viewport) {
                    let _ = dock_state.set_active_tab(path);
                }
            }
            DockPane::Pipeline | DockPane::Inspector => {
                self.active = WorkArea::Results;
                if let Some(path) = dock_state.find_tab(&pane) {
                    let _ = dock_state.set_active_tab(path);
                } else if let Some(path) = dock_state.find_tab(&DockPane::Pipeline) {
                    let _ = dock_state.set_active_tab(path);
                }
            }
        }
    }
}

pub(crate) fn chart_split_open(dock_state: &DockState<DockPane>) -> bool {
    dock_state.find_tab(&DockPane::Plot).is_some()
}

pub(crate) fn open_chart_split(dock_state: &mut DockState<DockPane>) {
    if let Some(path) = dock_state.find_tab(&DockPane::Plot) {
        let _ = dock_state.set_active_tab(path);
        return;
    }
    if let Some(viewport) = dock_state.find_tab(&DockPane::Viewport) {
        let surface = viewport.surface;
        let node = viewport.node;
        dock_state[surface].split_below(node, 0.62, vec![DockPane::Plot]);
    } else {
        dock_state
            .main_surface_mut()
            .split_below(NodeIndex::root(), 0.62, vec![DockPane::Plot]);
    }
}

pub(crate) fn close_chart_split(dock_state: &mut DockState<DockPane>) {
    if let Some(path) = dock_state.find_tab(&DockPane::Plot) {
        dock_state.remove_tab(path);
    }
}

pub(crate) fn toggle_chart_split(dock_state: &mut DockState<DockPane>) {
    if chart_split_open(dock_state) {
        close_chart_split(dock_state);
    } else {
        open_chart_split(dock_state);
    }
}
