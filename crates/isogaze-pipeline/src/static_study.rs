use crate::{AnalysisEvidence, Evidence, GeometryDocument, SolveError, SolveResult};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccuracyGoal {
    pub relative_target: f64,
    pub max_cells: u64,
    pub max_solves: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AccuracyDecision {
    pub next_size_m: Option<f64>,
    pub relative_error: Option<f64>,
    pub reached: bool,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct StaticStudy {
    goal: AccuracyGoal,
    previous: Option<(f64, f64)>,
    solves: u32,
    stopped: bool,
}

impl StaticStudy {
    pub fn new(relative_target: f64, max_cells: u64, max_solves: u32) -> Result<Self, SolveError> {
        if !relative_target.is_finite()
            || relative_target <= 0.
            || relative_target >= 1.
            || max_cells == 0
            || max_solves == 0
        {
            return Err(SolveError::InvalidCase("Set a fractional error goal between zero and one and positive solve and cell budgets".into()));
        }
        Ok(Self {
            goal: AccuracyGoal {
                relative_target,
                max_cells,
                max_solves,
            },
            previous: None,
            solves: 0,
            stopped: false,
        })
    }

    pub fn observe(
        &mut self,
        result: &SolveResult,
        size_m: f64,
        cells: u64,
        document: Option<&GeometryDocument>,
    ) -> Result<AccuracyDecision, SolveError> {
        if result.verification_report.verdict == isogaze_verify::Verdict::Fail {
            return Err(SolveError::InvalidCase(
                "A failed solve cannot establish accuracy".into(),
            ));
        }
        if let Evidence::Cantilever {
            tip_displacement_m, ..
        } = &result.solution.evidence
        {
            return self.compare(tip_displacement_m.abs(), size_m, cells, None);
        }
        let Evidence::General(evidence) = &result.solution.evidence else {
            return Err(SolveError::Unsupported(
                "Accuracy refinement requires a linear static solid".into(),
            ));
        };
        let AnalysisEvidence::Static(step) = &evidence.details else {
            return Err(SolveError::Unsupported(
                "Accuracy refinement requires a linear static solid".into(),
            ));
        };
        let corner = if let (Some(doc), Some(peak)) = (document, &step.stress_peak) {
            peak.singular_corner(
                doc,
                doc.bodies
                    .iter()
                    .map(|b| b.tolerance_m)
                    .fold(1e-9, f64::max),
            )
        } else {
            None
        };
        self.compare(step.maximum_displacement_m, size_m, cells, corner)
    }

    fn compare(
        &mut self,
        value: f64,
        size_m: f64,
        cells: u64,
        corner: Option<crate::EdgeId>,
    ) -> Result<AccuracyDecision, SolveError> {
        if self.stopped
            || !value.is_finite()
            || value < 0.
            || !size_m.is_finite()
            || size_m <= 0.
            || cells == 0
            || self.previous.is_some_and(|(_, last)| size_m >= last)
        {
            return Err(SolveError::InvalidMesh("A refinement study needs an active run, finite displacement and successively smaller positive mesh sizes".into()));
        }
        self.solves += 1;
        let relative_error = self.previous.and_then(|(previous, _)| {
            if value > 0. {
                Some((value - previous).abs() / value)
            } else {
                None
            }
        });
        self.previous = Some((value, size_m));
        self.stopped = true;
        let mut decision = AccuracyDecision {
            next_size_m: None,
            relative_error,
            reached: false,
            reason: String::new(),
        };
        if cells > self.goal.max_cells {
            decision.reason = format!(
                "The generated mesh has {cells} cells above the {} cell ceiling",
                self.goal.max_cells
            );
        } else if let Some(edge) = corner {
            decision.reason = format!(
                "Peak stress at re-entrant edge {edge} may be singular. Stop refinement and review displacement away from this edge before changing the shape."
            );
        } else if relative_error.is_some_and(|error| error <= self.goal.relative_target) {
            decision.reached = true;
            decision.reason =
                "The change in maximum displacement meets the requested accuracy".into();
        } else if self.solves >= self.goal.max_solves {
            decision.reason = format!("The {} solve allowance is exhausted", self.goal.max_solves);
        } else if cells.saturating_mul(64).div_ceil(27) > self.goal.max_cells {
            decision.reason = format!(
                "Reducing spacing by a quarter could require {} cells above the {} cell ceiling",
                cells.saturating_mul(64).div_ceil(27),
                self.goal.max_cells
            );
        } else {
            self.stopped = false;
            decision.next_size_m = Some(size_m * 0.75);
            decision.reason =
                "Reduce solid spacing by a quarter and compare maximum displacement again".into();
        }
        Ok(decision)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stops_by_accuracy_cost_or_corner() {
        let mut study = StaticStudy::new(0.01, 800, 3).unwrap();
        assert_eq!(
            study.compare(0.97, 0.1, 10, None).unwrap().next_size_m,
            Some(0.1 * 0.75)
        );
        let mut limited = study.clone();
        assert!(
            limited
                .compare(1., 0.05, 340, None)
                .unwrap()
                .next_size_m
                .is_none()
        );
        let mut corner = study.clone();
        assert!(
            corner
                .compare(1., 0.05, 80, Some(crate::EdgeId("inside".into())))
                .unwrap()
                .reason
                .contains("inside")
        );
        assert!(
            study
                .compare(1., 0.05, 80, None)
                .unwrap()
                .next_size_m
                .is_some()
        );
        assert!(study.compare(1.001, 0.025, 640, None).unwrap().reached);
    }
}
