use super::{CAPABILITIES, CASES_DIRECTORY, ResultStanding, parse, run::case_sha256};
use isogaze_verify::{
    CapabilityEvidence, CapabilityUse, CaseEvidence, CaseOutcome, CaseSet, Comparison, Conditions,
    Covered, Engine, Level, MeshStudy, Parameter, Reference, StudyBasis, StudyPoint,
};
use std::path::{Path, PathBuf};

fn cases() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(CASES_DIRECTORY)
}

pub(crate) fn engine() -> Engine {
    Engine {
        name: "CalculiX".into(),
        version: "2.23".into(),
        build: "image-a".into(),
    }
}

pub(crate) fn conditions(ratio: f64) -> Conditions {
    Conditions {
        setting: [("shape".into(), "beam".into())].into(),
        parameters: [(
            "length_to_height".into(),
            Parameter::new(ratio, "1", Covered::Between),
        )]
        .into(),
        not_comparable: None,
    }
}

pub(crate) fn used(ratio: f64) -> CapabilityUse {
    CapabilityUse {
        capability: "linear-static-solid".into(),
        engine: engine(),
        conditions: conditions(ratio),
    }
}

fn study() -> MeshStudy {
    MeshStudy {
        quantity: "tip_displacement_m".into(),
        against: StudyBasis::Reference,
        reference: Some(1.),
        expected_order: 2.,
        order_tolerance: 0.5,
        points: [(4., 1.16), (2., 1.04), (1., 1.01)]
            .map(|(size, measured)| StudyPoint { size, measured })
            .into(),
    }
}

fn case(name: &str, outcome: CaseOutcome, ratio: f64) -> CaseEvidence {
    CaseEvidence {
        name: name.into(),
        set: CaseSet::Known,
        case_sha256: "0".repeat(64),
        engine: engine(),
        recorded_at: "2026-12-24T00:00:00Z".into(),
        conditions: Some(conditions(ratio)),
        outcome,
    }
}

fn reference(name: &str, ratio: f64, measured: f64, mesh_study: Option<MeshStudy>) -> CaseEvidence {
    let outcome = CaseOutcome::Reference {
        comparisons: vec![Comparison {
            reference: Reference {
                quantity: "tip_displacement_m".into(),
                unit: "m".into(),
                value: 1.,
                relative_tolerance: 0.02,
                source: "hand formula".into(),
                set: CaseSet::Known,
            },
            measured: Some(measured),
        }],
        failures: Vec::new(),
        mesh_study,
    };
    case(name, outcome, ratio)
}

fn mistake(name: &str, found: bool) -> CaseEvidence {
    let outcome = CaseOutcome::Mistake {
        mistake: "a wrong unit".into(),
        flagged_by: "refusal".into(),
        found,
        detail: String::new(),
    };
    case(name, outcome, 10.)
}

pub(crate) fn verified() -> CapabilityEvidence {
    let mut evidence = CapabilityEvidence::empty("linear-static-solid");
    evidence.cases = vec![
        reference("a", 10., 1.01, Some(study())),
        reference("b", 15., 1.01, None),
        reference("c", 20., 0.99, None),
        reference("d", 30., 1.0, None),
        reference("e", 40., 1.01, None),
        mistake("f", true),
        mistake("g", true),
        mistake("h", true),
    ];
    evidence
}

#[test]
fn b18_the_level_drops_when_the_engine_changes_until_the_cases_pass_again() {
    let mut evidence = verified();
    assert_eq!(evidence.assess(&engine()).level, Level::Verified);
    let updates = [
        Engine {
            version: "2.24".into(),
            ..engine()
        },
        Engine {
            build: "image-b".into(),
            ..engine()
        },
    ];
    for updated in updates {
        assert_eq!(evidence.assess(&updated).level, Level::Runs);
        let result = CapabilityUse {
            engine: updated,
            ..used(20.)
        };
        assert_eq!(evidence.assess_use(&result).level, Level::Runs);
    }
    let updated = Engine {
        version: "2.24".into(),
        ..engine()
    };
    for case in &mut evidence.cases {
        case.engine = updated.clone();
    }
    assert_eq!(evidence.assess(&updated).level, Level::Verified);
}

#[test]
fn b18_the_level_drops_when_any_one_case_is_removed() {
    let complete = verified();
    for index in 0..complete.cases.len() {
        let mut evidence = complete.clone();
        let removed = evidence.cases.remove(index);
        assert_eq!(
            evidence.assess(&engine()).level,
            Level::Runs,
            "without {}",
            removed.name
        );
    }
}

#[test]
fn b18_a_result_outside_the_range_is_level_1() {
    let evidence = verified();
    for inside in [10., 20., 40.] {
        assert_eq!(evidence.assess_use(&used(inside)).level, Level::Verified);
    }
    let mut another_shape = used(20.);
    another_shape
        .conditions
        .setting
        .insert("shape".into(), "plate".into());
    let mut another_kind = used(20.);
    another_kind.conditions.not_comparable = Some("the shape is not known".into());
    let mut unknown_ratio = used(20.);
    unknown_ratio.conditions.parameters.clear();
    let mut not_a_number = used(20.);
    not_a_number.conditions = conditions(f64::NAN);
    for outside in [
        used(9.),
        used(45.),
        another_shape,
        another_kind,
        unknown_ratio,
        not_a_number,
    ] {
        let assessment = evidence.assess_use(&outside);
        assert_eq!(assessment.level, Level::Runs, "{outside:?}");
        assert!(assessment.gaps[0].starts_with("outside the proven range"));
    }
}

#[test]
fn a_failed_case_blocks_level_2_only_inside_the_range() {
    let mut evidence = verified();
    evidence.cases.push(reference("far", 5., 1.5, None));
    assert_eq!(evidence.assess(&engine()).level, Level::Verified);
    assert_eq!(evidence.assess_use(&used(5.)).level, Level::Runs);
    evidence.cases.push(reference("near", 25., 1.5, None));
    assert_eq!(evidence.assess(&engine()).level, Level::Runs);
}

#[test]
fn cases_of_different_kinds_are_not_added_up() {
    let mut evidence = verified();
    let other_mesh = |case: &mut CaseEvidence| {
        let conditions = case.conditions.as_mut().unwrap();
        conditions.setting.insert("mesh".into(), "coarse".into());
    };
    other_mesh(&mut evidence.cases[1]);
    assert_eq!(evidence.assess(&engine()).level, Level::Runs);

    let mut evidence = verified();
    let mut lone = reference("lone", 20., 1., None);
    other_mesh(&mut lone);
    let result = CapabilityUse {
        conditions: lone.conditions.clone().unwrap(),
        ..used(20.)
    };
    evidence.cases.push(lone);
    assert_eq!(evidence.assess(&engine()).level, Level::Verified);
    assert_eq!(evidence.assess_use(&result).level, Level::Runs);
}

#[test]
fn a_missed_mistake_blocks_level_2() {
    let mut evidence = verified();
    evidence.cases.push(mistake("missed", false));
    assert_eq!(evidence.assess(&engine()).level, Level::Runs);
}

#[test]
fn a_quantity_without_its_own_references_is_not_proven() {
    let evidence = verified();
    let level = |quantity| evidence.assess_quantity(&used(20.), quantity).level;
    assert_eq!(level("tip_displacement_m"), Level::Verified);
    assert_eq!(level("root_stress_pa"), Level::Runs);

    let mut named = verified();
    for case in &mut named.cases {
        if let CaseOutcome::Reference { comparisons, .. } = &mut case.outcome {
            comparisons[0].reference.quantity = "outputs/tip/value".into();
        }
    }
    let level = |quantity| named.assess_quantity(&used(20.), quantity).level;
    assert_eq!(level("outputs/tip/value"), Level::Verified);
    assert_eq!(level("outputs/root/value"), Level::Runs);
}

#[test]
fn the_order_is_found_with_and_without_a_reference() {
    let known = study();
    assert!((known.order().unwrap() - 2.).abs() < 1e-9);
    let unknown = MeshStudy {
        against: StudyBasis::Differences,
        reference: None,
        ..study()
    };
    assert!((unknown.order().unwrap() - 2.).abs() < 1e-6);
    let mut stalled = study();
    stalled.points[2].measured = 1.05;
    assert!(!stalled.shows_the_expected_order());
}

#[test]
fn a_report_without_a_capability_is_experimental() {
    let standing = ResultStanding::of_use(None);
    assert_eq!((standing.level, standing.experimental), (1, true));
}

#[test]
fn the_stored_evidence_belongs_to_the_case_files() {
    for capability in CAPABILITIES {
        let evidence = parse(capability.evidence.as_bytes(), capability.id).unwrap();
        for case in evidence
            .cases
            .iter()
            .filter(|case| case.set == CaseSet::Known)
        {
            let folder = cases().join(capability.id).join(&case.name);
            assert_eq!(
                case_sha256(&folder).unwrap(),
                case.case_sha256,
                "run `isogaze capability check {}` again, because {} changed",
                capability.id,
                folder.display()
            );
        }
    }
}

#[test]
fn the_registry_holds_every_capability_once() {
    let mut registered: Vec<_> = CAPABILITIES.iter().map(|known| known.id).collect();
    let mut all: Vec<_> = isogaze_verify::Capability::ALL
        .iter()
        .map(|capability| capability.id())
        .collect();
    registered.sort_unstable();
    all.sort_unstable();
    assert_eq!(registered, all);
}

#[test]
fn a_mistake_that_only_a_known_answer_reveals_does_not_count() {
    let mut evidence = verified();
    let used = used(20.);
    assert_eq!(evidence.assess_use(&used).level, Level::Verified);
    let found = evidence
        .cases
        .iter_mut()
        .find_map(|case| match &mut case.outcome {
            CaseOutcome::Mistake { flagged_by, .. } => Some(flagged_by),
            CaseOutcome::Reference { .. } => None,
        })
        .unwrap();
    *found = "analysis.expected-values".into();
    assert_eq!(evidence.assess_use(&used).level, Level::Runs);
}
