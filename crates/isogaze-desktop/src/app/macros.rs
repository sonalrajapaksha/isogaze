use std::collections::{BTreeMap, VecDeque};
use std::io::Read;

use isogaze_core::{
    filters::{FIRST_FILTER_ID, FilterChain, SavedFilter},
    formats::Format,
    graph::GraphRevision,
    sidecar::write_atomic,
};
use serde::{Deserialize, Serialize};

use super::{DesktopApp, Node, NodeId, Operation, Path, PathBuf, RenderQuality, egui};

const MAX_STEPS: usize = 128;
const MAX_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Step {
    source: PathBuf,
    filters: Vec<SavedFilter>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Macro {
    version: u32,
    steps: Vec<Step>,
}

#[derive(Default)]
pub(super) struct MacroState {
    recording: bool,
    steps: Vec<Step>,
    replay: VecDeque<Step>,
    awaiting_source: Option<Step>,
    awaiting_graph: bool,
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
    pub(super) fn show_macros(&mut self, ui: &mut egui::Ui) {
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
                self.record_macro_step();
            }
        }
        if replaying && ui.button("Stop replay").clicked() {
            self.macro_state.stop_replay();
        }
        ui.label(format!("{} recorded steps", self.macro_state.steps.len()));
        ui.horizontal(|ui| {
            ui.label("Macro file");
            ui.add(
                egui::TextEdit::singleline(&mut self.macro_state.macro_path)
                    .hint_text("workflow.json")
                    .desired_width(180.0),
            );
        });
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
        ui.horizontal(|ui| {
            ui.label("Python script");
            ui.add(
                egui::TextEdit::singleline(&mut self.macro_state.python_path)
                    .hint_text("workflow.py")
                    .desired_width(180.0),
            );
        });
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
        if !self.macro_state.recording || self.macro_state.steps.len() >= MAX_STEPS {
            return;
        }
        let Some(source) = self
            .source_path
            .as_ref()
            .filter(|path| supports_source(path))
            .and_then(|path| path.canonicalize().ok())
        else {
            return;
        };
        let Some(graph) = self.outline.committed_revision() else {
            return;
        };
        let Some(step) = step(source, graph.nodes()) else {
            return;
        };
        if self.macro_state.steps.last() != Some(&step) {
            self.macro_state.steps.push(step);
        }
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

    pub(super) fn resume_macro_source(&mut self, path: &Path, generation: u64) -> bool {
        let Some(step) = self.macro_state.awaiting_source.take() else {
            return false;
        };
        if path.canonicalize().ok().as_ref() == Some(&step.source) {
            self.source_loaded(None);
            self.apply_macro_step(step, generation);
            return true;
        }
        self.macro_state.stop_replay();
        false
    }

    fn apply_macro_step(&mut self, step: Step, generation: u64) {
        let graph = nodes(step.filters, generation);
        self.outline.replace_draft_nodes(graph);
        self.macro_state.awaiting_graph = true;
        self.run_pipeline_with_options(
            RenderQuality::Exact,
            None,
            std::time::Duration::ZERO,
            "Replay macro".into(),
        );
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
    matches!(Format::detect(path), Some(format) if !matches!(format, Format::Pvd | Format::Vtm | Format::Json))
}

fn step(source: PathBuf, nodes: &[Node]) -> Option<Step> {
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
    Some(Step { source, filters })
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
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(MAX_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("Macro file exceeds 256 KiB".into());
    }
    let document: Macro = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if document.version != 1 || document.steps.is_empty() || document.steps.len() > MAX_STEPS {
        return Err("Unsupported macro version or step count".into());
    }
    for step in &document.steps {
        if !step.source.is_absolute()
            || !supports_source(&step.source)
            || step.filters.len() > 64
            || step.filters.iter().any(|filter| {
                filter.id < FIRST_FILTER_ID || matches!(filter.operation, Operation::Source { .. })
            })
        {
            return Err("Macro needs an absolute static dataset path and valid filters".into());
        }
        GraphRevision::build(1, nodes(step.filters.clone(), 1))
            .and_then(|graph| graph.plan(None).map(|_| ()))
            .map_err(|e| e.to_string())?;
    }
    Ok(document)
}

fn python(document: &Macro) -> Result<String, String> {
    let text = serde_json::to_string_pretty(document).map_err(|e| e.to_string())?;
    let literal = serde_json::to_string(&text).map_err(|e| e.to_string())?;
    Ok(format!(
        "import json\nfrom isogaze import Session, replay_macro\n\nmacro = json.loads({literal})\nwith Session() as session:\n    replay_macro(session, macro)\n"
    ))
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
        let step = step(source, &original).unwrap();
        assert_eq!(step.filters[0].input, 1);
        assert_eq!(nodes(step.filters.clone(), 4)[1].inputs, vec![NodeId(1)]);
        let document = Macro {
            version: 1,
            steps: vec![step],
        };
        assert!(python(&document).unwrap().contains("replay_macro"));
        assert!(!supports_source(Path::new("project.json")));
    }
}
