use super::{
    CAPABILITIES, CASES_DIRECTORY, CapabilityRun, ResultStanding, capability_folder, parse,
    record_evidence, run::case_sha256,
};
use crate::{CaseDocument, PreparedCase};
use isogaze_verify::{
    CapabilityEvidence, CapabilityUse, CaseEvidence, CaseOutcome, CaseSet, Comparison, Conditions,
    Covered, Engine, Level, Measure, MeshStudy, Parameter, Reference, StudyBasis, StudyPoint,
    output_name,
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
        ..Conditions::default()
    }
}

pub(crate) fn used(ratio: f64) -> CapabilityUse {
    CapabilityUse {
        capability: "linear-static-solid".into(),
        engine: engine(),
        conditions: conditions(ratio),
        outputs: [
            ("tip", "displacement", "point"),
            ("furthest", "displacement", "maximum"),
            ("root", "stress", "point"),
        ]
        .map(|(name, kind, place)| (name.into(), measure(kind, place)))
        .into(),
    }
}

fn measure(kind: &str, place: &str) -> Measure {
    Measure {
        kind: kind.into(),
        place: Some(place.into()),
    }
}

fn study() -> MeshStudy {
    MeshStudy {
        quantity: "tip_displacement_m".into(),
        measure: None,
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
            measure: None,
            measured: Some(measured),
        }],
        failures: Vec::new(),
        mesh_study: mesh_study.map(Box::new),
        time_study: None,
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
fn b18_stored_levels_drop_for_another_engine_fewer_cases_and_a_wider_range() {
    let mut proven = Vec::new();
    for capability in CAPABILITIES {
        let evidence = capability.evidence();
        let Some((engine, conditions, outputs)) = evidence.cases.iter().find_map(|case| {
            let CaseOutcome::Reference { comparisons, .. } = &case.outcome else {
                return None;
            };
            let found = CapabilityUse {
                capability: capability.id.into(),
                engine: case.engine.clone(),
                conditions: case.conditions.clone()?,
                outputs: comparisons
                    .iter()
                    .filter_map(|comparison| {
                        let name = output_name(&comparison.reference.quantity)?;
                        Some((name.to_string(), comparison.measure.clone()?))
                    })
                    .collect(),
            };
            (!found.conditions.parameters.is_empty()
                && evidence.assess_use(&found).level == Level::Verified)
                .then_some((found.engine, found.conditions, found.outputs))
        }) else {
            continue;
        };
        let used = CapabilityUse {
            capability: capability.id.into(),
            engine,
            conditions,
            outputs,
        };
        let id = capability.id;

        let mut other_engine = used.clone();
        other_engine.engine.version.push_str(".1");
        assert_eq!(
            evidence.assess(&other_engine.engine).level,
            Level::Runs,
            "{id}"
        );
        assert_eq!(
            evidence.assess_use(&other_engine).level,
            Level::Runs,
            "{id}"
        );

        let is_reference =
            |case: &CaseEvidence| matches!(case.outcome, CaseOutcome::Reference { .. });
        let mut four_references = evidence.clone();
        let mut kept = 0;
        four_references.cases.retain(|case| {
            kept += usize::from(is_reference(case));
            !is_reference(case) || kept <= 4
        });
        let mut no_mistakes = evidence.clone();
        no_mistakes.cases.retain(is_reference);
        for reduced in [four_references, no_mistakes] {
            assert_eq!(reduced.assess(&used.engine).level, Level::Runs, "{id}");
            assert_eq!(reduced.assess_use(&used).level, Level::Runs, "{id}");
        }

        for (name, parameter) in &used.conditions.parameters {
            let step = 1e6 * parameter.value.abs().max(1.);
            let mut outside = used.clone();
            outside.conditions.parameters.get_mut(name).unwrap().value = match parameter.covered {
                Covered::AtLeastSmallest => parameter.value - step,
                _ => parameter.value + step,
            };
            assert_eq!(
                evidence.assess_use(&outside).level,
                Level::Runs,
                "{id}: {name}"
            );
        }
        proven.push(id);
    }
    assert!(proven.len() >= 10, "{proven:?}");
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
}

fn declare(evidence: &mut CapabilityEvidence, kind: &str) {
    for (index, case) in evidence.cases.iter_mut().enumerate() {
        if let CaseOutcome::Reference {
            comparisons,
            mesh_study,
            ..
        } = &mut case.outcome
        {
            comparisons[0].reference.quantity = format!("outputs/label_{index}/value");
            comparisons[0].measure = Some(measure(kind, "point"));
            if let Some(study) = mesh_study {
                study.measure = Some(measure(kind, "point"));
            }
        }
    }
}

#[test]
fn an_output_is_judged_by_its_type_and_not_by_its_name() {
    let mut evidence = verified();
    declare(&mut evidence, "displacement");
    let used = used(20.);
    let level = |quantity| evidence.assess_quantity(&used, quantity).level;
    assert_eq!(level("outputs/tip/value"), Level::Verified);
    assert_eq!(level("outputs/root/value"), Level::Runs);
    assert_eq!(level("outputs/furthest/value"), Level::Runs);

    let standing = ResultStanding::judged(&evidence, &used);
    assert_eq!(standing.level, 2);
    let levels: Vec<_> = standing
        .outputs
        .iter()
        .map(|output| (output.name.as_str(), output.level))
        .collect();
    assert_eq!(levels, [("furthest", 1), ("root", 1), ("tip", 2)]);

    let mut only_stress = used.clone();
    only_stress.outputs.retain(|name, _| name == "root");
    assert_eq!(ResultStanding::judged(&evidence, &only_stress).level, 1);
}

#[test]
fn outputs_recorded_without_a_type_do_not_support_each_other() {
    let mut evidence = verified();
    for (index, case) in evidence.cases.iter_mut().enumerate() {
        if let CaseOutcome::Reference { comparisons, .. } = &mut case.outcome {
            comparisons[0].reference.quantity = format!("outputs/label_{index}/value");
        }
    }
    assert_eq!(evidence.assess(&engine()).level, Level::Runs);
}

#[test]
fn a_study_of_another_type_proves_nothing() {
    let mut evidence = verified();
    declare(&mut evidence, "displacement");
    if let CaseOutcome::Reference {
        mesh_study: Some(study),
        ..
    } = &mut evidence.cases[0].outcome
    {
        study.measure = Some(measure("stress", "point"));
    }
    assert_eq!(evidence.assess(&engine()).level, Level::Runs);
}

#[test]
fn a_transient_capability_needs_a_time_study() {
    let mut evidence = verified();
    evidence.capability = "transient-conduction".into();
    assert_eq!(evidence.assess(&engine()).level, Level::Runs);
    if let CaseOutcome::Reference { time_study, .. } = &mut evidence.cases[1].outcome {
        *time_study = Some(Box::new(study()));
    }
    assert_eq!(evidence.assess(&engine()).level, Level::Verified);
}

#[test]
fn a_combination_of_shape_and_load_that_no_case_has_is_outside_the_range() {
    let mut evidence = verified();
    let with = |shape: &str, load: &str| {
        [("shape", shape), ("loads", load)]
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .into()
    };
    for (index, case) in evidence.cases.iter_mut().enumerate() {
        case.conditions.as_mut().unwrap().features = if index % 2 == 0 {
            with("block", "force")
        } else {
            with("cylinder", "moment")
        };
    }
    let level = |features| {
        let mut result = used(20.);
        result.conditions.features = features;
        evidence.assess_use(&result).level
    };
    assert_eq!(level(with("block", "force")), Level::Verified);
    assert_eq!(level(with("cylinder", "moment")), Level::Verified);
    assert_eq!(level(with("block", "moment")), Level::Runs);
    assert_eq!(level(Default::default()), Level::Runs);
}

#[test]
fn the_cases_of_a_rebuilt_engine_are_stored_beside_the_others() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("evidence.json");
    let first = CapabilityRun {
        engine: engine(),
        cases: verified().cases,
        is_whole_set: true,
    };
    record_evidence(&path, "linear-static-solid", &first).unwrap();
    let rebuilt = Engine {
        build: "stored:sha256:b".into(),
        ..engine()
    };
    let mut second = first.clone();
    for case in &mut second.cases {
        case.engine = rebuilt.clone();
    }
    second.cases.remove(0);
    let evidence = record_evidence(&path, "linear-static-solid", &second).unwrap();
    assert_eq!(evidence.assess(&engine()).level, Level::Verified);
    assert_eq!(evidence.assess(&rebuilt).level, Level::Runs);
}

#[test]
fn every_reference_case_of_the_solid_analyses_describes_its_range() {
    let token = Default::default();
    let mut described = 0;
    for capability in [
        "natural-frequencies",
        "linear-buckling",
        "harmonic-response",
        "large-displacement",
        "metal-plasticity",
        "steady-conduction",
        "transient-conduction",
        "thermal-stress",
    ] {
        for entry in std::fs::read_dir(cases().join(capability)).unwrap() {
            let folder = entry.unwrap().path();
            if !folder.join("reference.json").is_file() {
                continue;
            }
            let case = CaseDocument::read(&folder.join("case.json"))
                .and_then(|case| PreparedCase::new(case, Some(&folder.join("mesh.json")), &token))
                .unwrap_or_else(|error| panic!("{}: {error}", folder.display()));
            let found = case.capability_use();
            assert_eq!(found.capability, capability, "{}", folder.display());
            assert_eq!(
                found.conditions.not_comparable,
                None,
                "{}",
                folder.display()
            );
            println!("{}: {:?}", folder.display(), found.conditions);
            for (name, parameter) in &found.conditions.parameters {
                assert!(parameter.value.is_finite(), "{}: {name}", folder.display());
            }
            described += 1;
        }
    }
    assert!(described >= 40, "{described}");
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

#[test]
fn the_cases_are_found_from_their_folder_or_the_folder_above() {
    let root = tempfile::tempdir().unwrap();
    let own = root.path().join("linear-buckling");
    std::fs::create_dir(&own).unwrap();
    for given in [root.path(), &own] {
        assert_eq!(capability_folder(given, "linear-buckling").unwrap(), own);
    }
    let message = capability_folder(root.path(), "thermal-stress")
        .unwrap_err()
        .to_string();
    let missing = root.path().join("thermal-stress");
    assert!(
        message.contains(&missing.display().to_string()),
        "{message}"
    );
}

#[test]
fn a_prescribed_inflow_cannot_qualify_a_duct_by_continuity() {
    let stored = cases().join("laminar-flow-general");
    let channel =
        CaseDocument::read(&stored.join("couette-poiseuille-channel-oil/case.json")).unwrap();
    assert_eq!(
        super::run::prescribed_outputs(&channel),
        ["volume_flow_rate"]
    );
    let branch = CaseDocument::read(&stored.join("symmetric-four-port-cross/case.json")).unwrap();
    assert!(super::run::prescribed_outputs(&branch).is_empty());
}
