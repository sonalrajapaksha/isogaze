mod support;

use isogaze_verify::{
    BalanceTolerance, NodalForce, PatchCondition, PatchFlux, Verdict, VerificationInputs,
    cfd_conservation, fea_conservation,
};

const TOLERANCE: BalanceTolerance = BalanceTolerance {
    absolute: 1e-10,
    relative: 1e-6,
};

#[test]
fn cfd_flags_unbalanced_mass_flow() {
    let mut data = support::cfd();
    data.patch_fluxes = [("inlet", -3.0), ("outlet", 3.0)]
        .into_iter()
        .map(|(name, mass_flow)| PatchFlux {
            patch: PatchCondition {
                name: name.into(),
                conditions: Default::default(),
            },
            outward_mass_flow_kg_s: Some(mass_flow),
        })
        .collect();
    assert_eq!(
        cfd_conservation(
            &VerificationInputs::SimpleFoamLaminarDuct(data.clone()),
            &TOLERANCE
        )
        .verdict,
        Verdict::Pass
    );
    data.patch_fluxes[1].outward_mass_flow_kg_s = Some(2.5);
    let result = cfd_conservation(&VerificationInputs::SimpleFoamLaminarDuct(data), &TOLERANCE);
    assert_eq!(result.verdict, Verdict::Fail);
    assert_eq!(result.evidence[2].value, Some(-0.5));
}

#[test]
fn fea_flags_unbalanced_force_vector() {
    let mut data = support::fea();
    data.applied_loads.push(NodalForce {
        node_id: 8,
        position_m: [1.0, 0.0, 0.0],
        force_n: [0.0, -3.0, 0.0],
    });
    data.reactions.push(NodalForce {
        node_id: 1,
        position_m: [0.0; 3],
        force_n: [0.0, 3.0, 0.0],
    });
    assert_eq!(
        fea_conservation(
            &VerificationInputs::CalculixLinearCantilever(data.clone()),
            &TOLERANCE
        )
        .verdict,
        Verdict::Pass
    );
    data.reactions[0].force_n = [3.0, 0.0, 0.0];
    assert_eq!(
        fea_conservation(
            &VerificationInputs::CalculixLinearCantilever(data),
            &TOLERANCE
        )
        .verdict,
        Verdict::Fail
    );
}
