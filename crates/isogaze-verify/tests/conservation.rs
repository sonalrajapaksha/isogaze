mod support;

use isogaze_verify::{
    ForceBalanceTolerance, MassBalanceTolerance, NodalForce, PatchCondition, PatchFlux, Verdict,
    VerificationInputs, cfd_conservation, fea_conservation,
};

const MASS: MassBalanceTolerance = MassBalanceTolerance {
    declared_inflow_kg_s: 3.0,
    relative: 1e-6,
};
const FORCE: ForceBalanceTolerance = ForceBalanceTolerance { relative: 1e-6 };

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
            &MASS
        )
        .verdict,
        Verdict::Pass
    );
    let mut still = data.clone();
    for patch in &mut still.patch_fluxes {
        patch.outward_mass_flow_kg_s = Some(0.0);
    }
    assert_eq!(
        cfd_conservation(&VerificationInputs::SimpleFoamLaminarDuct(still), &MASS).verdict,
        Verdict::Fail
    );
    for declared_inflow_kg_s in [0.0, -3.0, f64::NAN, f64::INFINITY] {
        let invalid = MassBalanceTolerance {
            declared_inflow_kg_s,
            ..MASS
        };
        assert_eq!(
            cfd_conservation(
                &VerificationInputs::SimpleFoamLaminarDuct(data.clone()),
                &invalid
            )
            .verdict,
            Verdict::Fail
        );
    }
    data.patch_fluxes[1].outward_mass_flow_kg_s = Some(2.5);
    let result = cfd_conservation(&VerificationInputs::SimpleFoamLaminarDuct(data), &MASS);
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
            &FORCE
        )
        .verdict,
        Verdict::Pass
    );
    data.reactions[0].force_n = [3.0, 0.0, 0.0];
    assert_eq!(
        fea_conservation(&VerificationInputs::CalculixLinearCantilever(data), &FORCE).verdict,
        Verdict::Fail
    );
}
