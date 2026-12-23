#![cfg(unix)]

use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use isogaze_core::autosave::{AutosaveSession, inspect_autosave};
use isogaze_core::journal::{
    JournalError, append_edit, checkpoint_atomic, journal_path_for, replay_journal,
    replay_to_sequence, restore_prior_snapshot,
};
use isogaze_core::project::PreviewProject;
use isogaze_core::project_lock::ProjectLock;
use isogaze_pipeline::{Docker, SolveError, Solver, StageName, StageStore, Template};
use serde_json::{Value, json};

static CONTAINERS: Mutex<()> = Mutex::new(());

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .canonicalize()
        .unwrap()
}

fn isogaze_bin() -> &'static str {
    env!("CARGO_BIN_EXE_isogaze")
}

fn tools_available(solver: Solver) -> bool {
    let token = isogaze_core::graph::CancellationToken::default();
    match Docker::local().and_then(|docker| {
        docker.discover_gmsh(&token)?;
        docker.discover(solver, &token)
    }) {
        Ok(_) => true,
        Err(error @ (SolveError::Unavailable(_) | SolveError::Unsupported(_))) => {
            isogaze_test_support::skip(format!("the {solver:?} durability test: {error}"));
            false
        }
        Err(error) => panic!("{error}"),
    }
}

fn real_docker() -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|path| path.join("docker"))
        .find(|path| path.is_file())
}

fn docker_container_exists(name: &str) -> bool {
    let Some(docker) = real_docker() else {
        return false;
    };
    let output = Command::new(docker)
        .args([
            "ps",
            "-a",
            "--filter",
            &format!("name=^{name}$"),
            "--format",
            "{{.Names}}",
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout.lines().any(|line| line.trim() == name)
}

fn create_pipeline_project(root: &Path, name: &str, case: &str) -> PathBuf {
    let phase07 = fixtures().join("phase07/mesh");
    let request: Value =
        serde_json::from_slice(&fs::read(phase07.join(format!("{name}.json"))).unwrap()).unwrap();
    let geometry = request["geometry"].as_str().unwrap();
    for (source, target) in [
        (
            fixtures().join("phase-02/f-cube.vtu"),
            "cube.vtu".to_string(),
        ),
        (phase07.join(geometry), geometry.to_owned()),
        (
            phase07.join(format!("{name}.json")),
            "mesh.json".to_string(),
        ),
    ] {
        fs::copy(source, root.join(&target)).unwrap();
    }
    fs::write(root.join("case.json"), case).unwrap();
    let manifest = root.join("project.json");
    let output = Command::new(isogaze_bin())
        .arg("save-project")
        .arg(root.join("cube.vtu"))
        .arg("--out")
        .arg(&manifest)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut doc: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    doc["pipeline"] =
        json!({"version": 1, "mesh": "mesh.json", "case": "case.json", "wall_time_s": 300});
    fs::write(&manifest, serde_json::to_string_pretty(&doc).unwrap()).unwrap();
    manifest
}

fn wait_for_file(path: &Path, timeout: Duration) -> Option<String> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Ok(text) = fs::read_to_string(path)
            && !text.trim().is_empty()
        {
            return Some(text);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}

fn sigkill(child: &mut Child) {
    unsafe {
        libc::kill(child.id() as libc::pid_t, libc::SIGKILL);
    }
    let _ = child.wait();
}

#[test]
fn journal_checkpoint_replay_undo_and_corruption_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = create_pipeline_project(
        dir.path(),
        "cantilever",
        Template::LinearCantilever.document(),
    );

    let mut project = PreviewProject::load_safe(&manifest).unwrap().project;
    let external_file = dir.path().join("committed-export.txt");
    fs::write(&external_file, "external-data").unwrap();

    let e1 = append_edit(&manifest, &project, "initial commit").unwrap();
    assert_eq!(e1.sequence, 2);

    project.name = "iteration-2".to_string();
    let cp = checkpoint_atomic(&manifest, &project).unwrap();
    assert_eq!(cp.sequence, 3);
    assert!(cp.prior_snapshot_saved);

    let mut project3 = project.clone();
    project3.name = "iteration-3".to_string();
    let e3 = append_edit(&manifest, &project3, "rename to iteration-3").unwrap();
    assert_eq!(e3.sequence, 4);

    let mut jfile = OpenOptions::new()
        .append(true)
        .open(journal_path_for(&manifest))
        .unwrap();
    jfile.write_all(b"{\"sequence\":5,\"partial").unwrap();
    drop(jfile);

    let safe = Command::new(isogaze_bin())
        .args(["project", "safe-open"])
        .arg(&manifest)
        .output()
        .unwrap();
    assert!(safe.status.success());
    let safe_json: Value = serde_json::from_slice(&safe.stdout).unwrap();
    assert_eq!(safe_json["journal"]["latest_sequence"], 4);
    assert_eq!(safe_json["journal"]["uncheckpointed_count"], 1);
    assert_eq!(safe_json["journal"]["discarded_tail"]["line_number"], 5);

    let recover = Command::new(isogaze_bin())
        .args(["project", "recover"])
        .arg(&manifest)
        .output()
        .unwrap();
    assert!(recover.status.success());
    let rec_json: Value = serde_json::from_slice(&recover.stdout).unwrap();
    assert_eq!(rec_json["journal_truncated"], true);
    assert_eq!(rec_json["manifest_restored"], true);
    assert_eq!(rec_json["discarded_tail"]["line_number"], 5);

    let restored = PreviewProject::load_safe(&manifest).unwrap().project;
    assert_eq!(restored.name, "iteration-3");

    let undone = replay_to_sequence(&manifest, 2).unwrap();
    assert_eq!(undone.name, "cube");
    assert_eq!(fs::read_to_string(&external_file).unwrap(), "external-data");

    let prior = restore_prior_snapshot(&manifest).unwrap();
    assert_eq!(prior.name, "iteration-2");

    let jpath = journal_path_for(&manifest);
    let mut lines: Vec<String> = fs::read_to_string(&jpath)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    lines[2] = lines[2].replacen("iteration-2", "corrupted-2", 1);
    fs::write(&jpath, format!("{}\n", lines.join("\n"))).unwrap();
    assert!(matches!(
        replay_journal(&manifest),
        Err(JournalError::CorruptEntry { line_number: 3, .. })
    ));
    assert_eq!(
        restore_prior_snapshot(&manifest).unwrap().name,
        "iteration-2"
    );
}

#[test]
fn autosave_interval_and_non_destructive_restore() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = create_pipeline_project(
        dir.path(),
        "cantilever",
        Template::LinearCantilever.document(),
    );
    let saved_bytes = fs::read(&manifest).unwrap();

    let mut session = AutosaveSession::new(manifest.clone(), Duration::from_secs(30)).unwrap();
    let mut draft = PreviewProject::load_safe(&manifest).unwrap().project;
    draft.name = "uncommitted-work".to_string();
    session.mark_dirty(draft);
    let now = Instant::now();
    assert!(session.tick(now).unwrap());
    assert!(!session.tick(now + Duration::from_secs(29)).unwrap());
    assert!(session.tick(now + Duration::from_secs(30)).unwrap());

    assert_eq!(fs::read(&manifest).unwrap(), saved_bytes);

    let status = Command::new(isogaze_bin())
        .args(["project", "autosave"])
        .arg(&manifest)
        .arg("--status")
        .output()
        .unwrap();
    assert!(status.status.success());
    let status_json: Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(status_json["present"], true);
    assert_eq!(status_json["differs_from_saved"], true);

    let refused_overwrite = Command::new(isogaze_bin())
        .args(["project", "autosave"])
        .arg(&manifest)
        .arg("--restore")
        .arg(&manifest)
        .output()
        .unwrap();
    assert_eq!(refused_overwrite.status.code(), Some(6));
    assert_eq!(fs::read(&manifest).unwrap(), saved_bytes);

    let restored_path = dir.path().join("recovered-draft.json");
    let restored = Command::new(isogaze_bin())
        .args(["project", "autosave"])
        .arg(&manifest)
        .arg("--restore")
        .arg(&restored_path)
        .output()
        .unwrap();
    assert!(restored.status.success());
    assert_eq!(
        PreviewProject::from_json(&fs::read_to_string(&restored_path).unwrap())
            .unwrap()
            .name,
        "uncommitted-work"
    );

    let discard = Command::new(isogaze_bin())
        .args(["project", "autosave"])
        .arg(&manifest)
        .arg("--discard")
        .output()
        .unwrap();
    assert!(discard.status.success());
    assert!(inspect_autosave(&manifest).unwrap().is_none());
}

#[test]
fn safe_open_runs_no_external_tools_and_keeps_readable_parts_usable() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = create_pipeline_project(
        dir.path(),
        "cantilever",
        Template::LinearCantilever.document(),
    );

    let trap_bin = dir.path().join("trap-bin");
    let trap_log = dir.path().join("trap-invoked.log");
    fs::create_dir(&trap_bin).unwrap();
    for tool in ["docker", "python3", "python"] {
        let script = trap_bin.join(tool);
        fs::write(
            &script,
            format!(
                "#!/bin/sh\necho '{tool}' >> '{}'\nexit 99\n",
                trap_log.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fs::create_dir(dir.path().join("moved")).unwrap();
    fs::rename(
        dir.path().join("cube.vtu"),
        dir.path().join("moved/cube.vtu"),
    )
    .unwrap();

    let lock = ProjectLock::try_acquire(&manifest).unwrap();
    let output = Command::new(isogaze_bin())
        .env("PATH", &trap_bin)
        .args(["project", "safe-open"])
        .arg(&manifest)
        .arg("--search-root")
        .arg(dir.path().join("moved"))
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(!trap_log.exists());

    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["lock"]["state"], "held_by_other");
    assert_eq!(report["source"]["status"], "missing");
    assert_eq!(
        report["source"]["candidates"][0]["fingerprint_matches"],
        true
    );
    let usable = report["usable_parts"].as_array().unwrap();
    assert!(usable.iter().any(|v| v == "pipeline_descriptor"));
    assert!(usable.iter().any(|v| v == "pipeline_case_document"));
    let blocked = report["blocked_parts"].as_array().unwrap();
    assert!(blocked.iter().any(|v| v == "preview_source"));

    let blocked_cp = Command::new(isogaze_bin())
        .args(["project", "checkpoint"])
        .arg(&manifest)
        .output()
        .unwrap();
    assert_eq!(blocked_cp.status.code(), Some(6));
    drop(lock);

    let bad_schema = dir.path().join("newer-schema.json");
    let raw = fs::read_to_string(&manifest)
        .unwrap()
        .replace("\"schema_version\": 1", "\"schema_version\": 99");
    fs::write(&bad_schema, raw).unwrap();
    let unsupported = Command::new(isogaze_bin())
        .args(["project", "safe-open"])
        .arg(&bad_schema)
        .output()
        .unwrap();
    assert_eq!(unsupported.status.code(), Some(3));
}

fn store_cantilever_stages(root: &Path, manifest: &Path) -> PathBuf {
    let store_path = StageStore::path_for(manifest);
    let store = StageStore::open(&store_path).unwrap();
    let mut records = Vec::new();
    for stage in StageName::ALL {
        let dir_name = match stage {
            StageName::Geometry => "geometry",
            StageName::Mesh => "mesh",
            StageName::Case => "case",
            StageName::Solve => "solve",
            StageName::Verify => "verify",
        };
        let stage_dir = store_path.join(dir_name);
        fs::create_dir_all(&stage_dir).unwrap();
        if stage == StageName::Geometry {
            fs::copy(
                root.join("cantilever.step"),
                stage_dir.join("cantilever.step"),
            )
            .unwrap();
        } else {
            fs::write(stage_dir.join("marker.txt"), dir_name).unwrap();
        }
        let digest = isogaze_core::project::sha256_bytes(dir_name.as_bytes());
        let file_name = if stage == StageName::Geometry {
            "cantilever.step"
        } else {
            "marker.txt"
        };
        let file_sha = isogaze_core::project::sha256_file(stage_dir.join(file_name)).unwrap();
        let listing = format!("{}:{file_name}:{file_sha}\n", file_name.len());
        let tree_sha = isogaze_core::project::sha256_bytes(listing.as_bytes());
        records.push(json!({
            "stage": dir_name,
            "signature": digest,
            "artifact_sha256": tree_sha,
        }));
    }
    fs::write(
        store_path.join("record.json"),
        json!({"version": 1, "stages": records}).to_string(),
    )
    .unwrap();
    drop(store);
    assert_eq!(StageStore::inspect_intact(&store_path).len(), 5);
    store_path
}

#[test]
fn a_moved_mesh_request_keeps_its_results_only_with_the_stored_geometry() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Beside {
        Same,
        Other,
        Nothing,
    }
    for old_request_stays in [false, true] {
        for beside in [Beside::Same, Beside::Other, Beside::Nothing] {
            let label = format!("{beside:?}, old request stays: {old_request_stays}");
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let manifest =
                create_pipeline_project(root, "cantilever", Template::LinearCantilever.document());
            let store_path = store_cantilever_stages(root, &manifest);
            let digest = |name: &str| isogaze_core::project::sha256_file(root.join(name)).unwrap();
            fs::write(
                store_path.join("inputs.json"),
                json!({
                    "version": 1,
                    "record_sha256": digest("project.json.stages/record.json"),
                    "mesh_request_sha256": digest("mesh.json"),
                    "case_sha256": digest("case.json"),
                })
                .to_string(),
            )
            .unwrap();
            fs::create_dir(root.join("moved")).unwrap();
            fs::copy(root.join("mesh.json"), root.join("moved/mesh.json")).unwrap();
            if !old_request_stays {
                fs::remove_file(root.join("mesh.json")).unwrap();
            }
            let mut geometry = fs::read(root.join("cantilever.step")).unwrap();
            if beside == Beside::Other {
                geometry.push(b'\n');
            }
            if beside != Beside::Nothing {
                fs::write(root.join("moved/cantilever.step"), geometry).unwrap();
            }
            let relink = |options: &[&str]| {
                Command::new(isogaze_bin())
                    .args(["project", "relink"])
                    .arg(&manifest)
                    .args(["--input", "mesh", "--target"])
                    .arg(root.join("moved/mesh.json"))
                    .args(options)
                    .output()
                    .unwrap()
            };
            let before = fs::read(&manifest).unwrap();
            let first = relink(&[]);
            if beside == Beside::Same {
                assert!(first.status.success(), "{label}: {first:?}");
                let linked: Value = serde_json::from_slice(&first.stdout).unwrap();
                assert_eq!(linked["content_changed"], false, "{label}");
                assert_eq!(linked["invalidated_stages"], json!([]), "{label}");
                assert_eq!(StageStore::inspect_intact(&store_path).len(), 5, "{label}");
                continue;
            }
            assert_eq!(first.status.code(), Some(6), "{label}: {first:?}");
            let message = String::from_utf8_lossy(&first.stderr);
            assert!(message.contains("its geometry"), "{label}: {message}");
            assert_eq!(fs::read(&manifest).unwrap(), before, "{label}");
            assert_eq!(StageStore::inspect_intact(&store_path).len(), 5, "{label}");

            let accepted = relink(&["--accept-changed"]);
            assert!(accepted.status.success(), "{label}: {accepted:?}");
            let linked: Value = serde_json::from_slice(&accepted.stdout).unwrap();
            assert_eq!(linked["content_changed"], true, "{label}");
            assert_eq!(
                linked["invalidated_stages"],
                json!(["mesh", "case", "solve", "verify"]),
                "{label}"
            );
            let warnings = linked["warnings"].to_string();
            assert!(warnings.contains("its geometry"), "{label}: {warnings}");
            assert_eq!(
                StageStore::inspect_intact(&store_path),
                vec![StageName::Geometry],
                "{label}"
            );
        }
    }
}

#[test]
fn relink_requires_decision_on_content_change_and_invalidates_only_affected_stages() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = create_pipeline_project(
        dir.path(),
        "cantilever",
        Template::LinearCantilever.document(),
    );

    let store_path = store_cantilever_stages(dir.path(), &manifest);

    fs::create_dir(dir.path().join("relocated")).unwrap();
    let moved_vtu = dir.path().join("relocated/cube.vtu");
    fs::rename(dir.path().join("cube.vtu"), &moved_vtu).unwrap();

    let relink_same = Command::new(isogaze_bin())
        .args(["project", "relink"])
        .arg(&manifest)
        .args(["--input", "source", "--target"])
        .arg(&moved_vtu)
        .output()
        .unwrap();
    assert!(
        relink_same.status.success(),
        "{}",
        String::from_utf8_lossy(&relink_same.stderr)
    );
    let out_same: Value = serde_json::from_slice(&relink_same.stdout).unwrap();
    assert_eq!(out_same["content_changed"], false);
    assert_eq!(out_same["invalidated_stages"], json!([]));
    assert_eq!(StageStore::inspect_intact(&store_path).len(), 5);

    let modified_case = dir.path().join("relocated/case-modified.json");
    let mut case_doc: Value =
        serde_json::from_slice(&fs::read(dir.path().join("case.json")).unwrap()).unwrap();
    case_doc["materials"][0]["young_modulus_pa"] = json!(180e9);
    fs::write(
        &modified_case,
        serde_json::to_string_pretty(&case_doc).unwrap(),
    )
    .unwrap();

    let refused = Command::new(isogaze_bin())
        .args(["project", "relink"])
        .arg(&manifest)
        .args(["--input", "case", "--target"])
        .arg(&modified_case)
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(6));
    assert_eq!(StageStore::inspect_intact(&store_path).len(), 5);

    let accepted = Command::new(isogaze_bin())
        .args(["project", "relink"])
        .arg(&manifest)
        .args(["--input", "case", "--target"])
        .arg(&modified_case)
        .arg("--accept-changed")
        .output()
        .unwrap();
    assert!(
        accepted.status.success(),
        "{}",
        String::from_utf8_lossy(&accepted.stderr)
    );
    let out_case: Value = serde_json::from_slice(&accepted.stdout).unwrap();
    assert_eq!(out_case["content_changed"], true);
    assert_eq!(
        out_case["invalidated_stages"],
        json!(["case", "solve", "verify"])
    );
    assert_eq!(
        StageStore::inspect_intact(&store_path),
        vec![StageName::Geometry, StageName::Mesh]
    );

    let modified_geom = dir.path().join("relocated/cantilever-v2.step");
    let mut geom_text = fs::read_to_string(dir.path().join("cantilever.step")).unwrap();
    geom_text.push('\n');
    fs::write(&modified_geom, geom_text).unwrap();

    let accepted_geom = Command::new(isogaze_bin())
        .args(["project", "relink"])
        .arg(&manifest)
        .args(["--input", "geometry", "--target"])
        .arg(&modified_geom)
        .arg("--accept-changed")
        .output()
        .unwrap();
    assert!(
        accepted_geom.status.success(),
        "{}",
        String::from_utf8_lossy(&accepted_geom.stderr)
    );
    let out_geom: Value = serde_json::from_slice(&accepted_geom.stdout).unwrap();
    assert_eq!(out_geom["content_changed"], true);
    assert_eq!(out_geom["invalidated_stages"], json!(["geometry", "mesh"]));
    assert!(StageStore::inspect_intact(&store_path).is_empty());
}

#[test]
fn disk_refusal_via_rlimit_fsize_and_readonly_dir_preserves_committed_project() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = create_pipeline_project(
        dir.path(),
        "cantilever",
        Template::LinearCantilever.document(),
    );
    let original_bytes = fs::read(&manifest).unwrap();

    let mut cmd = Command::new(isogaze_bin());
    cmd.args(["project", "checkpoint"]).arg(&manifest);
    unsafe {
        cmd.pre_exec(|| {
            let limit = libc::rlimit {
                rlim_cur: 64,
                rlim_max: 64,
            };
            if libc::setrlimit(libc::RLIMIT_FSIZE, &limit) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
            Ok(())
        });
    }
    let output = cmd.output().unwrap();
    assert!(!output.status.success());
    assert_eq!(fs::read(&manifest).unwrap(), original_bytes);
    for entry in fs::read_dir(dir.path()).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        assert!(
            !name.contains(".isogaze.tmp."),
            "temp file left behind: {name}"
        );
    }

    let ro_dir = dir.path().join("readonly");
    fs::create_dir(&ro_dir).unwrap();
    let ro_manifest = ro_dir.join("project.json");
    fs::write(&ro_manifest, &original_bytes).unwrap();
    fs::set_permissions(&ro_dir, fs::Permissions::from_mode(0o500)).unwrap();

    let ro_out = Command::new(isogaze_bin())
        .args(["project", "checkpoint"])
        .arg(&ro_manifest)
        .output()
        .unwrap();
    fs::set_permissions(&ro_dir, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(!ro_out.status.success());
    assert_eq!(fs::read(&ro_manifest).unwrap(), original_bytes);
}

#[test]
fn real_sigkill_during_mesh_and_solve_cleans_containers_and_continues() {
    let _guard = CONTAINERS.lock().unwrap_or_else(|e| e.into_inner());
    if !tools_available(Solver::OpenFoam) {
        return;
    }
    let Some(real) = real_docker() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let case = Template::LaminarPipe
        .document()
        .replace("\"length_m\": 0.03", "\"length_m\": 0.1");
    let manifest = create_pipeline_project(dir.path(), "pipe-swept", &case);

    let bin = dir.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let started_marker = dir.path().join("container-started");
    let wrapper = bin.join("docker");
    fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nif test \"$5\" = start; then\n  echo \"$7\" > '{}'\nfi\nexec '{}' \"$@\"\n",
            started_marker.display(),
            real.display(),
        ),
    )
    .unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700)).unwrap();

    let run_cmd = |use_wrapper: bool| {
        let mut cmd = Command::new(isogaze_bin());
        if use_wrapper {
            let mut paths = vec![bin.clone()];
            paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
            cmd.env("PATH", std::env::join_paths(paths).unwrap());
        }
        cmd.env("ISOGAZE_STATE_DIR", dir.path().join("state"))
            .env("ISOGAZE_MEMORY_BUDGET_BYTES", "1073741824")
            .arg("run")
            .arg(&manifest);
        cmd
    };

    let mut mesh_child = run_cmd(true)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mesh_container = wait_for_file(&started_marker, Duration::from_secs(30))
        .expect("mesh container should start")
        .trim()
        .to_string();
    assert!(
        mesh_container.starts_with("isogaze-mesh-"),
        "{mesh_container}"
    );
    sigkill(&mut mesh_child);

    let verify_after_mesh_kill = Command::new(isogaze_bin())
        .arg("verify")
        .arg(&manifest)
        .output()
        .unwrap();
    assert_eq!(verify_after_mesh_kill.status.code(), Some(2));

    let recover = Command::new(isogaze_bin())
        .args(["project", "recover"])
        .arg(&manifest)
        .output()
        .unwrap();
    assert!(
        recover.status.success(),
        "{}",
        String::from_utf8_lossy(&recover.stderr)
    );
    let rec_json: Value = serde_json::from_slice(&recover.stdout).unwrap();
    assert_eq!(
        rec_json["recovered_containers"][0]["container_name"],
        mesh_container
    );
    assert!(!docker_container_exists(&mesh_container));

    let full = run_cmd(false).output().unwrap();
    assert_eq!(
        full.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&full.stderr)
    );

    let mut case_val: Value =
        serde_json::from_slice(&fs::read(dir.path().join("case.json")).unwrap()).unwrap();
    case_val["boundaries"][0]["mean_velocity_m_s"] = json!(0.0018);
    fs::write(
        dir.path().join("case.json"),
        serde_json::to_string_pretty(&case_val).unwrap(),
    )
    .unwrap();
    let _ = fs::remove_file(&started_marker);

    let mut solve_child = run_cmd(true)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let solve_container = wait_for_file(&started_marker, Duration::from_secs(30))
        .expect("solve container should start")
        .trim()
        .to_string();
    assert!(
        solve_container.starts_with("isogaze-solve-"),
        "{solve_container}"
    );
    let active_json: Value = serde_json::from_slice(
        &fs::read(dir.path().join("project.json.stages/active-staging.json")).unwrap(),
    )
    .unwrap();
    let run_dir = active_json["run_dir"].as_str().unwrap();
    let solver_log = std::env::temp_dir()
        .join(run_dir)
        .join(&solve_container)
        .join("solver.log");
    let progress_deadline = Instant::now() + Duration::from_secs(30);
    let mut saw_progress = false;
    while Instant::now() < progress_deadline {
        if let Ok(text) = fs::read_to_string(&solver_log)
            && text.contains("Time = 5")
        {
            saw_progress = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(saw_progress, "solver did not report Time = 5 before kill");
    sigkill(&mut solve_child);

    let verify_after_solve_kill = Command::new(isogaze_bin())
        .arg("verify")
        .arg(&manifest)
        .output()
        .unwrap();
    assert_eq!(verify_after_solve_kill.status.code(), Some(2));
    let record_text =
        fs::read_to_string(dir.path().join("project.json.stages/record.json")).unwrap();
    assert!(!record_text.contains("\"solve\""));

    let continued = run_cmd(false).output().unwrap();
    assert_eq!(
        continued.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&continued.stderr)
    );
    assert!(!docker_container_exists(&solve_container));
    let summary: Value = serde_json::from_slice(&continued.stdout).unwrap();
    let stages = summary["stages"].as_array().unwrap();
    assert_eq!(stages[0]["reused"], true);
    assert_eq!(stages[1]["reused"], true);
    assert_eq!(stages[3]["reused"], false);
    assert!(
        StageStore::inspect_abandoned_containers(&dir.path().join("project.json.stages"))
            .is_empty()
    );
}

#[test]
fn real_sigkill_of_mcp_client_and_mcp_server_during_solve() {
    let _guard = CONTAINERS.lock().unwrap_or_else(|e| e.into_inner());
    if !tools_available(Solver::OpenFoam) {
        return;
    }
    let Some(real) = real_docker() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let outputs = dir.path().join("outputs");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&outputs).unwrap();
    fs::copy(
        fixtures().join("phase-02/f-cube.vtu"),
        data.join("cube.vtu"),
    )
    .unwrap();
    let mut case: Value =
        serde_json::from_slice(&fs::read(fixtures().join("phase06/pipe.json")).unwrap()).unwrap();
    case["physics"]["iterations"] = json!(600);
    fs::write(data.join("pipe.json"), case.to_string()).unwrap();

    let manifest = dir.path().join("project.json");
    let save = Command::new(isogaze_bin())
        .arg("save-project")
        .arg(data.join("cube.vtu"))
        .arg("--out")
        .arg(&manifest)
        .output()
        .unwrap();
    assert!(save.status.success());
    let mut doc: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    doc["agent_scope"] = json!({
        "readable_roots": ["data", "."],
        "writable_roots": ["outputs", "."],
        "allowed_tools": ["solve_run", "job_status", "job_cancel", "project_read"],
        "budget": {
            "memory_bytes": 1073741824_u64,
            "disk_bytes": 134217728_u64,
            "wall_time_ms": 120000_u64,
            "concurrent_processes": 2
        },
        "approval": {
            "starts_process_requires_approval": false,
            "allow_unconfined_adapters": false
        }
    });
    fs::write(&manifest, serde_json::to_string_pretty(&doc).unwrap()).unwrap();

    let bin = dir.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let started_marker = dir.path().join("mcp-container-started");
    let wrapper = bin.join("docker");
    fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nif test \"$5\" = start; then\n  echo \"$7\" > '{}'\nfi\nexec '{}' \"$@\"\n",
            started_marker.display(),
            real.display(),
        ),
    )
    .unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700)).unwrap();

    let spawn_server = || {
        let mut paths = vec![bin.clone()];
        paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
        Command::new(isogaze_bin())
            .env("PATH", std::env::join_paths(paths).unwrap())
            .env("ISOGAZE_MEMORY_BUDGET_BYTES", "1073741824")
            .args(["agent", "serve", "--project"])
            .arg(&manifest)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };

    let start_solve = |child: &mut Child, dest_name: &str| {
        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut send = |msg: Value| {
            writeln!(stdin, "{msg}").unwrap();
            stdin.flush().unwrap();
        };
        send(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "durability-test", "version": "1"}
            }
        }));
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        send(json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "solve_run",
                "arguments": {
                    "path": "data/pipe.json",
                    "destination": format!("outputs/{dest_name}")
                }
            }
        }));
        line.clear();
        stdout.read_line(&mut line).unwrap();
        (stdin, stdout)
    };

    let mut server1 = spawn_server();
    let (stdin1, stdout1) = start_solve(&mut server1, "disconnect-result.json");
    let c1 = wait_for_file(&started_marker, Duration::from_secs(30))
        .expect("mcp solve container should start")
        .trim()
        .to_string();
    drop(stdin1);
    drop(stdout1);
    let status1 = server1.wait().unwrap();
    assert!(status1.success());
    assert!(!docker_container_exists(&c1));
    assert!(!outputs.join("disconnect-result.json").exists());
    assert!(!outputs.join(&c1).exists());

    let _ = fs::remove_file(&started_marker);
    let mut server2 = spawn_server();
    let (_stdin2, _stdout2) = start_solve(&mut server2, "server-kill-result.json");
    let c2 = wait_for_file(&started_marker, Duration::from_secs(30))
        .expect("second mcp solve container should start")
        .trim()
        .to_string();
    sigkill(&mut server2);
    assert!(!outputs.join("server-kill-result.json").exists());

    let recover = Command::new(isogaze_bin())
        .args(["project", "recover"])
        .arg(&manifest)
        .arg("--staging-root")
        .arg(&outputs)
        .output()
        .unwrap();
    assert!(
        recover.status.success(),
        "{}",
        String::from_utf8_lossy(&recover.stderr)
    );
    let rec_json: Value = serde_json::from_slice(&recover.stdout).unwrap();
    assert_eq!(rec_json["recovered_containers"][0]["container_name"], c2);
    assert!(!docker_container_exists(&c2));
    assert!(!outputs.join(&c2).exists());
    assert!(PreviewProject::load_safe(&manifest).is_ok());
}
