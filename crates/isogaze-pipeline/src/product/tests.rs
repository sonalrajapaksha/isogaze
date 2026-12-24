use super::{
    Assumption, ClaimEvidence, ClaimRequest, ClaimState, Limit, ProductContent, ProductDraft,
    ProductEntry, ProductError, ProductModel, ProductStore, Requirement,
    judge::{ResultFacts, judge},
};
use crate::{
    ResultCurrency,
    capability::tests::{engine, used, verified},
};
use isogaze_core::project::{PRODUCT_PROJECT_VERSION, PreviewProject};
use isogaze_verify::{
    CapabilityEvidence, CapabilityUse, Coverage, ResultIdentity, ResultKind, SolverProvenance,
    Verdict, VerificationReport,
};
use std::{fs, path::PathBuf};

fn requirement() -> Requirement {
    Requirement {
        quantity: "tip_displacement_m".into(),
        unit: "m".into(),
        limit: Limit::AtMost(0.003),
        load_case: "the full load on the free end".into(),
        safety_factor: 1.5,
        source: "customer specification 4.2".into(),
    }
}

fn assumption() -> Assumption {
    Assumption {
        statement: "The root does not move".into(),
        reason: "The wall is much stiffer than the bracket".into(),
        effect: "The real deflection is larger if the wall gives way".into(),
    }
}

fn confirmed(id: &str, content: ProductContent) -> ProductEntry {
    ProductEntry {
        id: id.into(),
        content,
        proposed_by: "agent".into(),
        proposed_at: "2026-12-24T00:00:00Z".into(),
        confirmed: Some(super::EngineerDecision {
            engineer: "A. Engineer".into(),
            at: "2026-12-24T00:00:00Z".into(),
            reason: None,
        }),
        withdrawn: None,
    }
}

fn report(used: CapabilityUse) -> VerificationReport {
    VerificationReport {
        schema_version: 1,
        kind: ResultKind::CalculixLinearCantilever,
        result: ResultIdentity {
            id: "result".into(),
            source_sha256: "0".repeat(64),
            source_generation: 1,
            supporting_sha256: Default::default(),
        },
        provenance: SolverProvenance {
            case_id: "case".into(),
            solver_version: "2.23".into(),
        },
        verdict: Verdict::Pass,
        checks: vec![],
        coverage: Coverage {
            not_applicable_checks: vec![],
            limitations: vec![],
        },
        plots: vec![],
        mesh_quality_override: None,
        capability: Some(used),
    }
}

struct Situation {
    model: ProductModel,
    evidence: CapabilityEvidence,
    currency: ResultCurrency,
    report: VerificationReport,
    signature: &'static str,
    value: Option<f64>,
}

impl Situation {
    fn sound() -> Self {
        Self {
            model: ProductModel {
                entries: vec![
                    confirmed("requirement-1", ProductContent::Requirement(requirement())),
                    confirmed("assumption-1", ProductContent::Assumption(assumption())),
                ],
                ..ProductModel::default()
            },
            evidence: verified(),
            currency: ResultCurrency::Current,
            report: report(used(20.)),
            signature: "solve-a",
            value: Some(0.001),
        }
    }

    fn judge(&self) -> Result<ClaimEvidence, ProductError> {
        let facts = ResultFacts {
            currency: &self.currency,
            report: Some(&self.report),
            solve_signature: Some(self.signature),
            value: self.value,
        };
        judge(&self.model, "requirement-1", &facts, |_| Ok(&self.evidence))
    }
}

type Change = fn(&mut Situation);

#[test]
fn a_sound_claim_has_a_margin_against_the_reduced_limit() {
    let claim = Situation::sound().judge().unwrap();
    assert!((claim.margin - 0.5).abs() < 1e-12);
    assert_eq!(claim.level, 2);
}

#[test]
fn b18_a_claim_is_refused_when_its_evidence_does_not_hold() {
    let changes: [(&str, Change); 13] = [
        ("engine version", |now| {
            now.report.capability.as_mut().unwrap().engine.version = "2.24".into();
        }),
        ("engine build", |now| {
            now.report.capability.as_mut().unwrap().engine.build = "image-b".into();
        }),
        ("removed reference case", |now| {
            now.evidence.cases.remove(1);
        }),
        ("removed mistake", |now| {
            now.evidence.cases.pop();
        }),
        ("outside the range", |now| {
            now.report.capability = Some(used(50.));
        }),
        ("no recorded capability", |now| now.report.capability = None),
        ("result out of date", |now| {
            now.currency = ResultCurrency::OutOfDate("the case changed".into());
        }),
        ("result not confirmed", |now| {
            now.currency = ResultCurrency::Unknown("no stored stage".into());
        }),
        ("failed verification", |now| {
            now.report.verdict = Verdict::Fail;
        }),
        ("limit exceeded", |now| now.value = Some(0.0025)),
        ("margin below the error of the cases", |now| {
            now.value = Some(0.00199);
        }),
        ("no value", |now| now.value = None),
        ("unconfirmed requirement", |now| {
            now.model.entries[0].confirmed = None;
        }),
    ];
    for (name, change) in changes {
        let mut now = Situation::sound();
        change(&mut now);
        assert!(
            matches!(now.judge(), Err(ProductError::ClaimRefused(_))),
            "{name} did not refuse the claim"
        );
    }
}

#[test]
fn b18_a_claim_on_an_unproven_quantity_or_unit_is_refused() {
    for change in [
        |wanted: &mut Requirement| wanted.quantity = "root_stress_pa".into(),
        |wanted: &mut Requirement| wanted.unit = "mm".into(),
    ] {
        let mut now = Situation::sound();
        let mut wanted = requirement();
        change(&mut wanted);
        now.model.entries[0].content = ProductContent::Requirement(wanted);
        assert!(matches!(now.judge(), Err(ProductError::ClaimRefused(_))));
    }
}

#[test]
fn b18_a_change_upstream_marks_a_claim_out_of_date() {
    let made = Situation::sound().judge().unwrap();
    assert_eq!(
        ClaimState::of(&made, Situation::sound().judge()),
        ClaimState::Current
    );
    let changes: [(&str, Change); 7] = [
        ("solve", |now| now.signature = "solve-b"),
        ("case", |now| {
            now.report.provenance.case_id = "case-b".into()
        }),
        ("requirement", |now| {
            let mut wanted = requirement();
            wanted.source = "another document".into();
            now.model.entries[0].content = ProductContent::Requirement(wanted);
        }),
        ("assumption", |now| {
            now.model.entries.pop();
        }),
        ("removed case", |now| {
            now.evidence.cases.remove(2);
        }),
        ("engine", |now| {
            now.report.capability.as_mut().unwrap().engine.version = "2.24".into();
        }),
        ("engine with new evidence", |now| {
            let mut updated = engine();
            updated.version = "2.24".into();
            for case in &mut now.evidence.cases {
                case.engine = updated.clone();
            }
            now.report.capability.as_mut().unwrap().engine = updated;
        }),
    ];
    for (name, change) in changes {
        let mut now = Situation::sound();
        change(&mut now);
        assert!(
            matches!(
                ClaimState::of(&made, now.judge()),
                ClaimState::OutOfDate(reasons) if !reasons.is_empty()
            ),
            "a changed {name} was not noticed"
        );
    }
}

fn stored_project() -> (tempfile::TempDir, PathBuf, String) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("part.isogaze.json");
    let old = r#"{"schema_version":1,"name":"part","source_path":"part.vtu","source_kind":"vtu","source_sha256":"0000000000000000000000000000000000000000000000000000000000000000","selected_frame_index":0,"selected_time":null,"display_field":"u","display_association":"point","quality":"exact","slice":{"field":"u","normal":[1,0,0],"offset":0},"contour":{"field":"u","isovalue":0},"threshold":{"field":"u","minimum":0,"maximum":1},"probe_point":[0,0,0],"history_field":"u","kept_by_another_tool":{"a":1}}"#;
    fs::write(&path, old).unwrap();
    (folder, path, old.into())
}

#[test]
fn the_first_entry_moves_the_project_to_the_new_version_and_keeps_the_old_file() {
    let (_folder, path, old) = stored_project();
    let store = ProductStore::new(&path);
    let proposed = store
        .propose(ProductDraft::Requirement(requirement()), "agent")
        .unwrap();
    let copy = proposed.copy_of_old_project.unwrap();
    assert_eq!(fs::read_to_string(copy).unwrap(), old);
    let raw = fs::read_to_string(&path).unwrap();
    assert!(raw.contains("kept_by_another_tool"));
    let project = PreviewProject::from_json(&raw).unwrap();
    assert_eq!(project.schema_version, PRODUCT_PROJECT_VERSION);

    let stale_window = PreviewProject::from_json(&old).unwrap();
    stale_window.save_atomic(&path).unwrap();
    let kept = store.read().unwrap();
    assert_eq!(kept.entries, [proposed.entry]);
    let second = store
        .propose(ProductDraft::Assumption(assumption()), "agent")
        .unwrap();
    assert_eq!(second.copy_of_old_project, None);
}

#[test]
fn an_engineer_confirms_exactly_what_was_reviewed() {
    let (_folder, path, _) = stored_project();
    let store = ProductStore::new(&path);
    let proposed = store
        .propose(ProductDraft::Requirement(requirement()), "agent")
        .unwrap()
        .entry;
    let mut altered = proposed.clone();
    altered.proposed_by = "somebody else".into();
    assert!(matches!(
        store.confirm(&altered, "A. Engineer"),
        Err(ProductError::ReviewedAnother(_))
    ));
    let confirmed = store.confirm(&proposed, "A. Engineer").unwrap().entry;
    assert_eq!(
        confirmed.confirmed.as_ref().unwrap().engineer,
        "A. Engineer"
    );
    assert!(matches!(
        store.confirm(&confirmed, "A. Engineer"),
        Err(ProductError::AlreadyConfirmed(_))
    ));
    let refused = store.propose(
        ProductDraft::Claim(ClaimRequest {
            requirement: proposed.id,
        }),
        "agent",
    );
    assert!(matches!(refused, Err(ProductError::ClaimRefused(_))));
    let withdrawn = store
        .withdraw(&confirmed, "A. Engineer", "replaced by a new version")
        .unwrap()
        .entry;
    assert_eq!(withdrawn.state(), "withdrawn");
}

#[test]
fn a_name_that_the_result_does_not_have_is_answered_with_the_names_it_has() {
    let mut now = Situation::sound();
    let mut wanted = requirement();
    wanted.quantity = "outputs/deflection/value".into();
    now.model.entries[0].content = ProductContent::Requirement(wanted);
    now.value = None;
    let message = now.judge().unwrap_err().to_string();
    assert!(
        message.contains("outputs/deflection/value")
            && message.contains("outputs/tip/value (displacement)"),
        "{message}"
    );
}
