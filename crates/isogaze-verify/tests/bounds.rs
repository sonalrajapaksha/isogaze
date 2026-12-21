mod support;

use isogaze_verify::{
    CfdBounds, FeaBounds, FieldAssociation, FieldQuantity, ResultField, Verdict,
    VerificationInputs, cfd_bounds, fea_bounds,
};

#[test]
fn cfd_flags_nonpositive_absolute_pressure() {
    let mut data = support::cfd();
    data.fields.push(ResultField {
        quantity: FieldQuantity::AbsolutePressure,
        association: FieldAssociation::Cell,
        unit: "Pa".into(),
        components: 1,
        values: vec![Some(101_325.0), Some(101_300.0)],
    });
    let limits = CfdBounds {
        absolute_pressure_max_pa: Some(200_000.0),
        temperature_max_k: None,
    };
    assert_eq!(
        cfd_bounds(
            &VerificationInputs::SimpleFoamLaminarDuct(data.clone()),
            &limits
        )
        .verdict,
        Verdict::Pass
    );
    data.fields[0].values[0] = Some(-5.0);
    assert_eq!(
        cfd_bounds(&VerificationInputs::SimpleFoamLaminarDuct(data), &limits).verdict,
        Verdict::Fail
    );
}

#[test]
fn fea_flags_large_displacement_and_invalid_stress() {
    let mut data = support::fea();
    data.fields = vec![
        ResultField {
            quantity: FieldQuantity::Displacement,
            association: FieldAssociation::Point,
            unit: "m".into(),
            components: 3,
            values: vec![Some(0.0), Some(0.001), Some(0.0)],
        },
        ResultField {
            quantity: FieldQuantity::Stress,
            association: FieldAssociation::Cell,
            unit: "Pa".into(),
            components: 6,
            values: vec![Some(10.0); 6],
        },
    ];
    let limits = FeaBounds {
        maximum_displacement_ratio: 0.01,
    };
    assert_eq!(
        fea_bounds(
            &VerificationInputs::CalculixLinearCantilever(data.clone()),
            &limits
        )
        .verdict,
        Verdict::Pass
    );
    data.fields[0].values[1] = Some(0.1);
    assert_eq!(
        fea_bounds(
            &VerificationInputs::CalculixLinearCantilever(data.clone()),
            &limits
        )
        .verdict,
        Verdict::Fail
    );
    data.fields[0].values[1] = Some(0.001);
    data.fields[1].values[0] = None;
    assert_eq!(
        fea_bounds(&VerificationInputs::CalculixLinearCantilever(data), &limits).verdict,
        Verdict::Fail
    );
}
