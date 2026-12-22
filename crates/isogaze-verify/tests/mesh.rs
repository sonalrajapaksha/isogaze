mod support;

use isogaze_verify::{
    CfdMeshLimits, CfdMeshQuality, FeaMeshLimits, FeaMeshQuality, Verdict, VerificationInputs,
    cfd_mesh_quality, fea_mesh_quality,
};

#[test]
fn cfd_flags_inverted_cells() {
    let limits = CfdMeshLimits {
        minimum_volume_m3: 0.0,
        maximum_non_orthogonality_deg: 65.0,
        maximum_skewness: 4.0,
        maximum_aspect_ratio: 10.0,
    };
    let mut data = support::cfd();
    let mut mesh = CfdMeshQuality {
        minimum_volume_m3: 0.001,
        maximum_non_orthogonality_deg: 20.0,
        maximum_skewness: 1.0,
        maximum_aspect_ratio: 3.0,
    };
    data.mesh = Some(mesh);
    let pass = cfd_mesh_quality(
        &VerificationInputs::SimpleFoamLaminarDuct(data.clone()),
        &limits,
    );
    assert_eq!(pass.verdict, Verdict::Pass);

    mesh.minimum_volume_m3 = -0.001;
    data.mesh = Some(mesh);
    let fail = cfd_mesh_quality(&VerificationInputs::SimpleFoamLaminarDuct(data), &limits);
    assert_eq!(fail.verdict, Verdict::Fail);
    assert_eq!(fail.evidence[0].value, Some(-0.001));
}

#[test]
fn fea_flags_degenerate_elements() {
    let limits = FeaMeshLimits {
        minimum_scaled_jacobian: 0.2,
        maximum_aspect_ratio: 10.0,
        maximum_distortion: 0.5,
    };
    let mut data = support::fea();
    let mut mesh = FeaMeshQuality {
        minimum_scaled_jacobian: 0.8,
        maximum_aspect_ratio: 3.0,
        maximum_distortion: 0.1,
    };
    data.mesh = Some(mesh);
    let pass = fea_mesh_quality(
        &VerificationInputs::CalculixLinearCantilever(data.clone()),
        &limits,
    );
    assert_eq!(pass.verdict, Verdict::Pass);

    mesh.minimum_scaled_jacobian = 0.0;
    data.mesh = Some(mesh);
    let fail = fea_mesh_quality(&VerificationInputs::CalculixLinearCantilever(data), &limits);
    assert_eq!(fail.verdict, Verdict::Fail);
    assert_eq!(fail.evidence[0].value, Some(0.0));
}
