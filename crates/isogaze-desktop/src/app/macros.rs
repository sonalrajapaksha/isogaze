use std::collections::{BTreeMap, VecDeque};

use isogaze_core::{
    filters::{FIRST_FILTER_ID, FilterChain, SavedFilter},
    formats::Format,
    graph::GraphRevision,
    project::PreviewProject,
    sidecar::{read_regular, write_atomic},
};
use serde::{Deserialize, Serialize};

use super::{DesktopApp, Node, NodeId, Operation, Path, PathBuf, RenderQuality, egui};

const MAX_STEPS: usize = 128;
const MAX_FILTERS: usize = 64;
const MAX_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Step {
    source: PathBuf,
    #[serde(default)]
    frame: usize,
    filters: Vec<SavedFilter>,
    #[serde(default)]
    hidden: Vec<u64>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Macro {
    version: u32,
    steps: Vec<Step>,
}

#[derive(Default)]
pub(super) struct MacroState {
    open: bool,
    recording: bool,
    steps: Vec<Step>,
    replay: VecDeque<Step>,
    awaiting_source: Option<Step>,
    awaiting_graph: bool,
    stopped: Option<String>,
    macro_path: String,
    python_path: String,
}

impl MacroState {
    pub(super) fn stop_replay(&mut self) {
        self.replay.clear();
        self.awaiting_source = None;
        self.awaiting_graph = false;
    }

    fn replaying(&self) -> bool {
        self.awaiting_graph || self.awaiting_source.is_some()
    }

    fn document(&self) -> Macro {
        Macro {
            version: 1,
            steps: self.steps.clone(),
        }
    }
}

impl DesktopApp {
    pub(super) fn toggle_macros(&mut self) {
        self.macro_state.open = !self.macro_state.open;
    }

    pub(super) fn show_macro_panel(&mut self, ctx: &egui::Context) {
        if !self.macro_state.open {
            return;
        }
        let mut open = true;
        egui::Window::new("Macros")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-12.0, 52.0))
            .default_width(340.0)
            .show(ctx, |ui| {
                let colors = crate::design::Palette::for_ui(ui);
                ui.horizontal(|ui| {
                    crate::design::emphasis_label(ui, "Macros", crate::design::Metrics::SECTION);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if crate::design::icon_button(
                            ui,
                            crate::design::Icon::Close,
                            "Close Macros",
                            colors,
                            false,
                        )
                        .clicked()
                        {
                            open = false;
                        }
                    });
                });
                ui.separator();
                self.show_macro_controls(ui);
            });
        self.macro_state.open = open;
    }

    fn show_macro_controls(&mut self, ui: &mut egui::Ui) {
        let replaying = self.macro_state.replaying();
        if ui
            .add_enabled(
                !replaying,
                egui::Button::new(if self.macro_state.recording {
                    "Stop recording"
                } else {
                    "Start recording"
                }),
            )
            .clicked()
        {
            self.macro_state.recording = !self.macro_state.recording;
            if self.macro_state.recording {
                self.macro_state.steps.clear();
                self.macro_state.stopped = None;
                self.record_macro_step();
            }
        }
        if replaying && ui.button("Stop replay").clicked() {
            self.macro_state.stop_replay();
        }
        let count = self.macro_state.steps.len();
        ui.label(match count {
            0 => "No recorded steps".into(),
            1 => "1 recorded step".into(),
            _ => format!("{count} recorded steps"),
        });
        if let Some(reason) = &self.macro_state.stopped {
            ui.colored_label(crate::design::Palette::for_ui(ui).fault, reason);
        }
        ui.add_space(8.0);
        let macro_file = ui.label("Macro file");
        ui.add(
            egui::TextEdit::singleline(&mut self.macro_state.macro_path)
                .hint_text("workflow.json")
                .desired_width(340.0),
        )
        .labelled_by(macro_file.id);
        let can_save =
            !self.macro_state.steps.is_empty() && !self.macro_state.macro_path.trim().is_empty();
        if ui
            .add_enabled(can_save, egui::Button::new("Save macro"))
            .clicked()
        {
            let result = serde_json::to_vec_pretty(&self.macro_state.document())
                .map_err(|error| error.to_string())
                .and_then(|bytes| save(&self.macro_state.macro_path, &bytes));
            self.macro_message(result, "Macro saved");
        }
        if ui
            .add_enabled(
                !replaying
                    && !self.macro_state.recording
                    && self.jobs.active_job().is_none()
                    && !self.macro_state.macro_path.trim().is_empty(),
                egui::Button::new("Replay macro"),
            )
            .clicked()
        {
            match read_macro(Path::new(self.macro_state.macro_path.trim())) {
                Ok(document) => {
                    self.macro_state.replay = document.steps.into();
                    self.next_macro_step();
                }
                Err(error) => self.macro_message(Err(error), ""),
            }
        }
        ui.add_space(8.0);
        let python_file = ui.label("Python script");
        ui.add(
            egui::TextEdit::singleline(&mut self.macro_state.python_path)
                .hint_text("workflow.py")
                .desired_width(340.0),
        )
        .labelled_by(python_file.id);
        if ui
            .add_enabled(
                !self.macro_state.steps.is_empty()
                    && !self.macro_state.python_path.trim().is_empty(),
                egui::Button::new("Export Python"),
            )
            .clicked()
        {
            let result = python(&self.macro_state.document())
                .and_then(|text| save(&self.macro_state.python_path, text.as_bytes()));
            self.macro_message(result, "Python script saved");
        }
    }

    fn macro_message(&mut self, result: Result<(), String>, success: &str) {
        self.status_banner = Some(match result {
            Ok(()) => (success.into(), false),
            Err(error) => (error, true),
        });
    }

    pub(super) fn record_macro_step(&mut self) {
        if !self.macro_state.recording {
            return;
        }
        let Some(path) = &self.source_path else {
            return;
        };
        if !supports_source(path) {
            self.stop_recording("a macro cannot open this type of file");
            return;
        }
        let Ok(source) = path.canonicalize() else {
            self.stop_recording("the dataset file was not found");
            return;
        };
        let Some(graph) = self.outline.committed_revision() else {
            return;
        };
        let frame = self
            .time
            .display_state()
            .displayed_index
            .unwrap_or_default();
        let Some(step) = step(source, frame, graph.nodes(), |id| {
            self.outline.is_visible(id)
        }) else {
            self.stop_recording("a filter without exactly one input cannot be recorded");
            return;
        };
        if self.macro_state.steps.last() == Some(&step) {
            return;
        }
        if step.filters.len() > MAX_FILTERS {
            self.stop_recording(&format!("a step can hold at most {MAX_FILTERS} filters"));
        } else if self.macro_state.steps.len() >= MAX_STEPS {
            self.stop_recording(&format!("a macro can hold at most {MAX_STEPS} steps"));
        } else {
            self.macro_state.steps.push(step);
        }
    }

    fn stop_recording(&mut self, reason: &str) {
        self.macro_state.recording = false;
        let message = format!(
            "Recording stopped: {reason}. The last step and later steps are not in the macro."
        );
        self.macro_state.stopped = Some(message.clone());
        self.macro_message(Err(message), "");
    }

    fn next_macro_step(&mut self) {
        let Some(step) = self.macro_state.replay.pop_front() else {
            return;
        };
        if let (Some(path), Some(dataset)) = (&self.source_path, &self.active_dataset)
            && path.canonicalize().ok().as_ref() == Some(&step.source)
        {
            self.apply_macro_step(step, dataset.source_generation);
        } else {
            self.macro_state.awaiting_source = Some(step.clone());
            self.request_open(step.source);
        }
    }

    pub(super) fn resume_macro_source(
        &mut self,
        path: &Path,
        generation: u64,
        default_project: &mut Option<Box<PreviewProject>>,
    ) -> bool {
        let Some(step) = self.macro_state.awaiting_source.take() else {
            return false;
        };
        if path.canonicalize().ok().as_ref() == Some(&step.source) {
            self.source_loaded(default_project.take(), false);
            self.apply_macro_step(step, generation);
            return true;
        }
        self.macro_state.stop_replay();
        false
    }

    fn apply_macro_step(&mut self, step: Step, generation: u64) {
        if step.frame >= self.time.frame_count().max(1) {
            self.macro_state.stop_replay();
            self.macro_message(
                Err("Recorded frame is outside this dataset's timeline".into()),
                "",
            );
            return;
        }
        let graph = nodes(step.filters, generation);
        let ids: Vec<_> = graph.iter().map(|node| node.id).collect();
        self.outline.replace_draft_nodes(graph);
        self.forget_filter_opacities();
        for id in ids {
            self.outline.set_visible(id, !step.hidden.contains(&id.0));
        }
        self.macro_state.awaiting_graph = true;
        if let Some((frame, time, request)) = self.time.request_index(step.frame) {
            self.requested_quality = RenderQuality::Exact;
            self.seek_to_time_frame(frame, time, request, std::time::Duration::ZERO);
        } else {
            self.run_pipeline_with_options(
                RenderQuality::Exact,
                None,
                std::time::Duration::ZERO,
                "Replay macro".into(),
            );
        }
        if self.jobs.active_job().is_none() {
            self.macro_state.stop_replay();
        }
    }

    pub(super) fn advance_macro(&mut self) {
        if std::mem::take(&mut self.macro_state.awaiting_graph) {
            self.next_macro_step();
        }
    }
}

fn supports_source(path: &Path) -> bool {
    matches!(Format::detect(path), Some(format) if !matches!(format, Format::Vtm | Format::Json))
}

fn step(
    source: PathBuf,
    frame: usize,
    nodes: &[Node],
    visible: impl Fn(NodeId) -> bool,
) -> Option<Step> {
    let mut ids = BTreeMap::new();
    for node in nodes {
        let id = if matches!(node.operation, Operation::Source { .. }) {
            1
        } else {
            FIRST_FILTER_ID + ids.values().filter(|&&id| id >= FIRST_FILTER_ID).count() as u64
        };
        ids.insert(node.id, id);
    }
    let filters = nodes
        .iter()
        .filter(|node| !matches!(node.operation, Operation::Source { .. }))
        .map(|node| {
            let [input] = node.inputs.as_slice() else {
                return None;
            };
            Some(SavedFilter {
                id: ids[&node.id],
                input: *ids.get(input)?,
                operation: node.operation.clone(),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let hidden = ids
        .iter()
        .filter_map(|(&node, &id)| (!visible(node)).then_some(id))
        .collect();
    Some(Step {
        source,
        frame,
        filters,
        hidden,
    })
}

fn nodes(filters: Vec<SavedFilter>, generation: u64) -> Vec<Node> {
    let chain = FilterChain {
        nodes: filters,
        ..FilterChain::default()
    };
    std::iter::once(Node {
        id: NodeId(1),
        operation: Operation::Source { generation },
        inputs: vec![],
    })
    .chain(chain.graph_nodes())
    .collect()
}

fn read_macro(path: &Path) -> Result<Macro, String> {
    let bytes = read_regular(path, MAX_BYTES)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "Macro file was not found".to_string())?;
    let document: Macro = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if document.version != 1 || document.steps.is_empty() || document.steps.len() > MAX_STEPS {
        return Err("Unsupported macro version or step count".into());
    }
    for step in &document.steps {
        if !step.source.is_absolute()
            || !supports_source(&step.source)
            || step.filters.len() > MAX_FILTERS
            || step.filters.iter().any(|filter| {
                filter.id < FIRST_FILTER_ID || matches!(filter.operation, Operation::Source { .. })
            })
        {
            return Err("Macro needs an absolute dataset path and valid filters".into());
        }
        GraphRevision::build(1, nodes(step.filters.clone(), 1))
            .and_then(|graph| graph.plan(None).map(|_| ()))
            .map_err(|e| e.to_string())?;
    }
    Ok(document)
}

fn python(document: &Macro) -> Result<String, String> {
    let text = serde_json::to_string_pretty(document).map_err(|e| e.to_string())?;
    let mut script = String::from(
        "import json\nfrom isogaze import Session, replay_macro\n\nmacro = json.loads(\n",
    );
    for line in text.lines() {
        let literal = serde_json::to_string(line).map_err(|error| error.to_string())?;
        script.push_str(&format!("    {literal}\n"));
    }
    script.push_str(")\nwith Session() as session:\n    replay_macro(session, macro)\n");
    Ok(script)
}

fn save(path: &str, bytes: &[u8]) -> Result<(), String> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err("Macro export exceeds 256 KiB".into());
    }
    write_atomic(Path::new(path.trim()), bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macro_retains_filter_links_and_rejects_project_open() {
        let source = std::env::temp_dir().join("mesh.vtu");
        let original = vec![
            Node {
                id: NodeId(3),
                operation: Operation::Source { generation: 2 },
                inputs: vec![],
            },
            Node {
                id: NodeId(8),
                operation: Operation::Surface,
                inputs: vec![NodeId(3)],
            },
        ];
        let step = step(source, 2, &original, |id| id != NodeId(3)).unwrap();
        assert_eq!(step.frame, 2);
        assert_eq!(step.hidden, vec![1]);
        assert_eq!(step.filters[0].input, 1);
        assert_eq!(nodes(step.filters.clone(), 4)[1].inputs, vec![NodeId(1)]);
        let document = Macro {
            version: 1,
            steps: vec![step],
        };
        assert!(python(&document).unwrap().contains("replay_macro"));
        assert!(!supports_source(Path::new("project.json")));
    }
    #[test]
    fn desktop_records_and_replays_a_committed_filter_graph() {
        use crate::app::{DesktopConfig, tests::wait_desktop_idle};
        use std::time::Duration;

        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".into(),
            false,
        );
        let source =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
        app.open_path(source, Duration::ZERO);
        wait_desktop_idle(&mut app, 10);
        app.macro_state.recording = true;
        app.outline.clear_filters();
        app.outline.add_filter(Operation::Surface).unwrap();
        app.run_pipeline_with_options(RenderQuality::Exact, None, Duration::ZERO, "Record".into());
        wait_desktop_idle(&mut app, 10);
        app.macro_state.recording = false;
        assert_eq!(app.macro_state.steps.len(), 1);
        assert_eq!(
            app.macro_state.steps[0].filters[0].operation,
            Operation::Surface
        );
        app.outline.clear_filters();
        app.macro_state.replay = app.macro_state.steps.clone().into();
        app.next_macro_step();
        wait_desktop_idle(&mut app, 10);
        assert!(!app.macro_state.replaying());
        let output = app
            .committed_outputs
            .as_ref()
            .unwrap()
            .output
            .get(&NodeId(FIRST_FILTER_ID))
            .unwrap();
        assert_eq!(output.dataset().unwrap().cells.types.len(), 6);
    }
    #[test]
    fn macro_replay_returns_to_the_recorded_calculix_result_frame() {
        use crate::app::{DesktopConfig, tests::wait_desktop_idle};
        use std::time::Duration;

        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".into(),
            false,
        );
        let source =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/frd/tetra-binary.frd");
        app.open_path(source, Duration::ZERO);
        wait_desktop_idle(&mut app, 10);
        app.macro_state.recording = true;
        let (frame, time, request) = app.time.request_index(1).unwrap();
        app.seek_to_time_frame(frame, time, request, Duration::ZERO);
        wait_desktop_idle(&mut app, 10);
        app.macro_state.recording = false;
        assert_eq!(app.macro_state.steps[0].frame, 1);
        let (frame, time, request) = app.time.request_index(0).unwrap();
        app.seek_to_time_frame(frame, time, request, Duration::ZERO);
        wait_desktop_idle(&mut app, 10);
        app.macro_state.replay = app.macro_state.steps.clone().into();
        app.next_macro_step();
        wait_desktop_idle(&mut app, 10);
        assert!(!app.macro_state.replaying());
        assert_eq!(app.time.display_state().displayed_index, Some(1));
        let field = app
            .active_dataset
            .as_ref()
            .unwrap()
            .field(isogaze_core::Association::Point, "NDTEMP")
            .unwrap();
        assert_eq!(field.values.value_f64(3), Some(35.0));
    }

    fn recording_app() -> DesktopApp {
        let mut app = crate::app::inside::tests::opened("f-cube.vtu");
        app.macro_state.recording = true;
        app
    }

    fn commit(app: &mut DesktopApp, label: &str) {
        app.run_pipeline_with_options(
            RenderQuality::Exact,
            None,
            std::time::Duration::ZERO,
            label.into(),
        );
        crate::app::tests::wait_desktop_idle(app, 20);
    }

    #[test]
    fn a_full_macro_stops_the_recording_and_says_so() {
        let mut app = recording_app();
        app.record_macro_step();
        let first = app.macro_state.steps[0].clone();
        for frame in 1..MAX_STEPS {
            app.macro_state.steps.push(Step {
                frame,
                ..first.clone()
            });
        }
        app.outline.add_filter(Operation::Surface).unwrap();
        commit(&mut app, "one more");
        assert!(!app.macro_state.recording);
        assert_eq!(app.macro_state.steps.len(), MAX_STEPS);
        let (message, is_error) = app.status_banner.clone().unwrap();
        assert!(is_error && message.contains("128 steps"), "{message}");
    }

    #[test]
    fn a_step_with_too_many_filters_stops_the_recording_and_says_so() {
        let mut app = recording_app();
        app.outline.clear_filters();
        for _ in 0..65 {
            app.outline.select_node(NodeId(1));
            app.outline.add_filter(Operation::Surface).unwrap();
        }
        commit(&mut app, "too many");
        assert!(!app.macro_state.recording);
        let (message, is_error) = app.status_banner.clone().unwrap();
        assert!(is_error && message.contains("64 filters"), "{message}");
    }
}
