use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use isogaze_core::{graph::CancellationToken, project::sha256_file, workflow::run_project_file};

static CLI_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn channel_pvd() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("fixtures/phase-03/openfoam-channel/channel.pvd")
}

fn temp_dir(tag: &str) -> PathBuf {
    let seq = CLI_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(format!(
            "isogaze-cli-p03-{tag}-{}-{seq}",
            std::process::id()
        ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn cli_end_to_end_open_save_execute_export_matches_core_parity_and_exit_codes() {
    let tmp = temp_dir("e2e");
    let project_path = tmp.join("channel-review.isogaze.json");
    let history_csv = tmp.join("pressure_history.csv");
    let slice_csv = tmp.join("slice_z05.csv");
    let figure_svg = tmp.join("pressure_history.svg");
    let figure_png = tmp.join("pressure_history.png");

    // 1. Metadata-only inspect on .pvd series.
    let inspect_out = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .arg("inspect")
        .arg(channel_pvd())
        .output()
        .expect("run isogaze inspect");
    assert!(
        inspect_out.status.success(),
        "{}",
        String::from_utf8_lossy(&inspect_out.stderr)
    );
    let inspect_json = String::from_utf8(inspect_out.stdout).unwrap();
    assert!(inspect_json.contains("\"source_kind\":\"pvd\""));
    assert!(inspect_json.contains("\"frame_count\":4"));
    assert!(inspect_json.contains("\"point_count\":45"));
    assert!(inspect_json.contains("\"cell_count\":16"));

    // 2. Direct physical-time pressure history command.
    let history_out = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .arg("history")
        .arg(channel_pvd())
        .args(["--field", "p", "--point", "2.0,0.5,0.5"])
        .output()
        .expect("run isogaze history");
    assert!(
        history_out.status.success(),
        "{}",
        String::from_utf8_lossy(&history_out.stderr)
    );
    let history_json = String::from_utf8(history_out.stdout).unwrap();
    assert!(history_json.contains("\"sample_mean\":119.75"));
    assert!(history_json.contains("\"time_weighted_mean\":121.75"));
    assert!(history_json.contains("\"trapezoidal_integral\":182.625"));

    // 3. Save minimal durable project.
    let save_out = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .arg("save-project")
        .arg(channel_pvd())
        .arg("--out")
        .arg(&project_path)
        .args([
            "--time",
            "0.75",
            "--field",
            "p",
            "--slice-field",
            "p",
            "--slice-normal",
            "0,0,1",
            "--slice-offset",
            "0.5",
            "--contour-field",
            "p",
            "--contour-value",
            "128",
            "--threshold-field",
            "p",
            "--threshold-min",
            "120",
            "--threshold-max",
            "140",
            "--probe",
            "2,0.5,0.5",
            "--history-field",
            "p",
        ])
        .output()
        .expect("run isogaze save-project");
    assert!(
        save_out.status.success(),
        "{}",
        String::from_utf8_lossy(&save_out.stderr)
    );
    assert!(project_path.exists());

    // 4. Reopen and execute via CLI, verifying exact parity with isogaze_core::workflow.
    let exec_out = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .arg("execute")
        .arg(&project_path)
        .args(["--revision", "5"])
        .output()
        .expect("run isogaze execute");
    assert!(
        exec_out.status.success(),
        "{}",
        String::from_utf8_lossy(&exec_out.stderr)
    );
    let exec_json = String::from_utf8(exec_out.stdout).unwrap();

    let (_loaded, _source, core_outputs) =
        run_project_file(&project_path, 5, true, &CancellationToken::default()).unwrap();
    assert!(exec_json.contains(&format!(
        "\"graph_signature\":{}",
        core_outputs.graph_signature
    )));
    assert!(exec_json.contains("\"boundary_faces\":40"));
    assert!(exec_json.contains("\"area\":18"));
    assert!(exec_json.contains("\"polygon_count\":8"));
    assert!(exec_json.contains("\"area_weighted_mean\":128"));
    assert!(exec_json.contains("\"selected_cell_indices\":[1,2,5,6,9,10,13,14]"));
    assert!(exec_json.contains("\"sample_mean\":119.75"));
    assert!(exec_json.contains("\"time_weighted_mean\":121.75"));

    // 5. Export exact CSVs + SVG + PNG with requested resolution & DPI.
    let export_out = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .arg("export")
        .arg(&project_path)
        .args([
            "--revision",
            "5",
            "--width",
            "640",
            "--height",
            "360",
            "--dpi",
            "200",
        ])
        .arg("--history-csv")
        .arg(&history_csv)
        .arg("--slice-csv")
        .arg(&slice_csv)
        .arg("--figure-svg")
        .arg(&figure_svg)
        .arg("--figure-png")
        .arg(&figure_png)
        .output()
        .expect("run isogaze export");
    assert!(
        export_out.status.success(),
        "{}",
        String::from_utf8_lossy(&export_out.stderr)
    );
    let export_json = String::from_utf8(export_out.stdout).unwrap();
    assert!(export_json.contains("\"status\":\"exported\""));
    assert!(export_json.contains(&sha256_file(&history_csv).unwrap()));
    assert!(export_json.contains(&sha256_file(&slice_csv).unwrap()));
    assert!(export_json.contains(&sha256_file(&figure_svg).unwrap()));
    assert!(export_json.contains(&sha256_file(&figure_png).unwrap()));

    // 6. Cancellation exit code (4) leaves prior committed export intact.
    let before_csv = fs::read_to_string(&history_csv).unwrap();
    let cancel_export = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .arg("export")
        .arg(&project_path)
        .arg("--history-csv")
        .arg(&history_csv)
        .args(["--overwrite", "--cancel-before-commit"])
        .output()
        .expect("run cancelled export");
    assert_eq!(cancel_export.status.code(), Some(4));
    assert_eq!(fs::read_to_string(&history_csv).unwrap(), before_csv);

    let cancel_exec = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .arg("execute")
        .arg(&project_path)
        .arg("--cancel-before-run")
        .output()
        .expect("run cancelled execute");
    assert_eq!(cancel_exec.status.code(), Some(4));

    // 7. Preview quality project is refused by exact export with exit code 3.
    let preview_project_path = tmp.join("preview-only.isogaze.json");
    let save_preview = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .arg("save-project")
        .arg(channel_pvd())
        .arg("--out")
        .arg(&preview_project_path)
        .args(["--quality", "preview"])
        .output()
        .expect("save preview project");
    assert!(save_preview.status.success());

    let refused_export = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .arg("export")
        .arg(&preview_project_path)
        .arg("--history-csv")
        .arg(tmp.join("should-not-exist.csv"))
        .output()
        .expect("run refused preview export");
    assert_eq!(refused_export.status.code(), Some(3));
    assert!(!tmp.join("should-not-exist.csv").exists());

    // 8. Benchmark preview subset (B02/B09/B12).
    let bench_out = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .arg("benchmark")
        .arg(channel_pvd())
        .args(["--trials", "5"])
        .output()
        .expect("run isogaze benchmark");
    assert!(
        bench_out.status.success(),
        "{}",
        String::from_utf8_lossy(&bench_out.stderr)
    );
    let bench_json = String::from_utf8(bench_out.stdout).unwrap();
    assert!(bench_json.contains("\"gate_p95_le_100ms\":true"));
    assert!(bench_json.contains("\"prior_output_preserved\":true"));
    assert!(bench_json.contains("\"surface_area\":18"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn execute_returns_successful_branches_and_a_nonzero_exit_for_a_failed_filter() {
    let tmp = temp_dir("partial");
    let project = tmp.join("project.isogaze.json");
    let filters = tmp.join("filters.json");
    fs::write(
        &filters,
        r#"{"nodes":[
        {"id":7,"input":1,"kind":"contour","field":"absent","value":1},
        {"id":8,"input":7,"kind":"surface"},
        {"id":9,"input":1,"kind":"surface"}
    ]}"#,
    )
    .unwrap();
    let executable = env!("CARGO_BIN_EXE_isogaze");
    let save = Command::new(executable)
        .arg("save-project")
        .arg(channel_pvd())
        .arg("--out")
        .arg(&project)
        .arg("--filters")
        .arg(&filters)
        .output()
        .unwrap();
    assert!(
        save.status.success(),
        "{}",
        String::from_utf8_lossy(&save.stderr)
    );
    let run = Command::new(executable)
        .arg("execute")
        .arg(&project)
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(2));
    let message = String::from_utf8_lossy(&run.stderr);
    assert!(
        message.contains("Filter 7 (contour) failed") && message.contains("absent"),
        "{message}"
    );
    let result: serde_json::Value = serde_json::from_slice(&run.stdout).unwrap();
    assert_eq!(result["status"], "partial");
    let filters = result["filters"].as_array().unwrap();
    let node = |id| filters.iter().find(|node| node["id"] == id).unwrap();
    assert_eq!(node(7)["status"], "failed");
    assert!(node(7)["reason"].as_str().unwrap().contains("absent"));
    assert_eq!(node(8)["status"], "skipped");
    assert_eq!(node(8)["upstream"], 7);
    assert!(node(9)["area"].as_f64().unwrap() > 0.0);
    let failed_vtu = Command::new(executable)
        .arg("execute")
        .arg(&project)
        .args(["--node-vtu", "7"])
        .output()
        .unwrap();
    assert_eq!(failed_vtu.status.code(), Some(2));
    assert!(failed_vtu.stdout.is_empty());
    assert!(String::from_utf8_lossy(&failed_vtu.stderr).contains("absent"));
    fs::remove_dir_all(tmp).unwrap();
}

fn channel_project_with(name: &str, filters: &str) -> (PathBuf, PathBuf) {
    let folder = temp_dir(name);
    let project = folder.join("project.isogaze.json");
    let chain = folder.join("filters.json");
    fs::write(&chain, filters).unwrap();
    let save = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .arg("save-project")
        .arg(channel_pvd())
        .arg("--out")
        .arg(&project)
        .arg("--filters")
        .arg(&chain)
        .output()
        .unwrap();
    assert!(
        save.status.success(),
        "{}",
        String::from_utf8_lossy(&save.stderr)
    );
    (folder, project)
}

#[test]
fn an_unsupported_filter_keeps_its_exit_code_when_the_project_runs() {
    let (folder, project) = channel_project_with(
        "unsupported",
        r#"{"nodes":[
        {"id":7,"input":1,"kind":"calculator","association":"cell","name":"each","formula":"1"},
        {"id":8,"input":7,"kind":"contour","field":"each","value":1}
    ]}"#,
    );
    let history = folder.join("history.csv");
    let run = |args: &[&std::ffi::OsStr]| {
        Command::new(env!("CARGO_BIN_EXE_isogaze"))
            .args(args)
            .output()
            .unwrap()
    };
    for args in [
        vec!["execute".as_ref(), project.as_os_str()],
        vec![
            "execute".as_ref(),
            project.as_os_str(),
            "--node-vtu".as_ref(),
            "8".as_ref(),
        ],
        vec![
            "export".as_ref(),
            project.as_os_str(),
            "--history-csv".as_ref(),
            history.as_os_str(),
        ],
    ] {
        let result = run(&args);
        let message = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.code(), Some(3), "{args:?}: {message}");
        assert!(
            message.contains('8') && message.contains("'each'"),
            "{message}"
        );
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn removed_standard_filters_are_empty_in_the_result() {
    let (folder, project) = channel_project_with("removed", r#"{"removed":[3,4]}"#);
    let run = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .arg("execute")
        .arg(&project)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let outputs = &serde_json::from_slice::<serde_json::Value>(&run.stdout).unwrap()["outputs"];
    assert!(outputs["slice"].is_null() && outputs["contour"].is_null());
    assert_eq!(outputs["surface"]["boundary_faces"], 40);
    let export = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .arg("export")
        .arg(&project)
        .arg("--slice-csv")
        .arg(folder.join("slice.csv"))
        .output()
        .unwrap();
    assert_eq!(export.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&export.stderr).contains("slice"));
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn cli_slice_csv_names_the_filter_node() {
    let (folder, project) = channel_project_with(
        "export-slice-node",
        r#"{"removed":[3],"nodes":[
            {"id":7,"input":1,"kind":"slice","field":"p","normal":[0,0,1],"offset":0.25},
            {"id":9,"input":1,"kind":"slice","field":"p","normal":[0,0,1],"offset":0.75}
        ]}"#,
    );
    let dest = folder.join("slice.csv");
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_isogaze"))
            .arg("export")
            .arg(&project)
            .arg("--slice-csv")
            .arg(&dest)
            .args(args)
            .output()
            .unwrap()
    };
    let ambiguous = run(&[]);
    assert_eq!(ambiguous.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&ambiguous.stderr).contains("[7, 9]"));
    assert!(!dest.exists());
    let selected = run(&["--slice-node", "9"]);
    assert!(
        selected.status.success(),
        "{}",
        String::from_utf8_lossy(&selected.stderr)
    );
    let csv = fs::read_to_string(dest).unwrap();
    assert!(
        csv.lines()
            .skip(1)
            .all(|line| line.split(',').nth(5) == Some("0.75"))
    );
    fs::remove_dir_all(folder).unwrap();
}
