use isogaze_core::adapter::AdapterConfig;
use std::{fs, process::Command};

#[test]
fn worker_discovery_ignores_scripts_under_the_working_directory() {
    const CHILD: &str = "ISOGAZE_TEST_WORKER_DISCOVERY_ROOT";
    if let Some(root) = std::env::var_os(CHILD) {
        if let Ok(config) = AdapterConfig::discover_default() {
            assert!(!config.worker.starts_with(root));
        }
        return;
    }
    let root = std::env::temp_dir().join(format!("isogaze-discovery-{}", std::process::id()));
    let candidate = root.join("tools/vtk-adapter/worker.py");
    let work = root.join("work");
    fs::create_dir_all(candidate.parent().unwrap()).unwrap();
    fs::create_dir_all(&work).unwrap();
    fs::write(&candidate, []).unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "worker_discovery_ignores_scripts_under_the_working_directory",
        ])
        .env(CHILD, root.canonicalize().unwrap())
        .env_remove("ISOGAZE_VTK_WORKER")
        .current_dir(&work)
        .output()
        .unwrap();
    fs::remove_dir_all(&root).unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{stdout}"
    );
}
