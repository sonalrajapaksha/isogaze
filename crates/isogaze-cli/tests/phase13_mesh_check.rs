#[cfg(unix)]
mod terminal;

use std::process::Command;

#[test]
fn a_pipe_cannot_change_the_mesh_rule() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("project.json");
    let output = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .args(["part", "mesh-check"])
        .arg(&file)
        .args([
            "waive",
            "--engineer",
            "Reviewer",
            "--reason",
            "Early exploration",
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("interactive terminal"));
    assert!(!file.with_added_extension("mesh-review.json").exists());
}

#[cfg(unix)]
#[test]
fn the_engineer_can_waive_and_reinstate_the_check() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("project.json");
    isogaze_pipeline::draft::create_project(&file, "Plate", &serde_json::json!({})).unwrap();
    for action in ["waive", "require"] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_isogaze"));
        command.args(["part", "mesh-check"]).arg(&file).args([
            action,
            "--engineer",
            "A. Reviewer",
            "--reason",
            "Bench test of plate",
        ]);
        let (ok, report) = terminal::converse(&mut command, terminal::requested_code);
        assert!(ok, "{report}");
        let decision: isogaze_pipeline::draft::MeshDecision = serde_json::from_slice(
            &std::fs::read(file.with_added_extension("mesh-review.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(decision.waived, action == "waive");
    }
}
