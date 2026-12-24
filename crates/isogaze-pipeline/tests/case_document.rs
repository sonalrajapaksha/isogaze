use isogaze_pipeline::{
    CaseDocument, CaseError, ExternalCase, MeshRegion, RegionKind, RegionName, SolveError, Solver,
    Template,
};
use serde_json::{Value, json};
use std::path::Path;

fn edited(template: Template, edit: impl FnOnce(&mut Value)) -> Result<ExternalCase, CaseError> {
    let mut document: Value = serde_json::from_str(template.document()).unwrap();
    edit(&mut document);
    ExternalCase::parse(&serde_json::to_vec(&document).unwrap())
}

fn pipe(edit: impl FnOnce(&mut Value)) -> CaseError {
    edited(Template::LaminarPipe, edit).unwrap_err()
}

fn beam(edit: impl FnOnce(&mut Value)) -> CaseError {
    edited(Template::LinearCantilever, edit).unwrap_err()
}

fn regions(entries: &[(&str, RegionKind)]) -> Vec<MeshRegion> {
    entries
        .iter()
        .map(|(name, kind)| MeshRegion {
            name: RegionName::new("mesh", name).unwrap(),
            kind: *kind,
        })
        .collect()
}

#[test]
fn templates_round_trip_through_the_typed_document() {
    for (template, solver) in Template::ALL
        .into_iter()
        .zip([Solver::OpenFoam, Solver::Calculix])
    {
        let case = ExternalCase::parse(template.document().as_bytes()).unwrap();
        assert_eq!(case.solver(), solver);
        let written: Value = serde_json::to_value(&case).unwrap();
        let shipped: Value = serde_json::from_str(template.document()).unwrap();
        assert_eq!(written, shipped);
    }
}

#[test]
fn version_one_documents_still_read() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase06");
    for file in ["pipe.json", "cantilever.json"] {
        let document = CaseDocument::read(&fixtures.join(file)).unwrap();
        assert!(matches!(document, CaseDocument::Structured(_)));
        let written: Value = serde_json::to_value(&document).unwrap();
        let stored: Value =
            serde_json::from_slice(&std::fs::read(fixtures.join(file)).unwrap()).unwrap();
        assert_eq!(written, stored);
    }
}

#[test]
fn field_errors_name_the_field() {
    assert_eq!(
        pipe(|case| case["fluid"]["raw"] = json!("#calc")),
        CaseError::UnknownField {
            field: "fluid.raw".into()
        }
    );
    assert_eq!(
        beam(|case| case["boundaries"][2]["force_n"] = json!([1, 0, 0])),
        CaseError::UnknownField {
            field: "boundaries[2].force_n".into()
        }
    );
    assert_eq!(
        pipe(|case| {
            case["solver"].as_object_mut().unwrap().remove("iterations");
        }),
        CaseError::MissingField {
            field: "solver.iterations".into()
        }
    );
    assert_eq!(
        pipe(|case| {
            let reference = case["reference"].as_object_mut().unwrap();
            reference.remove("radius_m");
            reference.insert("radius_mm".into(), json!(5));
        }),
        CaseError::WrongUnit {
            field: "reference.radius_mm".into(),
            expected: "radius_m".into()
        }
    );
    assert_eq!(
        beam(|case| case["materials"][0]["young_modulus_gpa"] = json!(210)),
        CaseError::WrongUnit {
            field: "materials[0].young_modulus_gpa".into(),
            expected: "young_modulus_pa".into()
        }
    );
    assert_eq!(
        beam(|case| case["solver"]["equation_solver"] = json!("direct\n*CLOAD")),
        CaseError::UnsupportedValue {
            field: "solver.equation_solver".into(),
            value: "direct\n*CLOAD".into(),
            expected: "direct".into()
        }
    );
    let repeated = Template::LaminarPipe.document().replacen(
        "\"iterations\"",
        "\"iterations\": 1, \"iterations\"",
        1,
    );
    assert_eq!(
        ExternalCase::parse(repeated.as_bytes()).unwrap_err(),
        CaseError::DuplicateField {
            field: "solver.iterations".into()
        }
    );
}

#[test]
fn nonfinite_and_unphysical_values_are_refused() {
    let out_of_range = |error: CaseError, name: &str| {
        assert!(
            matches!(&error, CaseError::OutOfRange { field, .. } if field == name),
            "{name}: {error}"
        );
    };
    for (path, name, value) in [
        ("/fluid/density_kg_m3", "fluid.density_kg_m3", -1.),
        (
            "/fluid/kinematic_viscosity_m2_s",
            "fluid.kinematic_viscosity_m2_s",
            0.,
        ),
        (
            "/boundaries/0/mean_velocity_m_s",
            "boundaries[0].mean_velocity_m_s",
            0.,
        ),
        (
            "/boundaries/1/gauge_pressure_pa",
            "boundaries[1].gauge_pressure_pa",
            1e12,
        ),
        (
            "/solver/pressure_relaxation",
            "solver.pressure_relaxation",
            1.5,
        ),
        (
            "/reference/relative_tolerance",
            "reference.relative_tolerance",
            1.,
        ),
        ("/reference/length_m", "reference.length_m", 0.),
        ("/solver/iterations", "solver.iterations", 0.),
    ] {
        out_of_range(
            pipe(|case| *case.pointer_mut(path).unwrap() = json!(value)),
            name,
        );
    }
    for (path, name, value) in [
        (
            "/materials/0/young_modulus_pa",
            "materials[0].young_modulus_pa",
            210.,
        ),
        (
            "/materials/0/poisson_ratio",
            "materials[0].poisson_ratio",
            0.5,
        ),
        ("/boundaries/1/force_n/2", "boundaries[1].force_n[2]", 1e12),
    ] {
        out_of_range(
            beam(|case| *case.pointer_mut(path).unwrap() = json!(value)),
            name,
        );
    }
    out_of_range(
        pipe(|case| case["boundaries"][0]["mean_velocity_m_s"] = json!(0.3)),
        "Reynolds number from reference.radius_m",
    );
    assert!(matches!(
        beam(|case| case["boundaries"][1]["force_n"] = json!([0, 0, 0])),
        CaseError::WrongType { field, .. } if field == "boundaries[1].force_n"
    ));
    let overflow = Template::LaminarPipe
        .document()
        .replacen("1000.0", "1e999", 1);
    assert!(matches!(
        ExternalCase::parse(overflow.as_bytes()).unwrap_err(),
        CaseError::Malformed(_)
    ));
}

#[test]
fn a_developed_flow_reference_needs_a_developed_inlet() {
    let uniform = |case: &mut Value| case["boundaries"][0]["profile"] = json!("uniform");
    let error = pipe(uniform);
    assert!(
        matches!(&error, CaseError::InconsistentReference { field, .. } if *field == "reference.formula"),
        "{error}"
    );
    let mut document: Value = serde_json::from_str(Template::LaminarPipe.document()).unwrap();
    uniform(&mut document);
    document.as_object_mut().unwrap().remove("reference");
    ExternalCase::parse(document.to_string().as_bytes()).unwrap();
}

#[test]
fn unsupported_versions_are_refused() {
    for version in [0., 1.5, 4.] {
        let mut document: Value = serde_json::from_str(Template::LaminarPipe.document()).unwrap();
        document["version"] = json!(version);
        let error = CaseDocument::parse(&serde_json::to_vec(&document).unwrap()).unwrap_err();
        assert!(matches!(
            error,
            SolveError::Case(CaseError::UnsupportedVersion { .. })
        ));
    }
}

#[test]
fn names_that_could_inject_solver_text_are_refused() {
    let long = "a".repeat(65);
    for name in [
        "",
        "inlet;",
        "inlet\n*CLOAD",
        "in let",
        "#calc",
        "$inlet",
        "a,b",
        "a=b",
        "../inlet",
        "`id`",
        "$(id)",
        "\".*\"",
        "inlet}",
        "1inlet",
        "-inlet",
        "entrée",
        &long,
    ] {
        assert!(
            matches!(
                pipe(|case| case["boundaries"][0]["region"] = json!(name)),
                CaseError::InvalidRegionName { field, .. } if field == "boundaries[0].region"
            ),
            "{name:?}"
        );
    }
}

#[test]
fn incomplete_conditions_are_refused() {
    assert_eq!(
        pipe(|case| {
            case["boundaries"].as_array_mut().unwrap().remove(1);
        }),
        CaseError::ConditionCount {
            field: "boundaries",
            condition: "pressure_outlet",
            found: 0
        }
    );
    assert_eq!(
        pipe(|case| {
            let mut second = case["boundaries"][0].clone();
            second["region"] = json!("inlet2");
            case["boundaries"].as_array_mut().unwrap().push(second);
        }),
        CaseError::ConditionCount {
            field: "boundaries",
            condition: "velocity_inlet",
            found: 2
        }
    );
    assert!(matches!(
        beam(|case| case["boundaries"][0]["axes"] = json!(["x", "z"])),
        CaseError::UnderConstrained { detail } if detail.contains("y axis")
    ));
    assert!(matches!(
        beam(|case| case["boundaries"][1] = json!({"region": "tip", "condition": "traction_free"})),
        CaseError::ConditionCount {
            condition: "surface_force",
            found: 0,
            ..
        }
    ));
    assert_eq!(
        pipe(|case| case["boundaries"][2]["region"] = json!("INLET")),
        CaseError::DuplicateRegion {
            region: "INLET".into()
        }
    );
}

#[test]
fn case_regions_must_match_the_mesh() {
    use RegionKind::{Boundary, Volume};
    let case = ExternalCase::parse(Template::LaminarPipe.document().as_bytes()).unwrap();
    let complete = [
        ("inlet", Boundary),
        ("outlet", Boundary),
        ("wall", Boundary),
        ("fluid", Volume),
    ];
    case.check_regions(&regions(&complete)).unwrap();

    assert_eq!(
        case.check_regions(&regions(&complete[1..])).unwrap_err(),
        CaseError::UnknownRegion {
            region: "inlet".into()
        }
    );
    let with = |extra| {
        let mut entries = complete.to_vec();
        entries.push(extra);
        case.check_regions(&regions(&entries)).unwrap_err()
    };
    assert_eq!(
        with(("leak", Boundary)),
        CaseError::MissingCondition {
            region: "leak".into()
        }
    );
    assert_eq!(
        with(("core", Volume)),
        CaseError::MissingMaterial {
            region: "core".into()
        }
    );
    assert_eq!(
        with(("Wall", Boundary)),
        CaseError::DuplicateRegion {
            region: "Wall".into()
        }
    );
    let mut swapped = complete;
    swapped[2].1 = Volume;
    assert_eq!(
        case.check_regions(&regions(&swapped)).unwrap_err(),
        CaseError::RegionKindMismatch {
            region: "wall".into(),
            expected: Boundary,
            found: Volume
        }
    );
}

#[test]
fn a_load_too_small_to_verify_is_refused() {
    use isogaze_pipeline::{Case, PreparedCase};

    let template = Template::LinearCantilever.document();
    for (force, accepted) in [
        ("1e-9", true),
        ("0.9e-9", false),
        ("1e-200", false),
        ("5e-324", false),
    ] {
        let document = template.replace("-100.0", &format!("-{force}"));
        let external = CaseDocument::parse(document.as_bytes());
        assert_eq!(external.is_ok(), accepted, "{force}: {external:?}");
        if let Err(error) = external {
            assert!(error.to_string().contains("force_n"), "{error}");
        }
        let structured = include_str!("../../../fixtures/phase06/cantilever.json").replace(
            "\"tip_force_n\": 100.0",
            &format!("\"tip_force_n\": {force}"),
        );
        let case: Case = serde_json::from_str(&structured).unwrap();
        assert_eq!(PreparedCase::structured(case).is_ok(), accepted, "{force}");
    }
}
