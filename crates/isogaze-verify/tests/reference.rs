mod support;

use std::f64::consts::PI;

use isogaze_verify::{
    ReferenceComparison, ReferenceSection, ReferenceTolerance, Verdict, VerificationInputs,
    cfd_reference_comparison, fea_reference_comparison,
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
