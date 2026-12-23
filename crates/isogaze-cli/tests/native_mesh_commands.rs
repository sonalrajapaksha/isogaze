use std::fs;
use std::process::Command;

use serde_json::Value;

#[test]
fn registry_inspect_validate_and_convert_share_native_formats() {
    let isogaze = || Command::new(env!("CARGO_BIN_EXE_isogaze"));
    let tmp = tempfile::tempdir().unwrap();
    let obj = tmp.path().join("mesh.OBJ");
    let vtu = tmp.path().join("mesh.vtu");
    fs::write(&obj, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
    let listed = isogaze().arg("formats").output().unwrap();
    assert!(listed.status.success());
    let listed: Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert!(
        listed
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["extensions"] == serde_json::json!(["obj"]))
    );
    let inspect = isogaze().arg("inspect").arg(&obj).output().unwrap();
    assert!(
        inspect.status.success(),
        "{}",
        String::from_utf8_lossy(&inspect.stderr)
    );
    let inspect: Value = serde_json::from_slice(&inspect.stdout).unwrap();
    assert_eq!(inspect["point_count"], 3);
    assert_eq!(inspect["cell_count"], 1);
    let converted = isogaze()
        .arg("convert")
        .arg(&obj)
        .arg(&vtu)
        .output()
        .unwrap();
    assert!(
        converted.status.success(),
        "{}",
        String::from_utf8_lossy(&converted.stderr)
    );
    let validated = isogaze().arg("validate").arg(&vtu).output().unwrap();
    assert!(
        validated.status.success(),
        "{}",
        String::from_utf8_lossy(&validated.stderr)
    );
    let validated: Value = serde_json::from_slice(&validated.stdout).unwrap();
    assert_eq!(validated["point_count"], 3);
    assert_eq!(validated["cell_count"], 1);
}

#[test]
fn frd_uses_requested_result_step() {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/frd/tetra-binary.frd");
    let cli = || Command::new(env!("CARGO_BIN_EXE_isogaze"));
    let metadata = cli().arg("inspect").arg(&source).output().unwrap();
    assert!(
        metadata.status.success(),
        "{}",
        String::from_utf8_lossy(&metadata.stderr)
    );
    let metadata: Value = serde_json::from_slice(&metadata.stdout).unwrap();
    assert_eq!(metadata["frames"][1]["step"], 2);
    let report = cli()
        .arg("validate")
        .arg(&source)
        .args(["--time", "2", "--point-arrays", "NDTEMP"])
        .output()
        .unwrap();
    assert!(
        report.status.success(),
        "{}",
        String::from_utf8_lossy(&report.stderr)
    );
    let report: Value = serde_json::from_slice(&report.stdout).unwrap();
    assert_eq!(report["source_generation"], 2);
    assert_eq!(report["fields"][0]["name"], "NDTEMP");
}
