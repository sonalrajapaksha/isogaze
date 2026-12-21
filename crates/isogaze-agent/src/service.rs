use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use isogaze_core::{
    admission::ProductBudgets,
    graph::{CancellationToken, Operation},
};
use serde_json::{Value, json};

use crate::{Cost, ErrorCode, Quality, ToolArgs, ToolError, ToolResult, operations};

#[derive(Clone)]
pub struct Agent(Arc<ProjectSession>);

struct ProjectSession {
    project: PathBuf,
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
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(journal)
            .map_err(ToolError::io)?;
        let budget = ProductBudgets::detect(project.parent().unwrap_or(Path::new(".")))
            .map_err(ToolError::admission)?;
        let start_id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_micros() as u64;
        Ok(Self(Arc::new(ProjectSession {
            project,
            budget,
            journal: Mutex::new(file),
            next_request: AtomicU64::new(start_id),
            jobs: Mutex::default(),
        })))
    }

    fn append(&self, value: Value) -> Result<(), ToolError> {
        let mut journal = self.0.journal.lock().expect("journal lock poisoned");
        writeln!(journal, "{value}").map_err(ToolError::io)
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
        self.append(
            json!({"request_id":id,"tool":name,"arguments":arguments,"decision":"received"}),
        )?;
        let args = match ToolArgs::parse(name, arguments) {
            Ok(args) => args,
            Err(error) => return self.finish(id, start, Err(error)),
        };
        if args.cost() == Cost::Long {
            self.0.jobs.lock().expect("job lock poisoned").insert(
                id,
                Job {
                    token: token.clone(),
                    result: None,
                },
            );
            let agent = self.clone();
            tokio::spawn(async move {
                let result = agent.run(id, args, token).await;
                let result = agent.finish(id, start, result);
                if let Some(job) = agent.0.jobs.lock().expect("job lock poisoned").get_mut(&id) {
                    job.result = Some(result);
                }
            });
            return Ok(Self::envelope(id, json!({"job_id":id}), vec![], vec![]));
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
        let agent = self.clone();
        tokio::task::spawn_blocking(move || agent.execute(id, args, &token))
            .await
            .map_err(|error| ToolError::new(ErrorCode::ToolFailed, error.to_string()))?
    }

    fn job(&self, id: u64, job_id: u64, cancel: bool) -> Result<ToolResult, ToolError> {
        let jobs = self.0.jobs.lock().expect("job lock poisoned");
        let job = jobs.get(&job_id).ok_or_else(|| {
            ToolError::new(ErrorCode::InvalidInput, format!("Unknown job {job_id}"))
        })?;
        let data = match &job.result {
            Some(Ok(result)) => json!({"job_id":job_id,"state":"completed","result":result}),
            Some(Err(error)) => {
                json!({"job_id":job_id,"state":if error.code == ErrorCode::Cancelled {"cancelled"} else {"failed"},"error":error})
            }
            None => {
                if cancel {
                    job.token.cancel();
                }
                json!({"job_id":job_id,"state":if job.token.is_cancelled() {"cancel_requested"} else {"running"}})
            }
        };
        Ok(Self::envelope(id, data, vec![], vec![]))
    }

    fn execute(
        &self,
        id: u64,
        args: ToolArgs,
        token: &CancellationToken,
    ) -> Result<ToolResult, ToolError> {
        if token.is_cancelled() {
            return Err(ToolError::new(
                ErrorCode::Cancelled,
                "Request cancelled before execution",
            ));
        }
        let budget = &self.0.budget;
        let mut generations = Vec::new();
        let mut provenance = Vec::new();
        let data = match args {
            ToolArgs::Inspect(args) => {
                provenance.push(args.path.display().to_string());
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
                provenance.push(self.0.project.display().to_string());
                operations::project(&self.0.project)?
            }
            ToolArgs::Export(args) => {
                provenance.push(self.0.project.display().to_string());
                operations::export(&self.0.project, args, budget, token)?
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
        Ok(Self::envelope(id, data, generations, provenance))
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

    pub(crate) fn cancel_jobs(&self) {
        for job in self.0.jobs.lock().expect("job lock poisoned").values() {
            if job.result.is_none() {
                job.token.cancel();
            }
        }
    }
}
