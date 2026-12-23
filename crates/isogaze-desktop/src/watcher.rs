use crate::source_watch::{SourceChange, SourceWatch};
use eframe::egui;
use isogaze_pipeline::ProjectEvidence;
use std::{
    path::PathBuf,
    sync::{
        Arc, OnceLock,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

pub const CHECK_PERIOD: Duration = Duration::from_secs(2);

enum Command {
    Watch(Vec<Arc<ProjectEvidence>>),
    WatchSource(Arc<SourceWatch>),
    CheckNow,
}

pub struct ProjectWatcher {
    commands: Sender<Command>,
    changes: Receiver<PathBuf>,
    source_changes: Receiver<(Arc<SourceWatch>, Option<SourceChange>)>,
    context: Arc<OnceLock<egui::Context>>,
}

impl Default for ProjectWatcher {
    fn default() -> Self {
        let (commands, received) = mpsc::channel();
        let (sender, changes) = mpsc::channel();
        let (source_sender, source_changes) = mpsc::channel();
        let context = Arc::new(OnceLock::<egui::Context>::new());
        let wake = Arc::clone(&context);
        thread::Builder::new()
            .name("isogaze-project-watcher".into())
            .spawn(move || watch(&received, &sender, &source_sender, &wake))
            .expect("failed to spawn the project watcher");
        Self {
            commands,
            changes,
            source_changes,
            context,
        }
    }
}

impl ProjectWatcher {
    pub fn wake(&self, context: &egui::Context) {
        self.context.get_or_init(|| context.clone());
    }

    pub fn watch(&self, projects: Vec<Arc<ProjectEvidence>>) {
        let _ = self.commands.send(Command::Watch(projects));
    }

    pub fn check_now(&self) {
        let _ = self.commands.send(Command::CheckNow);
    }

    pub fn next_change(&self) -> Option<PathBuf> {
        self.changes.try_recv().ok()
    }

    pub(crate) fn watch_source(&self, source: Arc<SourceWatch>) {
        let _ = self.commands.send(Command::WatchSource(source));
    }

    pub(crate) fn next_source_change(&self) -> Option<(Arc<SourceWatch>, Option<SourceChange>)> {
        self.source_changes.try_recv().ok()
    }
}

fn watch(
    commands: &Receiver<Command>,
    changes: &Sender<PathBuf>,
    source_changes: &Sender<(Arc<SourceWatch>, Option<SourceChange>)>,
    wake: &OnceLock<egui::Context>,
) {
    let mut projects: Vec<Arc<ProjectEvidence>> = Vec::new();
    let mut source = None;
    let mut last_source_change = None;
    let mut due = Instant::now() + CHECK_PERIOD;
    loop {
        let command = if projects.is_empty() && source.is_none() {
            commands.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            commands.recv_timeout(due.saturating_duration_since(Instant::now()))
        };
        match command {
            Ok(Command::Watch(watched)) => {
                if projects.is_empty() && source.is_none() {
                    due = Instant::now() + CHECK_PERIOD;
                }
                projects = watched;
                continue;
            }
            Ok(Command::WatchSource(watched)) => {
                source = Some(watched);
                last_source_change = None;
            }
            Ok(Command::CheckNow) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let (changed, unchanged): (Vec<_>, Vec<_>) = projects
            .into_iter()
            .partition(|evidence| evidence.has_changed());
        projects = unchanged;
        for evidence in &changed {
            if changes.send(evidence.project().to_path_buf()).is_err() {
                return;
            }
        }
        let mut source_changed = false;
        if let Some(source) = &source {
            let next = source.check();
            if next != last_source_change {
                last_source_change.clone_from(&next);
                if source_changes.send((Arc::clone(source), next)).is_err() {
                    return;
                }
                source_changed = true;
            }
        }
        if (!changed.is_empty() || source_changed)
            && let Some(context) = wake.get()
        {
            context.request_repaint();
        }
        due = Instant::now() + CHECK_PERIOD;
    }
}
