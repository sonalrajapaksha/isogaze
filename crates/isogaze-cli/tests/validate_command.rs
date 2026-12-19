use std::{path::PathBuf, process::Command};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("fixtures/phase-02")
        .join(name)
}

#[test]
fn validate_command_reports_real_vtu_schema_and_bounds() {
    let output = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .arg("validate")
        .arg(fixture("f-cube.vtu"))
        .output()
        .expect("launch isogaze binary");

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = String::from_utf8(output.stdout).expect("UTF-8 JSON report");
    assert!(report.starts_with("{\"status\":\"passed\",\"file\":"));
    assert!(report.contains("\"point_count\":8"));
    assert!(report.contains("\"cell_count\":1"));
    assert!(report.contains("\"bounds\":[[0.00000000000000000,1.00000000000000000]"));
    assert!(
        report.contains("\"name\":\"pressure\",\"association\":\"point\",\"dtype\":\"Float64\"")
    );
    assert!(
        report.contains("\"name\":\"pressure\",\"association\":\"cell\",\"dtype\":\"Float64\"")
    );
}

#[test]
fn validate_command_returns_nonzero_for_missing_file() {
    let output = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .args(["validate", "fixtures/phase-02/does-not-exist.vtu"])
        .output()
        .expect("launch isogaze binary");

    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("failed to read VTU file"));
}

#[test]
fn recipe_command_executes_all_f_cube_operators_and_reports_analytic_values() {
    let output = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .arg("recipe")
        .arg(fixture("f-cube.vtu"))
        .output()
        .expect("launch isogaze binary");

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = String::from_utf8(output.stdout).expect("UTF-8 JSON report");
    assert!(report.contains("\"graph_signature\":"));
    assert!(report.contains("\"boundary_faces\":6"));
    assert!(report.contains("\"pressure_range\":[120.00000000000000000,150.00000000000000000]"));
    assert!(report.contains("\"selected_cell_indices\":[0]"));
    assert!(report.contains("\"point_pressure\":135.00000000000000000"));
    assert!(report.contains("\"cell_pressure\":135.00000000000000000"));
}
