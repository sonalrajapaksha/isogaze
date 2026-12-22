use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use crate::{
    CheckDefinition, CheckOutcome, FeaInputs, ReferenceBeam, ResultKind, Verdict,
    VerificationInputs, measurement, unsupported_result,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FlowPattern {
    DevelopedStraightPipe,
    DevelopedOtherSection,
    UniformInlet,
    VaryingSection,
}

impl FlowPattern {
    const fn describe(self) -> &'static str {
        match self {
            Self::DevelopedStraightPipe => "developed flow in a straight round pipe",
            Self::DevelopedOtherSection => "developed flow in a straight duct that is not round",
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
        largest_shown_error: 0.0038,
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

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BeamAccuracyInputs {
    pub beam: ReferenceBeam,
    pub thinnest_side_to_longest_edge: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ShownBeamAccuracy {
    pub length_to_height: RangeInclusive<f64>,
    pub width_to_height: RangeInclusive<f64>,
    pub minimum_length_to_widest_side: f64,
    pub poisson_ratio: RangeInclusive<f64>,
    pub minimum_thinnest_side_to_longest_edge: f64,
    pub largest_shown_error: f64,
}

pub const SHOWN_BEAM_ACCURACY: ShownBeamAccuracy = ShownBeamAccuracy {
    length_to_height: 4.99..=40.01,
    width_to_height: 0.499..=4.01,
    minimum_length_to_widest_side: 4.99,
    poisson_ratio: 0.1..=0.45,
    minimum_thinnest_side_to_longest_edge: 0.999,
    largest_shown_error: 0.004,
};

pub fn fea_accuracy_definition() -> CheckDefinition<ShownBeamAccuracy> {
    CheckDefinition {
        id: "fea.accuracy-range",
        version: 1,
        applies_to: ResultKind::CalculixLinearCantilever,
        method: "Without an analytic reference, look for clamped rectangular beams, whose tip deflection was measured against a three-dimensional solution, and whose shape, Poisson ratio and longest element edge cover this one. The root stress is not covered.",
        thresholds: SHOWN_BEAM_ACCURACY,
    }
}

const ROOT_STRESS_NOT_SHOWN: &str = "The root stress is not covered. Its accuracy has not been shown, and it can grow with refinement at a clamped edge.";

pub fn fea_accuracy_range(inputs: &VerificationInputs) -> CheckOutcome {
    let VerificationInputs::CalculixLinearCantilever(inputs) = inputs else {
        return unsupported_result();
    };
    let mut outcome = tip_deflection_accuracy(inputs);
    if let Some(stress) = inputs.root_stress_pa {
        outcome.reason = format!("{} {ROOT_STRESS_NOT_SHOWN}", outcome.reason);
        outcome.evidence.push(measurement(
            "root_stress_with_unknown_accuracy",
            "Pa",
            stress,
        ));
    }
    outcome
}

fn tip_deflection_accuracy(inputs: &FeaInputs) -> CheckOutcome {
    if inputs.reference.is_some() {
        return CheckOutcome {
            verdict: Verdict::NotApplicable,
            reason: "The analytic reference comparison judges the accuracy of the tip deflection."
                .into(),
            evidence: Vec::new(),
        };
    }
    let Some(case) = inputs.accuracy else {
        return CheckOutcome {
            verdict: Verdict::Warn,
            reason: "The error of the tip deflection is unknown. It has no analytic reference, and it is not shown to be a solid rectangular beam of one material, clamped at one end and loaded across the other.".into(),
            evidence: Vec::new(),
        };
    };
    let ReferenceBeam {
        length_m,
        width_m,
        height_m,
        poisson_ratio,
    } = case.beam;
    let shown = SHOWN_BEAM_ACCURACY;
    let length_to_height = length_m / height_m;
    let width_to_height = width_m / height_m;
    let length_to_widest_side = length_m / width_m.max(height_m);
    let elements = case.thinnest_side_to_longest_edge;
    let mut evidence = vec![
        measurement("length_to_height", "1", length_to_height),
        measurement("width_to_height", "1", width_to_height),
        measurement("poisson_ratio", "1", poisson_ratio),
        measurement("thinnest_side_to_longest_edge", "1", elements),
    ];
    let gap = if !shown.length_to_height.contains(&length_to_height)
        || length_to_widest_side.is_nan()
        || length_to_widest_side < shown.minimum_length_to_widest_side
    {
        Some(format!(
            "accuracy has been shown only for a length of 5 to 40 times the height and at least 5 times the widest side, while this beam has {length_to_height:.3} and {length_to_widest_side:.3}"
        ))
    } else if !shown.width_to_height.contains(&width_to_height) {
        Some(format!(
            "accuracy has been shown only for a width of 0.5 to 4 times the height, while this beam has {width_to_height:.3}"
        ))
    } else if !shown.poisson_ratio.contains(&poisson_ratio) {
        Some(format!(
            "accuracy has been shown only for a Poisson ratio from {} to {}, while this material has {poisson_ratio}",
            shown.poisson_ratio.start(),
            shown.poisson_ratio.end()
        ))
    } else if elements.is_nan() || elements < shown.minimum_thinnest_side_to_longest_edge {
        Some(format!(
            "accuracy has been shown only where the thinnest side is at least {} times the longest element edge, while in this mesh it is {elements:.3} times",
            shown.minimum_thinnest_side_to_longest_edge
        ))
    } else {
        None
    };
    if let Some(gap) = gap {
        return CheckOutcome {
            verdict: Verdict::Warn,
            reason: format!(
                "The error of the tip deflection is unknown. It has no analytic reference, and {gap}."
            ),
            evidence,
        };
    }
    evidence.push(measurement(
        "largest_shown_tip_deflection_error",
        "1",
        shown.largest_shown_error,
    ));
    CheckOutcome {
        verdict: Verdict::Pass,
        reason: "Measured beams with this kind of shape, Poisson ratio and element size agree with the three-dimensional solution in tip deflection.".into(),
        evidence,
    }
}
