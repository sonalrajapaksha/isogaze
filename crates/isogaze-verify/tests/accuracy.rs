mod support;

use isogaze_verify::{
    CheckOutcome, FlowAccuracyInputs, FlowElement, FlowPattern, ReferenceComparison, Verdict,
    VerificationInputs, cfd_accuracy_range,
};

const SWEPT_PIPE: FlowAccuracyInputs = FlowAccuracyInputs {
    pattern: FlowPattern::DevelopedStraightPipe,
    element: FlowElement::SweptPrisms,
    reynolds_number: 1498.,
    cells_across_section: 27.7,
};

const UNSWEPT_PIPE: FlowAccuracyInputs = FlowAccuracyInputs {
    pattern: FlowPattern::DevelopedStraightPipe,
    element: FlowElement::MedianDual,
    reynolds_number: 500.,
    cells_across_section: 15.45,
};

fn largest_shown_error(outcome: &CheckOutcome) -> Option<f64> {
    outcome
        .evidence
        .iter()
        .find(|evidence| evidence.quantity == "largest_shown_error")
        .and_then(|evidence| evidence.value)
}

fn check(accuracy: Option<FlowAccuracyInputs>) -> CheckOutcome {
    let mut inputs = support::cfd();
    inputs.accuracy = accuracy;
    cfd_accuracy_range(&VerificationInputs::SimpleFoamLaminarDuct(inputs))
}

#[test]
fn a_case_inside_the_shown_range_passes_with_the_largest_shown_error() {
    let fine_at_high_speed = FlowAccuracyInputs {
        reynolds_number: 1498.,
        cells_across_section: 16.03,
        ..UNSWEPT_PIPE
    };
    for (inputs, error) in [
        (SWEPT_PIPE, 0.004),
        (UNSWEPT_PIPE, 0.0192),
        (fine_at_high_speed, 0.0251),
    ] {
        let outcome = check(Some(inputs));
        assert_eq!(outcome.verdict, Verdict::Pass, "{}", outcome.reason);
        assert_eq!(largest_shown_error(&outcome), Some(error));
    }
}

#[test]
fn every_departure_from_the_shown_range_warns_and_names_itself() {
    for (inputs, reason) in [
        (
            FlowAccuracyInputs {
                element: FlowElement::Tetrahedra,
                ..SWEPT_PIPE
            },
            "has not been shown",
        ),
        (
            FlowAccuracyInputs {
                cells_across_section: 15.3,
                ..UNSWEPT_PIPE
            },
            "at least 15.4 cells across",
        ),
        (
            FlowAccuracyInputs {
                reynolds_number: 10.,
                ..UNSWEPT_PIPE
            },
            "median dual",
        ),
        (
            FlowAccuracyInputs {
                reynolds_number: 1498.,
                ..UNSWEPT_PIPE
            },
            "at least 16 cells across",
        ),
        (
            FlowAccuracyInputs {
                pattern: FlowPattern::VaryingSection,
                ..UNSWEPT_PIPE
            },
            "not a straight pipe",
        ),
        (
            FlowAccuracyInputs {
                reynolds_number: 1900.,
                ..SWEPT_PIPE
            },
            "Reynolds number",
        ),
        (
            FlowAccuracyInputs {
                reynolds_number: f64::NAN,
                ..SWEPT_PIPE
            },
            "Reynolds number",
        ),
        (
            FlowAccuracyInputs {
                cells_across_section: 14.,
                ..SWEPT_PIPE
            },
            "cells across",
        ),
        (
            FlowAccuracyInputs {
                element: FlowElement::Other,
                ..SWEPT_PIPE
            },
            "other cell shapes",
        ),
        (
            FlowAccuracyInputs {
                pattern: FlowPattern::UniformInlet,
                ..SWEPT_PIPE
            },
            "uniform inlet",
        ),
        (
            FlowAccuracyInputs {
                pattern: FlowPattern::VaryingSection,
                ..SWEPT_PIPE
            },
            "not a straight pipe",
        ),
    ] {
        let outcome = check(Some(inputs));
        assert_eq!(outcome.verdict, Verdict::Warn, "{inputs:?}");
        assert!(outcome.reason.contains(reason), "{}", outcome.reason);
    }
}

#[test]
fn a_case_that_records_no_mesh_facts_warns() {
    assert_eq!(check(None).verdict, Verdict::Warn);
}

#[test]
fn a_case_with_a_reference_is_left_to_the_reference_comparison() {
    let mut inputs = support::cfd();
    inputs.reference = Some(ReferenceComparison {
        measured: 1.3,
        expected: 1.,
    });
    let outcome = cfd_accuracy_range(&VerificationInputs::SimpleFoamLaminarDuct(inputs));
    assert_eq!(outcome.verdict, Verdict::NotApplicable);
}

#[test]
fn a_beam_result_is_outside_this_check() {
    let inputs = VerificationInputs::CalculixLinearCantilever(support::fea());
    assert_eq!(cfd_accuracy_range(&inputs).verdict, Verdict::NotApplicable);
}
