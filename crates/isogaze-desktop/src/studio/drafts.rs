use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use isogaze_pipeline::draft::{DraftRecord, DraftState, Iteration, Part};
use serde_json::Value;

use super::model::{DOCUMENT_FILE, number, words};

const DRAFT_FILE: &str = "draft.json";
const STOP_FILE: &str = "stop";
const MOST_BYTES: u64 = 4 * 1024 * 1024;
const MOST_REQUEST_BYTES: usize = 4_000;
const MOST_ITERATIONS: usize = 1_000;

#[derive(Debug)]
pub struct Draft {
    pub id: String,
    pub directory: PathBuf,
    pub record: DraftRecord,
    pub stop_requested: bool,
    pub iterations: Vec<Iteration>,
    pub proposed: Option<usize>,
    pub unreadable: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    Waiting,
    Working,
    Stopping,
    Stopped,
    Finished,
}

impl Draft {
    pub fn progress(&self) -> Progress {
        match self.record.state {
            DraftState::Finished => Progress::Finished,
            DraftState::Stopped => Progress::Stopped,
            DraftState::Running if self.stop_requested => Progress::Stopping,
            DraftState::Running if self.iterations.is_empty() => Progress::Waiting,
            DraftState::Running => Progress::Working,
        }
    }

    pub fn shape_path(&self, iteration: usize) -> Option<PathBuf> {
        let path = self
            .directory
            .join(iteration.to_string())
            .join(DOCUMENT_FILE);
        path.is_file().then_some(path)
    }

    pub fn request_stop(&mut self) -> io::Result<()> {
        match File::create_new(self.directory.join(STOP_FILE)) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error),
            _ => {}
        }
        self.stop_requested = true;
        Ok(())
    }
}

pub fn folder(project: &Path) -> PathBuf {
    let mut name = project.file_name().unwrap_or_default().to_owned();
    name.push(".drafts");
    project.with_file_name(name)
}

pub fn create(project: &Path, request: &str) -> Result<String, String> {
    let request = request.trim();
    if request.is_empty() {
        return Err("Describe the part or the change first.".into());
    }
    if request.len() > MOST_REQUEST_BYTES {
        return Err(format!(
            "The request is longer than {MOST_REQUEST_BYTES} bytes. Shorten it."
        ));
    }
    let failed = |error: io::Error| format!("The draft could not be created: {error}");
    let folder = folder(project);
    fs::create_dir_all(&folder).map_err(failed)?;
    for number in 1.. {
        let id = format!("draft-{number:04}");
        let directory = folder.join(&id);
        match fs::create_dir(&directory) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            result => result.map_err(failed)?,
        }
        let record = DraftRecord {
            charged_ms: None,
            request: request.to_owned(),
            state: DraftState::Running,
            proposal_id: None,
            start: None,
        };
        let part = directory.join(".draft.json.part");
        let mut file = File::create_new(&part).map_err(failed)?;
        serde_json::to_writer_pretty(&mut file, &record).map_err(|error| failed(error.into()))?;
        file.flush()
            .and_then(|()| file.sync_all())
            .map_err(failed)?;
        fs::rename(&part, directory.join(DRAFT_FILE)).map_err(failed)?;
        return Ok(id);
    }
    unreachable!("the draft numbers never end")
}

pub fn proposed_iteration(id: &str, rationale: &str, count: usize) -> Option<usize> {
    let number = rationale
        .strip_prefix(&format!("Draft {id}, iteration "))?
        .split_once(". ")?
        .0;
    number.parse::<usize>().ok().filter(|index| *index < count)
}

pub fn refresh(project: &Path, drafts: &mut Vec<Draft>) -> Result<bool, String> {
    let folder = folder(project);
    let mut ids = Vec::new();
    match fs::read_dir(&folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("Could not read {}: {error}", folder.display())),
        Ok(entries) => ids.extend(
            entries
                .flatten()
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                .filter_map(|entry| entry.file_name().into_string().ok())
                .filter(|id| folder.join(id).join(DRAFT_FILE).is_file()),
        ),
    }
    ids.sort_unstable();
    let mut changed = false;
    drafts.retain(|draft| {
        let kept = draft.directory.parent() == Some(&*folder) && ids.contains(&draft.id);
        changed |= !kept;
        kept
    });
    for id in ids {
        let directory = folder.join(&id);
        let record = match read_json::<DraftRecord>(&directory.join(DRAFT_FILE)) {
            Ok(record) => record,
            Err(error) => {
                if let Some(draft) = drafts.iter_mut().find(|draft| draft.id == id) {
                    draft.unreadable = Some(error);
                }
                continue;
            }
        };
        let at = drafts
            .iter()
            .position(|draft| draft.id == id)
            .unwrap_or_else(|| {
                changed = true;
                drafts.push(Draft {
                    id,
                    record: record.clone(),
                    stop_requested: false,
                    iterations: Vec::new(),
                    proposed: None,
                    unreadable: None,
                    directory,
                });
                drafts.len() - 1
            });
        let draft = &mut drafts[at];
        let stop_requested = draft.directory.join(STOP_FILE).exists();
        changed |= draft.record != record || draft.stop_requested != stop_requested;
        if draft.record.proposal_id != record.proposal_id {
            draft.proposed = None;
        }
        draft.record = record;
        draft.stop_requested = stop_requested;
        draft.unreadable = None;
        while draft.iterations.len() < MOST_ITERATIONS {
            let path = draft
                .directory
                .join(format!("{}.json", draft.iterations.len()));
            if !path.is_file() {
                break;
            }
            match read_json(&path) {
                Ok(iteration) => {
                    draft.iterations.push(iteration);
                    changed = true;
                }
                Err(error) => {
                    draft.unreadable = Some(error);
                    break;
                }
            }
        }
        if draft.proposed.is_none()
            && let Some(id) = &draft.record.proposal_id
        {
            draft.proposed = isogaze_pipeline::ProposalStore::new(project)
                .ok()
                .and_then(|store| store.read(&id.parse().ok()?).ok())
                .and_then(|proposal| {
                    proposed_iteration(&draft.id, &proposal.rationale, draft.iterations.len())
                });
        }
    }
    drafts.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(changed)
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let failed =
        |error: &dyn std::fmt::Display| format!("Could not read {}: {error}", path.display());
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MOST_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|error| failed(&error))?;
    if bytes.len() as u64 > MOST_BYTES {
        return Err(failed(&"the file is larger than 4 MiB"));
    }
    serde_json::from_slice(&bytes).map_err(|error| failed(&error))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    pub what: String,
    pub before: String,
    pub after: String,
}

pub fn differences(before: &Part, after: &Part) -> Vec<Difference> {
    let mut found = Vec::new();
    let mut add = |what: String, before: String, after: String| {
        if before != after {
            found.push(Difference {
                what,
                before,
                after,
            });
        }
    };
    let names = before.parameters.keys().chain(after.parameters.keys());
    for name in names.collect::<std::collections::BTreeSet<_>>() {
        let shown = |part: &Part| {
            part.parameters
                .get(name)
                .map_or_else(none, |it| format!("{} {}", number(it.value), it.unit))
        };
        add(words(name), shown(before), shown(after));
    }
    let features = |part: &Part| -> Vec<(String, String)> {
        part.features
            .iter()
            .map(|it| (it.name.clone(), it.source.trim().to_owned()))
            .collect()
    };
    let regions =
        |part: &Part| -> Vec<(String, String)> { part.regions.clone().into_iter().collect() };
    for (kind, before, after) in [
        ("Feature", features(before), features(after)),
        ("Region", regions(before), regions(after)),
    ] {
        let mut names: Vec<_> = before.iter().chain(&after).map(|(name, _)| name).collect();
        names.sort_unstable();
        names.dedup();
        for name in names {
            let shown = |list: &[(String, String)]| {
                list.iter()
                    .find(|(own, _)| own == name)
                    .map_or_else(none, |(_, source)| source.clone())
            };
            add(format!("{kind} {name}"), shown(&before), shown(&after));
        }
    }
    if before.source != after.source {
        let lines = |part: &Part| format!("{} lines", part.source.lines().count());
        found.push(Difference {
            what: "Source".into(),
            before: lines(before),
            after: format!("{}, edited", lines(after)),
        });
    }
    let sketch = |part: &Part| serde_json::to_string(&part.sketch).unwrap_or_default();
    if sketch(before) != sketch(after) {
        let shown = |part: &Part| {
            part.sketch
                .as_ref()
                .map_or_else(none, |sketch| format!("{} curves", sketch.curves.len()))
        };
        found.push(Difference {
            what: "Sketch".into(),
            before: shown(before),
            after: format!("{}, edited", shown(after)),
        });
    }
    found
}

fn none() -> String {
    "none".into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Met,
    Missed,
    Unreliable,
    Failed,
    NotChecked,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub verdict: Verdict,
    pub error: Option<String>,
    pub facts: Vec<(&'static str, String)>,
}

pub fn outcome(result: &Value) -> Outcome {
    let error = result
        .get("error")
        .filter(|error| !error.is_null())
        .map(text);
    let margin = result.get("margin").and_then(Value::as_f64);
    let mut facts: Vec<_> = [
        ("Requirement", "requirement"),
        ("Value", "value"),
        ("Limit", "limit"),
        ("Margin", "margin"),
    ]
    .into_iter()
    .filter_map(|(label, key)| Some((label, text(result.get(key).filter(|it| !it.is_null())?))))
    .collect();
    if let Some(place) = result.get("place").and_then(Value::as_array) {
        let place: Vec<_> = place.iter().map(text).collect();
        facts.push(("Worst at", format!("{} mm", place.join(", "))));
    }
    if let Some(mass) = result.get("mass").and_then(Value::as_f64) {
        facts.push(("Mass", format!("{} kg", number(mass))));
    }
    if let Some(why) = result.pointer("/worst/why").and_then(Value::as_str) {
        facts.push(("Why there", why.to_owned()));
    }
    let moved: Vec<_> = result
        .get("region_state")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(|(_, state)| *state != "kept")
        .map(|(name, state)| format!("{name}: {}", text(state)))
        .collect();
    if !moved.is_empty() {
        facts.push(("Regions", moved.join(", ")));
    }
    let is_unreliable = result.get("meets_requirements") == Some(&Value::Bool(false));
    Outcome {
        verdict: match (&error, margin) {
            (Some(_), _) => Verdict::Failed,
            (None, Some(margin)) if margin >= 0. && is_unreliable => Verdict::Unreliable,
            (None, Some(margin)) if margin >= 0. => Verdict::Met,
            (None, Some(_)) => Verdict::Missed,
            (None, None) => Verdict::NotChecked,
        },
        error,
        facts,
    }
}

fn text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(found) => found.as_f64().map_or_else(|| found.to_string(), number),
        other => other.to_string(),
    }
}
