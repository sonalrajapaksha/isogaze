use super::{dataset_facts::DatasetFacts, flow_view::ShownFlow, scene::SceneLook, *};
use crate::design::{BUSY_SHOW_DELAY_MS, format_cell_count};
use crate::render::{
    OpacityCurve, VolumeGrid,
    gpu::{GpuError, LoadedPicture, SceneLoader, TurningCost},
};
use isogaze_core::{
    admission::{ProductBudgets, SourceAdmission},
    graph::CancellationToken,
    resources::{Lease, Resources},
};
use std::sync::mpsc::{TryRecvError, channel};

const QUIET_TIME: Duration = Duration::from_millis(BUSY_SHOW_DELAY_MS);
const MOST_WORTH_WAITING_FOR: u64 = 128 << 20;
const FREED_BY_A_WORKER: u64 = 32 << 20;
const SAME_MODEL_PATIENCE: Duration = Duration::from_millis(400);
const MEMORY_PATIENCE: Duration = Duration::from_secs(5);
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

#[derive(Clone)]
pub(super) struct PictureOrder {
    pub(super) admission: Option<Arc<SourceAdmission>>,
    pub(super) look: SceneLook,
    pub(super) source: Arc<Dataset>,
    pub(super) outputs: Option<Arc<GraphOutputs>>,
    pub(super) chosen: filter_chain::Picture,
    pub(super) flow: Option<ShownFlow>,
    pub(super) undeformed: Vec<Arc<Dataset>>,
    pub(super) volume: Option<(Arc<VolumeGrid>, OpacityCurve)>,
    pub(super) is_smooth: bool,
    pub(super) outlines: Arc<Mutex<OutlineCache>>,
    pub(super) asked: Instant,
    is_rough: bool,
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
        let bytes = |dataset: &Arc<Dataset>| RenderSnapshot::expected_bytes(dataset);
        let main: u64 = self.chosen.shown.iter().map(bytes).sum();
        let layers: u64 = self
            .chosen
            .layers
            .iter()
            .map(|(_, dataset)| bytes(dataset))
            .sum();
        layers
            + if self.is_rough {
                main.min(RenderSnapshot::most_rough_bytes())
            } else {
                main
            }
    }

    fn draw(self, cancellation: &CancellationToken) -> Option<Arc<RenderSnapshot>> {
        let mut outlines = self
            .outlines
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let flow = self.flow.and_then(|flow| flow.geometry());
        let mut snapshot = self.look.build(
            &self.source,
            self.chosen,
            flow,
            &mut outlines,
            self.is_rough,
            cancellation,
        )?;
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
    upload_error: Option<GpuError>,
    memory: HeldMemory,
}

struct HeldMemory {
    admission: Option<Arc<SourceAdmission>>,
    from_source: u64,
    _lease: Lease,
}

impl HeldMemory {
    fn new(admission: Option<Arc<SourceAdmission>>, bytes: u64, mut lease: Lease) -> Self {
        let share = admission
            .as_ref()
            .map_or(0, |admission| admission.reserved.shared);
        let from_source = bytes.min(share);
        lease.shrink_shared(bytes - from_source);
        lease.mark_allocated();
        if let Some(admission) = &admission {
            admission.use_for_picture(from_source);
        }
        Self {
            admission,
            from_source,
            _lease: lease,
        }
    }
}

impl Drop for HeldMemory {
    fn drop(&mut self) {
        if let Some(admission) = &self.admission {
            admission.picture_was_released(self.from_source);
        }
    }
}

enum Outcome {
    NeedsRoom(Box<PictureOrder>),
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
    Simplified,
    Failed(String),
}

impl PictureState {
    pub(super) fn note(&self) -> Option<(String, bool)> {
        match self {
            Self::Preparing { cells, since } => (since.elapsed() >= QUIET_TIME)
                .then(|| (format!("Preparing {}", format_cell_count(*cells)), false)),
            Self::Stopped => Some(("The picture was not updated".into(), false)),
            Self::Simplified => Some((
                "Simpler model: there is too little free memory for the full one".into(),
                false,
            )),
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
    shown_memory: Option<HeldMemory>,
    was_released: bool,
    pub(super) waits_for_the_card: bool,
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

fn try_reserve(budgets: &ProductBudgets, shared: u64) -> Option<Lease> {
    budgets
        .reserve(
            Resources {
                shared,
                ..Resources::default()
            },
            "the picture",
        )
        .ok()
}

fn wait_for_memory(
    budgets: &ProductBudgets,
    shared: u64,
    cancellation: &CancellationToken,
) -> Option<Lease> {
    let started = Instant::now();
    loop {
        if let Some(lease) = try_reserve(budgets, shared) {
            return Some(lease);
        }
        if cancellation.is_cancelled()
            || shared > budgets.limits().shared
            || shared > budgets.budget().available().shared && shared > MOST_WORTH_WAITING_FOR
            || started.elapsed() >= MEMORY_PATIENCE
        {
            return None;
        }
        std::thread::sleep(BETWEEN_MEMORY_CHECKS);
    }
}

fn too_little_memory(budgets: &ProductBudgets, needed: u64) -> String {
    let free = budgets.budget().available().shared;
    format!(
        "there is not enough free memory. It needs {} MB more and {} MB are free. Close other programs and open the model again.",
        needed.div_ceil(1 << 20),
        free >> 20
    )
}

struct Room {
    free_share: u64,
    can_release: bool,
}

fn prepare(
    order: PictureOrder,
    budgets: &ProductBudgets,
    room: &Room,
    loader: Option<&SharedLoader>,
    cancellation: &CancellationToken,
) -> Outcome {
    let copies = 1 + u64::from(loader.is_some());
    let extra = |bytes: u64| bytes.saturating_mul(copies).saturating_sub(room.free_share);
    let reserve = |bytes: u64| {
        if room.can_release {
            try_reserve(budgets, bytes)
        } else {
            wait_for_memory(budgets, bytes, cancellation)
        }
    };
    let refused = |mut order: PictureOrder, bytes: u64| {
        let is_smaller = order.most_bytes() > RenderSnapshot::most_rough_bytes();
        if cancellation.is_cancelled() {
            Outcome::Stopped
        } else if room.can_release {
            Outcome::NeedsRoom(Box::new(order))
        } else if !order.is_rough && is_smaller {
            order.is_rough = true;
            prepare(order, budgets, room, loader, cancellation)
        } else {
            Outcome::Failed(too_little_memory(budgets, bytes))
        }
    };
    let expected = extra(order.most_bytes());
    let Some(mut lease) = reserve(expected) else {
        return refused(order, expected);
    };
    let display = order.look.display;
    let facts = order
        .known_facts
        .clone()
        .filter(|facts| facts.is_current(&order.source, display))
        .unwrap_or_else(|| Arc::new(DatasetFacts::of(&order.source, display)));
    let Some(snapshot) = order.clone().draw(cancellation) else {
        return Outcome::Stopped;
    };
    let needed = extra(snapshot.memory());
    if needed > expected {
        drop(lease);
        lease = match reserve(needed) {
            Some(lease) => lease,
            None => {
                drop(snapshot);
                return refused(order, needed);
            }
        };
    }
    let loaded = loader.map(|loader| {
        loader
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .load(&snapshot, cancellation)
    });
    if cancellation.is_cancelled() {
        return Outcome::Stopped;
    }
    let (loaded, upload_error) = match loaded.transpose() {
        Ok(loaded) => (loaded, None),
        Err(error) => (None, Some(error)),
    };
    let copies = 1 + u64::from(loaded.is_some());
    let bytes = snapshot.memory().saturating_mul(copies);
    Outcome::Ready(Box::new(Prepared {
        facts,
        snapshot,
        loaded,
        upload_error,
        memory: HeldMemory::new(order.admission, bytes, lease),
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
            .or_else(|| {
                self.waiting.as_ref().map(|order| PictureState::Preparing {
                    cells: order.cells(),
                    since: order.asked,
                })
            })
            .or_else(|| self.ended.clone())
    }

    pub(super) fn cancel(&mut self) -> bool {
        if let Some(waiting) = self.waiting.take() {
            self.owed_fit = self.owed_fit.or(waiting.fit);
            if self.running.is_none() {
                self.ended = Some(PictureState::Stopped);
                return true;
            }
        }
        let Some(running) = &self.running else {
            return false;
        };
        running.cancellation.cancel();
        true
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
            if self.waits_for_the_card {
                self.waiting = Some(order);
            } else {
                self.start(order, budgets);
            }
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
            started: order.asked,
            cells: order.cells(),
            fit: order.fit,
        });
        let loader = self.loader.clone();
        let source_share = order
            .admission
            .as_ref()
            .map_or(0, |admission| admission.reserved.shared);
        let room = Room {
            free_share: match (&self.shown_memory, &order.admission) {
                (Some(held), Some(admission))
                    if held
                        .admission
                        .as_ref()
                        .is_some_and(|known| Arc::ptr_eq(known, admission)) =>
                {
                    source_share.saturating_sub(held.from_source)
                }
                _ => source_share,
            },
            can_release: self.shown_memory.is_some(),
        };
        #[cfg(test)]
        let gate = Arc::clone(&self.gate);
        let spawned = std::thread::Builder::new()
            .name("isogaze-picture".into())
            .spawn(move || {
                #[cfg(test)]
                drop(gate.lock());
                let outcome = prepare(order, &budgets, &room, loader.as_ref(), &cancellation);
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
            asked: Instant::now(),
            is_rough: false,
            admission: self.active_admission.clone(),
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
            self.start_waiting_picture();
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
            Outcome::NeedsRoom(order) if !is_stopped => {
                self.picture_work.owed_fit = running.fit;
                self.release_picture();
                self.picture_work.waiting.get_or_insert(*order);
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
        self.start_waiting_picture();
    }

    fn release_picture(&mut self) {
        self.render_snapshot = None;
        self.last_pick = None;
        self.picture_work.shown_memory = None;
        self.picture_work.was_released = true;
        self.picture_work.turning_cost = TurningCost::default();
        self.forget_loaded_pictures();
    }

    fn start_waiting_picture(&mut self) {
        if self.picture_work.waits_for_the_card {
            return;
        }
        if let Some(mut order) = self.picture_work.waiting.take() {
            order.fit = order
                .fit
                .or(std::mem::take(&mut self.picture_work.owed_fit));
            self.picture_work.start(order, self.jobs.budgets_result());
        }
    }

    fn will_fit(&self, fit: CameraFit) -> bool {
        (fit.wanted
            || fit.if_first && self.render_snapshot.is_none() && !self.picture_work.was_released)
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
            upload_error,
            memory,
        } = prepared;
        self.picture_work.turning_cost = TurningCost::default();
        if let Some(loaded) = loaded {
            self.picture_work.turning_cost = loaded.turning_cost;
            self.take_loaded_picture(loaded);
        }
        if let Some(error) = upload_error {
            self.use_software(&error);
        }
        if self
            .render_snapshot
            .as_ref()
            .is_some_and(|prior| !Arc::ptr_eq(&prior.dataset, &snapshot.dataset))
        {
            self.focus_marker = None;
        }
        let radius = snapshot.radius;
        if snapshot.is_simpler() {
            self.picture_work.ended = Some(PictureState::Simplified);
        }
        if let Some(old) = self.render_snapshot.replace(snapshot)
            && old.memory() > FREED_BY_A_WORKER
        {
            std::thread::spawn(move || drop(old));
        }
        self.picture_work.shown_memory = Some(memory);
        self.picture_work.was_released = false;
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
    use isogaze_core::admission::SourceEstimate;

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
    fn a_picture_stopped_while_the_card_starts_can_be_prepared_again() {
        let mut app = opened("f-cube.vtu");
        let old = app.render_snapshot.clone().unwrap();
        app.picture_work.waits_for_the_card = true;
        app.rebuild_render_snapshot();
        assert!(app.picture_work.running.is_none() && app.picture_work.is_busy());
        assert!(app.picture_work.cancel());
        assert!(!app.picture_work.is_busy());
        assert_eq!(app.picture_work.state(), Some(PictureState::Stopped));
        app.picture_work.waits_for_the_card = false;
        run_frames(&mut app, 3);
        assert_eq!(app.picture_work.state(), Some(PictureState::Stopped));
        app.rebuild_render_snapshot();
        app.wait_for_the_picture();
        assert!(!Arc::ptr_eq(&old, app.render_snapshot.as_ref().unwrap()));
        assert_eq!(app.picture_work.state(), None);
        assert!(!app.picture_work.cancel());
        assert_eq!(app.picture_work.state(), None);
    }

    #[test]
    fn the_status_bar_offers_cancel_while_a_large_picture_is_prepared() {
        let mut app = opened("f-cube.vtu");
        let shown = |app: &mut DesktopApp| {
            crate::app::tests::drawn_text(|ui| app.show_time_and_tasks_bars(ui, false))
        };
        assert!(!shown(&mut app).contains("Cancel"));
        app.picture_work.waits_for_the_card = true;
        app.rebuild_render_snapshot();
        assert!(!shown(&mut app).contains("Cancel"));
        app.picture_work.waiting.as_mut().unwrap().asked -= Duration::from_secs(1);
        let text = shown(&mut app);
        assert!(
            text.contains("Preparing") && text.contains("Cancel"),
            "{text}"
        );
        app.picture_work.cancel();
        assert!(!shown(&mut app).contains("Cancel"));
    }

    #[test]
    fn a_failed_upload_is_reported_and_the_processor_draws_the_picture() {
        let Ok(card) = crate::render::gpu::GpuRenderer::without_window() else {
            return;
        };
        let mut app = opened("f-cube.vtu");
        let old = app.render_snapshot.clone().unwrap();
        app.use_picture_loader(Some(card.loader()));
        card.device().destroy();
        app.rebuild_render_snapshot();
        app.wait_for_the_picture();
        assert!(!Arc::ptr_eq(&old, app.render_snapshot.as_ref().unwrap()));
        assert_eq!(app.picture_work.state(), None);
        let reason = app.viewport_raster.software_reason.as_deref();
        assert!(
            reason.is_some_and(|reason| reason.contains("graphics card")),
            "{reason:?}"
        );
        assert!(app.picture_work.loader.is_none());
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

    fn sheet(cells: usize) -> Dataset {
        crate::app::picture_timing::sheet_or_block(cells, true)
    }

    fn just_enough_for(dataset: &Dataset, spare: u64) -> Arc<ProductBudgets> {
        let estimate = SourceEstimate::from_dataset(dataset);
        Arc::new(ProductBudgets::with_limits(Resources {
            memory: estimate.decode_memory(),
            disk: 0,
            shared: estimate.render_shared() + spare,
        }))
    }

    fn show(app: &mut DesktopApp, dataset: Dataset, budgets: &Arc<ProductBudgets>) {
        app.jobs = JobManager::with_budgets(16, Ok(Arc::clone(budgets))).unwrap();
        let admission = budgets
            .admit_estimate(SourceEstimate::from_dataset(&dataset), 1, "the model")
            .unwrap();
        app.active_admission = Some(Arc::new(admission));
        app.committed_outputs = None;
        app.active_dataset = Some(Arc::new(dataset));
        app.rebuild_render_snapshot();
        app.wait_for_the_picture();
    }

    #[test]
    fn a_change_releases_the_old_picture_when_both_do_not_fit() {
        let mut app = opened("f-cube.vtu");
        let dataset = sheet(300_000);
        let budgets = just_enough_for(&dataset, 1 << 20);
        show(&mut app, dataset, &budgets);
        assert_eq!(app.picture_work.state(), None);
        let first = Arc::downgrade(app.render_snapshot.as_ref().unwrap());
        app.camera.distance = 7.0;
        app.active_field = field("temperature");
        app.order_picture(CameraFit {
            if_first: true,
            ..CameraFit::default()
        });
        app.wait_for_the_picture();
        assert_eq!(app.picture_work.state(), None);
        assert!(first.upgrade().is_none());
        let shown = app.render_snapshot.as_ref().unwrap();
        assert_eq!(shown.active_field, field("temperature"));
        assert_eq!(app.camera.distance, 7.0);
    }

    #[test]
    fn a_model_too_large_for_the_memory_is_shown_as_a_simpler_one_and_not_saved() {
        let mut app = opened("f-cube.vtu");
        app.jobs = JobManager::with_budgets(
            16,
            Ok(Arc::new(ProductBudgets::with_limits(Resources {
                memory: 0,
                disk: 0,
                shared: RenderSnapshot::most_rough_bytes() + (1 << 20),
            }))),
        )
        .unwrap();
        app.active_admission = None;
        app.committed_outputs = None;
        app.active_dataset = Some(Arc::new(sheet(500_000)));
        app.rebuild_render_snapshot();
        app.wait_for_the_picture();
        assert_eq!(app.picture_work.state(), Some(PictureState::Simplified));
        assert!(app.render_snapshot.as_ref().unwrap().is_simpler());
        app.picture_export.path = "never-written.png".into();
        let refused = app.save_picture(egui::Theme::Dark).unwrap_err();
        assert!(refused.contains("simpler model"), "{refused}");
    }

    #[test]
    fn the_full_picture_replaces_a_simpler_one_when_memory_returns() {
        let mut app = opened("f-cube.vtu");
        let dataset = Arc::new(sheet(500_000));
        let rough_allowance = RenderSnapshot::most_rough_bytes() + (1 << 20);
        let full_allowance = RenderSnapshot::expected_bytes(&dataset) * 2 + rough_allowance;
        let budgets = Arc::new(ProductBudgets::with_limits(Resources {
            shared: full_allowance,
            ..Resources::default()
        }));
        let held = budgets
            .reserve(
                Resources {
                    shared: full_allowance - rough_allowance,
                    ..Resources::default()
                },
                "temporary work",
            )
            .unwrap();
        app.jobs = JobManager::with_budgets(16, Ok(budgets)).unwrap();
        app.committed_outputs = None;
        app.active_admission = None;
        app.active_dataset = Some(Arc::clone(&dataset));
        app.active_field = field("pressure");
        app.rebuild_render_snapshot();
        app.wait_for_the_picture();

        assert_eq!(app.picture_work.state(), Some(PictureState::Simplified));
        let rough = app.render_snapshot.as_ref().unwrap();
        assert!(rough.is_simpler());
        assert!(Arc::ptr_eq(&rough.dataset, &dataset));
        let shown_range = rough.color_domain.range;
        let picked =
            crate::render::pick_primitive(rough, (rough.triangles.len() / 2) as u32).unwrap();
        let end = dataset.cells.offsets[picked.cell_id as usize] as usize;
        let expected = dataset.cells.connectivity[end - 4..end]
            .iter()
            .map(|&vertex| {
                let [x, y, z] = dataset.points[vertex as usize];
                x * y + z
            })
            .sum::<f64>()
            / 4.0;
        assert!((picked.field_value_f64.unwrap() - expected).abs() < 1e-12);

        drop(held);
        app.rebuild_render_snapshot();
        app.wait_for_the_picture();
        assert_eq!(app.picture_work.state(), None);
        let full = app.render_snapshot.as_ref().unwrap();
        assert!(!full.is_simpler());
        assert_eq!(full.color_domain.range, shown_range);
        assert!(Arc::ptr_eq(&full.dataset, &dataset));
    }

    #[test]
    fn a_picture_beyond_all_memory_gives_a_plain_reason() {
        let mut app = opened("f-cube.vtu");
        app.jobs = JobManager::with_budgets(
            16,
            Ok(Arc::new(ProductBudgets::with_limits(Resources {
                memory: 100,
                disk: 0,
                shared: 100,
            }))),
        )
        .unwrap();
        app.active_admission = None;
        app.rebuild_render_snapshot();
        app.wait_for_the_picture();
        let Some(PictureState::Failed(reason)) = app.picture_work.state() else {
            panic!("{:?}", app.picture_work.state());
        };
        assert!(reason.contains("not enough free memory"), "{reason}");
    }

    fn write_sheet(path: &Path, dataset: &Dataset) {
        use std::fmt::Write;
        let mut text = format!(
            r#"<VTKFile type="UnstructuredGrid" version="0.1" byte_order="LittleEndian"><UnstructuredGrid><Piece NumberOfPoints="{}" NumberOfCells="{}"><PointData>"#,
            dataset.points.len(),
            dataset.cells.types.len()
        );
        for field in dataset.fields.iter() {
            write!(
                text,
                r#"<DataArray type="Float64" Name="{}" NumberOfComponents="1" format="ascii">"#,
                field.name
            )
            .unwrap();
            for index in 0..field.values.len() {
                write!(text, "{:.4} ", field.values.value_f64(index).unwrap()).unwrap();
            }
            text.push_str("</DataArray>");
        }
        text.push_str(r#"</PointData><Points><DataArray type="Float64" NumberOfComponents="3" format="ascii">"#);
        for [x, y, z] in dataset.points.iter() {
            write!(text, "{x:.5} {y:.5} {z:.5} ").unwrap();
        }
        text.push_str(r#"</DataArray></Points><Cells><DataArray type="Int64" Name="connectivity" format="ascii">"#);
        for point in dataset.cells.connectivity.iter() {
            write!(text, "{point} ").unwrap();
        }
        text.push_str(r#"</DataArray><DataArray type="Int64" Name="offsets" format="ascii">"#);
        for offset in dataset.cells.offsets.iter() {
            write!(text, "{offset} ").unwrap();
        }
        text.push_str(r#"</DataArray><DataArray type="UInt8" Name="types" format="ascii">"#);
        for kind in dataset.cells.types.iter() {
            write!(text, "{kind} ").unwrap();
        }
        text.push_str("</DataArray></Cells></Piece></UnstructuredGrid></VTKFile>");
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn a_large_file_that_opens_gets_its_picture_in_the_memory_of_a_small_computer() {
        let folder = tempfile::tempdir().unwrap();
        for is_shell in [true, false] {
            let path = folder.path().join("large.vtu");
            let dataset = crate::app::picture_timing::sheet_or_block(150_000, is_shell);
            write_sheet(&path, &dataset);
            let sized = ProductBudgets::with_limits(Resources {
                memory: u64::MAX,
                disk: 0,
                shared: u64::MAX,
            })
            .admit_vtu(&path)
            .unwrap()
            .reserved;
            let host = isogaze_core::resources::HostMemorySnapshot {
                total_bytes: 8 << 30,
                available_bytes: (sized.memory.max(sized.shared) as f64 * 1.3 / 0.6) as u64
                    + (256 << 20),
                unified_memory: true,
            };
            let policy = isogaze_core::resources::MemoryPolicy::default();
            let limits = policy.compute_budgets(&host, None);
            let mut app = opened("f-cube.vtu");
            app.jobs = JobManager::with_budgets(
                16,
                Ok(Arc::new(ProductBudgets::with_limits(Resources {
                    memory: limits.host_budget_bytes,
                    disk: 0,
                    shared: limits.gpu_budget_bytes,
                }))),
            )
            .unwrap();
            assert!(app.load_source(path, Duration::ZERO, None));
            wait_desktop_idle(&mut app, 60);
            assert_eq!(app.picture_work.state(), None, "{is_shell}");
            let shown = app.render_snapshot.as_ref().unwrap();
            assert_eq!(shown.dataset.cells.types.len(), dataset.cells.types.len());
            app.active_field = field("temperature");
            app.rebuild_render_snapshot();
            app.wait_for_the_picture();
            assert_eq!(app.picture_work.state(), None, "{is_shell}");
            assert_eq!(
                app.render_snapshot.as_ref().unwrap().active_field,
                field("temperature")
            );
        }
    }
}
