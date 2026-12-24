use isogaze_core::graph::CancellationToken;
use isogaze_pipeline::{
    Docker, Limit, ProductDraft, ProductStore, Requirement, SolveError, SolveLimits, Submitter,
    draft::{Change, Draft, DraftBudget, Iteration, Part, Setup, create_project, record},
};
use serde_json::{Value, json};
use std::{fs, path::Path, path::PathBuf, sync::Barrier, thread};

fn setup() -> Setup {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/products/bracket/setup.json");
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn project(folder: &Path) -> PathBuf {
    let project = folder.canonicalize().unwrap().join("project.json");
    create_project(&project, "Rules", &json!({})).unwrap();
    let requirement = Requirement {
        quantity: "mass_kg".into(),
        unit: "kg".into(),
        limit: Limit::AtMost(1.),
        load_case: "50 kg".into(),
        safety_factor: 1.,
        source: "the request".into(),
    };
    ProductStore::new(&project)
        .propose(ProductDraft::Requirement(requirement), "test")
        .unwrap();
    project
}

fn start(project: &Path, setup: Setup) -> Result<Draft, SolveError> {
    let budget = DraftBudget::default();
    Draft::start(project, "rules", "Hold 50 kg", Some(setup), budget)
}

fn solved(cells: usize, mesh_check: Value) -> Value {
    json!({
        "solved": true,
        "meets_requirements": true,
        "requirements": [{"id": "requirement-1", "margin": 0.5}],
        "failed_checks": [],
        "worst": {"sharp_corner": null},
        "mesh": {"size_mm": 4.0, "cells": cells, "check": mesh_check},
    })
}

fn refusal(results: &[Value]) -> String {
    let folder = tempfile::tempdir().unwrap();
    let project = project(folder.path());
    drop(start(&project, setup()).unwrap());
    for result in results {
        let iteration = Iteration {
            part: Part::default(),
            reason: "Try it".into(),
            result: result.clone(),
            solve_ms: 1,
        };
        let directory = Draft::directory(&project, "rules").unwrap();
        record(&directory, iteration, 32, 1_800_000).unwrap();
    }
    Draft::open(&project, "rules")
        .unwrap()
        .finish(0, "It holds", Submitter::new("test", 1))
        .unwrap_err()
        .to_string()
}

#[test]
fn a_finer_solve_that_failed_blocks_the_proposal_and_says_why() {
    let reason = "The solve with a mesh size of 2.62 mm ran out of memory";
    let unfinished = solved(9_000, json!({"reached": false, "reason": reason}));
    let error = refusal(&[unfinished]);
    assert!(error.contains(reason), "{error}");

    let coarse = solved(9_000, Value::Null);
    let mut finer = solved(18_000, Value::Null);
    finer["meets_requirements"] = json!(false);
    let error = refusal(&[coarse.clone(), finer]);
    assert!(
        error.contains("Iteration 1 solved the same shape"),
        "{error}"
    );

    let stopped = json!({
        "solved": false,
        "meets_requirements": false,
        "error": reason,
        "asked": {"mesh_size_mm": 3.0, "accuracy": null},
    });
    let error = refusal(&[coarse, stopped]);
    assert!(error.contains(reason), "{error}");
}

#[test]
fn a_shape_without_a_solve_cannot_become_a_proposal() {
    let mut light = solved(0, Value::Null);
    light["solved"] = json!(false);
    let error = refusal(&[light]);
    assert!(error.contains("not solved"), "{error}");
}

#[test]
fn an_unsolved_shape_never_says_that_it_meets_the_requirements() {
    let folder = tempfile::tempdir().unwrap();
    let project = project(folder.path());
    let docker = match Docker::local() {
        Ok(docker) => docker,
        Err(error) => {
            isogaze_test_support::skip(format!("draft rules: {error}"));
            return;
        }
    };
    let setup = Setup {
        interfaces: serde_json::from_value(json!({
            "bolts": [{"centre_mm": [0.0, 0.0, 0.0], "direction": [0.0, 0.0, -1.0]}],
            "load": [{"centre_mm": [0.0, 0.0, 10.0], "direction": [0.0, 0.0, 1.0]}],
        }))
        .unwrap(),
        ..setup()
    };
    let mut draft = start(&project, setup).unwrap();
    let change: Change = serde_json::from_value(
        json!({"reason": "A small block", "source": "part = Pos(0, 0, 5) * Box(10, 10, 10)"}),
    )
    .unwrap();
    let token = CancellationToken::default();
    let result = match draft.edit(&change, &docker, SolveLimits::DEFAULT, &token) {
        Err(SolveError::Unavailable(error)) => {
            isogaze_test_support::skip(format!("draft rules: {error}"));
            return;
        }
        outcome => outcome.unwrap().iteration.result,
    };
    assert!(result["margin"].as_f64().unwrap() > 0., "{result:#}");
    assert_eq!(result["meets_requirements"], false, "{result:#}");
}

#[test]
fn a_draft_keeps_the_load_case_that_the_engineer_wrote_before_any_shape() {
    let folder = tempfile::tempdir().unwrap();
    let project = project(folder.path());
    let case = folder.path().join("design/case.json");
    fs::write(&case, setup().case.to_string()).unwrap();
    let mut lighter = setup();
    lighter.case["steps"][0]["conditions"][1]["force_n"] = json!([0.0, 0.0, -1.0]);
    let error = start(&project, lighter.clone()).unwrap_err().to_string();
    assert!(error.contains("already has a load case"), "{error}");

    let mut draft = start(&project, setup()).unwrap();
    fs::write(&case, lighter.case.to_string()).unwrap();
    let error = draft
        .finish(0, "It holds", Submitter::new("test", 1))
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("changed after this draft started"),
        "{error}"
    );
}

#[test]
fn two_writers_never_share_one_design() {
    for names in [["one.json", "two.json"], ["one.json", "one.json"]] {
        for _ in 0..40 {
            let folder = tempfile::tempdir().unwrap();
            let barrier = Barrier::new(2);
            let made = thread::scope(|scope| {
                let writers = names.map(|name| {
                    let path = folder.path().join(name);
                    let barrier = &barrier;
                    scope.spawn(move || {
                        barrier.wait();
                        create_project(&path, name, &json!({})).is_ok()
                    })
                });
                writers.map(|writer| writer.join().unwrap())
            });
            assert_eq!(made.iter().filter(|made| **made).count(), 1, "{names:?}");
            let projects = fs::read_dir(folder.path())
                .unwrap()
                .filter(|entry| {
                    let name = entry.as_ref().unwrap().file_name();
                    names.iter().any(|project| name == *project)
                })
                .count();
            assert_eq!(projects, 1, "{names:?}");
        }
    }
}

#[test]
fn a_creation_that_crashed_can_be_repeated_by_the_same_project_only() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("project.json");
    create_project(&path, "Bracket", &json!({})).unwrap();
    fs::remove_file(&path).unwrap();
    let other = folder.path().join("other.json");
    assert!(create_project(&other, "Other", &json!({})).is_err());
    assert!(
        create_project(&path, "Bracket", &json!({})).is_err(),
        "a design without a mark belongs to someone"
    );
    fs::write(folder.path().join("design/.unfinished"), "project.json").unwrap();
    assert!(create_project(&other, "Other", &json!({})).is_err());
    create_project(&path, "Bracket", &json!({})).unwrap();
    assert!(!folder.path().join("design/.unfinished").exists());
}

#[test]
fn a_single_solve_needs_a_mesh_check() {
    assert!(refusal(&[solved(4500, Value::Null)]).contains("second mesh"));
}

#[test]
fn differing_stress_blocks_two_meshes() {
    let mut first = solved(4500, Value::Null);
    first["requirements"] = json!([{"id":"requirement-1", "quantity":"stress", "value":12.}]);
    let site = json!({"at_mm":[0.,0.,0.],"size_mm":2.,"incident_cells":1});
    first["mesh"]["local"] =
        json!({"sites":{"stress":site,"displacement":site},"values":{"displacement":1.}});
    let mut second = first.clone();
    for key in ["stress", "displacement"] {
        second["mesh"]["local"]["sites"][key]["size_mm"] = json!(1.);
    }
    second["mesh"]["cells"] = json!(7200);
    second["requirements"][0]["value"] = json!(13.);
    assert!(refusal(&[first, second]).contains("stress"));
}

#[test]
fn changing_the_mesh_decision_stops_a_running_draft() {
    let folder = tempfile::tempdir().unwrap();
    let path = project(folder.path());
    let mut draft = start(&path, setup()).unwrap();
    isogaze_pipeline::draft::MeshDecision::record(
        &path,
        true,
        "Taylor",
        "Check against the measured sample",
    )
    .unwrap();
    assert!(
        draft
            .finish(0, "Plate", Submitter::new("test", 1))
            .unwrap_err()
            .to_string()
            .contains("mesh decision changed")
    );
    assert_eq!(
        Draft::read(&path, "rules").unwrap().record.state,
        isogaze_pipeline::draft::DraftState::Stopped
    );
}

#[test]
fn a_solve_without_accuracy_still_requests_five_percent() {
    let change: Change = serde_json::from_value(json!({"solve":true,"reason":"Check"})).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let project = project(folder.path());
    let draft = start(&project, setup()).unwrap();
    let initial = draft.record.start.as_ref().unwrap();
    assert_eq!(initial.accuracy(&change).unwrap(), Some(0.05));
    assert!(
        initial
            .accuracy(&Change {
                accuracy: Some(0.9),
                ..change.clone()
            })
            .is_err()
    );
    assert_eq!(
        initial
            .accuracy(&Change {
                accuracy: Some(0.01),
                ..change
            })
            .unwrap(),
        Some(0.01)
    );
}
