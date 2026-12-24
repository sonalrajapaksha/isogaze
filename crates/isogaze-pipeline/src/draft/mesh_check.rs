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

fn agrees(chosen: &Value, other: &Value, target: f64) -> Result<String, String> {
    let previous = other["requirements"]
        .as_array()
        .ok_or("Missing comparison results.")?;
    let judged = chosen["requirements"]
        .as_array()
        .ok_or("Missing judged results.")?;
    if judged.len() != previous.len() || judged.is_empty() {
        return Err("The two meshes did not judge the same requirements.".into());
    }
    let read = |row: &Value| {
        serde_json::from_value::<crate::MeshSampling>(row["mesh"]["local"].clone())
            .map_err(|_| "Missing measured local element sizes. Solve again.".to_string())
    };
    let (mut fine, mut coarse) = (read(chosen)?, read(other)?);
    let selected_coarse = fine.sites.get("displacement").map(|s| s.size_mm)
        > coarse.sites.get("displacement").map(|s| s.size_mm);
    if selected_coarse {
        std::mem::swap(&mut fine, &mut coarse);
    }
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
        let (x, y) = if selected_coarse { (b, a) } else { (a, b) };
        if !fine.sites.contains_key(name) && !matches!(name, "mass_kg" | "maximum_displacement_m") {
            return Err(format!("Missing measured peak for {name}."));
        }
        fine.values.insert(name.into(), x);
        coarse.values.insert(name.into(), y);
    }
    let mut comparison = fine.compare(&coarse)?;
    if selected_coarse {
        for (name, error) in &mut comparison.remaining_error {
            *error = (*error
                * comparison.ratios.get(name).copied().unwrap_or_else(|| {
                    comparison
                        .ratios
                        .values()
                        .copied()
                        .fold(f64::INFINITY, f64::min)
                }))
            .min(f64::MAX);
        }
    }
    comparison.check(target)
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
        let comparison: crate::MeshComparison = serde_json::from_value(check["comparison"].clone())
            .map_err(|_| "Missing measured refinement ratios. Solve again.")?;
        let requirements = result["requirements"]
            .as_array()
            .filter(|items| !items.is_empty())
            .ok_or("Missing judged results.")?;
        for item in requirements {
            let name = item["quantity"]
                .as_str()
                .ok_or("Missing judged quantity.")?;
            if !comparison.change.contains_key(name)
                || (!matches!(name, "mass_kg" | "maximum_displacement_m")
                    && !comparison.ratios.contains_key(name))
            {
                return Err(format!("Missing measured comparison for {name}."));
            }
        }
        let report = comparison.check(goal)?;
        return Ok(format!(
            "{report} The mesh study reached {:.3}% accuracy for displacement and every judged result.",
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
            Ok(report) => {
                return Ok(format!(
                    "Compared with iteration {at} ({} and {cells} cells), {report}",
                    data["mesh"]["cells"],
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
        let solved = |cells: usize, stress: f64| {
            let h = if cells == 3000 { 2. } else { 1. };
            let site = json!({"at_mm":[0.,0.,0.],"size_mm":h,"incident_cells":3});
            Iteration {
                reason: "Check".into(),
                solve_ms: 100,
                part: Part::default(),
                result: json!({"solved":true,"meets_requirements":true,"mesh":{"cells":cells,"local":{"sites":{"stress":site,"displacement":site},"values":{"displacement":1.}}},
            "requirements":[{"id":"1","quantity":"stress","unit":"Pa","allowed":110.,"value":stress},{"id":"2","quantity":"mass_kg","unit":"kg","allowed":10.,"value":1.}]}),
            }
        };
        let mut trials = [solved(3000, 100.), solved(4200, 102.)];
        assert!(proof(&trials, 0).unwrap().contains("iteration 1"));
        trials[1] = solved(4200, 100.);
        trials[1].result["mesh"]["local"]["sites"]["stress"]["size_mm"] = json!(1.96);
        assert!(proof(&trials, 0).unwrap_err().contains("1.0204"));
        trials[1] = solved(4200, 104.);
        assert!(proof(&trials, 0).unwrap_err().contains("estimated"));
        trials[1] = solved(4200, 102.);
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
            let mut pair = [read(folder.join(a)), read(folder.join(b))];
            assert!(proof(&pair, 0).unwrap_err().contains("Missing measured"));
            let review: Value = serde_json::from_slice(
                &fs::read(folder.join("local-review/measurements.json")).unwrap(),
            )
            .unwrap();
            for (row, trial) in pair.iter_mut().zip(
                review["attempts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|r| r["local"].is_object())
                    .rev(),
            ) {
                row.result["mesh"]["local"] = trial["local"].clone();
                row.result["mesh"]["cells"] = trial["cells"].clone();
                for item in row.result["requirements"].as_array_mut().unwrap() {
                    let key = item["quantity"].as_str().unwrap();
                    let value = &trial["local"]["values"][if key == "maximum_displacement_m" {
                        "displacement"
                    } else {
                        key
                    }];
                    if value.is_number() {
                        item["value"] = value.clone();
                    }
                }
            }
            let why = proof(&pair, 0).unwrap_err();
            assert!(
                why.contains(if name == "bracket" {
                    "1.0864"
                } else {
                    "0.9789"
                }),
                "{why}"
            );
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

    #[test]
    fn qualified_products_pass_on_two_measured_meshes_with_the_first_load_case() {
        let products = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/products");
        let mut found = 0;
        for name in ["bracket", "enclosure", "pump"] {
            let folder = products.join(name).join("qualified");
            if !folder.exists() {
                continue;
            }
            found += 1;
            let load = |file: PathBuf| -> Value {
                serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
            };
            let draft = load(folder.join("draft.json"));
            assert_eq!(
                draft["start"]["setup"],
                load(products.join(name).join("setup.json"))
            );
            let count = fs::read_dir(&folder)
                .unwrap()
                .filter(|entry| {
                    let path = entry.as_ref().unwrap().path();
                    path.extension().is_some_and(|kind| kind == "json")
                        && path
                            .file_stem()
                            .is_some_and(|stem| stem.to_string_lossy().parse::<usize>().is_ok())
                })
                .count();
            let iterations: Vec<Iteration> = (0..count)
                .map(|at| serde_json::from_value(load(folder.join(format!("{at}.json")))).unwrap())
                .collect();
            assert!(draft["proposal_id"].is_string());
            let proposed = count - 1;
            let comparison = &iterations[proposed].result["mesh"]["check"]["comparison"];
            assert!(
                comparison["ratios"]
                    .as_object()
                    .unwrap()
                    .values()
                    .all(|ratio| {
                        ratio.as_f64().unwrap() >= crate::local_refinement::MINIMUM_REFINEMENT
                    })
            );
            let report = proof(&iterations, proposed).unwrap();
            assert!(report.contains("reached 5.000% accuracy"), "{report}");
        }
        assert!(found > 0);
    }
}
