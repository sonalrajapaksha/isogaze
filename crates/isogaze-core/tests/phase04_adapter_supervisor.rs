#![cfg(unix)]
use isogaze_core::{
    Association,
    adapter::{AdapterConfig, AdapterError, AdapterRequest, inspect_adapter, read_adapter},
    graph::CancellationToken,
    resources::{Budget, ResourceError, Resources},
    vtk_series::SourceGeneration,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

struct TestDir(PathBuf);
impl TestDir {
    fn new() -> Self {
        static NEXT_DIR: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "isogaze-supervisor-test-{}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn worker(&self, body: &str) -> PathBuf {
        let path = self.0.join("worker.py");
        fs::write(&path, body).unwrap();
        path
    }
    fn assert_clean(&self) {
        assert!(fs::read_dir(&self.0).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("isogaze-vtk-")
        }));
    }
}
impl Drop for TestDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu")
}
fn config(dir: &TestDir, worker: PathBuf, limit: u64) -> AdapterConfig {
    AdapterConfig {
        interpreter: "python3".into(),
        worker,
        temporary_root: dir.0.clone(),
        output_limit: limit,
        memory_reservation: 268_435_456,
        readable_roots: None,
    }
}
fn request() -> AdapterRequest {
    AdapterRequest {
        format: "test".into(),
        source: fixture(),
        block: None,
        object_kind: None,
        time: None,
        fields: Some(vec![(Association::Cell, "pressure".into())]),
        extent: None,
    }
}
fn budget() -> Budget {
    Budget::new(Resources {
        memory: 536_870_912,
        disk: 1048576,
        ..Resources::default()
    })
}
const SUCCESS: &str = r#"import json,sys,shutil
p=json.load(open(sys.argv[2]));shutil.copyfile(p['source'],p['output']);json.dump({'status':'ok'},open(sys.argv[4],'x'))
"#;
#[test]
fn supervised_success_releases_reservation_and_cleans_private_files() {
    let dir = TestDir::new();
    let cfg = config(&dir, dir.worker(SUCCESS), 32768);
    let budget = budget();
    let generation = SourceGeneration::default();
    let result = read_adapter(
        &cfg,
        &request(),
        &budget,
        &CancellationToken::default(),
        &generation,
        generation.current(),
    )
    .unwrap();
    assert_eq!(
        result
            .dataset
            .field(Association::Cell, "pressure")
            .unwrap()
            .values
            .value_f64(0),
        Some(135.)
    );
    assert!(result.output_bytes > 0);
    assert_eq!(budget.used(), Resources::default());
    dir.assert_clean();
}
#[test]
fn rejects_oversized_output_and_releases_reservation() {
    let dir = TestDir::new();
    let code = "import json,sys\np=json.load(open(sys.argv[2]));f=open(p['output'],'wb',buffering=0)\nfor _ in range(200): f.write(b'x'*512)\n";
    let cfg = config(&dir, dir.worker(code), 1024);
    let budget = budget();
    let generation = SourceGeneration::default();
    assert!(matches!(
        read_adapter(
            &cfg,
            &request(),
            &budget,
            &CancellationToken::default(),
            &generation,
            generation.current()
        ),
        Err(AdapterError::OutputLimit(1024))
    ));
    assert_eq!(budget.used(), Resources::default());
    dir.assert_clean();
}
#[test]
fn cancellation_kills_worker_and_cleans_up() {
    let dir = TestDir::new();
    let cfg = config(&dir, dir.worker("import time\ntime.sleep(30)\n"), 32768);
    let budget = budget();
    let generation = SourceGeneration::default();
    let token = CancellationToken::default();
    let trigger = token.clone();
    let thread = thread::spawn(move || {
        thread::sleep(Duration::from_millis(150));
        trigger.cancel();
    });
    assert!(matches!(
        read_adapter(
            &cfg,
            &request(),
            &budget,
            &token,
            &generation,
            generation.current()
        ),
        Err(AdapterError::Resource(ResourceError::Cancelled))
    ));
    thread.join().unwrap();
    assert_eq!(budget.used(), Resources::default());
    dir.assert_clean();
}
#[test]
fn rejects_stale_generation_and_reports_missing_interpreter() {
    let dir = TestDir::new();
    let mut cfg = config(&dir, dir.worker(SUCCESS), 32768);
    let budget = budget();
    let generation = SourceGeneration::default();
    let old = generation.current();
    generation.invalidate().unwrap();
    assert!(matches!(
        read_adapter(
            &cfg,
            &request(),
            &budget,
            &CancellationToken::default(),
            &generation,
            old
        ),
        Err(AdapterError::Generation(_))
    ));
    cfg.interpreter = dir.0.join("no-python");
    assert!(matches!(
        read_adapter(
            &cfg,
            &request(),
            &budget,
            &CancellationToken::default(),
            &generation,
            generation.current()
        ),
        Err(AdapterError::Unavailable(_))
    ));
    dir.assert_clean();
}

#[test]
fn optional_real_vtk_worker_runs_under_supervisor() {
    let Some(python) = std::env::var_os("ISOGAZE_VTK_PYTHON") else {
        isogaze_test_support::skip("the VTK supervisor test: set ISOGAZE_VTK_PYTHON");
        return;
    };
    let dir = TestDir::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut cfg = config(&dir, root.join("tools/vtk-adapter/worker.py"), 65536);
    cfg.interpreter = python.into();
    let request = AdapterRequest {
        format: "vtkhdf".into(),
        source: root.join("fixtures/phase-04/cube.vtkhdf"),
        block: None,
        object_kind: None,
        time: None,
        fields: Some(vec![(Association::Cell, "pressure".into())]),
        extent: None,
    };
    let budget = budget();
    let generation = SourceGeneration::default();
    let result = read_adapter(
        &cfg,
        &request,
        &budget,
        &CancellationToken::default(),
        &generation,
        generation.current(),
    )
    .unwrap();
    assert_eq!(result.dataset.fields.len(), 1);
    assert_eq!(
        result
            .dataset
            .field(Association::Cell, "pressure")
            .unwrap()
            .values
            .value_f64(0),
        Some(135.)
    );
    assert_eq!(result.metadata["backend"], "VTK");
    assert!(result.output_bytes < cfg.output_limit);
    drop(result);
    cfg.output_limit = 1024;
    assert!(matches!(
        read_adapter(
            &cfg,
            &request,
            &budget,
            &CancellationToken::default(),
            &generation,
            generation.current()
        ),
        Err(AdapterError::OutputLimit(1024))
    ));
    dir.assert_clean();
}

#[test]
fn rejects_insufficient_budget_before_starting_worker() {
    let dir = TestDir::new();
    let cfg = config(
        &dir,
        dir.worker("raise RuntimeError('should not run')\n"),
        32768,
    );
    let budget = Budget::new(Resources {
        memory: 1,
        disk: 1,
        ..Resources::default()
    });
    let generation = SourceGeneration::default();
    assert!(matches!(
        read_adapter(
            &cfg,
            &request(),
            &budget,
            &CancellationToken::default(),
            &generation,
            generation.current()
        ),
        Err(AdapterError::Resource(ResourceError::TooLarge))
    ));
    dir.assert_clean();
}

#[test]
fn source_invalidation_during_worker_rejects_result() {
    let dir = TestDir::new();
    let code = format!("import time\ntime.sleep(0.3)\n{SUCCESS}");
    let cfg = config(&dir, dir.worker(&code), 32768);
    let budget = budget();
    let generation = SourceGeneration::default();
    let expected = generation.current();
    let invalidate = generation.clone();
    let thread = thread::spawn(move || {
        thread::sleep(Duration::from_millis(100));
        invalidate.invalidate().unwrap();
    });
    assert!(matches!(
        read_adapter(
            &cfg,
            &request(),
            &budget,
            &CancellationToken::default(),
            &generation,
            expected
        ),
        Err(AdapterError::Generation(_))
    ));
    thread.join().unwrap();
    assert_eq!(budget.used(), Resources::default());
    dir.assert_clean();
}

#[test]
fn malformed_or_misplaced_extent_is_refused_before_starting_a_worker() {
    let dir = TestDir::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cfg = config(&dir, root.join("tools/vtk-adapter/worker.py"), 65536);
    let generation = SourceGeneration::default();
    for (format, extent) in [
        ("openfoam", [0, 1, 0, 1, 0, 1]),
        ("vtkhdf", [-1, 1, 0, 1, 0, 1]),
        ("vtkhdf", [2, 1, 0, 1, 0, 1]),
    ] {
        let mut bad = request();
        bad.format = format.into();
        bad.extent = Some(extent);
        let budget = budget();
        let error = read_adapter(
            &cfg,
            &bad,
            &budget,
            &CancellationToken::default(),
            &generation,
            generation.current(),
        )
        .unwrap_err();
        assert!(
            matches!(error, AdapterError::InvalidRequest(_)),
            "{format} {extent:?}: {error:?}"
        );
        assert_eq!(budget.used().memory, 0);
    }
}

#[test]
fn confined_worker_reads_sources_and_writes_only_its_own_staging() {
    use isogaze_core::confinement::FilesystemConfinement;
    use std::os::unix::fs::symlink;

    if !FilesystemConfinement::available() {
        eprintln!("skipping worker filesystem test: confinement unavailable");
        return;
    }
    let dir = TestDir::new();
    let readable = dir.0.join("readable");
    fs::create_dir(&readable).unwrap();
    let source = readable.join("cube.vtu");
    fs::copy(fixture(), &source).unwrap();
    let outside = dir.0.join("outside");
    fs::write(&outside, b"outside").unwrap();
    symlink(&outside, readable.join("link")).unwrap();
    let worker = dir.worker(
        r#"import json, pathlib, shutil, socket, sys

def denied(action):
    try:
        action()
    except PermissionError:
        return
    raise AssertionError("confinement did not deny operation")

def bind():
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as handle:
        handle.bind(("127.0.0.1", 0))

request = json.load(open(sys.argv[2]))
source = pathlib.Path(request["source"])
denied(lambda: source.with_name("link").read_bytes())
denied(lambda: source.with_name("link").write_bytes(b"changed"))
denied(lambda: source.with_name("new").write_bytes(b"changed"))
denied(bind)
shutil.copyfile(source, request["output"])
json.dump({"status":"ok"}, open(sys.argv[4], "x"))
"#,
    );
    let mut cfg = config(&dir, worker, 32768);
    cfg.readable_roots = Some(vec![readable.canonicalize().unwrap()]);
    let mut request = request();
    request.source = source;
    let generation = SourceGeneration::default();
    let result = read_adapter(
        &cfg,
        &request,
        &budget(),
        &CancellationToken::default(),
        &generation,
        generation.current(),
    )
    .unwrap();
    assert_eq!(result.dataset.cells.types.len(), 1);
    assert_eq!(fs::read(outside).unwrap(), b"outside");
    assert!(!readable.join("new").exists());
    dir.assert_clean();
}

#[test]
fn confined_openfoam_catalog_rejects_denied_boundary_read() {
    use isogaze_core::confinement::FilesystemConfinement;
    use std::os::unix::fs::symlink;

    let Some(python) = std::env::var_os("ISOGAZE_VTK_PYTHON") else {
        isogaze_test_support::skip("confined OpenFOAM catalog test: set ISOGAZE_VTK_PYTHON");
        return;
    };
    if !FilesystemConfinement::available() {
        isogaze_test_support::skip(
            "confined OpenFOAM catalog test: filesystem confinement unavailable",
        );
        return;
    }
    let dir = TestDir::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let case = dir.0.join("case");
    fs::create_dir(&case).unwrap();
    let source = case.join("case.foam");
    fs::write(&source, b"").unwrap();
    symlink(
        root.join("fixtures/phase-04/openfoam-cube/constant"),
        case.join("constant"),
    )
    .unwrap();
    let mut config = config(&dir, root.join("tools/vtk-adapter/worker.py"), 65536);
    config.interpreter = python.into();
    config.readable_roots = Some(vec![case.canonicalize().unwrap()]);
    let error =
        inspect_adapter(&config, "openfoam", &source, &CancellationToken::default()).unwrap_err();
    assert!(
        matches!(&error, AdapterError::Worker(message) if message.contains("constant/polyMesh/boundary")
            && (message.contains("[Errno 1]") || message.contains("[Errno 13]"))),
        "{error}"
    );
    dir.assert_clean();
}
