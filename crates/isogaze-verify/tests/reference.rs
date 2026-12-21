mod support;

use std::f64::consts::PI;

use isogaze_verify::{
    ReferenceComparison, ReferenceTolerance, Verdict, VerificationInputs, cfd_reference_comparison,
    fea_reference_comparison,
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
