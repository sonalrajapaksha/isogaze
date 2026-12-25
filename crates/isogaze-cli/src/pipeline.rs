use crate::{
    CliError, EXIT_RUNTIME_IO, USAGE,
    durability::{from_journal, from_lock},
    product_budgets,
    proposal::proposal_error,
    require_verified, unless_stored,
};
use isogaze_agent::AgentScope;
use isogaze_core::{
    graph::CancellationToken,
    journal::{ManifestUpdate, settle_pending_edit},
    project::{LoadedProject, PreviewProject},
    project_lock::ProjectLock,
};
use isogaze_pipeline::{
    Docker, OverrideStore, Pipeline, PipelineDocument, PipelineProgress, ProposalStore,
    RefusedMesh, StageStore,
};
use isogaze_verify::{ReportError, VerificationReport};
use std::{
    io::{BufRead, IsTerminal, Write},
    path::{Path, PathBuf},
};

const SCOPE_EXTENSION: &str = "agent_scope";
const CONFIRMATION_CHARACTERS: usize = 12;
const STORED_STAGES: u64 = 4;

struct Entry {
    loaded: LoadedProject,
    document: PipelineDocument,
}

struct Project {
    pipeline: Pipeline,
    overrides: OverrideStore,
}

impl Entry {
    fn read(path: &str) -> Result<Self, CliError> {
        let path = Path::new(path).canonicalize().map_err(runtime)?;
        let loaded = PreviewProject::load_safe(&path).map_err(CliError::from_project)?;
        let document = PipelineDocument::of_project(&loaded.project)
            .map_err(CliError::from_case)?
            .ok_or_else(|| CliError::invalid("the project has no pipeline entry"))?;
        Ok(Self { loaded, document })
    }

    fn store(&self) -> Result<StageStore, CliError> {
        StageStore::open(&StageStore::path_for(&self.loaded.project_path))
            .map_err(CliError::from_case)
    }

    fn finish_approvals(&self, store: &StageStore) -> Result<(), CliError> {
        let finished = ProposalStore::new(&self.loaded.project_path)
            .and_then(|proposals| proposals.recover(store))
            .map_err(proposal_error)?;
        for decided in finished {
            eprintln!(
                "Finished the interrupted decision on proposal {}: {}",
                decided.proposal.id,
                decided.proposal.status.name()
            );
            for warning in decided.warnings {
                eprintln!("{warning}");
            }
        }
        Ok(())
    }

    fn mark_unfinished(&self) -> Result<(), CliError> {
        VerificationReport::mark_unfinished_run(
            self.loaded.project.clone(),
            &self.loaded.project_path,
        )
        .map_err(|error| CliError::invalid(error.to_string()))
    }

    fn open(&self) -> Result<Project, CliError> {
        let directory = self.loaded.project_path.parent().unwrap_or(Path::new("/"));
        if let Some(scope) = self.loaded.project.extensions.get(SCOPE_EXTENSION) {
            serde_json::from_str::<AgentScope>(&scope)
                .map_err(|error| CliError::invalid(format!("agent_scope: {error}")))?;
        }
        Ok(Project {
            pipeline: Pipeline::new(&self.document, directory).map_err(CliError::from_case)?,
            overrides: OverrideStore::of_project(&self.loaded.project, directory)
                .map_err(CliError::invalid)?,
        })
    }
}

pub(crate) fn run(args: &[String]) -> Result<(), CliError> {
    let (path, output) = match args {
        [path] => (path, None),
        [path, flag, output] if flag == "--out" => (path, Some(PathBuf::from(output))),
        _ => return Err(CliError::invalid(USAGE)),
    };
    let canonical_path = Path::new(path).canonicalize().map_err(runtime)?;
    let project_lock = ProjectLock::try_acquire(&canonical_path).map_err(from_lock)?;
    let entry = Entry::read(path)?;
    let update = match VerificationReport::read_solver_project(&entry.loaded.project) {
        Err(ReportError::UnfinishedRun) => ManifestUpdate::resume(&project_lock),
        _ => ManifestUpdate::begin(&project_lock),
    }
    .map_err(from_journal)?;
    let store = entry.store()?;
    entry.finish_approvals(&store)?;
    entry.mark_unfinished()?;
    if let Some(output) = &output
        && output.symlink_metadata().is_ok()
    {
        return Err(CliError::invalid(format!(
            "{} already exists",
            output.display()
        )));
    }
    let project = entry.open()?;
    project
        .pipeline
        .require_solvable_contacts(&entry.loaded.project)
        .map_err(CliError::from_case)?;
    let limits = project.pipeline.limits();
    limits
        .validate_host(&std::env::temp_dir())
        .map_err(CliError::from_case)?;
    let budgets = product_budgets()?;
    let _lease = budgets
        .reserve(
            limits.resources(1 + STORED_STAGES),
            "pipeline tools and stored stages",
        )
        .map_err(CliError::from_admission)?;
    let token = CancellationToken::default();
    let run = project
        .pipeline
        .run(
            Docker::local,
            &store,
            |mesh, failures| project.overrides.find(mesh, failures),
            &token,
            |event| {
                if let PipelineProgress::Solve(progress) = event {
                    crate::solver_run::show_progress(progress);
                }
            },
        )
        .map_err(CliError::from_case)?;
    if let Some(output) = &output {
        run.result
            .publish(output, &token)
            .map_err(CliError::from_case)?;
    }
    let latest =
        PreviewProject::load_safe(&entry.loaded.project_path).map_err(CliError::from_project)?;
    let verification_report = run.result.verification_report.clone();
    let unsynced = unless_stored(
        verification_report.store_solver_project(latest.project, &latest.project_path),
    )?;
    let journaled = update.commit();
    println!(
        "{}",
        serde_json::json!({
            "status": "completed",
            "stages": run.stages,
            "accuracy":run.accuracy,
            "mesher_wall_ms": run.mesher_wall_ms,
            "solver_wall_ms": run.solver_wall_ms,
            "overhead_ms": run.overhead_ms(),
            "overhead_limit_ms": run.overhead_limit_ms(),
            "total_wall_ms": run.total_wall_ms,
            "result": run.result.summary(output),
        })
    );
    unsynced.map_or(Ok(()), Err)?;
    journaled.map_err(from_journal)?;
    require_verified(&verification_report)
}

pub(crate) fn accept_mesh(args: &[String]) -> Result<(), CliError> {
    let [path, engineer_flag, engineer, reason_flag, reason] = args else {
        return Err(CliError::invalid(USAGE));
    };
    if engineer_flag != "--engineer" || reason_flag != "--reason" {
        return Err(CliError::invalid(USAGE));
    }
    if !at_terminal() {
        return Err(CliError::invalid(
            "a mesh quality override needs an engineer at an interactive terminal",
        ));
    }
    let refused = with_refused_mesh(path, |_, refused| Ok(refused))?;
    let failures: String = refused
        .failures
        .iter()
        .map(|failure| format!("  {failure}\n"))
        .collect();
    let shown = format!(
        "Mesh {}\n{failures}Engineer: {engineer:?}\nReason: {reason:?}\n\
         The override covers only this mesh. Its quality check still reads as failed.\n",
        refused.mesh_sha256
    );
    if !confirm(&shown, &refused.mesh_sha256)? {
        return Err(CliError::cancelled("no override was recorded"));
    }
    let accepted = with_refused_mesh(path, |project, current| {
        if current != refused {
            return Err(CliError::invalid(
                "the stored mesh or its limits changed during the review, so no override was recorded. Review it again",
            ));
        }
        project
            .overrides
            .record(&refused, engineer, reason)
            .map_err(CliError::from_case)
    })?;
    println!("{}", serde_json::json!(accepted));
    Ok(())
}

fn with_refused_mesh<T>(
    path: &str,
    decide: impl FnOnce(&Project, RefusedMesh) -> Result<T, CliError>,
) -> Result<T, CliError> {
    let canonical_path = Path::new(path).canonicalize().map_err(runtime)?;
    let project_lock = ProjectLock::try_acquire(&canonical_path).map_err(from_lock)?;
    settle_pending_edit(project_lock.project_path()).map_err(from_journal)?;
    let entry = Entry::read(path)?;
    let store = entry.store()?;
    entry.finish_approvals(&store)?;
    let project = entry.open()?;
    let refused = project
        .pipeline
        .refused_mesh(&store, &CancellationToken::default())
        .map_err(CliError::from_case)?
        .ok_or_else(|| {
            CliError::invalid("the stored mesh meets its quality limits and needs no override")
        })?;
    decide(&project, refused)
}

pub(crate) fn at_terminal() -> bool {
    std::io::stdin().is_terminal() && std::io::stderr().is_terminal()
}

pub(crate) fn confirm(shown: &str, digest: &str) -> Result<bool, CliError> {
    let code = &digest[..CONFIRMATION_CHARACTERS];
    let mut terminal = std::io::stderr();
    write!(terminal, "{shown}Type {code} to record it: ")
        .and_then(|()| terminal.flush())
        .map_err(runtime)?;
    let mut answer = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut answer)
        .map_err(runtime)?;
    Ok(answer.trim() == code)
}

pub(crate) fn runtime(error: std::io::Error) -> CliError {
    CliError {
        code: EXIT_RUNTIME_IO,
        message: error.to_string(),
    }
}
