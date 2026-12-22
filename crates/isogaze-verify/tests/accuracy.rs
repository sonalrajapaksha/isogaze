mod support;

use isogaze_verify::{
    BeamAccuracyInputs, CheckOutcome, FlowAccuracyInputs, FlowElement, FlowPattern, ReferenceBeam,
    ReferenceComparison, Verdict, VerificationInputs, cfd_accuracy_range, fea_accuracy_range,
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

fn value(outcome: &CheckOutcome, quantity: &str) -> Option<f64> {
    outcome
        .evidence
        .iter()
        .find(|evidence| evidence.quantity == quantity)
        .and_then(|evidence| evidence.value)
}

fn largest_shown_error(outcome: &CheckOutcome) -> Option<f64> {
    value(outcome, "largest_shown_error")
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
        (SWEPT_PIPE, 0.0038),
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
                pattern: FlowPattern::DevelopedOtherSection,
                ..SWEPT_PIPE
            },
            "not round",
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

fn beam_check(shape: [f64; 4], elements: f64) -> CheckOutcome {
    let [length_m, width_m, height_m, poisson_ratio] = shape;
    let mut inputs = support::fea();
    inputs.accuracy = Some(BeamAccuracyInputs {
        beam: ReferenceBeam {
            length_m,
            width_m,
            height_m,
            poisson_ratio,
        },
        thinnest_side_to_longest_edge: elements,
    });
    fea_accuracy_range(&VerificationInputs::CalculixLinearCantilever(inputs))
}

#[test]
fn every_held_out_beam_is_inside_the_shown_range() {
    for (shape, elements) in [
        ([0.25, 0.05, 0.05, 0.3], 1.167),
        ([0.6, 0.03, 0.06, 0.25], 1.046),
        ([0.4, 0.08, 0.02, 0.45], 1.),
        ([0.8, 0.02, 0.02, 0.1], 1.065),
    ] {
        let outcome = beam_check(shape, elements);
        assert_eq!(outcome.verdict, Verdict::Pass, "{}", outcome.reason);
        assert_eq!(
            value(&outcome, "largest_shown_tip_deflection_error"),
            Some(0.004)
        );
        assert!(outcome.reason.contains("tip deflection"));
    }
}

#[test]
fn the_root_stress_is_reported_as_not_covered_whatever_the_verdict() {
    let mut with_reference = support::fea();
    with_reference.reference = Some(ReferenceComparison {
        measured: 1.,
        expected: 1.,
    });
    let judged = fea_accuracy_range(&VerificationInputs::CalculixLinearCantilever(
        with_reference,
    ));
    for outcome in [
        beam_check([1., 0.05, 0.05, 0.3], 1.1),
        beam_check([1., 0.05, 0.05, 0.3], 0.5),
        judged,
    ] {
        assert!(outcome.reason.contains("root stress is not covered"));
        assert_eq!(
            value(&outcome, "root_stress_with_unknown_accuracy"),
            Some(6e6)
        );
    }
}

#[test]
fn every_departure_from_the_held_out_beams_warns_and_names_itself() {
    for (shape, elements, reason) in [
        ([0.2, 0.05, 0.05, 0.3], 1.1, "length"),
        ([0.2, 0.08, 0.02, 0.3], 1.1, "widest side"),
        ([1., 0.02, 0.1, 0.3], 1.1, "width"),
        ([1., 0.05, 0.05, 0.], 1.1, "Poisson"),
        ([1., 0.05, 0.05, 0.3], 0.86, "longest element edge"),
        ([f64::NAN, 0.05, 0.05, 0.3], 1.1, "length"),
        ([1., 0.05, 0.05, 0.3], f64::NAN, "longest element edge"),
    ] {
        let outcome = beam_check(shape, elements);
        assert_eq!(outcome.verdict, Verdict::Warn, "{shape:?}");
        assert!(outcome.reason.contains(reason), "{}", outcome.reason);
    }
}

#[test]
fn a_beam_that_is_not_described_warns_and_one_with_a_reference_is_left_to_it() {
    let mut inputs = support::fea();
    let check = |inputs| fea_accuracy_range(&VerificationInputs::CalculixLinearCantilever(inputs));
    assert_eq!(check(inputs.clone()).verdict, Verdict::Warn);
    inputs.reference = Some(ReferenceComparison {
        measured: 1.,
        expected: 1.,
    });
    assert_eq!(check(inputs).verdict, Verdict::NotApplicable);
}
