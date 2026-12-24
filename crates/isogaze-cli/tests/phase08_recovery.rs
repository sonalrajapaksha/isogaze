#![cfg(unix)]

mod mcp;

use isogaze_core::{
    autosave::{load_autosave, write_autosave},
    journal::{
        append_edit, append_relink, checkpoint_atomic, journal_path_for, prior_snapshot_path_for,
        replay_journal,
    },
    project::PreviewProject,
    project_lock::{LockState, ProjectLock},
};
use isogaze_pipeline::{ProposalStore, Solver, StageStore, Template};
use mcp::{Client, Project, cli, fixtures, solver_available};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const REFUSED: i32 = 6;

fn isogaze(arguments: &[&str], project: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .args(arguments)
        .arg(project)
        .output()
        .unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn report(output: &Output) -> Value {
    assert!(output.status.success(), "{}", stderr(output));
    serde_json::from_slice(&output.stdout).unwrap()
}

fn load(manifest: &Path) -> PreviewProject {
    PreviewProject::from_json(&fs::read_to_string(manifest).unwrap()).unwrap()
}

fn canonical(manifest: &Path) -> String {
    load(manifest).to_json().unwrap()
}

fn renamed(manifest: &Path, name: &str) -> PreviewProject {
    let mut project = PreviewProject::load_safe(manifest).unwrap().project;
    project.name = name.into();
    project
}

fn verification_input(project: &Project) -> PathBuf {
    let digest = isogaze_core::project::source_fingerprint(&project.source).unwrap();
    let case: Value = serde_json::from_str(
        include_str!("../../../fixtures/phase-06/verification.jsonl")
            .lines()
            .next()
            .unwrap(),
    )
    .unwrap();
    let request = json!({
        "result": {"id":"pipe", "source_sha256":digest, "source_generation":3},
        "provenance": {"case_id":"pipe-b16", "solver_version":"2412"},
        "inputs": case["inputs"],
        "thresholds":{
            "kind":"simple-foam-laminar-duct",
            "convergence":{"initial_residual_max":{"p":1e-5,"Ux":1e-5},"monitor_relative_span_max":{"volume_flow":0.001},"monitor_window":3},
            "mesh":{"minimum_volume_m3":0,"maximum_non_orthogonality_deg":65,"maximum_skewness":4,"maximum_aspect_ratio":10},
            "conservation":{"declared_inflow_kg_s":std::f64::consts::FRAC_PI_8,"relative":1e-6},
            "bounds":{"absolute_pressure_max_pa":200000,"temperature_max_k":null},
            "reference":{"absolute":1e-12,"relative":0.01}
        }
    });
    let path = project.root.join("result.json");
    fs::write(&path, request.to_string()).unwrap();
    path
}

fn verify(project: &Project) -> Output {
    let input = verification_input(project);
    isogaze(
        &["verify", input.to_str().unwrap(), "--project"],
        &project.manifest,
    )
}

fn beam(project: &Project) {
    for (from, to) in [
        ("cantilever.step", "cantilever.step"),
        ("cantilever.json", "mesh.json"),
    ] {
        fs::copy(
            fixtures().join("phase07/mesh").join(from),
            project.root.join(to),
        )
        .unwrap();
    }
    fs::write(
        project.root.join("case.json"),
        Template::LinearCantilever.document(),
    )
    .unwrap();
    let mut manifest: Value =
        serde_json::from_slice(&fs::read(&project.manifest).unwrap()).unwrap();
    manifest["pipeline"] = json!({"version":1,"mesh":"mesh.json","case":"case.json"});
    fs::write(&project.manifest, manifest.to_string()).unwrap();
}

#[test]
fn a_project_lock_survives_other_attempts_and_inspections_in_its_process() {
    let project = Project::new();
    let lock = ProjectLock::try_acquire(&project.manifest).unwrap();
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..20 {
                    assert!(ProjectLock::try_acquire(&project.manifest).is_err());
                    assert!(matches!(
                        ProjectLock::inspect(&project.manifest).unwrap(),
                        LockState::HeldByOther { .. }
                    ));
                }
            });
        }
    });
    let other = isogaze(&["project", "checkpoint"], &project.manifest);
    assert_eq!(other.status.code(), Some(REFUSED), "{other:?}");
    let opened = report(&isogaze(&["project", "safe-open"], &project.manifest));
    assert_eq!(opened["lock"]["state"], "held_by_other");
    assert_eq!(opened["lock"]["pid"], std::process::id());
    drop(lock);
    report(&isogaze(&["project", "checkpoint"], &project.manifest));
    let opened = report(&isogaze(&["project", "safe-open"], &project.manifest));
    assert_eq!(opened["lock"]["state"], "available");
}

#[test]
fn inspecting_a_project_never_makes_a_writer_fail() {
    let project = Project::new();
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(|| {
                while !done.load(std::sync::atomic::Ordering::Relaxed) {
                    ProjectLock::inspect(&project.manifest).unwrap();
                }
            });
        }
        let refused = (0..2000)
            .filter(|_| ProjectLock::try_acquire(&project.manifest).is_err())
            .count();
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(refused, 0);
    });
}

#[test]
fn a_link_to_a_project_shares_its_lock_and_journal() {
    let project = Project::new();
    let link = project.root.join("link.json");
    std::os::unix::fs::symlink(&project.manifest, &link).unwrap();
    let lock = ProjectLock::try_acquire(&project.manifest).unwrap();
    let refused = isogaze(&["project", "checkpoint"], &link);
    assert_eq!(refused.status.code(), Some(REFUSED), "{refused:?}");
    drop(lock);
    report(&isogaze(&["project", "checkpoint"], &link));
    assert!(link.is_symlink());
    assert!(!journal_path_for(&link).exists());
    assert_eq!(
        replay_journal(&project.manifest).unwrap().latest_sequence,
        2
    );
}

#[test]
fn a_stored_verification_keeps_the_previous_project() {
    let project = Project::new();
    let before = canonical(&project.manifest);
    let output = verify(&project);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let prior = prior_snapshot_path_for(&project.manifest);
    assert_eq!(canonical(&prior), before);
    assert_ne!(canonical(&project.manifest), before);
    let replay = replay_journal(&project.manifest).unwrap();
    assert_eq!(
        replay.entries.last().unwrap().manifest_json,
        canonical(&project.manifest)
    );
}

#[test]
fn a_failed_journal_write_is_reported() {
    let project = Project::new();
    let before = fs::read(&project.manifest).unwrap();
    let journal = journal_path_for(&project.manifest);
    fs::remove_file(&journal).unwrap();
    fs::create_dir(&journal).unwrap();
    let output = verify(&project);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("journal"), "{}", stderr(&output));
    assert_eq!(fs::read(&project.manifest).unwrap(), before);
}

#[test]
fn a_run_and_a_solve_keep_the_previous_project() {
    if !solver_available(Solver::Calculix) {
        return;
    }
    let project = Project::new();
    beam(&project);
    let state = project.root.join("state");
    let command = |arguments: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_isogaze"))
            .env("ISOGAZE_STATE_DIR", &state)
            .env("ISOGAZE_MEMORY_BUDGET_BYTES", "1073741824")
            .args(arguments)
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", stderr(&output));
    };
    let manifest = project.manifest.to_str().unwrap();
    let prior = prior_snapshot_path_for(&project.manifest);
    let case = fixtures().join("phase06/cantilever.json");
    for arguments in [
        vec!["run", manifest],
        vec!["solve", case.to_str().unwrap(), "--project", manifest],
    ] {
        let before = canonical(&project.manifest);
        command(&arguments);
        assert_eq!(canonical(&prior), before, "{arguments:?}");
        assert_ne!(canonical(&project.manifest), before);
    }

    let finished = canonical(&project.manifest);
    let stopped = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .env("ISOGAZE_STATE_DIR", &state)
        .env("ISOGAZE_MEMORY_BUDGET_BYTES", "1")
        .args(["run", manifest])
        .output()
        .unwrap();
    assert!(!stopped.status.success());
    assert_eq!(canonical(&prior), finished);
    command(&["run", manifest]);
    assert_eq!(canonical(&prior), finished);
}

#[test]
fn a_checkpoint_keeps_an_autosave_that_holds_unsaved_work() {
    let project = Project::new();
    let draft = renamed(&project.manifest, "unsaved");
    write_autosave(&project.manifest, &draft, "").unwrap();
    let kept = report(&isogaze(&["project", "checkpoint"], &project.manifest));
    assert_eq!(load_autosave(&project.manifest).unwrap().1.name, "unsaved");
    assert_eq!(kept["autosave_kept"], true);

    checkpoint_atomic(&project.manifest, &draft).unwrap();
    let kept = report(&isogaze(&["project", "checkpoint"], &project.manifest));
    assert_eq!(kept["autosave_kept"], false);
    assert!(load_autosave(&project.manifest).is_err());
}

#[test]
fn recovery_does_not_replace_a_project_from_a_newer_version() {
    let project = Project::new();
    append_edit(
        &project.manifest,
        &renamed(&project.manifest, "older"),
        "rename",
    )
    .unwrap();
    let newer = fs::read_to_string(&project.manifest)
        .unwrap()
        .replace("\"schema_version\":1", "\"schema_version\":99");
    assert!(newer.contains("99"));
    fs::write(&project.manifest, &newer).unwrap();
    let output = isogaze(&["project", "recover"], &project.manifest);
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert_eq!(fs::read_to_string(&project.manifest).unwrap(), newer);
}

#[test]
fn recovery_restores_a_lost_project_and_keeps_a_damaged_one() {
    let project = Project::new();
    report(&isogaze(&["project", "checkpoint"], &project.manifest));
    let saved = canonical(&project.manifest);
    fs::remove_file(&project.manifest).unwrap();
    let recovered = report(&isogaze(&["project", "recover"], &project.manifest));
    assert_eq!(recovered["manifest_restored"], true);
    assert_eq!(canonical(&project.manifest), saved);

    let missing = project.root.join("missing/project.json");
    let output = isogaze(&["project", "recover"], &missing);
    assert!(!output.status.success());
    assert!(!missing.parent().unwrap().exists());

    fs::write(&project.manifest, "{\"name\": \"edited by hand\",}").unwrap();
    let recovered = report(&isogaze(&["project", "recover"], &project.manifest));
    assert_eq!(recovered["manifest_restored"], true);
    assert_eq!(canonical(&project.manifest), saved);
    let damaged = recovered["damaged_manifest"].as_str().unwrap();
    assert!(
        fs::read_to_string(damaged)
            .unwrap()
            .contains("edited by hand")
    );
}

#[test]
fn a_command_does_not_drop_an_edit_that_waits_for_recovery() {
    let project = Project::new();
    beam(&project);
    fs::copy(
        project.root.join("case.json"),
        project.root.join("moved.json"),
    )
    .unwrap();
    let mut edited = PreviewProject::load_safe(&project.manifest)
        .unwrap()
        .project;
    edited
        .extensions
        .insert(
            "pipeline",
            r#"{"version":1,"mesh":"mesh.json","case":"moved.json"}"#,
        )
        .unwrap();
    append_relink(
        &project.manifest,
        &edited,
        "case",
        "case.json",
        "moved.json",
        false,
    )
    .unwrap();
    let before = fs::read(&project.manifest).unwrap();
    for output in [
        isogaze(&["run"], &project.manifest),
        verify(&project),
        Command::new(env!("CARGO_BIN_EXE_isogaze"))
            .args(["project", "relink"])
            .arg(&project.manifest)
            .args(["--input", "source", "--target"])
            .arg(&project.source)
            .output()
            .unwrap(),
    ] {
        assert_eq!(output.status.code(), Some(REFUSED), "{output:?}");
        assert!(stderr(&output).contains("isogaze project recover"));
        assert_eq!(fs::read(&project.manifest).unwrap(), before);
    }
    report(&isogaze(&["project", "recover"], &project.manifest));
    let pipeline = load(&project.manifest).extensions.get("pipeline").unwrap();
    assert!(pipeline.contains("moved.json"), "{pipeline}");
    assert_eq!(verify(&project).status.code(), Some(0));
}

#[test]
fn a_damaged_journal_does_not_hide_the_project() {
    let project = Project::new();
    for name in ["one", "two", "three"] {
        checkpoint_atomic(&project.manifest, &renamed(&project.manifest, name)).unwrap();
    }
    let journal = journal_path_for(&project.manifest);
    let damaged = fs::read_to_string(&journal)
        .unwrap()
        .replacen("two", "2wo", 1);
    fs::write(&journal, damaged).unwrap();
    let opened = report(&isogaze(&["project", "safe-open"], &project.manifest));
    assert_eq!(opened["name"], "three");
    let parts = |key: &str| opened[key].to_string();
    assert!(parts("blocked_parts").contains("journal"));
    assert!(parts("usable_parts").contains("preview_source"));
    let refused = verify(&project);
    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains("Move"),
        "the refusal must say what to do: {}",
        stderr(&refused)
    );
    fs::rename(&journal, project.root.join("old-journal")).unwrap();
    assert_eq!(verify(&project).status.code(), Some(0));
}

#[test]
fn a_verification_tool_waits_for_a_short_lock_and_stores_its_report() {
    let project = Project::new();
    verification_input(&project);
    let mut client = Client::open(&project);
    let lock = ProjectLock::try_acquire(&project.manifest).unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(700));
        drop(lock);
    });
    let stored = client.request(
        "tools/call",
        json!({"name":"verify_run","arguments":{"path":"result.json"}}),
    );
    release.join().unwrap();
    assert_eq!(stored["isError"], false, "{stored}");
    let result = &stored["structuredContent"];
    assert_eq!(result["complete"], true, "{stored}");
    assert_eq!(client.tool("verify_report", json!({})), result["data"]);
}

#[test]
fn a_cancelled_verification_stops_waiting_for_the_lock_and_returns_its_report() {
    let project = Project::new();
    verification_input(&project);
    let mut manifest: Value =
        serde_json::from_slice(&fs::read(&project.manifest).unwrap()).unwrap();
    manifest["agent_scope"]["budget"]["wall_time_ms"] = json!(500);
    fs::write(&project.manifest, manifest.to_string()).unwrap();
    let mut client = Client::open(&project);
    let _lock = ProjectLock::try_acquire(&project.manifest).unwrap();
    let started = std::time::Instant::now();
    let unstored = client.request(
        "tools/call",
        json!({"name":"verify_run","arguments":{"path":"result.json"}}),
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
    assert_eq!(
        unstored["structuredContent"]["complete"], false,
        "{unstored}"
    );
}

#[test]
fn a_verification_tool_takes_the_project_lock_and_keeps_the_previous_project() {
    let project = Project::new();
    verification_input(&project);
    let call = json!({"name":"verify_run","arguments":{"path":"result.json"}});
    let mut client = Client::open(&project);
    let before = fs::read(&project.manifest).unwrap();
    let lock = ProjectLock::try_acquire(&project.manifest).unwrap();
    let unstored = client.request("tools/call", call);
    assert_eq!(unstored["isError"], false, "{unstored}");
    let result = &unstored["structuredContent"];
    assert_eq!(result["complete"], false, "{unstored}");
    assert!(result["data"]["verdict"].is_string(), "{unstored}");
    let warnings = result["warnings"].to_string();
    assert!(
        warnings.contains("not stored") && warnings.contains("locked"),
        "{unstored}"
    );
    assert_eq!(fs::read(&project.manifest).unwrap(), before);
    let journal = fs::read_to_string(project.root.join("project.json.agent.jsonl")).unwrap();
    let last: Value = serde_json::from_str(journal.lines().last().unwrap()).unwrap();
    assert_eq!(last["summary"]["complete"], false, "{last}");
    drop(lock);
    let earlier = canonical(&project.manifest);
    client.tool("verify_run", json!({"path":"result.json"}));
    assert_eq!(
        canonical(&prior_snapshot_path_for(&project.manifest)),
        earlier
    );
    assert_eq!(
        replay_journal(&project.manifest)
            .unwrap()
            .entries
            .last()
            .unwrap()
            .manifest_json,
        canonical(&project.manifest)
    );
}

#[test]
fn tools_refuse_the_names_of_project_records() {
    let project = Project::new();
    let stages = project.root.join("project.json.stages");
    fs::create_dir(&stages).unwrap();
    let mut client = Client::open(&project);
    for name in [
        "project.json.lock",
        "project.json.lock.holder",
        "project.json.journal.jsonl",
        "project.json.prev.json",
        "project.json.autosave.json",
        "project.json.damaged.json",
        "project.json.stages/active-staging.json",
        "PROJECT.json.Lock",
        "project.json.STAGES/active-staging.json",
    ] {
        let destination = project.root.join(name);
        let existing = destination.exists();
        for (tool, arguments) in [
            (
                "export_result",
                json!({"destination":destination,"format":"slice_csv"}),
            ),
            (
                "case_write",
                json!({"path":fixtures().join("phase06/cantilever.json"),"destination":destination}),
            ),
            (
                "mesh_generate",
                json!({"path":fixtures().join("phase07/mesh/cantilever.json"),"destination":destination}),
            ),
        ] {
            let response = client.request("tools/call", json!({"name":tool,"arguments":arguments}));
            let content = &response["structuredContent"];
            let code = if response["isError"] == true {
                content["code"].clone()
            } else {
                client.complete(content["data"].clone())["error"]["code"].clone()
            };
            assert_eq!(code, "PermissionDenied", "{tool} {name}: {response}");
        }
        assert_eq!(destination.exists(), existing, "{name}");
    }
    cli(&["execute", project.manifest.to_str().unwrap()]);
}

#[test]
fn relink_candidates_leave_out_the_records_of_the_project() {
    let project = Project::new();
    beam(&project);
    write_autosave(&project.manifest, &load(&project.manifest), "").unwrap();
    fs::rename(
        project.root.join("mesh.json"),
        project.root.join("renamed.json"),
    )
    .unwrap();
    let opened = report(&isogaze(&["project", "safe-open"], &project.manifest));
    let candidates = opened["mesh_request"]["candidates"].to_string();
    assert!(candidates.contains("renamed.json"), "{candidates}");
    assert!(!candidates.contains("project.json."), "{candidates}");
}

struct Planted {
    project: Project,
    tools: PathBuf,
}

impl Planted {
    fn new() -> Self {
        use std::os::unix::fs::PermissionsExt;
        let project = Project::new();
        beam(&project);
        report(&isogaze(&["project", "checkpoint"], &project.manifest));
        drop(StageStore::open(&StageStore::path_for(&project.manifest)).unwrap());
        fs::create_dir(project.root.join("project.json.proposals")).unwrap();
        let tools = project.root.join("tools");
        fs::create_dir(&tools).unwrap();
        let docker = tools.join("docker");
        fs::write(&docker, "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&docker, fs::Permissions::from_mode(0o700)).unwrap();
        Self { project, tools }
    }

    fn command(&self, arguments: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_isogaze"))
            .args(arguments)
            .arg(&self.project.manifest)
            .env("PATH", &self.tools)
            .output()
            .unwrap()
    }
}

#[test]
fn a_link_in_the_place_of_a_project_record_is_refused_and_its_target_stays() {
    const WORK: &str = "years of engineer work\n";
    type Plant = fn(&Path, &Path);
    let plants: [(&str, Plant); 2] = [
        ("symbolic link", |target, link| {
            std::os::unix::fs::symlink(target, link).unwrap();
        }),
        ("hard link", |target, link| {
            fs::hard_link(target, link).unwrap();
        }),
    ];
    let checkpoint = ["project", "checkpoint"];
    let recover = ["project", "recover"];
    let records: [(&str, &[&str]); 9] = [
        (".lock", &checkpoint),
        (".lock.holder", &checkpoint),
        (".journal.jsonl", &checkpoint),
        (".journal.jsonl", &recover),
        (".prev.json", &checkpoint),
        (".damaged.json", &recover),
        (".stages/lock", &recover),
        (".stages/record.json", &recover),
        (".stages/active-staging.json", &recover),
    ];
    for (kind, plant) in plants {
        for (suffix, command) in records {
            let planted = Planted::new();
            let target = planted.project.root.join("precious.txt");
            fs::write(&target, WORK).unwrap();
            let name = format!("project.json{suffix}");
            let link = planted.project.root.join(&name);
            let _ = fs::remove_file(&link);
            plant(&target, &link);
            if suffix == ".damaged.json" {
                fs::write(&planted.project.manifest, "{").unwrap();
            }
            let output = planted.command(command);
            let label = format!("{kind} {suffix} {command:?}");
            assert_eq!(fs::read_to_string(&target).unwrap(), WORK, "{label}");
            assert!(!output.status.success(), "{label}: {output:?}");
            assert!(stderr(&output).contains(&name), "{label}: {output:?}");
            assert_eq!(fs::read_to_string(&link).unwrap(), WORK, "{label}");
        }
    }
}

#[test]
fn a_linked_autosave_is_neither_read_nor_replaced() {
    let project = Project::new();
    let draft = load(&project.manifest);
    write_autosave(&project.manifest, &draft, "").unwrap();
    let autosave = project.root.join("project.json.autosave.json");
    let target = project.root.join("elsewhere.json");
    fs::rename(&autosave, &target).unwrap();
    let before = fs::read(&target).unwrap();
    std::os::unix::fs::symlink(&target, &autosave).unwrap();
    assert!(load_autosave(&project.manifest).is_err());
    assert!(write_autosave(&project.manifest, &draft, "").is_err());
    let opened = report(&isogaze(&["project", "safe-open"], &project.manifest));
    assert!(opened["warnings"].to_string().contains("autosave.json"));
    assert_eq!(fs::read(&target).unwrap(), before);
    assert!(autosave.is_symlink());
}

fn pending_relink(project: &Project) -> PreviewProject {
    beam(project);
    fs::copy(
        project.root.join("case.json"),
        project.root.join("moved.json"),
    )
    .unwrap();
    let mut edited = PreviewProject::load_safe(&project.manifest)
        .unwrap()
        .project;
    edited
        .extensions
        .insert(
            "pipeline",
            r#"{"version":1,"mesh":"mesh.json","case":"moved.json"}"#,
        )
        .unwrap();
    append_relink(
        &project.manifest,
        &edited,
        "case",
        "case.json",
        "moved.json",
        false,
    )
    .unwrap();
    edited
}

fn run_without_docker(project: &Project) -> Output {
    Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .arg("run")
        .arg(&project.manifest)
        .env("PATH", project.root.join("no-tools"))
        .env("ISOGAZE_STATE_DIR", project.root.join("state"))
        .env("ISOGAZE_MEMORY_BUDGET_BYTES", "1073741824")
        .output()
        .unwrap()
}

fn case_of(manifest: &Path) -> String {
    let pipeline = load(manifest).extensions.get("pipeline").unwrap();
    let pipeline: Value = serde_json::from_str(&pipeline).unwrap();
    pipeline["case"].as_str().unwrap().into()
}

#[test]
fn a_recovered_edit_does_not_come_back_after_the_engineer_undoes_it() {
    let project = Project::new();
    pending_relink(&project);
    let earlier = fs::read(&project.manifest).unwrap();
    let recovered = report(&isogaze(&["project", "recover"], &project.manifest));
    assert_eq!(recovered["manifest_restored"], true);
    assert_eq!(case_of(&project.manifest), "moved.json");

    fs::write(&project.manifest, &earlier).unwrap();
    for _ in 0..2 {
        let again = report(&isogaze(&["project", "recover"], &project.manifest));
        assert_eq!(again["manifest_restored"], false, "{again}");
        assert_eq!(again["manifest_conflict"], Value::Null);
        assert_eq!(fs::read(&project.manifest).unwrap(), earlier);
    }
    assert_eq!(verify(&project).status.code(), Some(0));
    assert_eq!(case_of(&project.manifest), "case.json");
}

#[test]
fn a_failed_run_after_a_settled_edit_does_not_block_the_project() {
    const NO_DOCKER: Option<i32> = Some(5);
    type Settle = fn(&Project, &PreviewProject);
    let settled: [(&str, Settle); 2] = [
        ("recovered", |project, _| {
            report(&isogaze(&["project", "recover"], &project.manifest));
        }),
        ("saved before a kill", |project, edited| {
            edited.save_atomic(&project.manifest).unwrap();
        }),
    ];
    for (label, settle) in settled {
        let project = Project::new();
        let edited = pending_relink(&project);
        settle(&project, &edited);
        for attempt in 0..3 {
            let output = run_without_docker(&project);
            assert_eq!(
                output.status.code(),
                NO_DOCKER,
                "{label} {attempt}: {output:?}"
            );
        }
        let recovered = report(&isogaze(&["project", "recover"], &project.manifest));
        assert_eq!(recovered["manifest_conflict"], Value::Null, "{label}");
        assert_eq!(case_of(&project.manifest), "moved.json", "{label}");
        assert_eq!(
            replay_journal(&project.manifest)
                .unwrap()
                .uncheckpointed_count,
            0,
            "{label}"
        );
    }
}

fn save_project(project: &Project, out: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .arg("save-project")
        .arg(&project.source)
        .arg("--out")
        .arg(out)
        .args(["--name", "saved again"])
        .output()
        .unwrap()
}

#[test]
fn saving_over_a_project_does_not_drop_an_edit_that_waits_for_recovery() {
    let project = Project::new();
    pending_relink(&project);
    let before = fs::read(&project.manifest).unwrap();
    let refused = save_project(&project, &project.manifest);
    assert_eq!(refused.status.code(), Some(REFUSED), "{refused:?}");
    assert!(stderr(&refused).contains("isogaze project recover"));
    assert_eq!(fs::read(&project.manifest).unwrap(), before);
    report(&isogaze(&["project", "recover"], &project.manifest));
    assert_eq!(case_of(&project.manifest), "moved.json");
    report(&save_project(&project, &project.manifest));
    assert_eq!(load(&project.manifest).name, "saved again");
}

#[test]
fn a_linked_project_is_saved_opened_and_recovered_as_the_real_one() {
    let project = Project::new();
    let links = project.root.join("links");
    fs::create_dir(&links).unwrap();
    let link = links.join("link.json");
    std::os::unix::fs::symlink(&project.manifest, &link).unwrap();
    report(&save_project(&project, &link));
    assert!(link.is_symlink());
    assert_eq!(load(&project.manifest).name, "saved again");
    PreviewProject::load_safe(&project.manifest).unwrap();

    beam(&project);
    write_autosave(
        &project.manifest,
        &renamed(&project.manifest, "unsaved"),
        "",
    )
    .unwrap();
    pending_relink(&project);
    let direct = report(&isogaze(&["project", "safe-open"], &project.manifest));
    let linked = report(&isogaze(&["project", "safe-open"], &link));
    assert_eq!(direct["journal"]["uncheckpointed_count"], 1);
    assert_ne!(direct["autosave"], Value::Null);
    assert_eq!(linked, direct);

    for (flag, expected) in [("--status", "present"), ("--discard", "discarded")] {
        let output = Command::new(env!("CARGO_BIN_EXE_isogaze"))
            .args(["project", "autosave"])
            .arg(&link)
            .arg(flag)
            .output()
            .unwrap();
        assert_eq!(report(&output)[expected], true, "{flag}");
    }
    let recovered = report(&isogaze(&["project", "recover"], &link));
    assert_eq!(recovered["manifest_restored"], true);
    assert_eq!(case_of(&project.manifest), "moved.json");
    assert_eq!(fs::read_dir(&links).unwrap().count(), 1);
}

#[test]
fn a_link_without_a_project_is_not_replaced() {
    let project = Project::new();
    let link = project.root.join("link.json");
    std::os::unix::fs::symlink(project.root.join("gone/project.json"), &link).unwrap();
    let refused = save_project(&project, &link);
    assert!(!refused.status.success());
    assert!(stderr(&refused).contains("link"), "{refused:?}");
    assert!(link.is_symlink());
}

#[test]
fn every_damaged_manifest_is_kept() {
    let project = Project::new();
    report(&isogaze(&["project", "checkpoint"], &project.manifest));
    let mut kept = Vec::new();
    for text in ["{ first", "{ second", "{ second"] {
        fs::write(&project.manifest, text).unwrap();
        let recovered = report(&isogaze(&["project", "recover"], &project.manifest));
        let damaged = PathBuf::from(recovered["damaged_manifest"].as_str().unwrap());
        assert_eq!(fs::read_to_string(&damaged).unwrap(), text);
        kept.push(damaged);
    }
    assert_eq!(fs::read_to_string(&kept[0]).unwrap(), "{ first");
    assert_ne!(kept[0], kept[1]);
    assert_eq!(kept[1], kept[2]);
}

#[test]
fn safe_open_says_how_to_restore_a_damaged_manifest() {
    let project = Project::new();
    report(&isogaze(&["project", "checkpoint"], &project.manifest));
    fs::write(&project.manifest, "{").unwrap();
    let refused = isogaze(&["project", "safe-open"], &project.manifest);
    assert_eq!(refused.status.code(), Some(2), "{refused:?}");
    assert!(stderr(&refused).contains("isogaze project recover"));
    fs::remove_file(journal_path_for(&project.manifest)).unwrap();
    let refused = isogaze(&["project", "safe-open"], &project.manifest);
    assert!(!stderr(&refused).contains("isogaze project recover"));
}

#[test]
fn a_record_name_is_reserved_in_every_spelling() {
    let mut project = Project::new();
    let manifest = project.root.join("proj\u{e9}t-stra\u{df}e.json");
    fs::rename(&project.manifest, &manifest).unwrap();
    project.manifest = manifest;
    fs::create_dir(ProposalStore::path_for(&project.manifest)).unwrap();
    let mut client = Client::open(&project);
    for name in [
        "proj\u{e9}t-stra\u{df}e.json.journal.jsonl",
        "proje\u{301}t-stra\u{df}e.json.journal.jsonl",
        "PROJE\u{301}T-STRASSE.json.journal.jsonl",
        "proje\u{301}t-stra\u{df}e.json.proposals/p-0001.json",
    ] {
        let response = client.request(
            "tools/call",
            json!({"name":"export_result","arguments":{
                "destination":project.root.join(name),"format":"slice_csv"
            }}),
        );
        let content = &response["structuredContent"];
        let code = if response["isError"] == true {
            content["code"].clone()
        } else {
            client.complete(content["data"].clone())["error"]["code"].clone()
        };
        assert_eq!(code, "PermissionDenied", "{name}: {response}");
    }
    report(&isogaze(&["project", "checkpoint"], &project.manifest));
}

#[test]
fn a_recovery_that_stops_reports_what_it_already_did() {
    let project = Project::new();
    report(&isogaze(&["project", "checkpoint"], &project.manifest));
    let saved = canonical(&project.manifest);
    let stages = StageStore::path_for(&project.manifest);
    drop(StageStore::open(&stages).unwrap());
    let run = "isogaze-run-abc123";
    fs::create_dir(project.root.join(run)).unwrap();
    fs::write(
        stages.join("active-staging.json"),
        json!({"run_dir":run, "temporary_directory":project.root}).to_string(),
    )
    .unwrap();
    fs::write(&project.manifest, "{ broken").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .args(["project", "recover"])
        .arg(&project.manifest)
        .env("PATH", project.root.join("no-tools"))
        .env("TMPDIR", &project.root)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(5), "{output:?}");
    assert!(stderr(&output).contains("Docker"), "{output:?}");
    let recovered: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(recovered["status"], "incomplete");
    assert_eq!(recovered["manifest_restored"], true);
    assert!(recovered["failures"].to_string().contains("Docker"));
    let damaged = recovered["damaged_manifest"].as_str().unwrap();
    assert_eq!(fs::read_to_string(damaged).unwrap(), "{ broken");
    assert_eq!(canonical(&project.manifest), saved);
}

#[test]
fn a_manifest_conflict_is_not_reported_as_recovered() {
    let project = Project::new();
    pending_relink(&project);
    let edited = renamed(&project.manifest, "edited elsewhere");
    edited.save_atomic(&project.manifest).unwrap();
    let before = fs::read(&project.manifest).unwrap();
    let output = isogaze(&["project", "recover"], &project.manifest);
    assert_eq!(output.status.code(), Some(REFUSED), "{output:?}");
    assert!(stderr(&output).contains("isogaze project checkpoint"));
    let recovered: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(recovered["status"], "conflict");
    assert_ne!(recovered["manifest_conflict"], Value::Null);
    assert_eq!(fs::read(&project.manifest).unwrap(), before);
    report(&isogaze(&["project", "checkpoint"], &project.manifest));
    assert_eq!(verify(&project).status.code(), Some(0));
}

#[test]
fn a_geometry_relink_keeps_the_mode_of_the_mesh_request() {
    use std::os::unix::fs::PermissionsExt;
    let project = Project::new();
    beam(&project);
    let mesh = project.root.join("mesh.json");
    fs::set_permissions(&mesh, fs::Permissions::from_mode(0o664)).unwrap();
    let moved = project.root.join("moved.step");
    fs::copy(project.root.join("cantilever.step"), &moved).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .args(["project", "relink"])
        .arg(&project.manifest)
        .args(["--input", "geometry", "--target"])
        .arg(&moved)
        .output()
        .unwrap();
    report(&output);
    assert!(fs::read_to_string(&mesh).unwrap().contains("moved.step"));
    let mode = fs::metadata(&mesh).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o664);
}
