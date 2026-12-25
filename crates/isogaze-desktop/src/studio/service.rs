use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use isogaze_core::graph::CancellationToken;
use isogaze_pipeline::draft::{Change, Draft, Part};
use isogaze_pipeline::{
    Docker, GEOMETRY_GRANT, GeometryJob, GeometryLimits, GeometryResult, SolveError, SolveLimits,
    WallTime,
};

use super::model::{CadModel, DOCUMENT_FILE, OpenError};

pub struct Task<T> {
    pub what: String,
    cancellation: CancellationToken,
    receiver: Receiver<Result<T, String>>,
}

impl<T: Send + 'static> Task<T> {
    pub(super) fn start<E: ToString>(
        what: String,
        run: impl FnOnce(&CancellationToken) -> Result<T, E> + Send + 'static,
    ) -> Self {
        let (sender, receiver) = channel();
        let cancellation = CancellationToken::default();
        let token = cancellation.clone();
        std::thread::spawn(move || {
            let _ = sender.send(run(&token).map_err(|error| error.to_string()));
        });
        Self {
            what,
            cancellation,
            receiver,
        }
    }
}

impl<T> Task<T> {
    pub fn cancel(&self) {
        self.cancellation.cancel();
    }

    pub fn finished(&self) -> Option<Result<T, String>> {
        match self.receiver.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(Err("The work stopped because of an internal error.".into()))
            }
        }
    }
}

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        self.cancellation.cancel();
    }
}

impl Task<CadModel> {
    pub fn open(path: PathBuf) -> Self {
        Self::start(format!("Reading {}", path.display()), move |token| {
            if !is_step(&path) {
                return CadModel::open(&path);
            }
            let result = GeometryJob::read(&path, GeometryLimits::default())
                .and_then(|job| run(&job, token))
                .map_err(|error| refused(&path, error))?;
            CadModel::from_step(path, result)
        })
    }

    pub fn apply(model: &CadModel) -> Self {
        let path = model.reviewed_path.clone();
        let job = model.repair_job();
        let regions = model.current_regions();
        Self::start(format!("Repairing {}", path.display()), move |token| {
            let result = job
                .and_then(|job| run(&job.skipping_impossible_changes(), token))
                .map_err(|error| refused(&path, error))?;
            let mut model = CadModel::repaired(path, result)?;
            if let Some(regions) = regions {
                model.take_regions(regions);
            }
            Ok::<_, OpenError>(model)
        })
    }

    pub fn build(part: Part) -> Self {
        Self::start("Building the shape".into(), move |token| {
            let path = PathBuf::from("preview");
            let staging = tempfile::tempdir().map_err(|error| error.to_string())?;
            let built = staging
                .path()
                .canonicalize()
                .map_err(SolveError::from)
                .and_then(|root| part.build(&Docker::local()?, &root, limits(), token))
                .map_err(|error| error.to_string())?;
            let mut model = CadModel::new(path, built.geometry.document, built.geometry.view)
                .map_err(|error| error.to_string())?;
            model.name_draft_regions(built.regions);
            Ok::<_, String>(model)
        })
    }
}

impl Task<usize> {
    pub fn record(
        project: &Path,
        id: &str,
        request: &str,
        part: Part,
        reason: &str,
        base: Option<usize>,
    ) -> Self {
        let project = project.to_path_buf();
        let id = id.to_owned();
        let request = request.to_owned();
        let change = Change {
            reason: format!("Engineer: {}", reason.trim()),
            part: Some(part),
            ..Change::default()
        };
        Self::start("Adding to the draft".into(), move |token| {
            let mut draft = Draft::start(&project, &id, &request, None, Default::default())?;
            if !can_follow(&draft, base) {
                return Err(SolveError::Draft(
                    "The draft changed. Preview your change again on the latest iteration.".into(),
                ));
            }
            draft
                .edit(&change, &Docker::local()?, limits(), token)
                .map(|outcome| outcome.index)
        })
    }
}

pub fn can_follow(draft: &Draft, base: Option<usize>) -> bool {
    let next = base.map_or(0, |base| base + 1);
    let has_failed = |at: usize| {
        draft.iterations[at].result.get("error").is_some()
            && !draft.files(at).join(DOCUMENT_FILE).is_file()
    };
    let last = draft.iterations.len();
    next == last || base.is_some() && next < last && (next..last).all(has_failed)
}

pub fn is_step(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("step") || extension.eq_ignore_ascii_case("stp")
    })
}

fn limits() -> SolveLimits {
    GEOMETRY_GRANT.limits(WallTime::DEFAULT)
}

fn refused(path: &Path, error: SolveError) -> OpenError {
    OpenError::Unreadable {
        path: path.to_path_buf(),
        message: error.to_string(),
    }
}

fn run(job: &GeometryJob, token: &CancellationToken) -> Result<GeometryResult, SolveError> {
    let staging = tempfile::tempdir()?;
    Docker::local()?.geometry(job, &staging.path().canonicalize()?, limits(), token)
}
