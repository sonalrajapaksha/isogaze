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

fn check(accuracy: Option<FlowAccuracyInputs>) -> CheckOutcome {
    let mut inputs = support::cfd();
    inputs.accuracy = accuracy;
    cfd_accuracy_range(&VerificationInputs::SimpleFoamLaminarDuct(inputs))
}

#[test]
fn a_case_inside_the_shown_range_passes_with_the_largest_shown_error() {
    let outcome = check(Some(SWEPT_PIPE));
    assert_eq!(outcome.verdict, Verdict::Pass, "{}", outcome.reason);
    assert!(
        outcome
            .evidence
            .iter()
            .any(|evidence| evidence.quantity == "largest_shown_error" && evidence.value.is_some())
    );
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
                element: FlowElement::MedianDual,
                ..SWEPT_PIPE
            },
            "median dual",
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
