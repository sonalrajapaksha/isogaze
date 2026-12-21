use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::Write,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use isogaze_core::{
    admission::ProductBudgets,
    graph::{CancellationToken, Operation},
    vtk_xml::with_parse_cancellation,
};
use serde_json::{Value, json};

use crate::{
    Cost, ErrorCode, JobHandle, JobResult, JobState, Quality, ToolArgs, ToolError, ToolResult,
    operations,
    scope::{MAX_ARGUMENT_BYTES, ScopedProject},
};
use tokio::sync::Semaphore;

const RETAINED_JOBS: usize = 256;

#[derive(Clone)]
pub struct Agent(Arc<ProjectSession>);

struct ProjectSession {
    project: ScopedProject,
    compute: Arc<Semaphore>,
    budget: ProductBudgets,
    journal: Mutex<File>,
    next_request: AtomicU64,
    jobs: Mutex<BTreeMap<u64, Job>>,
}

struct Job {
    token: CancellationToken,
    result: Option<Result<ToolResult, ToolError>>,
}

impl Agent {
    pub fn open(project: impl AsRef<Path>) -> Result<Self, ToolError> {
        let project = fs::canonicalize(project).map_err(ToolError::io)?;
        let mut journal = project.as_os_str().to_owned();
        journal.push(".agent.jsonl");
        let project = ScopedProject::open(project)?;
        if fs::symlink_metadata(&journal).is_ok_and(|meta| !meta.is_file()) {
            return Err(ToolError::new(
                ErrorCode::PermissionDenied,
                "Project journal must be a regular file",
            ));
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(journal)
            .map_err(ToolError::io)?;
        let budget = project.budget()?;
        let compute = Arc::new(Semaphore::new(project.concurrent_processes()));
        let start_id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_micros() as u64;
        Ok(Self(Arc::new(ProjectSession {
            project,
            compute,
            budget,
            journal: Mutex::new(file),
            next_request: AtomicU64::new(start_id),
            jobs: Mutex::default(),
        })))
    }

    fn append(&self, value: Value) -> Result<(), ToolError> {
        let mut journal = self.0.journal.lock().expect("journal lock poisoned");
        journal
            .write_all(format!("{value}\n").as_bytes())
            .map_err(ToolError::io)
    }

    pub async fn call(&self, name: &str, arguments: Value) -> Result<ToolResult, ToolError> {
        self.call_with_token(name, arguments, CancellationToken::default())
            .await
    }

    pub(crate) async fn call_with_token(
        &self,
        name: &str,
        arguments: Value,
        token: CancellationToken,
    ) -> Result<ToolResult, ToolError> {
        let id = self.0.next_request.fetch_add(1, Ordering::Relaxed);
        let start = Instant::now();
        let argument_bytes = arguments.to_string().len();
        let oversized = argument_bytes > MAX_ARGUMENT_BYTES || name.len() > 128;
        let logged_name = if name.len() > 128 {
            "<oversized>"
        } else {
            name
        };
        let logged_arguments = if oversized {
            json!({"bytes":argument_bytes})
        } else {
            arguments.clone()
        };
        self.append(json!({"request_id":id,"tool":logged_name,"arguments":logged_arguments,"decision":"received"}))?;
        if oversized {
            return self.finish(
                id,
                start,
                Err(ToolError::new(
                    ErrorCode::BudgetRefused,
                    "Tool arguments exceed the request byte limit",
                )),
            );
        }
        if let Err(error) = self.0.project.allow_tool(name) {
            return self.finish(id, start, Err(error));
        }
        let args = match ToolArgs::parse(name, arguments) {
            Ok(args) => args,
            Err(error) => return self.finish(id, start, Err(error)),
        };
        if args.cost() == Cost::Long {
            {
                let mut jobs = self.0.jobs.lock().expect("job lock poisoned");
                if jobs.len() >= RETAINED_JOBS {
                    let finished = jobs
                        .iter()
                        .find(|(_, job)| job.result.is_some())
                        .map(|(&id, _)| id);
                    if let Some(id) = finished {
                        jobs.remove(&id);
                    } else {
                        return self.finish(
                            id,
                            start,
                            Err(ToolError::new(
                                ErrorCode::BudgetRefused,
                                "Job registry is full",
                            )),
                        );
                    }
                }
                jobs.insert(
                    id,
                    Job {
                        token: token.clone(),
                        result: None,
                    },
                );
            }
            let agent = self.clone();
            tokio::spawn(async move {
                let result = agent.run(id, args, token).await;
                let result = agent.finish(id, start, result);
                if let Some(job) = agent.0.jobs.lock().expect("job lock poisoned").get_mut(&id) {
                    job.result = Some(result);
                }
            });
            let mut handle = Self::envelope(id, json!(JobHandle { job_id: id }), vec![], vec![]);
            handle.complete = false;
            return Ok(handle);
        }
        let result = self.run(id, args, token).await;
        self.finish(id, start, result)
    }

    fn finish(
        &self,
        id: u64,
        start: Instant,
        result: Result<ToolResult, ToolError>,
    ) -> Result<ToolResult, ToolError> {
        let (decision, summary) = match &result {
            Ok(result) => (
                "allowed",
                json!({"complete":result.complete,"quality":result.quality}),
            ),
            Err(error) => ("refused", json!(error)),
        };
        self.append(json!({"request_id":id,"duration_ms":start.elapsed().as_millis(),"decision":decision,"summary":summary}))?;
        result
    }

    async fn run(
        &self,
        id: u64,
        args: ToolArgs,
        token: CancellationToken,
    ) -> Result<ToolResult, ToolError> {
        match args {
            ToolArgs::Status(args) => return self.job(id, args.job_id, false),
            ToolArgs::Cancel(args) => return self.job(id, args.job_id, true),
            _ => {}
        }
        let permit = self.0.compute.clone().try_acquire_owned().map_err(|_| {
            ToolError::new(
                ErrorCode::BudgetRefused,
                "agent_scope.budget.concurrent_processes exceeded",
            )
        })?;
        let agent = self.clone();
        let compute_token = token.clone();
        let mut work = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            with_parse_cancellation(&compute_token, || agent.execute(id, args, &compute_token))
        });
        let result = match tokio::time::timeout(self.0.project.wall_time(), &mut work).await {
            Ok(result) => result,
            Err(_) => {
                token.cancel();
                let result = work.await;
                if !matches!(&result,Ok(Ok(result)) if result.data["status"] == "exported") {
                    return Err(ToolError::new(
                        ErrorCode::BudgetRefused,
                        "agent_scope.budget.wall_time_ms exceeded",
                    ));
                }
                result
            }
        };
        result.map_err(|error| ToolError::new(ErrorCode::ToolFailed, error.to_string()))?
    }

    fn job(&self, id: u64, job_id: u64, cancel: bool) -> Result<ToolResult, ToolError> {
        let jobs = self.0.jobs.lock().expect("job lock poisoned");
        let job = jobs.get(&job_id).ok_or_else(|| {
            ToolError::new(ErrorCode::InvalidInput, format!("Unknown job {job_id}"))
        })?;
        let (state, result, error) = match &job.result {
            Some(Ok(result)) => (JobState::Completed, Some(result.clone()), None),
            Some(Err(error)) => {
                let state = if error.code == ErrorCode::Cancelled {
                    JobState::Cancelled
                } else {
                    JobState::Failed
                };
                (state, None, Some(error.clone()))
            }
            None => {
                if cancel {
                    job.token.cancel();
                }
                let state = if job.token.is_cancelled() {
                    JobState::CancelRequested
                } else {
                    JobState::Running
                };
                (state, None, None)
            }
        };
        let mut result = Self::envelope(
            id,
            json!(JobResult {
                job_id,
                state,
                result,
                error
            }),
            vec![],
            vec![],
        );
        result.complete = job.result.is_some();
        Ok(result)
    }

    fn execute(
        &self,
        id: u64,
        mut args: ToolArgs,
        token: &CancellationToken,
    ) -> Result<ToolResult, ToolError> {
        if token.is_cancelled() {
            return Err(ToolError::new(
                ErrorCode::Cancelled,
                "Request cancelled before execution",
            ));
        }
        self.0.project.authorize(&mut args)?;
        let budget = &self.0.budget;
        let mut generations = Vec::new();
        let mut provenance = Vec::new();
        let data = match args {
            ToolArgs::Inspect(args) => {
                provenance.push(args.path.display().to_string());
                let bytes = fs::metadata(&args.path).map_err(ToolError::io)?.len();
                let _metadata = budget
                    .reserve(
                        isogaze_core::resources::Resources {
                            memory: bytes.saturating_mul(8),
                            ..Default::default()
                        },
                        "catalog metadata",
                    )
                    .map_err(ToolError::admission)?;
                operations::inspect(args, token)?
            }
            ToolArgs::Validate(args) => {
                provenance.push(args.path.display().to_string());
                let data = operations::validate(args, budget, token)?;
                generations.extend(data["source_generation"].as_u64());
                data
            }
            ToolArgs::Stats(args) => {
                provenance.push(args.path.display().to_string());
                operations::stats(args, budget, token)?
            }
            ToolArgs::History(args) => {
                provenance.push(args.path.display().to_string());
                let data = operations::history(args, budget, token)?;
                if let Some(samples) = data["samples"].as_array() {
                    generations.extend(
                        samples
                            .iter()
                            .filter_map(|s| s["source_generation"].as_u64()),
                    );
                }
                data
            }
            ToolArgs::Project(_) => {
                provenance.push(self.0.project.path().display().to_string());
                operations::project(self.0.project.loaded()?)?
            }
            ToolArgs::Export(args) => {
                provenance.push(self.0.project.path().display().to_string());
                operations::export(self.0.project.loaded()?, args, budget, token, id)?
            }
            args => {
                let (path, operation) = match args {
                    ToolArgs::Slice(args) => {
                        let plane = args.plane();
                        (
                            args.path,
                            Operation::Slice {
                                field: args.field,
                                normal: plane.normal,
                                offset: plane.offset,
                            },
                        )
                    }
                    ToolArgs::Contour(args) => (
                        args.path,
                        Operation::Contour {
                            field: args.field,
                            value: args.isovalue,
                        },
                    ),
                    ToolArgs::Threshold(args) => (
                        args.path,
                        Operation::Threshold {
                            field: args.field,
                            minimum: args.minimum,
                            maximum: args.maximum,
                        },
                    ),
                    ToolArgs::Probe(args) => (args.path, Operation::Probe { point: args.point }),
                    ToolArgs::Surface(args) => (args.path, Operation::Surface),
                    _ => unreachable!("job operations handled before compute"),
                };
                provenance.push(path.display().to_string());
                let (data, generation) = operations::operator(&path, 0, operation, budget, token)?;
                generations.push(generation);
                data
            }
        };
        if data.to_string().len() > 256 * 1024 {
            return Err(ToolError::new(
                ErrorCode::BudgetRefused,
                "Tool result exceeds the response byte limit",
            ));
        }
        let mut result = Self::envelope(id, data, generations, provenance);
        if result.data["quality"] == "preview" {
            result.quality = Quality::Preview;
        }
        if was_sampled(&result.data) {
            result
                .warnings
                .push("Summary contains a bounded sample of the source data".into());
        }
        Ok(result)
    }

    fn envelope(
        id: u64,
        data: Value,
        source_generations: Vec<u64>,
        provenance: Vec<String>,
    ) -> ToolResult {
        ToolResult {
            request_id: id,
            project_revision: 1,
            source_generations,
            complete: true,
            quality: Quality::Exact,
            provenance,
            warnings: vec![],
            data,
        }
    }
}

impl Agent {
    pub(crate) fn job_active(&self, id: u64) -> bool {
        self.0
            .jobs
            .lock()
            .expect("job lock poisoned")
            .get(&id)
            .is_some_and(|job| job.result.is_none())
    }

    pub(crate) async fn shutdown(&self) {
        {
            let jobs = self.0.jobs.lock().expect("job lock poisoned");
            for job in jobs.values().filter(|job| job.result.is_none()) {
                job.token.cancel();
            }
        }
        loop {
            let active = self
                .0
                .jobs
                .lock()
                .expect("job lock poisoned")
                .values()
                .any(|job| job.result.is_none());
            if !active {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

fn was_sampled(data: &Value) -> bool {
    data["truncated"] == true
        || ["frames", "fields", "samples", "selected_cell_indices"]
            .iter()
            .any(|key| {
                data[*key]
                    .as_array()
                    .is_some_and(|values| values.len() == operations::SAMPLE_LIMIT)
            })
}
