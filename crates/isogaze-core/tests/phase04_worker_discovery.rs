use isogaze_core::adapter::AdapterConfig;
use std::fs;

#[test]
fn worker_discovery_ignores_scripts_planted_under_the_working_directory() {
    let root = std::env::temp_dir().join(format!("isogaze-discovery-{}", std::process::id()));
    let planted = root.join("tools/vtk-adapter/worker.py");
    let work = root.join("work");
    fs::create_dir_all(planted.parent().unwrap()).unwrap();
    fs::create_dir_all(&work).unwrap();
    fs::write(&planted, "raise SystemExit(1)\n").unwrap();
    unsafe { std::env::remove_var("ISOGAZE_VTK_WORKER") };
    std::env::set_current_dir(&work).unwrap();
    let found = AdapterConfig::discover_default().map(|config| config.worker);
    fs::remove_dir_all(&root).unwrap();
    if let Ok(worker) = found {
        assert_ne!(worker, planted);
        assert!(!worker.starts_with(&root));
    }
}
