use isogaze_core::{
    graph::CancellationToken,
    workflow::{OpenedSource, default_project_for_source, open_source, run_project_file},
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const VALUE: [&str; 2] = ["135.0", "136.0"];

struct Dataset {
    root: tempfile::TempDir,
    source: PathBuf,
    changing: PathBuf,
    frame: usize,
}

fn copy_of(source: &str, changing: &str, frame: usize) -> Dataset {
    let root = tempfile::tempdir().unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02");
    let from = fixtures.join(source);
    for entry in fs::read_dir(from.parent().unwrap()).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            fs::copy(entry.path(), root.path().join(entry.file_name())).unwrap();
        }
    }
    Dataset {
        source: root.path().join(from.file_name().unwrap()),
        changing: root.path().join(changing),
        root,
        frame,
    }
}

fn datasets() -> [Dataset; 2] {
    [
        copy_of("f-cube.vtu", "f-cube.vtu", 0),
        copy_of("time-series/f-time.pvd", "f-time-001.vtu", 1),
    ]
}

impl Dataset {
    fn read(&self, source: &OpenedSource) -> (String, String) {
        (
            source.sha256().to_owned(),
            format!("{:?}", source.frame_dataset(self.frame).unwrap()),
        )
    }

    fn versions(&self) -> [String; 2] {
        let first = fs::read_to_string(&self.changing).unwrap();
        let number = VALUE.iter().find(|value| first.contains(**value)).unwrap();
        let second = first.replace(number, "137.0");
        assert_ne!(first, second);
        [first, second]
    }

    fn while_it_is_replaced(&self, versions: &[String; 2], pause: Duration, check: impl FnOnce()) {
        let stop = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let part = self.root.path().join("part");
                for version in versions.iter().cycle() {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    fs::write(&part, version).unwrap();
                    fs::rename(&part, &self.changing).unwrap();
                    std::thread::sleep(pause);
                }
            });
            let checked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(check));
            stop.store(true, Ordering::Relaxed);
            if let Err(panic) = checked {
                std::panic::resume_unwind(panic);
            }
        });
    }
}

#[test]
fn a_dataset_replaced_while_it_opens_keeps_the_hash_of_its_values() {
    for dataset in datasets() {
        let versions = dataset.versions();
        let stable = versions.each_ref().map(|version| {
            fs::write(&dataset.changing, version).unwrap();
            dataset.read(&open_source(&dataset.source).unwrap())
        });
        assert_ne!(stable[0].0, stable[1].0);
        assert_ne!(stable[0].1, stable[1].1);
        for pause in [0, 5] {
            dataset.while_it_is_replaced(&versions, Duration::from_millis(pause), || {
                let started = Instant::now();
                let mut opened = 0;
                while started.elapsed() < Duration::from_secs(2) {
                    match open_source(&dataset.source) {
                        Ok(source) => {
                            opened += 1;
                            assert!(
                                stable.contains(&dataset.read(&source)),
                                "{} has the hash of other values",
                                dataset.source.display()
                            );
                        }
                        Err(error) => {
                            assert!(error.to_string().contains("changed while"), "{error}");
                        }
                    }
                }
                assert!(opened > 0 || pause == 0);
            });
        }
    }
}

#[test]
fn a_project_run_reports_the_hash_of_the_dataset_that_it_read() {
    for dataset in datasets() {
        let versions = dataset.versions();
        let manifest = dataset.root.path().join("project.json");
        let source = open_source(&dataset.source).unwrap();
        let project = default_project_for_source(&source, &manifest).unwrap();
        project.save_atomic(&manifest).unwrap();
        let recorded = source.sha256().to_owned();
        for strict in [false, true] {
            dataset.while_it_is_replaced(&versions, Duration::from_millis(5), || {
                let started = Instant::now();
                while started.elapsed() < Duration::from_secs(2) {
                    let token = CancellationToken::default();
                    let Ok((loaded, source, _)) = run_project_file(&manifest, 1, strict, &token)
                    else {
                        continue;
                    };
                    assert_eq!(loaded.observed_source_sha256, source.sha256());
                    assert_eq!(
                        loaded.source_fingerprint_matches,
                        source.sha256() == recorded
                    );
                    assert!(!strict || loaded.source_fingerprint_matches);
                }
            });
        }
    }
}
