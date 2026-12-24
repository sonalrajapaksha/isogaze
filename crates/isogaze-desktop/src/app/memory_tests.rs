use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use isogaze_core::{
    Dataset,
    admission::ProductBudgets,
    execution::estimate_filter_bytes,
    graph::GraphRevision,
    resources::{HostMemorySnapshot, Resources},
};

use super::{
    DesktopApp, inside::tests::opened, picture_timing::sheet_or_block,
    picture_work::tests::write_sheet, tests::wait_desktop_idle,
};
use crate::{jobs::JobManager, render::RenderSnapshot};

const MIB: u64 = 1 << 20;

struct Computer {
    available: Arc<AtomicU64>,
    budgets: Arc<ProductBudgets>,
}

impl Computer {
    fn with_room_for(bytes: u64) -> Self {
        let available = Arc::new(AtomicU64::new(0));
        let probed = Arc::clone(&available);
        let budgets = ProductBudgets::with_memory_source(Resources::default(), move || {
            Some(HostMemorySnapshot {
                total_bytes: 8 << 30,
                available_bytes: probed.load(Ordering::Relaxed),
                unified_memory: true,
            })
        });
        let computer = Self {
            available,
            budgets: Arc::new(budgets),
        };
        computer.leave_room_for(bytes);
        computer
    }

    fn leave_room_for(&self, bytes: u64) {
        let available = (bytes as f64 / 0.6).ceil() as u64 + 256 * MIB + 16;
        self.available.store(available, Ordering::Relaxed);
    }

    fn open(&self, path: &std::path::Path) -> DesktopApp {
        let mut app = opened("f-cube.vtu");
        app.jobs = JobManager::with_budgets(16, Ok(Arc::clone(&self.budgets))).unwrap();
        assert!(app.load_source(path.to_path_buf(), Duration::ZERO, None));
        self.settle(&mut app, "open");
        app
    }

    fn settle(&self, app: &mut DesktopApp, step: &str) {
        wait_desktop_idle(app, 60);
        assert_eq!(app.picture_work.state(), None, "{step}");
        assert!(
            !app.status_banner.as_ref().is_some_and(|(_, bad)| *bad),
            "{step}: {:?}",
            app.status_banner
        );
        assert_eq!(
            self.budgets.budget().promised(),
            Resources::default(),
            "{step}"
        );
    }

    fn add(&self, app: &mut DesktopApp, filter: &str) {
        let before = app.outline.nodes().len();
        app.add_default_filter(filter);
        assert_eq!(app.outline.nodes().len(), before + 1, "{filter}");
        app.run_pipeline_with_options(
            crate::render::RenderQuality::Exact,
            None,
            Duration::ZERO,
            filter.into(),
        );
        self.settle(app, filter);
        let outputs = &app.committed_outputs.as_ref().unwrap().output;
        assert!(
            outputs.values().all(|output| output.failure().is_none()),
            "{filter}"
        );
    }
}

const FILTERS: [&str; 4] = ["clip", "slice", "contour", "warp_scalar"];

fn largest_filter_request(path: &std::path::Path, dataset: &Dataset) -> u64 {
    let roomy = Computer::with_room_for(4 << 30);
    let mut app = roomy.open(path);
    FILTERS
        .into_iter()
        .map(|filter| {
            roomy.add(&mut app, filter);
            let graph = GraphRevision::build(1, app.outline.nodes().to_vec()).unwrap();
            estimate_filter_bytes(&graph, dataset)
        })
        .max()
        .unwrap()
}

#[test]
fn filters_fit_one_after_the_other_when_the_free_memory_is_just_enough_for_each() {
    let folder = tempfile::tempdir().unwrap();
    for is_shell in [false, true] {
        let path = folder.path().join("model.vtu");
        let dataset = sheet_or_block(15_000, is_shell);
        write_sheet(&path, &dataset);
        if is_shell {
            let computer = Computer::with_room_for(512 * MIB);
            let mut app = computer.open(&path);
            computer.leave_room_for(2 * RenderSnapshot::expected_bytes(&dataset) + 24 * MIB);
            computer.add(&mut app, "clip");
            app.perform_undo();
            computer.settle(&mut app, "undo");
            continue;
        }
        let largest = largest_filter_request(&path, &dataset)
            .max(2 * RenderSnapshot::expected_bytes(&dataset));
        let computer = Computer::with_room_for(512 * MIB);
        let mut app = computer.open(&path);
        computer.leave_room_for(largest + MIB);
        for filter in FILTERS {
            computer.add(&mut app, filter);
        }
        for step in 0..FILTERS.len() {
            app.perform_undo();
            computer.settle(&mut app, &format!("undo {step}"));
        }
        assert_eq!(app.outline.nodes().len(), 1);
    }
}

#[test]
fn a_clip_that_does_not_fit_says_what_it_needs_and_what_helps() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("model.vtu");
    write_sheet(&path, &sheet_or_block(8_000, false));
    let computer = Computer::with_room_for(512 * MIB);
    let mut app = computer.open(&path);
    computer.leave_room_for(MIB + MIB / 2);
    app.add_default_filter("clip");
    app.run_pipeline_with_options(
        crate::render::RenderQuality::Exact,
        None,
        Duration::ZERO,
        "clip".into(),
    );
    wait_desktop_idle(&mut app, 60);
    let (message, is_bad) = app.status_banner.clone().unwrap();
    assert!(is_bad);
    assert!(
        message.starts_with("Not enough free memory for the clip. It needs about "),
        "{message}"
    );
    assert!(
        message.contains("Isogaze can use 1 MB now. Close other programs"),
        "{message}"
    );
}
