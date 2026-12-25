mod diagnosis;
mod repair;

pub use diagnosis::{ChangingContact, Diagnosis, FoldingElement, RemainingForce, StopCause};
use diagnosis::{StoppedFiles, diagnose};
pub use repair::Repair;

use crate::{
    RefinedPlace, SolveError, SolveLimits,
    checkpoint_calculix::{DECK, FIELDS, STATUS},
    docker::{ContainerRun, Staging},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fs;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RepairRecord {
    pub repair: Repair,
    pub reason: String,
    pub stopped: Diagnosis,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoppedSolve {
    pub diagnosis: Diagnosis,
    pub tried: Vec<RepairRecord>,
}

impl std::fmt::Display for StoppedSolve {
    fn fmt(&self, text: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(text, "{}", self.diagnosis)?;
        if !self.tried.is_empty() {
            let names: Vec<_> = self.tried.iter().map(|tried| tried.repair.name()).collect();
            write!(text, " Tried without success: {}.", names.join(", then "))?;
        }
        write!(text, " {}", self.next_step())
    }
}

impl StoppedSolve {
    fn next_step(&self) -> String {
        match self.diagnosis.cause {
            StopCause::RunsAway => {
                return "Next: add the support, contact or friction that holds this part.".into();
            }
            StopCause::OutOfTime => {
                return "Next: raise the wall time limit, or use larger elements away from the places that matter.".into();
            }
            StopCause::SwingsUntilOutOfTime => {
                return "More time alone will not help. Next: set a smaller first increment in the step, and check the contact and the load at that place.".into();
            }
            StopCause::NoEquilibrium | StopCause::TooManyIncrements => {}
        }
        let other = "a start with inertia can carry the model over an unstable place. That changes the physics of the step, so it needs the approval of an engineer.";
        let is_refined = self
            .tried
            .iter()
            .any(|tried| tried.repair == Repair::BetterMesh);
        match self.diagnosis.finer_place().filter(|_| !is_refined) {
            Some(finer) => {
                let [x, y, z] = finer.at_m;
                format!(
                    "Next: use elements of {:.2e} m around ({x:.4}, {y:.4}, {z:.4}) m, with refined_places in the mesh request. If that fails too, {other}",
                    finer.size_m
                )
            }
            None => format!("Next: {other}"),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct BetterMesh {
    pub(crate) place: RefinedPlace,
    pub(crate) records: Vec<RepairRecord>,
}

impl StoppedSolve {
    pub(crate) fn better_mesh(&self) -> Option<BetterMesh> {
        let mut records = self.tried.clone();
        records.push(RepairRecord {
            repair: Repair::BetterMesh,
            reason: Repair::BetterMesh.reason().into(),
            stopped: self.diagnosis.clone(),
        });
        Some(BetterMesh {
            place: self.diagnosis.finer_place()?,
            records,
        })
    }

    pub(crate) fn after(mut self, better: BetterMesh) -> Self {
        self.tried.splice(0..0, better.records);
        self
    }
}

pub(crate) fn explain_time_limit(
    error: SolveError,
    log: &str,
    staging: &Staging,
    contact_name: impl Fn(usize) -> Option<String>,
) -> SolveError {
    if !matches!(error, SolveError::WallTimeExceeded { .. }) {
        return error;
    }
    let read = |name: &str| fs::read_to_string(staging.work().join(name)).unwrap_or_default();
    let files = StoppedFiles {
        deck: &fs::read_to_string(staging.input().join(DECK)).unwrap_or_default(),
        log,
        status: &read(STATUS),
        fields: &read(FIELDS),
        is_out_of_time: true,
    };
    match diagnose(&files, contact_name) {
        Some(diagnosis) => SolveError::Stopped(Box::new(StoppedSolve {
            diagnosis,
            tried: Vec::new(),
        })),
        None => error,
    }
}

pub(crate) fn repair(
    mut run: ContainerRun,
    staging: &Staging,
    limits: SolveLimits,
    contact_name: impl Fn(usize) -> Option<String>,
    mut attempt: impl FnMut() -> Result<ContainerRun, SolveError>,
) -> Result<(ContainerRun, Vec<RepairRecord>), SolveError> {
    let path = staging.input().join(DECK);
    let mut deck = fs::read_to_string(&path)?;
    let mut tried = Vec::new();
    let mut left = Repair::AUTOMATIC.into_iter();
    loop {
        if run.exit_code == 0 {
            return Ok((run, tried));
        }
        let read = |name: &str| fs::read_to_string(staging.work().join(name)).unwrap_or_default();
        let files = StoppedFiles {
            deck: &deck,
            log: &run.log,
            status: &read(STATUS),
            fields: &read(FIELDS),
            is_out_of_time: false,
        };
        let Some(diagnosis) = diagnose(&files, &contact_name) else {
            return Err(run.failure(limits));
        };
        let next = left.find_map(|repair| Some((repair, repair.apply(&deck)?)));
        let (repair, repaired) = match next {
            Some(next) if diagnosis.cause != StopCause::RunsAway => next,
            _ => {
                return Err(SolveError::Stopped(Box::new(StoppedSolve {
                    diagnosis,
                    tried,
                })));
            }
        };
        deck = repaired;
        fs::write(&path, &deck)?;
        tried.push(RepairRecord {
            repair,
            reason: repair.reason().into(),
            stopped: diagnosis,
        });
        run = match attempt() {
            Ok(run) => run,
            Err(SolveError::WallTimeExceeded { .. }) => {
                let diagnosis = tried[0].stopped.clone();
                return Err(SolveError::Stopped(Box::new(StoppedSolve {
                    diagnosis,
                    tried,
                })));
            }
            Err(error) => return Err(error),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stop() -> StoppedSolve {
        StoppedSolve {
            diagnosis: Diagnosis {
                cause: StopCause::NoEquilibrium,
                solver_step: 1,
                load_reached: 0.4,
                remaining_force: Some(RemainingForce {
                    force_n: 12.,
                    axis: 'z',
                    at_m: [0.1, 0.2, 0.3],
                    node: 7,
                    element_size_m: Some(4e-3),
                }),
                changing_contact: None,
                folding_element: None,
            },
            tried: Vec::new(),
        }
    }

    #[test]
    fn a_better_mesh_halves_the_elements_and_is_not_advised_twice() {
        let better = stop().better_mesh().unwrap();
        assert_eq!(better.place.at_m, [0.1, 0.2, 0.3]);
        assert_eq!((better.place.reach_m, better.place.size_m), (8e-3, 2e-3));
        assert!(stop().to_string().contains("refined_places"));
        let later = stop().after(better);
        assert_eq!(later.tried[0].repair, Repair::BetterMesh);
        let message = later.to_string();
        assert!(!message.contains("refined_places"), "{message}");
        assert!(message.contains("a better mesh at that place"), "{message}");
    }
}
