use super::{dataset_facts::DatasetFacts, flow_view::ShownFlow, scene::SceneLook, *};
use crate::design::{BUSY_SHOW_DELAY_MS, format_cell_count};
use crate::render::{
    OpacityCurve, VolumeGrid,
    gpu::{LoadedPicture, SceneLoader, TurningCost},
};
use isogaze_core::{
    admission::{AdmissionError, ProductBudgets},
    graph::CancellationToken,
    resources::{Lease, Resources},
};
use std::sync::mpsc::{TryRecvError, channel};

const QUIET_TIME: Duration = Duration::from_millis(BUSY_SHOW_DELAY_MS);
const SAME_MODEL_PATIENCE: Duration = Duration::from_millis(400);
const MEMORY_PATIENCE: Duration = Duration::from_secs(10);
const BETWEEN_MEMORY_CHECKS: Duration = Duration::from_millis(50);

type SharedLoader = Arc<Mutex<SceneLoader>>;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct CameraFit {
    pub(super) wanted: bool,
    pub(super) if_first: bool,
    pub(super) keeps_saved_camera: bool,
}

impl CameraFit {
    fn or(self, other: Self) -> Self {
        Self {
            wanted: self.wanted || other.wanted,
            if_first: self.if_first || other.if_first,
            keeps_saved_camera: self.keeps_saved_camera || other.keeps_saved_camera,
        }
    }
}

pub(super) struct PictureOrder {
    pub(super) look: SceneLook,
    pub(super) source: Arc<Dataset>,
    pub(super) outputs: Option<Arc<GraphOutputs>>,
    pub(super) chosen: filter_chain::Picture,
    pub(super) flow: Option<ShownFlow>,
    pub(super) undeformed: Vec<Arc<Dataset>>,
    pub(super) volume: Option<(Arc<VolumeGrid>, OpacityCurve)>,
    pub(super) is_smooth: bool,
    pub(super) outlines: Arc<Mutex<OutlineCache>>,
    pub(super) known_facts: Option<Arc<DatasetFacts>>,
    pub(super) fit: CameraFit,
}

impl PictureOrder {
    fn cells(&self) -> usize {
        self.chosen
            .shown
            .iter()
            .chain(self.chosen.layers.iter().map(|(_, dataset)| dataset))
            .map(|dataset| dataset.cells.types.len())
            .sum()
    }

    fn most_bytes(&self) -> u64 {
        self.chosen
            .shown
            .iter()
            .chain(self.chosen.layers.iter().map(|(_, dataset)| dataset))
            .map(|dataset| RenderSnapshot::expected_bytes(dataset))
            .sum()
    }

    fn draw(self, cancellation: &CancellationToken) -> Option<Arc<RenderSnapshot>> {
        let mut outlines = self
            .outlines
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let flow = self.flow.and_then(|flow| flow.geometry());
        let mut snapshot =
            self.look
                .build(&self.source, self.chosen, flow, &mut outlines, cancellation)?;
        snapshot = filter_chain::with_outlines(snapshot, self.undeformed);
        if self.look.opacities.source == 0.0 {
            snapshot = snapshot.with_model_outline(&mut outlines);
        }
        if let Some((grid, curve)) = self.volume {
            snapshot = snapshot.with_volume(grid, &curve);
        }
        if self.is_smooth && !cancellation.is_cancelled() {
            snapshot = snapshot.with_smooth_normals();
        }
        if !cancellation.is_cancelled() {
            snapshot = snapshot.with_simpler();
        }
        (!cancellation.is_cancelled()).then_some(snapshot)
    }
}

struct Prepared {
    facts: Arc<DatasetFacts>,
    snapshot: Arc<RenderSnapshot>,
    loaded: Option<LoadedPicture>,
    lease: Lease,
}

enum Outcome {
    Ready(Box<Prepared>),
    Stopped,
    Failed(String),
}

struct Running {
    source: Arc<Dataset>,
    outputs: Option<Arc<GraphOutputs>>,
    cancellation: CancellationToken,
    outcome: Receiver<Outcome>,
    started: Instant,
    cells: usize,
    fit: CameraFit,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum PictureState {
    Preparing { cells: usize, since: Instant },
    Stopped,
    Failed(String),
}

impl PictureState {
    pub(super) fn note(&self) -> Option<(String, bool)> {
        match self {
            Self::Preparing { cells, since } => (since.elapsed() >= QUIET_TIME)
                .then(|| (format!("Preparing {}", format_cell_count(*cells)), false)),
            Self::Stopped => Some(("The picture was not updated".into(), false)),
            Self::Failed(reason) => Some((format!("The picture was not updated: {reason}"), true)),
        }
    }
}

#[derive(Default)]
pub(super) struct PictureWork {
    running: Option<Running>,
    waiting: Option<PictureOrder>,
    ended: Option<PictureState>,
    loader: Option<SharedLoader>,
    shown_lease: Option<Lease>,
    owed_fit: CameraFit,
    turning_cost: TurningCost,
    #[cfg(test)]
    pub(super) gate: Arc<Mutex<()>>,
}

impl Drop for PictureWork {
    fn drop(&mut self) {
        if let Some(running) = &self.running {
            running.cancellation.cancel();
        }
    }
}

fn reserve(
    budgets: &ProductBudgets,
    memory: u64,
    cancellation: &CancellationToken,
) -> Result<Lease, AdmissionError> {
    let started = Instant::now();
    loop {
        let amount = Resources {
            memory,
            ..Resources::default()
        };
        match budgets.reserve(amount, "the picture") {
            Ok(lease) => return Ok(lease),
            Err(error)
                if cancellation.is_cancelled()
                    || memory > budgets.limits().memory
                    || started.elapsed() >= MEMORY_PATIENCE =>
            {
                return Err(error);
            }
            Err(_) => std::thread::sleep(BETWEEN_MEMORY_CHECKS),
        }
    }
}

fn prepare(
    order: PictureOrder,
    budgets: &ProductBudgets,
    loader: Option<&SharedLoader>,
    cancellation: &CancellationToken,
) -> Result<Option<Prepared>, String> {
    let copies = 1 + u64::from(loader.is_some());
    let expected = order.most_bytes().saturating_mul(copies);
    let mut lease = match reserve(budgets, expected, cancellation) {
        Ok(lease) => lease,
        Err(_) if cancellation.is_cancelled() => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let display = order.look.display;
    let facts = order
        .known_facts
        .clone()
        .filter(|facts| facts.is_current(&order.source, display))
        .unwrap_or_else(|| Arc::new(DatasetFacts::of(&order.source, display)));
    let Some(snapshot) = order.draw(cancellation) else {
        return Ok(None);
    };
    let needed = snapshot.memory().saturating_mul(copies);
    if needed > expected {
        drop(lease);
        lease = match reserve(budgets, needed, cancellation) {
            Ok(lease) => lease,
            Err(_) if cancellation.is_cancelled() => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
    }
    let loaded = loader.and_then(|loader| {
        loader
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .load(&snapshot, cancellation)
            .ok()
    });
    if cancellation.is_cancelled() {
        return Ok(None);
    }
    lease.shrink(needed);
    Ok(Some(Prepared {
        facts,
        snapshot,
        loaded,
        lease,
    }))
}

impl PictureWork {
    pub(super) fn is_busy(&self) -> bool {
        self.running.is_some() || self.waiting.is_some()
    }

    pub(super) fn state(&self) -> Option<PictureState> {
        self.running
            .as_ref()
            .map(|running| PictureState::Preparing {
                cells: running.cells,
                since: running.started,
            })
            .or_else(|| self.ended.clone())
    }

    pub(super) fn cancel(&mut self) -> bool {
        if let Some(waiting) = self.waiting.take() {
            self.owed_fit = self.owed_fit.or(waiting.fit);
        }
        let Some(running) = &self.running else {
            return false;
        };
        running.cancellation.cancel();
        true
    }

    #[cfg(test)]
    pub(super) fn held(&self) -> Resources {
        self.shown_lease
            .as_ref()
            .map_or_else(Resources::default, Lease::amount)
    }

    fn pending_fit(&self) -> CameraFit {
        let running = self.running.as_ref().map(|running| running.fit);
        let waiting = self.waiting.as_ref().map(|waiting| waiting.fit);
        [running, waiting]
            .into_iter()
            .flatten()
            .fold(self.owed_fit, CameraFit::or)
    }

    pub(super) fn turning_cost(&self) -> TurningCost {
        self.turning_cost
    }

    fn request(&mut self, mut order: PictureOrder, budgets: Result<Arc<ProductBudgets>, String>) {
        self.ended = None;
        order.fit = order.fit.or(std::mem::take(&mut self.owed_fit));
        if let Some(replaced) = self.waiting.take() {
            order.fit = order.fit.or(replaced.fit);
        }
        let Some(running) = &self.running else {
            self.start(order, budgets);
            return;
        };
        let same_model = Arc::ptr_eq(&running.source, &order.source)
            && running.outputs.as_ref().map(Arc::as_ptr) == order.outputs.as_ref().map(Arc::as_ptr);
        if !same_model || running.started.elapsed() > SAME_MODEL_PATIENCE {
            running.cancellation.cancel();
        }
        self.waiting = Some(order);
    }

    fn start(&mut self, order: PictureOrder, budgets: Result<Arc<ProductBudgets>, String>) {
        let budgets = match budgets {
            Ok(budgets) => budgets,
            Err(error) => {
                self.ended = Some(PictureState::Failed(error));
                return;
            }
        };
        let cancellation = CancellationToken::default();
        let (sender, outcome) = channel();
        self.running = Some(Running {
            source: Arc::clone(&order.source),
            outputs: order.outputs.clone(),
            cancellation: cancellation.clone(),
            outcome,
            started: Instant::now(),
            cells: order.cells(),
            fit: order.fit,
        });
        let loader = self.loader.clone();
        #[cfg(test)]
        let gate = Arc::clone(&self.gate);
        let spawned = std::thread::Builder::new()
            .name("isogaze-picture".into())
            .spawn(move || {
                #[cfg(test)]
                drop(gate.lock());
                let outcome = match prepare(order, &budgets, loader.as_ref(), &cancellation) {
                    Ok(Some(prepared)) => Outcome::Ready(Box::new(prepared)),
                    Ok(None) => Outcome::Stopped,
                    Err(reason) => Outcome::Failed(reason),
                };
                let _ = sender.send(outcome);
            });
        if let Err(error) = spawned {
            self.running = None;
            self.ended = Some(PictureState::Failed(error.to_string()));
        }
    }
}

impl DesktopApp {
    pub(super) fn rebuild_render_snapshot(&mut self) {
        self.order_picture(CameraFit::default());
    }

    pub(super) fn order_picture(&mut self, fit: CameraFit) {
        let Some(source) = self.active_dataset.clone() else {
            return;
        };
        let outputs = self
            .committed_outputs
            .as_ref()
            .map(|committed| Arc::clone(&committed.output));
        let mut look = self.scene_look();
        let chosen = filter_chain::chosen_layers(
            &look.outline,
            &source,
            outputs.as_deref(),
            look.field.as_ref(),
        );
        let Some(mesh) = chosen.shown.clone() else {
            return;
        };
        let field = |chosen: &Option<(Association, String)>| {
            chosen
                .as_ref()
                .and_then(|(association, name)| mesh.field(*association, name))
        };
        if field(&self.active_field).is_none() {
            self.active_field = default_field_choice(&mesh);
            look.field.clone_from(&self.active_field);
        }
        let components = field(&self.active_field).map_or(1, |field| field.components);
        if components > 1 && !self.vector_display.fits(components) {
            self.vector_display = VectorDisplay::Magnitude;
            look.display = self.vector_display;
        }
        look.colors = self.resolved_color_transfer(&mesh, &look);
        let display = if components > 3 {
            VectorDisplay::Magnitude
        } else {
            look.display
        };
        let order = PictureOrder {
            flow: self.flow_view.shown_flow(
                self.time.display_state().displayed_time,
                self.time.series(),
                source.source_generation,
            ),
            undeformed: self.undeformed_outlines(),
            volume: self.shown_volume(&mesh, display),
            is_smooth: self.picture_view.is_smooth,
            outlines: Arc::clone(&self.outline_cache),
            known_facts: self.dataset_facts.clone(),
            look,
            source,
            outputs,
            chosen,
            fit,
        };
        self.picture_work.request(order, self.jobs.budgets_result());
    }

    pub(super) fn receive_picture(&mut self) {
        let Some(running) = &self.picture_work.running else {
            return;
        };
        let outcome = match running.outcome.try_recv() {
            Ok(outcome) => outcome,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Outcome::Failed(
                "Isogaze could not prepare the picture because of an internal error".into(),
            ),
        };
        let Some(running) = self.picture_work.running.take() else {
            return;
        };
        let is_stopped = running.cancellation.is_cancelled();
        match outcome {
            Outcome::Ready(prepared) if !is_stopped => {
                self.picture_work.owed_fit = running.fit;
                self.with_the_same_saved_state(|app| app.show_prepared(*prepared));
            }
            Outcome::Failed(reason) if !is_stopped => {
                self.picture_work.owed_fit = running.fit;
                self.picture_work.ended = Some(PictureState::Failed(reason));
            }
            _ => {
                self.picture_work.owed_fit = self.picture_work.owed_fit.or(running.fit);
                if self.picture_work.waiting.is_none() {
                    self.picture_work.ended = Some(PictureState::Stopped);
                }
            }
        }
        if let Some(mut order) = self.picture_work.waiting.take() {
            order.fit = order
                .fit
                .or(std::mem::take(&mut self.picture_work.owed_fit));
            self.picture_work.start(order, self.jobs.budgets_result());
        }
    }

    fn will_fit(&self, fit: CameraFit) -> bool {
        (fit.wanted || fit.if_first && self.render_snapshot.is_none())
            && !(fit.keeps_saved_camera && self.has_saved_camera())
    }

    pub(super) fn camera_is_not_fitted_yet(&self) -> bool {
        self.will_fit(self.picture_work.pending_fit())
    }

    fn show_prepared(&mut self, prepared: Prepared) {
        let fit = std::mem::take(&mut self.picture_work.owed_fit);
        let fits = self.will_fit(fit);
        let Prepared {
            facts,
            snapshot,
            loaded,
            lease,
        } = prepared;
        self.picture_work.turning_cost = TurningCost::default();
        if let Some(loaded) = loaded {
            self.picture_work.turning_cost = loaded.turning_cost;
            self.take_loaded_picture(loaded);
        }
        if self
            .render_snapshot
            .as_ref()
            .is_some_and(|prior| !Arc::ptr_eq(&prior.dataset, &snapshot.dataset))
        {
            self.focus_marker = None;
        }
        let radius = snapshot.radius;
        self.render_snapshot = Some(snapshot);
        self.picture_work.shown_lease = Some(lease);
        self.dataset_facts = Some(facts);
        self.last_pick = None;
        self.render_dirty = true;
        if fits {
            self.fit_camera_to_radius(radius, false);
        }
    }

    pub(super) fn use_picture_loader(&mut self, loader: Option<SceneLoader>) {
        self.picture_work.loader = loader.map(|loader| Arc::new(Mutex::new(loader)));
    }

    pub(super) fn wait_for_the_picture(&mut self) {
        while self.picture_work.is_busy() {
            self.receive_picture();
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{inside::tests::opened, tests::wait_desktop_idle};

    fn field(name: &str) -> Option<(Association, String)> {
        Some((Association::Point, name.into()))
    }

    fn run_frames(app: &mut DesktopApp, count: usize) {
        for _ in 0..count {
            app.poll_job_events();
            app.receive_picture();
        }
    }

    #[test]
    fn the_window_goes_on_with_the_old_picture_while_a_worker_builds_the_next() {
        let mut app = opened("f-cube.vtu");
        let old = app.render_snapshot.clone().unwrap();
        let gate = Arc::clone(&app.picture_work.gate);
        let closed = gate.lock().unwrap();
        app.show_velocity_glyphs = !app.show_velocity_glyphs;
        app.rebuild_render_snapshot();
        run_frames(&mut app, 50);
        assert!(Arc::ptr_eq(&old, app.render_snapshot.as_ref().unwrap()));
        assert!(matches!(
            app.picture_work.state(),
            Some(PictureState::Preparing { cells, .. }) if cells == old.dataset.cells.types.len()
        ));
        drop(closed);
        app.wait_for_the_picture();
        assert!(!Arc::ptr_eq(&old, app.render_snapshot.as_ref().unwrap()));
        assert_eq!(app.picture_work.state(), None);
    }

    #[test]
    fn only_the_last_of_many_requests_is_built_after_the_running_one() {
        let mut app = opened("f-cube.vtu");
        let old = app.render_snapshot.clone().unwrap();
        let gate = Arc::clone(&app.picture_work.gate);
        let closed = gate.lock().unwrap();
        app.rebuild_render_snapshot();
        for display in [VectorDisplay::X, VectorDisplay::Y, VectorDisplay::Magnitude] {
            app.active_field = field("grad_pressure");
            app.vector_display = display;
            app.rebuild_render_snapshot();
        }
        app.camera.distance = 1234.0;
        app.order_picture(CameraFit {
            wanted: true,
            ..CameraFit::default()
        });
        app.rebuild_render_snapshot();
        assert!(app.picture_work.waiting.as_ref().unwrap().fit.wanted);
        assert!(app.camera.distance > 1000.0);
        drop(closed);
        app.wait_for_the_picture();
        let shown = app.render_snapshot.as_ref().unwrap();
        assert!(!Arc::ptr_eq(&old, shown));
        assert_eq!(shown.active_field, field("grad_pressure"));
        assert_eq!(shown.vector_display, VectorDisplay::Magnitude);
        assert!(app.camera.distance < 1000.0);
    }

    #[test]
    fn a_picture_of_the_last_file_is_not_shown_after_another_file_was_opened() {
        let mut app = opened("f-cube.vtu");
        let gate = Arc::clone(&app.picture_work.gate);
        let closed = gate.lock().unwrap();
        app.rebuild_render_snapshot();
        let first = app
            .picture_work
            .running
            .as_ref()
            .unwrap()
            .cancellation
            .clone();
        let mut other = (**app.active_dataset.as_ref().unwrap()).clone();
        other.source_generation += 1;
        app.active_dataset = Some(Arc::new(other));
        app.committed_outputs = None;
        app.rebuild_render_snapshot();
        assert!(first.is_cancelled());
        drop(closed);
        app.wait_for_the_picture();
        let shown = app.render_snapshot.as_ref().unwrap();
        assert!(Arc::ptr_eq(
            &shown.dataset,
            app.active_dataset.as_ref().unwrap()
        ));
    }

    #[test]
    fn a_stopped_picture_keeps_the_old_one_and_the_next_request_works() {
        let mut app = opened("f-cube.vtu");
        let old = app.render_snapshot.clone().unwrap();
        let gate = Arc::clone(&app.picture_work.gate);
        let closed = gate.lock().unwrap();
        app.rebuild_render_snapshot();
        assert!(app.picture_work.cancel());
        drop(closed);
        app.wait_for_the_picture();
        assert!(Arc::ptr_eq(&old, app.render_snapshot.as_ref().unwrap()));
        assert_eq!(app.picture_work.state(), Some(PictureState::Stopped));
        app.rebuild_render_snapshot();
        app.wait_for_the_picture();
        assert!(!Arc::ptr_eq(&old, app.render_snapshot.as_ref().unwrap()));
        assert_eq!(app.picture_work.state(), None);
    }

    #[test]
    fn a_camera_fit_survives_a_stopped_picture() {
        let mut app = opened("f-cube.vtu");
        app.camera.distance = 1234.0;
        let gate = Arc::clone(&app.picture_work.gate);
        let closed = gate.lock().unwrap();
        app.order_picture(CameraFit {
            wanted: true,
            ..CameraFit::default()
        });
        app.picture_work.cancel();
        assert!(app.camera_is_not_fitted_yet());
        drop(closed);
        app.wait_for_the_picture();
        assert!(app.camera_is_not_fitted_yet() && app.camera.distance > 1000.0);
        app.rebuild_render_snapshot();
        app.wait_for_the_picture();
        assert!(!app.camera_is_not_fitted_yet() && app.camera.distance < 1000.0);
    }

    #[test]
    fn both_pictures_are_reserved_and_too_little_memory_keeps_the_old_one() {
        let mut app = opened("f-cube.vtu");
        wait_desktop_idle(&mut app, 20);
        let old = app.render_snapshot.clone().unwrap();
        let held = app.picture_work.shown_lease.as_ref().unwrap().amount();
        assert_eq!(held.memory, old.memory());
        let small = Arc::new(ProductBudgets::with_limits(Resources {
            memory: 100,
            ..Resources::default()
        }));
        app.rebuild_render_snapshot();
        let order = {
            app.wait_for_the_picture();
            let gate = Arc::clone(&app.picture_work.gate);
            let _closed = gate.lock().unwrap();
            app.rebuild_render_snapshot();
            app.rebuild_render_snapshot();
            app.picture_work.waiting.take().unwrap()
        };
        app.wait_for_the_picture();
        let shown = app.render_snapshot.clone().unwrap();
        app.picture_work.request(order, Ok(small));
        app.wait_for_the_picture();
        assert!(Arc::ptr_eq(&shown, app.render_snapshot.as_ref().unwrap()));
        assert!(matches!(
            app.picture_work.state(),
            Some(PictureState::Failed(_))
        ));
    }
}
