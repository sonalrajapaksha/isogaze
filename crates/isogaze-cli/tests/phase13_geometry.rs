#[cfg(unix)]
mod terminal;

#[cfg(unix)]
use serde_json::Value;
#[cfg(unix)]
use std::fs;
use std::{
    path::{Path, PathBuf},
    process::Command,
};

#[cfg(unix)]
const EXIT_INVALID_INPUT: i32 = 2;
#[cfg(unix)]
const EXIT_RUNTIME_IO: i32 = 5;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/phase13/geometry")
        .join(name)
}

fn geometry(action: &str, step: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_isogaze"));
    command.args(["geometry", action]).arg(step);
    command
}

#[cfg(unix)]
fn skipped_without_the_service(output: &std::process::Output) -> bool {
    let message = String::from_utf8_lossy(&output.stderr);
    let missing = output.status.code() == Some(EXIT_RUNTIME_IO)
        && message.contains("external tool unavailable");
    if missing {
        isogaze_test_support::skip(&message);
    }
    missing
}

#[cfg(unix)]
fn document(folder: &Path) -> Value {
    serde_json::from_slice(&fs::read(folder.join("geometry.json")).unwrap()).unwrap()
}

#[cfg(unix)]
#[test]
fn an_engineer_reviews_and_accepts_a_repair_at_the_terminal() {
    let folder = tempfile::tempdir().unwrap();
    let reviewed = folder.path().join("reviewed");
    let step = fixture("faults/sliver.step");
    let read = geometry("faults", &step)
        .arg("--out")
        .arg(&reviewed)
        .output()
        .unwrap();
    if skipped_without_the_service(&read) {
        return;
    }
    assert!(
        read.status.success(),
        "{}",
        String::from_utf8_lossy(&read.stderr)
    );
    let printed: Value = serde_json::from_slice(&read.stdout).unwrap();
    assert_eq!(printed["findings"][0]["kind"], "sliver_face");
    assert_eq!(printed["changes"][0]["state"], "proposed");
    assert_eq!(
        fs::read(reviewed.join("shape.step")).unwrap(),
        fs::read(&step).unwrap()
    );

    let repair = |out: &Path| {
        let mut command = geometry("repair", &step);
        command
            .arg("--reviewed")
            .arg(reviewed.join("geometry.json"))
            .args(["--accept", "change-1", "--engineer", "A. Engineer", "--out"])
            .arg(out);
        command
    };
    let repaired = folder.path().join("repaired");
    let unattended = repair(&repaired).output().unwrap();
    assert_eq!(unattended.status.code(), Some(EXIT_INVALID_INPUT));
    let (accepted, shown) = terminal::converse(&mut repair(&repaired), |_| "yes".into());
    assert!(!accepted, "{shown}");
    assert!(!repaired.exists());

    let (accepted, shown) = terminal::converse(&mut repair(&repaired), terminal::requested_code);
    assert!(accepted, "{shown}");
    assert!(shown.contains("remove_sliver_face"), "{shown}");
    let made = document(&repaired);
    assert_eq!(made["changes"][0]["state"], "accepted");
    assert_eq!(made["faces"].as_array().unwrap().len(), 6);
}

#[cfg(unix)]
#[test]
fn a_unit_is_stated_by_an_engineer_and_recorded() {
    let folder = tempfile::tempdir().unwrap();
    let step = fixture("faults/no_unit.step");
    let stated = |out: &Path| {
        let mut command = geometry("read", &step);
        command
            .args(["--unit", "inch", "--engineer", "A. Engineer", "--out"])
            .arg(out);
        command
    };
    let out = folder.path().join("stated");
    let unattended = stated(&out).output().unwrap();
    assert_eq!(unattended.status.code(), Some(EXIT_INVALID_INPUT));
    let silent = geometry("read", &step).output().unwrap();
    if skipped_without_the_service(&silent) {
        return;
    }
    let message = String::from_utf8_lossy(&silent.stderr);
    assert!(message.contains("State the unit"), "{message}");

    let (accepted, shown) = terminal::converse(&mut stated(&out), terminal::requested_code);
    assert!(accepted, "{shown}");
    let source = &document(&out)["source"];
    assert_eq!(source["unit"], "inch");
    assert_eq!(source["unit_stated"], true);
}

#[test]
fn a_missing_geometry_runner_leaves_the_destination_available_for_retry() {
    let folder = tempfile::tempdir().unwrap();
    let out = folder.path().join("result");
    let result = geometry("read", &fixture("faults/sliver.step"))
        .env("PATH", folder.path())
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("Docker CLI"));
    assert!(!out.exists());
}
