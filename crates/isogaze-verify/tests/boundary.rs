mod support;

use isogaze_verify::{
    PatchCondition, PatchFlux, RegionCoverage, Verdict, VerificationInputs,
    cfd_boundary_consistency, fea_boundary_consistency,
};

#[test]
fn cfd_flags_missing_patches_and_different_conditions() {
    let mut data = support::cfd();
    data.expected_patches = [("inlet", "fixedValue"), ("outlet", "zeroGradient")]
        .into_iter()
        .map(|(name, condition)| PatchCondition {
            name: name.into(),
            conditions: [("U".into(), condition.into())].into(),
        })
        .collect();
    data.patch_fluxes = data
        .expected_patches
        .iter()
        .cloned()
        .map(|patch| PatchFlux {
            patch,
            outward_mass_flow_kg_s: None,
        })
        .collect();
    assert_eq!(
        cfd_boundary_consistency(&VerificationInputs::SimpleFoamLaminarDuct(data.clone())).verdict,
        Verdict::Pass
    );
    let mut missing = data.clone();
    missing.patch_fluxes.pop();
    let outcome = cfd_boundary_consistency(&VerificationInputs::SimpleFoamLaminarDuct(missing));
    assert_eq!(outcome.verdict, Verdict::Fail);
    assert!(outcome.reason.contains("outlet"));

    data.patch_fluxes[0]
        .patch
        .conditions
        .insert("U".into(), "zeroGradient".into());
    assert_eq!(
        cfd_boundary_consistency(&VerificationInputs::SimpleFoamLaminarDuct(data)).verdict,
        Verdict::Fail
    );
}

#[test]
fn fea_flags_empty_regions_and_underconstraint() {
    let mut data = support::fea();
    data.load_regions.push(RegionCoverage {
        name: "tip".into(),
        node_count: 1,
    });
    data.constraint_regions.push(RegionCoverage {
        name: "root".into(),
        node_count: 4,
    });
    data.rigid_body_modes_constrained = Some(true);
    assert_eq!(
        fea_boundary_consistency(&VerificationInputs::CalculixLinearCantilever(data.clone()))
            .verdict,
        Verdict::Pass
    );
    let mut empty = data.clone();
    empty.load_regions[0].node_count = 0;
    let outcome = fea_boundary_consistency(&VerificationInputs::CalculixLinearCantilever(empty));
    assert_eq!(outcome.verdict, Verdict::Fail);
    assert!(outcome.reason.contains("tip"));
    data.rigid_body_modes_constrained = Some(false);
    assert_eq!(
        fea_boundary_consistency(&VerificationInputs::CalculixLinearCantilever(data)).verdict,
        Verdict::Fail
    );
}
