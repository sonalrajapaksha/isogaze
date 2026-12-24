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
    pub comparison: Option<crate::MeshComparison>,
    pub reached: bool,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct StaticStudy {
    goal: AccuracyGoal,
    previous: Option<(crate::MeshSampling, f64)>,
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
        self.observe_local(result, size_m, cells, document, None)
    }

    pub(crate) fn observe_local(
        &mut self,
        result: &SolveResult,
        size_m: f64,
        cells: u64,
        document: Option<&GeometryDocument>,
        local: Option<&crate::MeshSampling>,
    ) -> Result<AccuracyDecision, SolveError> {
        let data = &result.solution.dataset;
        if result.verification_report.verdict == isogaze_verify::Verdict::Fail {
            return Err(SolveError::InvalidCase(
                "A failed solve cannot establish accuracy".into(),
            ));
        }
        if let Evidence::Cantilever {
            tip_displacement_m, ..
        } = &result.solution.evidence
        {
            let sample = match local {
                Some(measured) => measured.clone(),
                None => crate::MeshSampling::displacement_of_one_material(
                    data,
                    tip_displacement_m.abs(),
                )?,
            };
            return self.compare(sample, size_m, cells, None);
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
        let mut sample = match local {
            Some(local) => local.clone(),
            None => crate::MeshSampling::displacement_of_one_material(
                data,
                step.maximum_displacement_m,
            )?,
        };
        if local.is_none()
            && let Some(peak) = &step.stress_peak
        {
            let node = data
                .points
                .iter()
                .position(|&point| point == peak.point_m)
                .ok_or_else(|| SolveError::InvalidMesh("No node at the stress peak".into()))?;
            sample.add("stress", data, &[node].into(), peak.von_mises_pa)?;
        }
        self.compare(sample, size_m, cells, corner)
    }

    fn compare(
        &mut self,
        sample: crate::MeshSampling,
        size_m: f64,
        cells: u64,
        corner: Option<crate::EdgeId>,
    ) -> Result<AccuracyDecision, SolveError> {
        let value = sample.values["displacement"];
        if self.stopped
            || !value.is_finite()
            || value < 0.
            || !size_m.is_finite()
            || size_m <= 0.
            || cells == 0
            || self
                .previous
                .as_ref()
                .is_some_and(|(_, last)| size_m >= *last)
        {
            return Err(SolveError::InvalidMesh("A refinement study needs an active run, finite displacement and successively smaller positive mesh sizes".into()));
        }
        self.solves += 1;
        let comparison = self
            .previous
            .as_ref()
            .map(|(old, _)| sample.compare(old))
            .transpose()
            .map_err(SolveError::InvalidMesh)?;
        let relative_error = comparison.as_ref().map(|pair| pair.change["displacement"]);
        let assessment = comparison
            .as_ref()
            .map(|pair| pair.check(self.goal.relative_target));
        self.previous = Some((sample, size_m));
        self.stopped = true;
        let mut decision = AccuracyDecision {
            next_size_m: None,
            comparison,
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
        } else if let Some(Ok(reason)) = &assessment {
            decision.reached = true;
            decision.reason = reason.clone();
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
        if let Some(Err(reason)) = assessment {
            decision.reason.push_str(&format!(". {reason}"));
        }
        Ok(decision)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn measured(value: f64, h: f64) -> crate::MeshSampling {
        crate::MeshSampling {
            sites: [(
                "displacement".into(),
                crate::local_refinement::Probe {
                    at_mm: [0.; 3],
                    size_mm: h,
                    incident_cells: 2,
                },
            )]
            .into(),
            values: [("displacement".into(), value)].into(),
        }
    }
    #[test]
    fn nearly_identical_local_sizes_refuse_even_when_requested_spacing_halves() {
        let mut study = StaticStudy::new(0.05, 800, 2).unwrap();
        study.compare(measured(1., 1.02), 0.1, 10, None).unwrap();
        let last = study.compare(measured(1., 1.), 0.05, 80, None).unwrap();
        assert!(!last.reached);
        assert!(last.reason.contains("1.0200"));
    }
    #[test]
    fn stops_by_accuracy_cost_or_corner() {
        let mut study = StaticStudy::new(0.01, 800, 3).unwrap();
        assert_eq!(
            study
                .compare(measured(0.97, 0.1), 0.1, 10, None)
                .unwrap()
                .next_size_m,
            Some(0.1 * 0.75)
        );
        let mut limited = study.clone();
        assert!(
            limited
                .compare(measured(1., 0.05), 0.05, 340, None)
                .unwrap()
                .next_size_m
                .is_none()
        );
        let mut corner = study.clone();
        assert!(
            corner
                .compare(
                    measured(1., 0.05),
                    0.05,
                    80,
                    Some(crate::EdgeId("inside".into()))
                )
                .unwrap()
                .reason
                .contains("inside")
        );
        assert!(
            study
                .compare(measured(1., 0.05), 0.05, 80, None)
                .unwrap()
                .next_size_m
                .is_some()
        );
        assert!(
            study
                .compare(measured(1.001, 0.025), 0.025, 640, None)
                .unwrap()
                .reached
        );
    }
}
