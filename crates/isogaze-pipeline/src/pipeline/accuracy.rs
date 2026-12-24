use super::*;
use crate::{MeshResult, StaticStudy};

impl Pipeline {
    pub fn run(
        &self,
        docker: impl Fn() -> Result<Docker, SolveError>,
        store: &StageStore,
        accepted: impl FnOnce(&str, &[MeshFailure]) -> Result<Option<MeshQualityOverride>, SolveError>,
        token: &CancellationToken,
        mut report: impl FnMut(PipelineProgress) + Send,
    ) -> Result<PipelineRun, SolveError> {
        let Some(goal) = self.accuracy else {
            return self.run_once(docker, store, accepted, token, report);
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
        let mut decisions = Vec::new();
        let mut first = Some(accepted);
        let mut meshing = 0u64;
        let mut solving = 0u64;
        let mut stages = Vec::new();
        let mut digest = None;
        loop {
            trial.limits.wall_time = self
                .limits
                .wall_time
                .checked_sub(started.elapsed())
                .filter(|left| left.as_secs() > 0)
                .ok_or_else(|| {
                    SolveError::InvalidCase(
                        "The accuracy study exhausted the project time allowance".into(),
                    )
                })?;
            let mut run = trial.run_once(
                &docker,
                store,
                |hash, failures| match first.take() {
                    Some(check) => check(hash, failures),
                    None => Ok(None),
                },
                token,
                &mut report,
            )?;
            let mesh = MeshResult::read(&store.directory(StageName::Mesh).join("mesh.json"))?;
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
                let crate::prepared::Setup::Solid(solid) = trial.prepare(store, token)?.setup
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
                    let path = store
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
            if trial.trial_size_m.is_none() {
                run.accuracy = decisions;
                run.stages = stages;
                run.total_wall_ms = started.elapsed().as_millis() as u64;
                run.mesher_wall_ms = meshing;
                run.solver_wall_ms = solving;
                return Ok(run);
            }
        }
    }
}
