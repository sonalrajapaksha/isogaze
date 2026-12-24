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
            let decision =
                study.observe(&run.result, size, cells, self.accuracy_geometry.as_ref())?;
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
