use isogaze_core::project::sha256_bytes;
use isogaze_pipeline::Solver;
use serde_json::{Value, json};
use std::{env, fs, path::Path, process::Command};

fn elmer_store(root: &Path) -> String {
    let receipt = json!({
        "format": 1,
        "solver": "elmer",
        "version": Solver::Elmer.version(),
        "platform": format!("linux-{}", env::consts::ARCH),
        "build_container": Solver::Elmer.image(),
        "files": {}
    })
    .to_string();
    let digest = sha256_bytes(receipt.as_bytes());
    let entry = root.join("entries").join(&digest);
    fs::create_dir_all(&entry).unwrap();
    fs::write(entry.join("receipt.json"), receipt).unwrap();
    digest
}

#[test]
fn a_failed_case_and_the_standing_name_the_stored_engine() {
    let root = tempfile::tempdir().unwrap();
    let store = root.path().join("store");
    let digest = elmer_store(&store);
    let case = root.path().join("linear-static-solid/unreadable-case");
    fs::create_dir_all(&case).unwrap();
    fs::write(case.join("case.json"), "{}").unwrap();
    fs::write(
        case.join("reference.json"),
        json!({
            "quantity": "outputs/tip/value", "unit": "m", "value": 1.0,
            "relative_tolerance": 0.01, "source": "none", "set": "known"
        })
        .to_string(),
    )
    .unwrap();
    let record = root.path().join("evidence.json");
    let check = || {
        let output = Command::new(env!("CARGO_BIN_EXE_isogaze"))
            .args(["capability", "check", "linear-static-solid", "--cases"])
            .arg(root.path())
            .arg("--record")
            .arg(&record)
            .args(["--engine-sha256", &digest])
            .env("ISOGAZE_ENGINE_STORE", &store)
            .output()
            .unwrap();
        let problem = String::from_utf8_lossy(&output.stderr).into_owned();
        serde_json::from_slice::<Value>(&output.stdout).expect(&problem)
    };
    let elmer = json!({
        "name": "Elmer",
        "version": Solver::Elmer.version(),
        "build": format!("stored:sha256:{digest}")
    });
    check();
    let shown = check();
    assert_eq!(shown["capability"]["engine"], elmer);
    assert_eq!(shown["capability"]["failed_cases"], 1);
    let stored: Value = serde_json::from_slice(&fs::read(&record).unwrap()).unwrap();
    let cases = stored["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 1);
    assert_eq!(cases[0]["engine"], elmer);
}
