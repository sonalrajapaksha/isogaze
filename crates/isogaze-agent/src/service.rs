use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use isogaze_core::{
    admission::ProductBudgets,
    graph::{CancellationToken, Operation},
    vtk_xml::with_parse_cancellation,
};
use isogaze_pipeline::AgentJournal;
use serde_json::{Value, json};

use crate::{
    Cost, ErrorCode, JobHandle, JobProgress, JobResult, JobState, Quality, ToolArgs, ToolError,
    ToolResult, modelling, operations, pipeline, product, proposals, regions,
    scope::{MAX_ARGUMENT_BYTES, ScopedProject},
    verification,
};
use tokio::sync::Semaphore;

const RETAINED_JOBS: usize = 256;
pub(crate) const MAX_RESPONSE_BYTES: usize = 256 * 1024;

#[derive(Clone)]
pub struct Agent(Arc<ProjectSession>);

struct ProjectSession {
    project: ScopedProject,
    compute: Arc<Semaphore>,
    budget: ProductBudgets,
    journal: Mutex<AgentJournal>,
    client: OnceLock<String>,
    verification_update: Mutex<()>,
    next_request: AtomicU64,
    jobs: Mutex<BTreeMap<u64, Job>>,
}

struct Job {
    token: CancellationToken,
    progress: Option<JobProgress>,
    result: Option<Result<ToolResult, ToolError>>,
}

impl Agent {
    pub fn open(project: impl AsRef<Path>) -> Result<Self, ToolError> {
        let project = fs::canonicalize(project).map_err(ToolError::io)?;
        let project = ScopedProject::open(project)?;
        let journal = AgentJournal::open(project.path()).map_err(journal_error)?;
        let budget = project.budget()?;
        let compute = Arc::new(Semaphore::new(project.concurrent_processes()));
        Ok(Self(Arc::new(ProjectSession {
            project,
            compute,
            budget,
            journal: Mutex::new(journal),
            client: OnceLock::new(),
            verification_update: Mutex::new(()),
            next_request: AtomicU64::new(AgentJournal::next_request_id()),
            jobs: Mutex::default(),
        })))
    }

    fn append(&self, value: Value) -> Result<(), ToolError> {
        self.0
            .journal
            .lock()
            .expect("journal lock poisoned")
            .append(value)
            .map_err(ToolError::io)
    }

    pub(crate) fn identify_client(&self, client: String) {
        self.0.client.get_or_init(|| client);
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
        let receipt = json!({"request_id":id,"tool":logged_name,"arguments":logged_arguments,"decision":"received"});
        if let Err(error) = self.append(receipt) {
            if !oversized
                && name == "job_status"
                && self.0.project.allow_tool(name).is_ok()
                && let Ok(ToolArgs::Status(args)) = ToolArgs::parse(name, arguments)
                && let Ok(result) = self.job(id, args.job_id, false)
                && is_committed(&result.data["result"]["data"])
            {
                return Ok(with_journal_warning(result, error));
            }
            return Err(error);
        }
        if oversized {
            return self.finish(
                id,
                start,
                false,
                Err(ToolError::new(
                    ErrorCode::BudgetRefused,
                    "Tool arguments exceed the request byte limit",
                )),
            );
        }
        if let Err(error) = self.0.project.allow_tool(name) {
            return self.finish(id, start, false, Err(error));
        }
        let args = match ToolArgs::parse(name, arguments) {
            Ok(args) => args,
            Err(error) => return self.finish(id, start, false, Err(error)),
        };
        if args.cost() == Cost::Long {
            let job_token = CancellationToken::default();
            if token.is_cancelled() {
                job_token.cancel();
            }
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
                            false,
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
                        token: job_token.clone(),
                        progress: None,
                        result: None,
                    },
                );
            }
            let agent = self.clone();
            tokio::spawn(async move {
                let result = agent.run(id, args, job_token).await;
                let result = agent.finish(id, start, false, result);
                if let Some(job) = agent.0.jobs.lock().expect("job lock poisoned").get_mut(&id) {
                    job.result = Some(result);
                }
            });
            let mut handle = Self::envelope(id, json!(JobHandle { job_id: id }), vec![], vec![]);
            handle.complete = false;
            return Ok(handle);
        }
        let stores_result = matches!(
            &args,
            ToolArgs::Verify(_) | ToolArgs::ProposalSubmit(_) | ToolArgs::PartFinish(_)
        );
        let result = self.run(id, args, token).await;
        self.finish(id, start, stores_result, result)
    }

    fn finish(
        &self,
        id: u64,
        start: Instant,
        stores_result: bool,
        result: Result<ToolResult, ToolError>,
    ) -> Result<ToolResult, ToolError> {
        let (decision, summary) = match &result {
            Ok(result) => ("allowed", {
                let mut summary = json!({"complete":result.complete,"quality":result.quality});
                if let Some(verdict) = result
                    .data
                    .get("verdict")
                    .or_else(|| result.data.get("verification_verdict"))
                {
                    summary["verification_verdict"] = verdict.clone();
                }
                if let Some(id) = result.data.get("id") {
                    summary["proposal_id"] = id.clone();
                }
                summary
            }),
            Err(error) => ("refused", json!(error)),
        };
        let appended = self.append(json!({"request_id":id,"duration_ms":start.elapsed().as_millis(),"decision":decision,"summary":summary}));
        match (result, appended) {
            (Ok(result), Err(error))
                if is_committed(&result.data)
                    || is_committed(&result.data["result"]["data"])
                    || stores_result =>
            {
                Ok(with_journal_warning(result, error))
            }
            (result, appended) => {
                appended?;
                result
            }
        }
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
        let stores_result = matches!(
            &args,
            ToolArgs::Verify(_) | ToolArgs::ProposalSubmit(_) | ToolArgs::PartFinish(_)
        );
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
                if !matches!(&result,Ok(Ok(result)) if is_committed(&result.data) || stores_result)
                {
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
                progress: job.progress.clone(),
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
        let _update = matches!(args, ToolArgs::Verify(_)).then(|| {
            self.0
                .verification_update
                .lock()
                .expect("verification lock poisoned")
        });
        let refreshed;
        let project = if matches!(
            args,
            ToolArgs::Verify(_)
                | ToolArgs::VerifyReport(_)
                | ToolArgs::Project(_)
                | ToolArgs::Export(_)
                | ToolArgs::Solve(_)
                | ToolArgs::Mesh(_)
                | ToolArgs::Case(_)
                | ToolArgs::ProposalSubmit(_)
                | ToolArgs::PartStart(_)
                | ToolArgs::PartEdit(_)
                | ToolArgs::PartFinish(_)
                | ToolArgs::ProposalStatus(_)
        ) {
            refreshed = ScopedProject::open(self.0.project.path().to_path_buf())?;
            refreshed.allow_tool(args.name())?;
            &refreshed
        } else {
            &self.0.project
        };
        let access = project.authorize(&mut args, token)?;
        if matches!(
            access,
            Some(crate::scope::AdapterAccess::UnconfinedApproved)
        ) {
            self.append(
                json!({"request_id":id,"decision":"unconfined_adapter_approved",
                "scope_entry":"agent_scope.approval.allow_unconfined_adapters"}),
            )?;
        }
        let adapter = access.map(operations::adapter_config).transpose()?;
        let adapter = adapter.as_ref();
        let budget = &self.0.budget;
        let mut generations = Vec::new();
        let mut provenance = Vec::new();
        let mut warnings = Vec::new();
        let mut complete = true;
        let mut picture = None;
        let data = match args {
            ToolArgs::Inspect(args) => {
                provenance.push(args.path.display().to_string());
                let _metadata = if adapter.is_none() {
                    let bytes = fs::metadata(&args.path).map_err(ToolError::io)?.len();
                    Some(
                        budget
                            .reserve(
                                isogaze_core::resources::Resources {
                                    memory: bytes.saturating_mul(8),
                                    ..Default::default()
                                },
                                "catalog metadata",
                            )
                            .map_err(ToolError::admission)?,
                    )
                } else {
                    None
                };
                operations::inspect(args, adapter, budget, token)?
            }
            ToolArgs::Validate(args) => {
                provenance.push(args.path.display().to_string());
                let data = operations::validate(args, adapter, budget, token, &mut warnings)?;
                generations.extend(data["source_generation"].as_u64());
                data
            }
            ToolArgs::Stats(args) => {
                provenance.push(args.path.display().to_string());
                operations::stats(args, adapter, budget, token, &mut warnings)?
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
                operations::project(project.loaded()?)?
            }
            ToolArgs::Verify(args) => {
                provenance.push(args.path.display().to_string());
                let verified = verification::run(project, &args.path, budget, token)?;
                complete = verified.not_stored.is_none();
                warnings.extend(verified.not_stored);
                let report = verified.report;
                generations.extend(report["result"]["source_generation"].as_u64());
                state_level(&report, &mut provenance, &mut warnings);
                report
            }
            ToolArgs::VerifyReport(_) => {
                provenance.push(project.path().display().to_string());
                let report = verification::read(project)?;
                generations.extend(report["result"]["source_generation"].as_u64());
                state_level(&report, &mut provenance, &mut warnings);
                report
            }
            ToolArgs::Mesh(args) => {
                provenance.push(isogaze_pipeline::GMSH_IMAGE.into());
                provenance.push(args.path.display().to_string());
                let wall_time = project.tool_wall_time(args.wall_time_s)?;
                pipeline::mesh(args, wall_time, budget, token, &mut warnings, |event| {
                    self.progress(id, JobProgress::Mesh(event));
                })?
            }
            ToolArgs::Case(args) => {
                provenance.push(args.path.display().to_string());
                pipeline::write_case(args, budget, token)?
            }
            ToolArgs::Solve(args) => {
                provenance.push(args.path.display().to_string());
                let host = project.solve_host(budget.limits(), token)?;
                let limits = project.solve_limits(args.wall_time_s, host)?;
                let destination = args.destination.clone();
                let result = pipeline::solve(args, limits, budget, token, |event| {
                    self.progress(id, JobProgress::Solve(event));
                })?;
                generations.push(result.solution.dataset.source_generation);
                provenance.push(result.solution.provenance.image.clone());
                let _update = self
                    .0
                    .verification_update
                    .lock()
                    .expect("verification lock poisoned");
                if let Err(error) = project.store_solver_report(&result.verification_report, token)
                {
                    complete = false;
                    warnings.push(format!(
                        "The result artifact contains its report. Project storage failed ({})",
                        error.message
                    ));
                }
                state_level(
                    &json!(result.verification_report),
                    &mut provenance,
                    &mut warnings,
                );
                json!(result.summary(Some(destination)))
            }
            ToolArgs::ProposalSubmit(args) => {
                provenance.push(project.path().display().to_string());
                let client = self.0.client.get().map_or("library", String::as_str);
                proposals::submit(&project.proposals()?, args, client, id, budget)?
            }
            ToolArgs::ProposalStatus(args) => {
                provenance.push(project.path().display().to_string());
                proposals::status(&project.proposals()?, args, budget)?
            }
            ToolArgs::Capabilities(_) => product::capabilities()?,
            ToolArgs::ModelImport(args) => {
                if args.text.len() > 262144 {
                    return Err(ToolError::new(
                        ErrorCode::InvalidInput,
                        "For decks over 256 KiB use isogaze import",
                    ));
                }
                let result =
                    isogaze_pipeline::model_import::inspect(args.format, &args.text, args.units)
                        .map_err(|err| ToolError::new(ErrorCode::InvalidInput, err.to_string()))?;
                let value = serde_json::to_value(&result)
                    .map_err(|err| ToolError::new(ErrorCode::ToolFailed, err.to_string()))?;
                if value.to_string().len() > MAX_RESPONSE_BYTES {
                    let cards = result
                        .cards
                        .iter()
                        .map(|card| {
                            json!({
                                "line": card.line,
                                "keyword": card.keyword,
                                "status": card.status,
                                "effect": card.effect,
                                "header": card.header,
                                "record_count": card.records.len(),
                            })
                        })
                        .collect::<Vec<_>>();
                    json!({
                        "units": result.units,
                        "model": result.model,
                        "cards": cards,
                        "refusals": result.refusals,
                        "truncated": true,
                    })
                } else {
                    value
                }
            }
            ToolArgs::HandCalc(args) => {
                let result = isogaze_verify::hand_calc::evaluate(&args.request)
                    .map_err(|err| ToolError::new(ErrorCode::InvalidInput, err.to_string()))?;
                serde_json::to_value(result)
                    .map_err(|err| ToolError::new(ErrorCode::ToolFailed, err.to_string()))?
            }
            ToolArgs::ProductRead(_) => {
                provenance.push(project.path().display().to_string());
                product::read(&isogaze_pipeline::ProductStore::new(project.path()))?
            }
            ToolArgs::PartStart(args) => modelling::start(project.path(), args)?,
            ToolArgs::PartRead(args) => modelling::read(project.path(), &args)?,
            ToolArgs::PartLook(args) => {
                let (data, png) = modelling::look(project.path(), &args, token)?;
                picture = Some(png);
                data
            }
            ToolArgs::PartEdit(args) => {
                provenance.push(isogaze_pipeline::GMSH_IMAGE.into());
                let host = project.solve_host(budget.limits(), token)?;
                let limits = project.solve_limits(None, host)?;
                let _lease = budget
                    .reserve(limits.resources(1), "geometry service and solver")
                    .map_err(ToolError::admission)?;
                modelling::edit(project.path(), &args, limits, token)?
            }
            ToolArgs::PartFinish(args) => {
                provenance.push(project.path().display().to_string());
                let client = self.0.client.get().map_or("library", String::as_str);
                let submitter = isogaze_pipeline::Submitter::new(client, id);
                json!(modelling::finish(project.path(), &args, submitter)?)
            }
            ToolArgs::ProductPropose(args) => {
                provenance.push(project.path().display().to_string());
                let client = self.0.client.get().map_or("library", String::as_str);
                let store = isogaze_pipeline::ProductStore::new(project.path());
                product::propose(&store, args, client)?
            }
            ToolArgs::RegionRead(args) => {
                provenance.push(project.path().display().to_string());
                regions::read(project.path(), &args)?
            }
            ToolArgs::RegionPropose(args) => {
                provenance.push(project.path().display().to_string());
                let client = self.0.client.get().map_or("library", String::as_str);
                regions::propose(project.path(), args, client)?
            }
            ToolArgs::ContactRead(_) => {
                provenance.push(project.path().display().to_string());
                regions::contacts(project.path())?
            }
            ToolArgs::ContactPropose(args) => {
                provenance.push(project.path().display().to_string());
                let client = self.0.client.get().map_or("library", String::as_str);
                let host = project.solve_host(budget.limits(), token)?;
                let limits = project.solve_limits(args.wall_time_s, host)?;
                regions::propose_contacts(project.path(), args, client, limits, budget, token)?
            }
            ToolArgs::ContactDraft(args) => {
                provenance.push(project.path().display().to_string());
                let host = project.solve_host(budget.limits(), token)?;
                let limits = project.solve_limits(args.wall_time_s, host)?;
                regions::draft_contacts(project.path(), &args, limits, budget, token)?
            }
            ToolArgs::Fluid(args) => {
                provenance.push(project.path().display().to_string());
                let host = project.solve_host(budget.limits(), token)?;
                let limits = project.solve_limits(args.wall_time_s, host)?;
                regions::fluid(project.path(), &args, limits, budget, token)?
            }
            ToolArgs::Export(args) => {
                provenance.push(self.0.project.path().display().to_string());
                operations::export(project.loaded()?, args, budget, token, id)?
            }
            ToolArgs::Chain(args) => {
                provenance.push(args.path.display().to_string());
                let (data, generation) =
                    operations::chain(args, adapter, budget, token, &mut warnings)?;
                generations.push(generation);
                data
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
                let (data, generation) =
                    operations::operator(&path, operation, adapter, budget, token, &mut warnings)?;
                generations.push(generation);
                data
            }
        };
        if data.to_string().len() > MAX_RESPONSE_BYTES {
            return Err(ToolError::new(
                ErrorCode::BudgetRefused,
                "Tool result exceeds the response byte limit",
            ));
        }
        let mut result = Self::envelope(id, data, generations, provenance);
        result.complete = complete;
        result.warnings = warnings;
        result.picture = picture;
        if result.data["quality"] == "preview" {
            result.quality = Quality::Preview;
        }
        if result.data["verdict"] == "fail"
            || result.data["verification_verdict"] == "fail"
            || result.data["latest_solve_verification_verdict"] == "fail"
        {
            result
                .warnings
                .push("The solver result failed verification.".into());
        }
        if was_sampled(&result.data) {
            result
                .warnings
                .push("Summary contains a bounded sample of the source data".into());
        }
        Ok(result)
    }

    fn progress(&self, id: u64, event: JobProgress) {
        if let Some(job) = self.0.jobs.lock().expect("job lock poisoned").get_mut(&id) {
            job.progress = Some(event);
        }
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
            picture: None,
        }
    }
}

impl Agent {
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

fn is_committed(data: &Value) -> bool {
    matches!(
        data["status"].as_str(),
        Some("exported" | "solved" | "meshed" | "written")
    )
}

fn with_journal_warning(mut result: ToolResult, error: ToolError) -> ToolResult {
    result.warnings.push(format!(
        "Could not append to the project journal: {}",
        error.message
    ));
    result
}

fn journal_error(error: std::io::Error) -> ToolError {
    if error.kind() == std::io::ErrorKind::PermissionDenied {
        ToolError::new(ErrorCode::PermissionDenied, error.to_string())
    } else {
        ToolError::io(error)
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

fn state_level(report: &Value, provenance: &mut Vec<String>, warnings: &mut Vec<String>) {
    let used = serde_json::from_value(report["capability"].clone()).ok();
    let standing = isogaze_pipeline::ResultStanding::of_use(used.as_ref());
    provenance.push(standing.level_text.clone());
    if standing.experimental {
        warnings.push(format!(
            "This result is experimental: {}",
            standing.reasons.join("; ")
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use isogaze_core::workflow::{default_project_for_source, open_source};

    #[test]
    fn committed_export_survives_journal_append_failure() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let source = root.join("cube.vtu");
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu"),
            &source,
        )
        .unwrap();
        let manifest = root.join("project.json");
        let project =
            default_project_for_source(&open_source(&source).unwrap(), &manifest).unwrap();
        let mut document: Value = serde_json::from_str(&project.to_json().unwrap()).unwrap();
        document["agent_scope"] = json!({
            "readable_roots":[root],
            "writable_roots":[root],
            "allowed_tools":["export_result","job_status"],
            "budget":{"memory_bytes":536870912_u64,"disk_bytes":16777216,"wall_time_ms":30000,"concurrent_processes":2},
            "approval":{"starts_process_requires_approval":true}
        });
        fs::write(&manifest, document.to_string()).unwrap();
        let agent = Agent::open(&manifest).unwrap();
        let destination = root.join("slice.csv");
        let args = ToolArgs::parse(
            "export_result",
            json!({"destination":destination,"format":"slice_csv"}),
        )
        .unwrap();
        let result = agent
            .execute(1, args, &CancellationToken::default())
            .unwrap();
        assert!(destination.is_file());
        *agent.0.journal.lock().unwrap() = fs::File::open(manifest).unwrap().into();

        let result = agent.finish(1, Instant::now(), false, Ok(result)).unwrap();
        assert_eq!(result.data["status"], "exported");
        assert!(
            result
                .warnings
                .iter()
                .any(|warning| warning.contains("journal"))
        );
        agent.0.jobs.lock().unwrap().insert(
            1,
            Job {
                token: CancellationToken::default(),
                progress: None,
                result: Some(Ok(result)),
            },
        );
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let status = runtime
            .block_on(agent.call("job_status", json!({"job_id":1})))
            .unwrap();
        assert_eq!(status.data["state"], "completed");
        assert_eq!(status.data["result"]["data"]["status"], "exported");
        assert!(
            status
                .warnings
                .iter()
                .any(|warning| warning.contains("journal"))
        );
    }

    #[test]
    fn a_job_outlives_the_token_of_the_request_that_started_it() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let source = root.join("cube.vtu");
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu"),
            &source,
        )
        .unwrap();
        let manifest = root.join("project.json");
        let project =
            default_project_for_source(&open_source(&source).unwrap(), &manifest).unwrap();
        let mut document: Value = serde_json::from_str(&project.to_json().unwrap()).unwrap();
        document["agent_scope"] = json!({
            "readable_roots":[root],
            "writable_roots":[root],
            "allowed_tools":["field_stats","job_status"],
            "budget":{"memory_bytes":536870912_u64,"disk_bytes":16777216,"wall_time_ms":30000,"concurrent_processes":2},
            "approval":{"starts_process_requires_approval":true}
        });
        fs::write(&manifest, document.to_string()).unwrap();
        let agent = Agent::open(&manifest).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let request = CancellationToken::default();
            let job = agent
                .call_with_token(
                    "field_stats",
                    json!({"path":source,"field":"pressure"}),
                    request.clone(),
                )
                .await
                .unwrap();
            request.cancel();
            let state = loop {
                let status = agent
                    .call("job_status", json!({"job_id":job.data["job_id"]}))
                    .await
                    .unwrap();
                if status.data["state"] != "running" && status.data["state"] != "cancel_requested" {
                    break status.data["state"].clone();
                }
                tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            };
            assert_eq!(state, "completed");
        });
    }

    #[test]
    fn model_import_omits_source_and_stays_within_response_budget_for_large_decks() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let source = root.join("cube.vtu");
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu"),
            &source,
        )
        .unwrap();
        let manifest = root.join("project.json");
        let project =
            default_project_for_source(&open_source(&source).unwrap(), &manifest).unwrap();
        let mut document: Value = serde_json::from_str(&project.to_json().unwrap()).unwrap();
        document["agent_scope"] = json!({
            "readable_roots":[root],
            "writable_roots":[root],
            "allowed_tools":["model_import"],
            "budget":{"memory_bytes":536870912_u64,"disk_bytes":16777216,"wall_time_ms":30000,"concurrent_processes":2},
            "approval":{"starts_process_requires_approval":true}
        });
        fs::write(&manifest, document.to_string()).unwrap();
        let agent = Agent::open(&manifest).unwrap();

        let mut text = String::from("*NODE\n");
        for i in 1..=3500 {
            text.push_str(&format!("{i}, 0.123456, 0.234567, 0.345678\n"));
        }
        assert!(text.len() > 100_000 && text.len() < 262_144);
        let args = ToolArgs::parse(
            "model_import",
            json!({"format": "abaqus_inp", "text": text, "units": "si"}),
        )
        .unwrap();
        let result = agent
            .execute(1, args, &CancellationToken::default())
            .unwrap();
        assert!(result.data.get("source").is_none());
        assert_eq!(result.data["truncated"], true);
        assert_eq!(result.data["model"]["node_count"], 3500);
        assert!(result.data.to_string().len() <= MAX_RESPONSE_BYTES);
    }
}
