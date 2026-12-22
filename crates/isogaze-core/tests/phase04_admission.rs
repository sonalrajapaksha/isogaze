use isogaze_core::{
    admission::{AdmissionError, Dimension, ProductBudgets, SourceEstimate},
    resources::Resources,
    vtk_xml::read_vtu_ascii,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}
fn cube() -> PathBuf {
    root().join("fixtures/phase-02/f-cube.vtu")
}
fn limits(memory: u64, disk: u64, shared: u64) -> Resources {
    Resources {
        memory,
        disk,
        shared,
    }
}

#[test]
fn refusal_in_each_dimension_holds_nothing_and_names_the_dimension() {
    let budgets = ProductBudgets::with_limits(limits(1 << 30, 1 << 20, 1 << 30));
    let held = budgets
        .admit_estimate(
            SourceEstimate {
                points: 8,
                cells: 1,
                file_bytes: 1000,
            },
            1,
            "open",
        )
        .unwrap();
    let before = budgets.held();
    for (request, expected) in [
        (limits(1 << 31, 0, 0), Dimension::Memory),
        (limits(0, 1 << 21, 0), Dimension::Staging),
        (limits(0, 0, 1 << 31), Dimension::Shared),
    ] {
        match budgets.reserve(request, "probe") {
            Err(AdmissionError::Refused { dimension, .. }) => assert_eq!(dimension, expected),
            other => panic!("expected refusal in {expected:?}, got {other:?}"),
        }
        assert_eq!(budgets.held(), before, "refusal must not change the ledger");
    }
    drop(held);
    assert_eq!(budgets.held(), Resources::default());
}

#[test]
fn vtu_admission_is_refused_before_decode_and_released_on_drop() {
    let tight = ProductBudgets::with_limits(limits(1024, 0, 1 << 30));
    let error = tight.admit_vtu(&cube()).unwrap_err();
    assert!(
        matches!(
            error,
            AdmissionError::Refused {
                dimension: Dimension::Memory,
                ..
            }
        ),
        "{error}"
    );
    assert_eq!(tight.held(), Resources::default());

    let roomy = ProductBudgets::with_limits(limits(1 << 30, 0, 1 << 30));
    let admission = roomy.admit_vtu(&cube()).unwrap();
    assert_eq!(roomy.held(), admission.reserved);
    assert!(admission.reserved.shared > 0 && admission.reserved.memory > 0);
    drop(admission);
    assert_eq!(roomy.held(), Resources::default());
}

#[test]
fn render_admission_refusal_preserves_existing_admission() {
    let dataset = read_vtu_ascii(cube(), 1).unwrap();
    let render = SourceEstimate::from_dataset(&dataset).render_shared();
    let budgets = ProductBudgets::with_limits(limits(1 << 30, 0, render + render / 2));
    let first = budgets.admit_render(&dataset, "first").unwrap();
    let held = budgets.held();
    assert!(matches!(
        budgets.admit_render(&dataset, "second"),
        Err(AdmissionError::Refused {
            dimension: Dimension::Shared,
            ..
        })
    ));
    assert_eq!(budgets.held(), held);
    drop(first);
    budgets.admit_render(&dataset, "second").unwrap();
}

#[test]
fn malformed_budget_override_is_an_error_not_a_default() {
    const CHILD: &str = "ISOGAZE_TEST_MALFORMED_BUDGET_CHILD";
    if std::env::var_os(CHILD).is_some() {
        assert!(matches!(
            ProductBudgets::detect(&std::env::temp_dir()),
            Err(AdmissionError::Estimate { .. })
        ));
        return;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "malformed_budget_override_is_an_error_not_a_default",
        ])
        .env(CHILD, "1")
        .env(isogaze_core::admission::ENV_SHARED_BUDGET, "lots")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{stdout}"
    );
}

#[cfg(unix)]
mod worker_memory {
    use super::*;
    use isogaze_core::{
        Association,
        adapter::{AdapterConfig, AdapterError, AdapterRequest, read_adapter},
        footprint,
        graph::CancellationToken,
        resources::Budget,
        vtk_series::SourceGeneration,
    };
    fn config(dir: &Path, worker: PathBuf, limit: u64) -> AdapterConfig {
        AdapterConfig {
            interpreter: "python3".into(),
            worker,
            temporary_root: dir.to_path_buf(),
            output_limit: 1 << 20,
            memory_reservation: limit,
            readable_roots: None,
        }
    }
    fn request() -> AdapterRequest {
        AdapterRequest {
            format: "test".into(),
            source: cube(),
            block: None,
            object_kind: None,
            time: None,
            fields: Some(vec![(Association::Cell, "pressure".into())]),
            extent: None,
        }
    }
    fn scratch(tag: &str) -> PathBuf {
        let dir = root().join(format!(
            "target/isogaze-admission-{tag}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }
    const BALLOON: &str = "import json,sys,time\nblock=bytearray(300*1024*1024)\nfor i in range(0,len(block),4096): block[i]=1\ntime.sleep(30)\n";

    const SUCCESS: &str = "import json,sys,shutil,time\ntime.sleep(0.25)\np=json.load(open(sys.argv[2]));shutil.copyfile(p['source'],p['output']);json.dump({'status':'ok'},open(sys.argv[4],'x'))\n";

    #[test]
    fn worker_over_limit_is_killed_and_nothing_stays_reserved() {
        if !footprint::sampling_available() {
            return;
        }
        let dir = scratch("kill");
        let worker = dir.join("balloon.py");
        fs::write(&worker, BALLOON).unwrap();
        let budget = Budget::new(limits(1 << 30, 1 << 24, 0));
        let generation = SourceGeneration::default();
        let started = std::time::Instant::now();
        let error = read_adapter(
            &config(&dir, worker, 128 << 20),
            &request(),
            &budget,
            &CancellationToken::default(),
            &generation,
            generation.current(),
        )
        .unwrap_err();
        assert!(
            started.elapsed().as_secs() < 20,
            "kill must not wait for the sleep"
        );
        match error {
            AdapterError::WorkerMemory { limit, peak } => {
                assert_eq!(limit, 128 << 20);
                assert!(peak > limit, "peak {peak} must exceed {limit}");
            }
            other => panic!("expected WorkerMemory, got {other}"),
        }
        assert_eq!(budget.used(), Resources::default());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn successful_worker_reports_a_peak_footprint_within_its_limit() {
        if !footprint::sampling_available() {
            return;
        }
        let dir = scratch("peak");
        let worker = dir.join("ok.py");
        fs::write(&worker, SUCCESS).unwrap();
        let budget = Budget::new(limits(1 << 30, 1 << 24, 0));
        let generation = SourceGeneration::default();
        let limit = 256 << 20;
        let result = read_adapter(
            &config(&dir, worker, limit),
            &request(),
            &budget,
            &CancellationToken::default(),
            &generation,
            generation.current(),
        )
        .unwrap();
        let peak = result.peak_footprint.expect("sampler available");
        assert!(peak > 0 && peak <= limit, "peak {peak}");
        let _ = fs::remove_dir_all(&dir);
    }
}

fn series_dir(tag: &str, frames: usize) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("isogaze-pvd-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::copy(cube(), dir.join("cube.vtu")).unwrap();
    let entries: String = (0..frames)
        .map(|i| format!(r#"<DataSet timestep="{i}" file="cube.vtu"/>"#))
        .collect();
    fs::write(
        dir.join("series.pvd"),
        format!(r#"<VTKFile type="Collection"><Collection>{entries}</Collection></VTKFile>"#),
    )
    .unwrap();
    dir
}

#[test]
fn long_series_of_small_frames_charges_shared_overhead_once() {
    let long = series_dir("long", 200);
    let single = series_dir("single", 1);
    let budgets = ProductBudgets::with_limits(limits(64 << 20, 0, 1 << 30));
    let many = budgets
        .admit_pvd_series(&long.join("series.pvd"))
        .expect("small frames fit one fixed overhead");
    let one = budgets
        .admit_pvd_series(&single.join("series.pvd"))
        .unwrap();
    let frame = read_vtu_ascii(cube(), 1).unwrap();
    let retained = frame.points.len() as u64 * 24
        + frame
            .fields
            .iter()
            .map(|f| f.values.len() as u64 * 8)
            .sum::<u64>();
    assert!(retained > 0);
    assert_eq!(many.reserved.memory - one.reserved.memory, 199 * retained);
    assert_eq!(many.reserved.shared, one.reserved.shared);
    drop((many, one));
    fs::remove_dir_all(long).unwrap();
    fs::remove_dir_all(single).unwrap();
}

#[test]
fn decode_admission_reserves_no_shared_render_memory() {
    let budgets = ProductBudgets::with_limits(isogaze_core::resources::Resources {
        memory: 1 << 30,
        disk: 0,
        shared: 40 << 20,
    });
    let estimate = SourceEstimate {
        points: 8,
        cells: 1,
        file_bytes: 1024,
    };
    let mut admission = budgets.admit_decode(estimate, "leaf").unwrap();
    assert_eq!(admission.reserved.shared, 0);
    admission
        .extend(
            &budgets,
            isogaze_core::resources::Resources {
                shared: estimate.render_shared(),
                ..Default::default()
            },
            "leaf",
        )
        .unwrap();
    assert_eq!(budgets.held().shared, estimate.render_shared());
}
