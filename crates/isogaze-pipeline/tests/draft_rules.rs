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

#[test]
fn a_used_up_solve_budget_still_allows_a_shape_without_a_solve() {
    let folder = tempfile::tempdir().unwrap();
    let step = |solve_ms| Iteration {
        part: Part::default(),
        reason: "Try it".into(),
        result: json!({}),
        solve_ms,
    };
    record(folder.path(), step(1_803_000), 32, 1_800_000).unwrap();
    assert!(record(folder.path(), step(1), 32, 1_800_000).is_err());
    assert_eq!(record(folder.path(), step(0), 32, 1_800_000).unwrap(), 1);
}

#[cfg(unix)]
fn recording_docker(folder: &Path) -> Option<Docker> {
    use std::os::unix::fs::PermissionsExt;
    let real = std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|path| path.join("docker"))
        .find(|path| path.is_file())?;
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let socket = [
        PathBuf::from("/var/run/docker.sock"),
        home.join(".docker/run/docker.sock"),
    ]
    .into_iter()
    .find(|path| path.exists())?;
    let recording = folder.join("docker");
    let script = format!(
        r#"#!/bin/sh
for word in "$@"; do
    case "$word" in
        [0-9]*.[0-9][0-9][0-9]s) echo "${{word%s}}" >> '{}' ;;
        --attach) sleep 1 ;;
    esac
done
exec '{}' "$@"
"#,
        folder.join("granted").display(),
        real.display()
    );
    fs::write(&recording, script).unwrap();
    fs::set_permissions(&recording, fs::Permissions::from_mode(0o700)).unwrap();
    Some(Docker::new(recording, socket))
}

#[cfg(unix)]
#[test]
fn every_container_of_one_solve_gets_only_the_time_that_is_left() {
    let folder = tempfile::tempdir().unwrap();
    let project = project(folder.path());
    let Some(docker) = recording_docker(folder.path()) else {
        isogaze_test_support::skip("draft time: Docker was not found");
        return;
    };
    let setup = Setup {
        interfaces: serde_json::from_value(json!({
            "bolts": [{"centre_mm": [0.0, 0.0, 0.0], "direction": [0.0, 0.0, -1.0]}],
            "load": [{"centre_mm": [0.0, 0.0, 30.0], "direction": [0.0, 0.0, 1.0]}],
        }))
        .unwrap(),
        ..setup()
    };
    let budget = DraftBudget {
        iterations: 4,
        solve_ms: 600_000,
    };
    let mut draft = Draft::start(&project, "time", "Hold 50 kg", Some(setup), budget).unwrap();
    let change: Change = serde_json::from_value(json!({
        "reason": "A block",
        "source": "part = Pos(0, 0, 15) * Box(10, 10, 30)",
        "solve": true,
        "mesh_size_mm": 5.0,
    }))
    .unwrap();
    let limits = SolveLimits {
        wall_time: std::time::Duration::from_secs(600),
        ..SolveLimits::DEFAULT
    };
    match draft.edit(&change, &docker, limits, &CancellationToken::default()) {
        Err(SolveError::Unavailable(error)) => {
            isogaze_test_support::skip(format!("draft time: {error}"));
            return;
        }
        outcome => drop(outcome.unwrap()),
    }
    let granted: Vec<f64> = fs::read_to_string(folder.path().join("granted"))
        .unwrap()
        .lines()
        .map(|seconds| seconds.parse().unwrap())
        .collect();
    println!("{granted:?}");
    let after_the_build = &granted[1..];
    assert!(after_the_build.len() >= 2, "{granted:?}");
    assert!(after_the_build[0] <= 599., "{granted:?}");
    assert!(
        after_the_build
            .windows(2)
            .all(|pair| pair[1] <= pair[0] - 1.),
        "{granted:?}"
    );
}

#[test]
fn cancelled_solves_charge_the_draft_after_reopening() {
    let folder = tempfile::tempdir().unwrap();
    let project = project(folder.path());
    let mut draft = start(&project, setup()).unwrap();
    let token = CancellationToken::default();
    token.cancel();
    let docker = Docker::new("absent".into(), "unused".into());
    let change = Change {
        reason: "Try a block".into(),
        source: Some("part = Box(10, 10, 10)".into()),
        solve: true,
        ..Change::default()
    };
    let error = draft
        .edit(&change, &docker, SolveLimits::DEFAULT, &token)
        .err()
        .unwrap();
    assert!(matches!(error, SolveError::Cancelled), "{error:?}");
    drop(draft);
    let reopened = Draft::open(&project, "rules").unwrap();
    assert!(reopened.solve_ms() > 0);
    assert!(reopened.iterations.is_empty());
}

#[cfg(unix)]
#[test]
fn a_crash_during_a_solve_costs_at_most_the_time_of_that_solve() {
    use std::os::unix::fs::PermissionsExt;
    let folder = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let project = project(folder.path());
    let mut draft = start(&project, setup()).unwrap();
    let seen = outside.path().canonicalize().unwrap().join("seen");
    let docker = outside.path().join("docker");
    let script = format!(
        "#!/bin/sh\n[ -e '{0}' ] || cp -R '{1}' '{0}'\nexit 1\n",
        seen.display(),
        project.parent().unwrap().display()
    );
    fs::write(&docker, script).unwrap();
    fs::set_permissions(&docker, fs::Permissions::from_mode(0o700)).unwrap();
    let change = Change {
        reason: "Try a block".into(),
        source: Some("part = Box(10, 10, 10)".into()),
        solve: true,
        ..Change::default()
    };
    let limits = SolveLimits {
        wall_time: std::time::Duration::from_secs(60),
        ..SolveLimits::DEFAULT
    };
    let socket = outside.path().join("socket");
    fs::write(&socket, "").unwrap();
    let docker = Docker::new(docker, socket);
    let error = draft
        .edit(&change, &docker, limits, &CancellationToken::default())
        .err()
        .unwrap();
    if !seen.exists() && matches!(error, SolveError::Unavailable(_)) {
        isogaze_test_support::skip(format!("the charge of a crashed solve: {error}"));
        return;
    }
    let crashed = Draft::open(&seen.join("project.json"), "rules").unwrap();
    assert_eq!(crashed.solve_ms(), 60_000);
}
