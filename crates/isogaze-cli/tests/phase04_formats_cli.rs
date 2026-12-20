use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn temp_dir(tag: &str) -> PathBuf {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = root().join("target").join(format!(
        "isogaze-cli-p04-{tag}-{}-{seq}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn cli_inspect_and_validate_support_vtm_and_reject_unsupported_extensions() {
    let dir = temp_dir("vtm");
    let vtm = dir.join("mesh.vtm");
    fs::copy(
        root().join("fixtures/phase-02/f-cube.vtu"),
        dir.join("cube.vtu"),
    )
    .unwrap();
    fs::write(
        &vtm,
        r#"<VTKFile type="vtkMultiBlockDataSet"><vtkMultiBlockDataSet><Block index="3"><DataSet index="4" name="cube" file="cube.vtu"/><DataSet index="5" name="missing" file="missing.vtu"/></Block></vtkMultiBlockDataSet></VTKFile>"#,
    )
    .unwrap();

    let inspect = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .arg("inspect")
        .arg(&vtm)
        .output()
        .unwrap();
    assert!(
        inspect.status.success(),
        "{}",
        String::from_utf8_lossy(&inspect.stderr)
    );
    let inspect_out = String::from_utf8(inspect.stdout).unwrap();
    assert!(inspect_out.contains("\"source_kind\":\"vtm\""));
    assert!(inspect_out.contains("\"block_count\":2"));

    let validate = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .arg("validate")
        .arg(&vtm)
        .args(["--block", "3,4", "--cell-arrays", "pressure"])
        .output()
        .unwrap();
    assert!(
        validate.status.success(),
        "{}",
        String::from_utf8_lossy(&validate.stderr)
    );
    let validate_out = String::from_utf8(validate.stdout).unwrap();
    assert!(validate_out.contains("\"point_count\":8"));
    assert!(validate_out.contains("\"cell_count\":1"));
    assert!(validate_out.contains("\"name\":\"pressure\",\"association\":\"cell\""));

    let unsupported = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .args(["inspect", "dataset.cgns"])
        .output()
        .unwrap();
    assert_eq!(unsupported.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&unsupported.stderr).contains("unsupported source format"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_reports_unavailable_adapter_with_exit_code_3() {
    let source = root().join("fixtures/phase-04/cube.vtkhdf");
    let out = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .env("ISOGAZE_VTK_PYTHON", "/nonexistent/isogaze-no-python")
        .arg("validate")
        .arg(&source)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&out.stderr).contains("unavailable"));
}

#[test]
fn cli_normal_access_to_openfoam_vtkhdf_and_exodus_via_adapter() {
    let Some(python) = std::env::var_os("ISOGAZE_VTK_PYTHON") else {
        eprintln!("CLI VTK adapter test skipped: set ISOGAZE_VTK_PYTHON");
        return;
    };
    let fixtures = root().join("fixtures/phase-04");

    // 1. OpenFOAM reconstructed (ASCII + binary) & decomposed
    for (rel, expected_kind, expected_cells, extra_args) in [
        (
            "openfoam-cube/case.foam",
            "openfoam",
            1,
            &["--time", "1", "--cell-arrays", "p"][..],
        ),
        (
            "openfoam-binary/case.foam",
            "openfoam",
            1,
            &["--time", "1", "--cell-arrays", "p"][..],
        ),
        (
            "openfoam-decomposed/case.foam",
            "openfoam_decomposed",
            2,
            &["--time", "0", "--cell-arrays", "p"][..],
        ),
        (
            "cube.vtkhdf",
            "vtkhdf",
            1,
            &["--cell-arrays", "pressure"][..],
        ),
        (
            "cube-time.e",
            "exodus",
            1,
            &["--time", "1", "--cell-arrays", "p"][..],
        ),
    ] {
        let path = fixtures.join(rel);
        let inspect = Command::new(env!("CARGO_BIN_EXE_isogaze"))
            .env("ISOGAZE_VTK_PYTHON", &python)
            .arg("inspect")
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            inspect.status.success(),
            "inspect {rel} failed: {}",
            String::from_utf8_lossy(&inspect.stderr)
        );
        let inspect_json = String::from_utf8(inspect.stdout).unwrap();
        assert!(
            inspect_json.contains(&format!("\"source_kind\":\"{expected_kind}\"")),
            "{inspect_json}"
        );
        assert!(
            inspect_json.contains("\"backend\":\"VTK\""),
            "{inspect_json}"
        );

        let validate = Command::new(env!("CARGO_BIN_EXE_isogaze"))
            .env("ISOGAZE_VTK_PYTHON", &python)
            .arg("validate")
            .arg(&path)
            .args(extra_args)
            .output()
            .unwrap();
        assert!(
            validate.status.success(),
            "validate {rel} failed: {}",
            String::from_utf8_lossy(&validate.stderr)
        );
        let validate_json = String::from_utf8(validate.stdout).unwrap();
        assert!(
            validate_json.contains("\"status\":\"passed\""),
            "{validate_json}"
        );
        assert!(
            validate_json.contains(&format!("\"cell_count\":{expected_cells}")),
            "{validate_json}"
        );
    }

    // 2. Exodus side_set selection through normal CLI flags
    let side_set = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .env("ISOGAZE_VTK_PYTHON", &python)
        .arg("validate")
        .arg(fixtures.join("cube-sets.e"))
        .args([
            "--object-kind",
            "side_set",
            "--block",
            "Unnamed set ID: 8",
            "--point-arrays",
            "",
            "--cell-arrays",
            "",
        ])
        .output()
        .unwrap();
    assert!(
        side_set.status.success(),
        "{}",
        String::from_utf8_lossy(&side_set.stderr)
    );
    let side_json = String::from_utf8(side_set.stdout).unwrap();
    assert!(side_json.contains("\"cell_count\":1"), "{side_json}");
}

fn isogaze() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_isogaze"));
    for name in [
        "ISOGAZE_MEMORY_BUDGET_BYTES",
        "ISOGAZE_STAGING_BUDGET_BYTES",
        "ISOGAZE_SHARED_BUDGET_BYTES",
        "ISOGAZE_WORKER_MEMORY_BYTES",
    ] {
        command.env_remove(name);
    }
    command
}

#[test]
fn cli_refuses_over_budget_sources_with_exit_6_and_no_output() {
    let cube = root().join("fixtures/phase-02/f-cube.vtu");
    let pvd = root().join("fixtures/phase-02/time-series/f-time.pvd");
    for (env_name, source) in [
        ("ISOGAZE_MEMORY_BUDGET_BYTES", cube.clone()),
        ("ISOGAZE_SHARED_BUDGET_BYTES", cube.clone()),
        ("ISOGAZE_MEMORY_BUDGET_BYTES", pvd.clone()),
    ] {
        let out = isogaze()
            .env(env_name, "1024")
            .arg("validate")
            .arg(&source)
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(6),
            "{env_name} {}",
            source.display()
        );
        assert!(out.stdout.is_empty(), "refusal must not report a result");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("refused"), "{stderr}");
    }
    // The same sources are accepted under the default budgets.
    for source in [&cube, &pvd] {
        let out = isogaze().arg("validate").arg(source).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn cli_rejects_malformed_budget_override_instead_of_ignoring_it() {
    let out = isogaze()
        .env("ISOGAZE_MEMORY_BUDGET_BYTES", "plenty")
        .arg("validate")
        .arg(root().join("fixtures/phase-02/f-cube.vtu"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("must be a byte count"));
}

#[test]
fn cli_adapter_refusals_cover_staging_and_worker_memory() {
    let Some(python) = std::env::var_os("ISOGAZE_VTK_PYTHON") else {
        eprintln!("CLI VTK adapter test skipped: set ISOGAZE_VTK_PYTHON");
        return;
    };
    let source = root().join("fixtures/phase-04/cube.vtkhdf");
    let staging = isogaze()
        .env("ISOGAZE_VTK_PYTHON", &python)
        .env("ISOGAZE_STAGING_BUDGET_BYTES", "1024")
        .arg("validate")
        .arg(&source)
        .output()
        .unwrap();
    assert_eq!(staging.status.code(), Some(6));
    assert!(staging.stdout.is_empty());

    let worker = isogaze()
        .env("ISOGAZE_VTK_PYTHON", &python)
        .env("ISOGAZE_WORKER_MEMORY_BYTES", "8388608")
        .arg("validate")
        .arg(&source)
        .output()
        .unwrap();
    if isogaze_core::footprint::sampling_available() {
        assert_eq!(
            worker.status.code(),
            Some(6),
            "{}",
            String::from_utf8_lossy(&worker.stderr)
        );
        assert!(String::from_utf8_lossy(&worker.stderr).contains("memory limit"));
        assert!(worker.stdout.is_empty());
    }

    let report = isogaze()
        .env("ISOGAZE_VTK_PYTHON", &python)
        .env("ISOGAZE_RESOURCE_REPORT", "1")
        .arg("validate")
        .arg(&source)
        .output()
        .unwrap();
    assert!(report.status.success());
    let stderr = String::from_utf8_lossy(&report.stderr);
    assert!(stderr.contains("\"resource_report\""), "{stderr}");
    if isogaze_core::footprint::sampling_available() {
        assert!(
            !stderr.contains("\"worker_peak_footprint\":null"),
            "{stderr}"
        );
    }
}

#[test]
fn cli_field_stats_streams_a_field_and_refuses_over_budget() {
    let cube = root().join("fixtures/phase-02/f-cube.vtu");
    let ok = isogaze()
        .args(["field-stats"])
        .arg(&cube)
        .args(["--field", "pressure", "--association", "cell"])
        .output()
        .unwrap();
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let out = String::from_utf8(ok.stdout).unwrap();
    assert!(
        out.contains("\"count\":1") && out.contains("\"sum\":135"),
        "{out}"
    );
    assert!(out.contains("\"reserved\":"), "{out}");

    let refused = isogaze()
        .env("ISOGAZE_SHARED_BUDGET_BYTES", "1024")
        .args(["field-stats"])
        .arg(&cube)
        .args(["--field", "pressure", "--association", "cell"])
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(6));
    assert!(refused.stdout.is_empty());

    let missing = isogaze()
        .args(["field-stats"])
        .arg(&cube)
        .args(["--field", "nope"])
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(2));
}
