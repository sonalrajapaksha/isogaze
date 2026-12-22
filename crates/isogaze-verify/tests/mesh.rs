mod support;

use isogaze_verify::{
    CentresBehindBoundary, CfdMeshLimits, CfdMeshQuality, FeaMeshLimits, FeaMeshQuality, Verdict,
    VerificationInputs, cfd_mesh_quality, fea_mesh_quality,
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
        centres_behind_boundary: None,
    };
    data.mesh = Some(mesh);
    let pass = cfd_mesh_quality(
        &VerificationInputs::SimpleFoamLaminarDuct(data.clone()),
        &limits,
    );
    assert_eq!(pass.verdict, Verdict::Pass);

    let mut judge = |mesh| {
        data.mesh = Some(mesh);
        cfd_mesh_quality(
            &VerificationInputs::SimpleFoamLaminarDuct(data.clone()),
            &limits,
        )
    };
    mesh.centres_behind_boundary = Some(CentresBehindBoundary::default());
    assert_eq!(judge(mesh).verdict, Verdict::Pass);

    mesh.centres_behind_boundary = Some(CentresBehindBoundary {
        faces: 3,
        deepest_in_cell_sizes: 0.07,
    });
    let warn = judge(mesh);
    assert_eq!(warn.verdict, Verdict::Warn);
    assert!(warn.reason.contains("behind"), "{}", warn.reason);
    let recorded = |quantity: &str| {
        warn.evidence
            .iter()
            .find(|evidence| evidence.quantity == quantity)
            .unwrap()
            .value
    };
    assert_eq!(recorded("boundary_faces_with_centre_behind"), Some(3.));
    assert_eq!(recorded("deepest_centre_behind_in_cell_sizes"), Some(0.07));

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
