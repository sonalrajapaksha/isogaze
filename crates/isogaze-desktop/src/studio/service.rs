use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use isogaze_core::graph::CancellationToken;
use isogaze_pipeline::{
    Docker, GEOMETRY_GRANT, GeometryJob, GeometryLimits, GeometryResult, SolveError, WallTime,
};

use super::model::{CadModel, OpenError};

pub type Loaded = Result<CadModel, OpenError>;

pub struct Work {
    pub path: PathBuf,
    pub what: &'static str,
    cancellation: CancellationToken,
    receiver: Receiver<Loaded>,
}

impl Work {
    fn start(
        path: PathBuf,
        what: &'static str,
        run: impl FnOnce(&Path, &CancellationToken) -> Loaded + Send + 'static,
    ) -> Self {
        let (sender, receiver) = channel();
        let cancellation = CancellationToken::default();
        let (own_path, token) = (path.clone(), cancellation.clone());
        std::thread::spawn(move || {
            let _ = sender.send(run(&own_path, &token));
        });
        Self {
            path,
            what,
            cancellation,
            receiver,
        }
    }

    pub fn open(path: PathBuf) -> Self {
        Self::start(path, "Reading", |path, cancellation| {
            if !is_step(path) {
                return CadModel::open(path);
            }
            let result = GeometryJob::read(path, GeometryLimits::default())
                .and_then(|job| run(&job, cancellation))
                .map_err(|error| refused(path, error))?;
            CadModel::from_step(path.to_path_buf(), result)
        })
    }

    pub fn apply(model: &CadModel) -> Self {
        let document = model.document.clone();
        let decisions = model.all_decisions();
        let regions = model.current_regions();
        Self::start(
            model.path.clone(),
            "Repairing",
            move |path, cancellation| {
                let result =
                    GeometryJob::apply(path, &document, &decisions, GeometryLimits::default())
                        .and_then(|job| run(&job, cancellation))
                        .map_err(|error| refused(path, error))?;
                let mut model = CadModel::repaired(path.to_path_buf(), result)?;
                if let Some(regions) = regions {
                    model.take_regions(regions);
                }
                Ok(model)
            },
        )
    }

    pub fn cancel(&self) {
        self.cancellation.cancel();
    }

    pub fn finished(&self) -> Option<Loaded> {
        match self.receiver.try_recv() {
            Ok(loaded) => Some(loaded),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(OpenError::Unreadable {
                path: self.path.clone(),
                message: "the work stopped because of an internal error".into(),
            })),
        }
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        self.cancellation.cancel();
    }
}

pub fn is_step(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("step") || extension.eq_ignore_ascii_case("stp")
    })
}

fn refused(path: &Path, error: SolveError) -> OpenError {
    OpenError::Unreadable {
        path: path.to_path_buf(),
        message: error.to_string(),
    }
}

fn run(job: &GeometryJob, cancellation: &CancellationToken) -> Result<GeometryResult, SolveError> {
    let staging = tempfile::tempdir()?;
    Docker::local()?.geometry(
        job,
        &staging.path().canonicalize()?,
        GEOMETRY_GRANT.limits(WallTime::DEFAULT),
        cancellation,
    )
}
