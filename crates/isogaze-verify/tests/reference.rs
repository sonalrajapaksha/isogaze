mod support;

use std::f64::consts::PI;

use isogaze_verify::{
    CheckOutcome, ReferenceBeam, ReferenceComparison, ReferenceSection, ReferenceTolerance,
    Verdict, VerificationInputs, cfd_reference_comparison, fea_reference_comparison,
};

const TOLERANCE: ReferenceTolerance = ReferenceTolerance {
    absolute: 1e-12,
    relative: 0.01,
};

#[test]
fn cfd_compares_hagen_poiseuille_flow() {
    let mut data = support::cfd();
    assert_eq!(
        cfd_reference_comparison(
            &VerificationInputs::SimpleFoamLaminarDuct(data.clone()),
            &TOLERANCE
        )
        .verdict,
        Verdict::NotApplicable
    );
    data.reference = Some(ReferenceComparison {
        measured: 0.393,
        expected: PI / 8.0,
    });
    assert_eq!(
        cfd_reference_comparison(
            &VerificationInputs::SimpleFoamLaminarDuct(data.clone()),
            &TOLERANCE
        )
        .verdict,
        Verdict::Pass
    );
    data.reference.as_mut().unwrap().measured = 0.48;
    assert_eq!(
        cfd_reference_comparison(&VerificationInputs::SimpleFoamLaminarDuct(data), &TOLERANCE)
            .verdict,
        Verdict::Fail
    );
}

#[test]
fn cfd_reference_records_the_declared_and_meshed_areas() {
    let mut data = support::cfd();
    data.reference = Some(ReferenceComparison {
        measured: 1.,
        expected: 1.,
    });
    data.reference_section = Some(ReferenceSection {
        declared_area_m2: 1.,
        inlet_area_m2: 0.99,
        outlet_area_m2: 0.98,
        allowed_inlet_difference_m2: 0.01,
        allowed_outlet_difference_m2: 0.02,
    });
    let outcome =
        cfd_reference_comparison(&VerificationInputs::SimpleFoamLaminarDuct(data), &TOLERANCE);
    let recorded = |quantity: &str| {
        outcome
            .evidence
            .iter()
            .find(|evidence| evidence.quantity == quantity)
            .and_then(|evidence| evidence.value)
    };
    assert_eq!(recorded("declared_section_area"), Some(1.));
    assert_eq!(recorded("meshed_inlet_area"), Some(0.99));
    assert_eq!(recorded("meshed_outlet_area"), Some(0.98));
}

#[test]
fn fea_compares_signed_euler_bernoulli_tip_deflection() {
    let mut data = support::fea();
    data.reference = Some(ReferenceComparison {
        measured: -0.334,
        expected: -1.0 / 3.0,
    });
    assert_eq!(
        fea_reference_comparison(
            &VerificationInputs::CalculixLinearCantilever(data.clone()),
            &TOLERANCE
        )
        .verdict,
        Verdict::Pass
    );
    data.reference.as_mut().unwrap().measured = 0.334;
    assert_eq!(
        fea_reference_comparison(
            &VerificationInputs::CalculixLinearCantilever(data),
            &TOLERANCE
        )
        .verdict,
        Verdict::Fail
    );
}

fn beam(
    [length_m, width_m, height_m, poisson_ratio]: [f64; 4],
    measured: f64,
    relative: f64,
) -> CheckOutcome {
    let mut data = support::fea();
    data.reference = Some(ReferenceComparison {
        measured,
        expected: 1.,
    });
    data.reference_beam = Some(ReferenceBeam {
        length_m,
        width_m,
        height_m,
        poisson_ratio,
    });
    let tolerance = ReferenceTolerance {
        absolute: 0.,
        relative,
    };
    fea_reference_comparison(
        &VerificationInputs::CalculixLinearCantilever(data),
        &tolerance,
    )
}

const REFERENCE: [f64; 4] = [1., 0.04, 0.04, 0.3];
const DEEP: [f64; 4] = [0.25, 0.05, 0.05, 0.3];
const UPRIGHT: [f64; 4] = [0.6, 0.03, 0.06, 0.25];
const FLAT: [f64; 4] = [0.4, 0.08, 0.02, 0.45];
const SLENDER: [f64; 4] = [0.8, 0.02, 0.02, 0.1];

#[test]
fn a_beam_that_simple_theory_describes_is_compared() {
    for shape in [REFERENCE, UPRIGHT, SLENDER] {
        assert_eq!(beam(shape, 1., 0.03).verdict, Verdict::Pass, "{shape:?}");
        assert_eq!(beam(shape, 1.04, 0.03).verdict, Verdict::Fail, "{shape:?}");
    }
}

#[test]
fn a_beam_beyond_simple_theory_is_not_judged_by_it() {
    let outcome = beam(FLAT, 0.9656, 0.03);
    assert_eq!(outcome.verdict, Verdict::Warn);
    assert!(
        outcome.reason.contains("-3.91% to +0.22%") && outcome.reason.contains("3.00%"),
        "{}",
        outcome.reason
    );
    assert_eq!(beam(DEEP, 1.013, 0.03).verdict, Verdict::Warn);
    assert_eq!(beam(DEEP, 1.013, 0.05).verdict, Verdict::Pass);
    assert_eq!(beam(REFERENCE, 1., 0.001).verdict, Verdict::Warn);
}

#[test]
fn the_estimated_gap_contains_every_three_dimensional_solution() {
    for (shape, three_dimensional) in [
        (REFERENCE, -0.00148337),
        (DEEP, 0.01746),
        (UPRIGHT, 0.00452),
        (FLAT, -0.03136),
        (SLENDER, 0.00023),
    ] {
        let outcome = beam(shape, 1., 1e-6);
        let value = |quantity: &str| {
            let evidence = outcome.evidence.iter().find(|e| e.quantity == quantity);
            evidence.and_then(|e| e.value).unwrap()
        };
        let gap = value("lowest_theory_gap")..=value("highest_theory_gap");
        assert!(gap.contains(&three_dimensional), "{shape:?} {gap:?}");
    }
}

#[test]
fn a_beam_outside_the_tested_shapes_is_not_judged_by_simple_theory() {
    for shape in [
        [2., 0.18, 0.02, 0.3],
        [1., 0.04, 0.04, 0.05],
        [1., 0.04, 0.04, 0.49],
        [0.1, 0.04, 0.04, 0.3],
    ] {
        let outcome = beam(shape, 1., 0.5);
        assert_eq!(outcome.verdict, Verdict::Warn, "{shape:?}");
        assert!(outcome.reason.contains("has not been shown"));
    }
}

#[test]
fn an_invalid_value_fails_even_where_simple_theory_does_not_apply() {
    assert_eq!(beam(FLAT, f64::NAN, 0.03).verdict, Verdict::Fail);
    assert_eq!(beam(FLAT, 1., -0.03).verdict, Verdict::Fail);
}
