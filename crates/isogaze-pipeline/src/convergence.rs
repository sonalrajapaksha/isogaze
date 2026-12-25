mod diagnosis;
mod repair;

pub use diagnosis::{ChangingContact, Diagnosis, FoldingElement, RemainingForce, StopCause};
use diagnosis::{StoppedFiles, diagnose};
pub use repair::Repair;

use crate::{
    SolveError, SolveLimits,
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
        write!(text, " {}", self.diagnosis.next_step())
    }
}

impl Diagnosis {
    fn next_step(&self) -> String {
        if self.cause == StopCause::RunsAway {
            return "Next: add the support, contact or friction that holds this part.".into();
        }
        let place = self
            .folding_element
            .as_ref()
            .map(|element| element.at_m)
            .or(self.remaining_force.as_ref().map(|force| force.at_m));
        let mesh = place.map_or(String::new(), |[x, y, z]| {
            format!(
                "Next: use elements of half the size around ({x:.4}, {y:.4}, {z:.4}) m, with refined_places in the mesh request. If that fails too, "
            )
        });
        let other = "a start with inertia can carry the model over an unstable place. That changes the physics of the step, so it needs the approval of an engineer.";
        if mesh.is_empty() {
            format!("Next: {other}")
        } else {
            format!("{mesh}{other}")
        }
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
