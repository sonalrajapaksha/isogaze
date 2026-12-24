use super::{Iteration, Start};
use crate::{
    SolveError,
    engineer_override::{engineer_name, engineer_reason, utc_time},
};
use isogaze_core::{
    project_lock::{ProjectLock, resolve_project_path},
    sidecar::{read_regular, replace_regular},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io,
    path::{Path, PathBuf},
    time::SystemTime,
};

pub const DEFAULT_ACCURACY: f64 = 0.05;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshDecision {
    pub waived: bool,
    pub engineer: String,
    pub reason: String,
    pub recorded_at: String,
}

impl MeshDecision {
    fn path(project: &Path) -> PathBuf {
        resolve_project_path(project).with_added_extension("mesh-review.json")
    }

    pub(super) fn read(project: &Path) -> Result<Option<Self>, SolveError> {
        read_regular(&Self::path(project), 65536)?
            .map(|bytes| {
                serde_json::from_slice(&bytes).map_err(|e| {
                    SolveError::Draft(format!("Cannot read the project mesh decision: {e}"))
                })
            })
            .transpose()
    }

    pub fn record(
        project: &Path,
        waived: bool,
        engineer: &str,
        reason: &str,
    ) -> Result<Self, SolveError> {
        let _lock =
            ProjectLock::try_acquire(project).map_err(|e| SolveError::Draft(e.to_string()))?;
        super::finish::design_of(project)?;
        let decision = Self {
            waived,
            engineer: engineer_name(engineer).map_err(SolveError::Draft)?,
            reason: engineer_reason(reason).map_err(SolveError::Draft)?,
            recorded_at: utc_time(SystemTime::now()),
        };
        replace_regular(
            &Self::path(project),
            &serde_json::to_vec_pretty(&decision).map_err(io::Error::other)?,
        )?;
        Ok(decision)
    }
}

impl Start {
    pub fn accuracy(&self, change: &super::Change) -> Result<Option<f64>, SolveError> {
        if !change.solve || self.waiver().is_some() {
            return Ok(change.accuracy);
        }
        let target = change.accuracy.unwrap_or(DEFAULT_ACCURACY);
        if !(target > 0. && target <= DEFAULT_ACCURACY) {
            return Err(SolveError::Draft(
                "Use a positive accuracy of 0.05 or tighter for a draft solve.".into(),
            ));
        }
        Ok(Some(target))
    }

    pub fn waiver(&self) -> Option<&MeshDecision> {
        self.mesh_decision
            .as_ref()
            .filter(|decision| decision.waived)
    }
}

pub(super) fn relative_change(value: f64, other: f64) -> f64 {
    if value == other {
        0.
    } else if value == 0. {
        f64::MAX
    } else {
        ((value - other) / value).abs().min(f64::MAX)
    }
}

fn agrees(chosen: &Value, other: &Value, target: f64) -> Result<f64, String> {
    let previous = other["requirements"]
        .as_array()
        .ok_or("Missing comparison results.")?;
    let judged = chosen["requirements"]
        .as_array()
        .ok_or("Missing judged results.")?;
    if judged.len() != previous.len() || judged.is_empty() {
        return Err("The two meshes did not judge the same requirements.".into());
    }
    let mut peak = 0_f64;
    for item in judged {
        let name = item["quantity"]
            .as_str()
            .ok_or("Missing judged quantity.")?;
        let pair = previous
            .iter()
            .find(|row| {
                row["id"] == item["id"]
                    && row["quantity"] == item["quantity"]
                    && row["unit"] == item["unit"]
                    && row["allowed"] == item["allowed"]
                    && row["limit"] == item["limit"]
                    && row["safety_factor"] == item["safety_factor"]
            })
            .ok_or_else(|| format!("The second mesh did not judge {name} with the same limit."))?;
        let value = |row: &Value| {
            row["value"]
                .as_f64()
                .ok_or_else(|| format!("Missing result for {name}."))
        };
        let (a, b) = (value(item)?, value(pair)?);
        let change = if chosen["mesh"]["cells"].as_u64() > other["mesh"]["cells"].as_u64() {
            relative_change(a, b)
        } else {
            relative_change(b, a)
        };
        if change > target {
            return Err(format!(
                "{name} changed by {:.3}%, above {:.3}%.",
                change * 100.,
                target * 100.
            ));
        }
        peak = peak.max(change);
    }
    Ok(peak)
}

pub(super) fn proof(iterations: &[Iteration], index: usize) -> Result<String, String> {
    let selected = &iterations[index];
    let result = &selected.result;
    let goal = result["asked"]["accuracy"]
        .as_f64()
        .unwrap_or(DEFAULT_ACCURACY)
        .min(DEFAULT_ACCURACY);
    if !(0. < goal && goal <= DEFAULT_ACCURACY) {
        return Err("Give an accuracy above zero and at most 0.05.".into());
    }
    let mesh = &result["mesh"];
    let check = &mesh["check"];
    if check["reached"] == true
        && check["target"].as_f64() == Some(goal)
        && check["displacement_change"]
            .as_f64()
            .is_some_and(|change| change <= goal)
        && check["largest_requirement_change"]
            .as_f64()
            .is_some_and(|change| change <= goal)
    {
        return Ok(format!(
            "The mesh study reached {:.3}% accuracy for displacement and every judged result.",
            goal * 100.
        ));
    }
    let cells = mesh["cells"]
        .as_u64()
        .filter(|count| *count > 0)
        .ok_or("The solve has no mesh size.")?;
    let mut refusal = if check["reached"] == false {
        format!(
            "The accuracy that this iteration asked for was not reached. {} Solve a second mesh of this part and compare every judged result.",
            check["reason"].as_str().unwrap_or_default()
        )
    } else {
        "Solve a second mesh of this part and compare every judged result.".to_owned()
    };
    for (at, other) in iterations.iter().enumerate().rev() {
        let data = &other.result;
        if other.part != selected.part
            || !super::finish::passes(data)
            || !data["mesh"]["cells"]
                .as_u64()
                .is_some_and(|count| count > 0 && count != cells)
        {
            continue;
        }
        match agrees(result, data, goal) {
            Ok(peak) => {
                return Ok(format!(
                    "Compared with iteration {at} ({} and {cells} cells), the largest change in any judged result was {:.3}% against {:.3}% allowed.",
                    data["mesh"]["cells"],
                    peak * 100.,
                    goal * 100.
                ));
            }
            Err(why) => refusal = format!("The second mesh in iteration {at} disagrees. {why}"),
        }
    }
    Err(refusal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draft::Part;
    use serde_json::json;

    #[test]
    fn two_meshes_of_the_same_part_must_agree_on_every_result() {
        let solved = |cells, stress| Iteration {
            reason: "Check".into(),
            solve_ms: 100,
            part: Part::default(),
            result: json!({"solved":true,"meets_requirements":true,"mesh":{"cells":cells},
            "requirements":[{"id":"1","quantity":"stress","unit":"Pa","allowed":110.,"value":stress},{"id":"2","quantity":"mass","unit":"kg","allowed":10.,"value":1.}]}),
        };
        let mut trials = [solved(3000, 100.), solved(4200, 104.)];
        assert!(proof(&trials, 0).unwrap().contains("iteration 1"));
        trials[0].result["asked"] = json!({"accuracy":0.01});
        assert!(proof(&trials, 0).unwrap_err().contains("stress"));
        trials[0].result["asked"] = Value::Null;
        trials[1].part.source = "another part".into();
        assert!(proof(&trials, 0).is_err());
        trials[1] = solved(3000, 100.);
        assert!(proof(&trials, 0).is_err());
    }
}

#[cfg(test)]
mod products {
    use super::*;
    use std::fs;

    #[test]
    fn matching_product_trials_preserve_the_load_case_and_all_limits() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/products");
        let read = |file: PathBuf| -> Iteration {
            serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
        };
        for (name, a, b) in [
            ("bracket", "record/17.json", "record/16.json"),
            ("enclosure", "record/8.json", "mesh-review/1.json"),
        ] {
            let folder = fixtures.join(name);
            let pair = [read(folder.join(a)), read(folder.join(b))];
            assert!(proof(&pair, 0).unwrap().contains("iteration 1"));
        }
        for (name, original, attempts) in [
            ("enclosure", "record", 2),
            ("pump", "record/pump_closed", 3),
        ] {
            let folder = fixtures.join(name);
            let load = |file: PathBuf| -> Value {
                serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
            };
            let review = load(folder.join("record/review.json"));
            assert_eq!(review["decision"], "rejected");
            assert_eq!(
                review["proposal_id"],
                load(folder.join("record/draft.json"))["proposal_id"]
            );
            let earlier = load(folder.join(original).join("draft.json"));
            let review = load(folder.join("mesh-review/draft.json"));
            assert_eq!(earlier["start"]["setup"], review["start"]["setup"]);
            assert_eq!(
                earlier["start"]["requirements"],
                review["start"]["requirements"]
            );
            let part =
                read(
                    folder
                        .join(original)
                        .join(if name == "pump" { "11.json" } else { "8.json" }),
                )
                .part;
            for index in 0..attempts {
                let trial = read(folder.join(format!("mesh-review/{index}.json")));
                assert_eq!(trial.part, part);
                if name == "pump" {
                    assert_eq!(trial.result["solved"], false);
                }
            }
        }
    }
}
