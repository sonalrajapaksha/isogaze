use isogaze_verify::{CheckDefinition, ResultKind, Verdict, VerificationInputs};
use serde_json::json;

#[test]
fn connector_input_kind_survives_json_round_trip() {
    let wire = json!({
        "kind": "simple-foam-laminar-duct",
        "residual_history": {},
        "monitor_history": {},
        "mesh": null,
        "patch_fluxes": [],
        "expected_patches": [],
        "fields": [],
        "reference": null
    });
    let inputs: VerificationInputs = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(inputs.kind(), ResultKind::SimpleFoamLaminarDuct);
    assert_eq!(serde_json::to_value(inputs).unwrap(), wire);
}

#[test]
fn check_definition_declares_thresholds_and_applicable_result() {
    let check = CheckDefinition {
        id: "cfd.residuals",
        version: 1,
        applies_to: ResultKind::SimpleFoamLaminarDuct,
        method: "Compare final residuals with a predeclared maximum.",
        thresholds: 1e-6,
    };
    assert!(check.applies_to(ResultKind::SimpleFoamLaminarDuct));
    assert!(!check.applies_to(ResultKind::CalculixLinearCantilever));
    let json = serde_json::to_value(check).unwrap();
    assert_eq!(json["thresholds"], 1e-6);
    assert_eq!(json["version"], 1);
}

#[test]
fn verdicts_sort_by_severity_and_have_stable_labels() {
    assert!(Verdict::NotApplicable < Verdict::Pass);
    assert!(Verdict::Pass < Verdict::Warn);
    assert!(Verdict::Warn < Verdict::Fail);
    assert_eq!(
        serde_json::to_value(Verdict::NotApplicable).unwrap(),
        "not-applicable"
    );
}
