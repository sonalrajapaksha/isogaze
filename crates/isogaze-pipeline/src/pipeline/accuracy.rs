use super::*;
use crate::{MeshResult, StaticStudy};

impl Pipeline {
    fn run_with_better_mesh(
        &self,
        docker: impl Fn() -> Result<Docker, SolveError>,
        store: &StageStore,
        accepted: impl FnOnce(&str, &[MeshFailure]) -> Result<Option<MeshQualityOverride>, SolveError>,
        token: &CancellationToken,
        mut report: impl FnMut(PipelineProgress) + Send,
    ) -> Result<PipelineRun, SolveError> {
        let started = Instant::now();
        let stop = match self.run_once(&docker, store, accepted, token, &mut report) {
            Err(SolveError::Stopped(stop)) => stop,
            run => return run,
        };
        let (Some(better), left) = (
            stop.better_mesh(),
            self.limits.wall_time.saturating_sub(started.elapsed()),
        ) else {
            return Err(SolveError::Stopped(stop));
        };
        if left.is_zero() {
            return Err(SolveError::Stopped(stop));
        }
        let mut again = self.clone();
        again.better_mesh = Some(better.clone());
        again.limits.wall_time = left;
        match again.run_once(&docker, store, |_, _| Ok(None), token, &mut report) {
            Err(SolveError::Stopped(later)) => {
                Err(SolveError::Stopped(Box::new(later.after(better))))
            }
            Err(error) if !matches!(error, SolveError::Cancelled) => {
                Err(SolveError::Stopped(Box::new(crate::StoppedSolve {
                    tried: better.records,
                    ..*stop
                })))
            }
            run => run,
        }
    }

    pub fn run(
        &self,
        docker: impl Fn() -> Result<Docker, SolveError>,
        store: &StageStore,
        accepted: impl FnOnce(&str, &[MeshFailure]) -> Result<Option<MeshQualityOverride>, SolveError>,
        token: &CancellationToken,
        mut report: impl FnMut(PipelineProgress) + Send,
    ) -> Result<PipelineRun, SolveError> {
        let Some(goal) = self.accuracy else {
            return self.run_with_better_mesh(docker, store, accepted, token, report);
        };
        let mut study = StaticStudy::new(goal.relative_target, goal.max_cells, goal.max_solves)?;
        let base = self.mesh_job()?;
        if base.request().solver != Solver::Calculix || base.request().sweep.is_some() {
            return Err(SolveError::Unsupported(
                "Accuracy refinement needs a static CalculiX tetrahedral case".into(),
            ));
        }
        let mut trial = self.clone();
        let started = Instant::now();
        let mut decisions = Vec::<crate::AccuracyDecision>::new();
        let mut first = Some(accepted);
        let mut meshing = 0u64;
        let mut solving = 0u64;
        let mut stages = Vec::new();
        let mut digest = None;
        let mut last: Option<PipelineRun> = None;
        let mut completed = loop {
            let remaining = self.limits.wall_time.saturating_sub(started.elapsed());
            if remaining.as_secs() == 0 {
                if token.is_cancelled() {
                    return Err(SolveError::Cancelled);
                }
                if let (Some(run), Some(decision)) = (last, decisions.last_mut()) {
                    decision.reason =
                        "The accuracy study exhausted the project time allowance before refinement"
                            .into();
                    break run;
                }
                return Err(SolveError::InvalidCase(
                    "The accuracy study exhausted the project time allowance".into(),
                ));
            }
            trial.limits.wall_time = remaining;
            let staging = last.as_ref().map(|_| store.refinement()).transpose()?;
            let working = staging.as_ref().unwrap_or(store);
            let next = trial.run_once(
                &docker,
                working,
                |hash, failures| match first.take() {
                    Some(check) => check(hash, failures),
                    None => Ok(None),
                },
                token,
                &mut report,
            );
            let mut run = match next {
                Ok(run) => run,
                Err(error)
                    if !token.is_cancelled()
                        && matches!(
                            error,
                            SolveError::InvalidMesh(_)
                                | SolveError::MeshQuality { .. }
                                | SolveError::Budget(_)
                                | SolveError::WallTimeExceeded { .. }
                                | SolveError::Stopped(_)
                                | SolveError::Failed(_)
                        ) =>
                {
                    let (Some(run), Some(decision)) = (last, decisions.last_mut()) else {
                        return Err(error);
                    };
                    decision.reason = format!(
                        "Refinement failed at {:.4} mm: {error}. The previous solution is retained with the accuracy goal unmet. {}",
                        trial.trial_size_m.unwrap_or_default() * 1000.,
                        decision.reason
                    );
                    break run;
                }
                Err(error) => return Err(error),
            };
            let mesh = MeshResult::read(&working.directory(StageName::Mesh).join("mesh.json"))?;
            if let Some(previous) = &digest
                && previous != &mesh.provenance.geometry_sha256
            {
                return Err(SolveError::InvalidMesh(
                    "The geometry changed during the accuracy study".into(),
                ));
            }
            digest = Some(mesh.provenance.geometry_sha256.clone());
            let size = mesh.provenance.request.maximum_size_m;
            let cells = mesh.mesh.cells().len() as u64;
            let mut local = None;
            if let crate::Evidence::Cantilever {
                tip_displacement_m,
                root_stress_pa,
                ..
            } = &run.result.solution.evidence
            {
                let crate::prepared::Setup::Solid(solid) = trial.prepare(working, token)?.setup
                else {
                    return Err(SolveError::InvalidMesh(
                        "Missing cantilever probe and root".into(),
                    ));
                };
                let data = &run.result.solution.dataset;
                let mut sample = crate::MeshSampling::displacement_of_one_material(
                    data,
                    tip_displacement_m.abs(),
                )?;
                sample.add(
                    "tip",
                    data,
                    &solid.probe.keys().copied().collect(),
                    *tip_displacement_m,
                )?;
                let field = crate::calculix::point_field(data, "stress_pa", 6)?;
                let stress = |n| {
                    crate::calculix::axial_stress(crate::calculix::tuple(field, n), solid.axis)
                        .abs()
                };
                let root = solid
                    .constrained_nodes()
                    .into_keys()
                    .max_by(|&a, &b| stress(a).total_cmp(&stress(b)))
                    .ok_or_else(|| SolveError::InvalidMesh("Missing root stress patch".into()))?;
                sample.add("root_stress", data, &[root].into(), *root_stress_pa)?;
                local = Some(sample);
            }
            if let (CaseDocument::General(case), crate::Evidence::General(evidence)) =
                (&self.case, &run.result.solution.evidence)
                && let crate::AnalysisEvidence::Static(step) = &evidence.details
            {
                let data = &run.result.solution.dataset;
                let mut sample = crate::MeshSampling::displacement_of_one_material(
                    data,
                    step.maximum_displacement_m,
                )?;
                if !evidence.outputs.is_empty() {
                    let path = working
                        .directory(StageName::Mesh)
                        .join(EXPORT)
                        .join("mesh.inp");
                    let model = crate::solid_analysis::SolidModel::new(
                        case,
                        crate::solid_mesh::SolidMesh::read(&path, token)?,
                    );
                    for (key, result) in &evidence.outputs {
                        let name = format!("outputs/{key}/value");
                        let nodes = crate::local_refinement::output_nodes(
                            &model,
                            &name,
                            data,
                            result.value,
                        )?;
                        sample.add(&name, data, &nodes, result.value)?;
                    }
                }
                local = Some(sample);
            }
            let decision = study.observe_local(
                &run.result,
                size,
                cells,
                self.accuracy_geometry.as_ref(),
                local.as_ref(),
            )?;
            trial.trial_size_m = decision.next_size_m;
            decisions.push(decision);
            meshing = meshing.saturating_add(run.mesher_wall_ms);
            solving = solving.saturating_add(run.solver_wall_ms);
            stages.append(&mut run.stages);
            if let Some(candidate) = staging.as_ref() {
                store.accept_refinement(candidate)?;
            }
            if trial.trial_size_m.is_none() {
                break run;
            }
            last = Some(run);
        };
        if let Some(last) = decisions.last_mut() {
            last.next_size_m = None;
        }
        completed.accuracy = decisions;
        completed.stages = stages;
        completed.total_wall_ms = started.elapsed().as_millis() as u64;
        completed.mesher_wall_ms = meshing;
        completed.solver_wall_ms = solving;
        Ok(completed)
    }
}
