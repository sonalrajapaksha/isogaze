use serde::{Deserialize, Serialize};

use crate::{
    CheckDefinition, CheckOutcome, ResultKind, Verdict, VerificationInputs, measurement,
    unsupported_result,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FlowPattern {
    DevelopedStraightPipe,
    UniformInlet,
    VaryingSection,
}

impl FlowPattern {
    const fn describe(self) -> &'static str {
        match self {
            Self::DevelopedStraightPipe => "developed flow in a straight pipe",
            Self::UniformInlet => "the pressure drop behind a uniform inlet",
            Self::VaryingSection => "a duct that is not a straight pipe",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FlowElement {
    SweptPrisms,
    Tetrahedra,
    MedianDual,
    Other,
}

impl FlowElement {
    const fn describe(self) -> &'static str {
        match self {
            Self::SweptPrisms => "prisms swept along the flow",
            Self::Tetrahedra => "tetrahedra",
            Self::MedianDual => "the median dual of tetrahedra",
            Self::Other => "other cell shapes",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FlowAccuracyInputs {
    pub pattern: FlowPattern,
    pub element: FlowElement,
    pub reynolds_number: f64,
    pub cells_across_section: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ShownFlowAccuracy {
    pub pattern: FlowPattern,
    pub element: FlowElement,
    pub minimum_reynolds_number: f64,
    pub maximum_reynolds_number: f64,
    pub minimum_cells_across_section: f64,
    pub largest_shown_error: f64,
}

pub const SHOWN_FLOW_ACCURACY: &[ShownFlowAccuracy] = &[
    ShownFlowAccuracy {
        pattern: FlowPattern::DevelopedStraightPipe,
        element: FlowElement::SweptPrisms,
        minimum_reynolds_number: 0.98,
        maximum_reynolds_number: 1500.,
        minimum_cells_across_section: 27.5,
        largest_shown_error: 0.004,
    },
    ShownFlowAccuracy {
        pattern: FlowPattern::DevelopedStraightPipe,
        element: FlowElement::MedianDual,
        minimum_reynolds_number: 59.9,
        maximum_reynolds_number: 1200.,
        minimum_cells_across_section: 15.4,
        largest_shown_error: 0.0192,
    },
    ShownFlowAccuracy {
        pattern: FlowPattern::DevelopedStraightPipe,
        element: FlowElement::MedianDual,
        minimum_reynolds_number: 19.9,
        maximum_reynolds_number: 1500.,
        minimum_cells_across_section: 16.,
        largest_shown_error: 0.0251,
    },
];

impl ShownFlowAccuracy {
    fn covers_reynolds_number(&self, value: f64) -> bool {
        (self.minimum_reynolds_number..=self.maximum_reynolds_number).contains(&value)
    }

    fn covers_cells(&self, value: f64) -> bool {
        value >= self.minimum_cells_across_section
    }
}

pub fn cfd_accuracy_definition() -> CheckDefinition<&'static [ShownFlowAccuracy]> {
    CheckDefinition {
        id: "cfd.accuracy-range",
        version: 1,
        applies_to: ResultKind::SimpleFoamLaminarDuct,
        method: "Without an analytic reference, look for a measured case with the same flow pattern and element kind whose Reynolds number range and section density cover this one.",
        thresholds: SHOWN_FLOW_ACCURACY,
    }
}

pub fn cfd_accuracy_range(inputs: &VerificationInputs) -> CheckOutcome {
    let VerificationInputs::SimpleFoamLaminarDuct(inputs) = inputs else {
        return unsupported_result();
    };
    if inputs.reference.is_some() {
        return CheckOutcome {
            verdict: Verdict::NotApplicable,
            reason: "The analytic reference comparison judges the accuracy of this result.".into(),
            evidence: Vec::new(),
        };
    }
    let Some(case) = inputs.accuracy else {
        return CheckOutcome {
            verdict: Verdict::Warn,
            reason: "The error of this result is unknown. It has no analytic reference and does not record its element kind, Reynolds number and section density.".into(),
            evidence: Vec::new(),
        };
    };
    let mut evidence = vec![
        measurement("reynolds_number", "1", case.reynolds_number),
        measurement("cells_across_section", "1", case.cells_across_section),
    ];
    match shown_accuracy(&case) {
        Ok(shown) => {
            evidence.push(measurement(
                "largest_shown_error",
                "1",
                shown.largest_shown_error,
            ));
            CheckOutcome {
                verdict: Verdict::Pass,
                reason: "Measured cases with this flow pattern, element kind, Reynolds number and section density agree with theory.".into(),
                evidence,
            }
        }
        Err(gap) => CheckOutcome {
            verdict: Verdict::Warn,
            reason: format!(
                "The error of this result is unknown. It has no analytic reference, and {gap}."
            ),
            evidence,
        },
    }
}

fn shown_accuracy(case: &FlowAccuracyInputs) -> Result<&'static ShownFlowAccuracy, String> {
    let setting = format!("{} on {}", case.pattern.describe(), case.element.describe());
    let similar = || {
        SHOWN_FLOW_ACCURACY
            .iter()
            .filter(|shown| shown.pattern == case.pattern && shown.element == case.element)
    };
    if similar().next().is_none() {
        return Err(format!("accuracy has not been shown for {setting}"));
    }
    let at_speed = || similar().filter(|shown| shown.covers_reynolds_number(case.reynolds_number));
    if at_speed().next().is_none() {
        let ranges: Vec<_> = similar()
            .map(|shown| {
                format!(
                    "{} to {}",
                    shown.minimum_reynolds_number, shown.maximum_reynolds_number
                )
            })
            .collect();
        return Err(format!(
            "accuracy for {setting} has been shown only for a Reynolds number of {}, while this case has {:.4}",
            ranges.join(" or "),
            case.reynolds_number
        ));
    }
    at_speed()
        .find(|shown| shown.covers_cells(case.cells_across_section))
        .ok_or_else(|| {
            let fewest = at_speed()
                .map(|shown| shown.minimum_cells_across_section)
                .fold(f64::INFINITY, f64::min);
            format!(
                "accuracy for {setting} at this Reynolds number has been shown only with at least {fewest} cells across the section, while this mesh has {:.1}",
                case.cells_across_section
            )
        })
}
