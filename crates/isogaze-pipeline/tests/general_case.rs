mod support;

use isogaze_pipeline::{CaseDocument, CaseError, GeneralCase, PreparedCase, SolveError, Template};
use isogaze_verify::Capability;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let name = path.strip_prefix(root).unwrap().to_path_buf();
                found.insert(name, fs::read(path).unwrap());
            }
        }
    }
    found
}

fn solver_input(document: CaseDocument, mesh: Option<&Path>) -> BTreeMap<PathBuf, Vec<u8>> {
    let root = tempfile::tempdir().unwrap();
    let input = root.path().join("input");
    PreparedCase::new(document, mesh, &Default::default())
        .unwrap()
        .write_input(&input)
        .unwrap();
    files(&input)
}

fn assert_same_input_after_conversion(document: &str, mesh: Option<&Path>) {
    let original = CaseDocument::parse(document.as_bytes()).unwrap();
    let converted = original.to_general().unwrap();
    let written = serde_json::to_vec(&converted.case).unwrap();
    let read_again = CaseDocument::parse(&written).unwrap();
    let root = tempfile::tempdir().unwrap();
    let built = converted.mesh.map(|built| {
        let path = root.path().join("mesh.json");
        fs::write(&path, serde_json::to_vec(&built).unwrap()).unwrap();
        path
    });
    let expected = solver_input(original, mesh);
    assert!(!expected.is_empty());
    let found = solver_input(read_again, built.as_deref().or(mesh));
    assert!(expected == found, "the solver input changed");
}

#[test]
fn version_one_cases_give_the_same_solver_input_as_version_three() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase06");
    for file in ["pipe.json", "cantilever.json"] {
        let document = fs::read_to_string(fixtures.join(file)).unwrap();
        assert_same_input_after_conversion(&document, None);
    }
}

#[test]
fn version_two_cases_give_the_same_solver_input_as_version_three() {
    let root = tempfile::tempdir().unwrap();
    let pipe = support::template_pipe_mesh(root.path());
    let beam = root.path().join("beam.inp");
    support::write_deck_mesh(
        &support::beam(1., 0.04, 0.04, 2, 20),
        &beam,
        ["root", "tip", "sides"],
        "beam",
        support::end_or_side(1.),
    );
    let mut uniform: Value = serde_json::from_str(Template::LaminarPipe.document()).unwrap();
    uniform["boundaries"][0]["profile"] = "uniform".into();
    uniform["reference"].take();
    uniform.as_object_mut().unwrap().remove("reference");
    for (document, mesh) in [
        (Template::LaminarPipe.document().to_owned(), &pipe),
        (uniform.to_string(), &pipe),
        (Template::LinearCantilever.document().to_owned(), &beam),
    ] {
        assert_same_input_after_conversion(&document, Some(mesh));
    }
}

fn modes() -> Value {
    json!({
        "version": 3,
        "intent": "Find the lowest frequencies of a clamped beam.",
        "materials": [{
            "name": "steel",
            "density_kg_m3": 7850.0,
            "elastic": {"young_modulus_pa": 2.1e11, "poisson_ratio": 0.3}
        }],
        "bodies": [{"name": "beam", "regions": ["beam"], "material": "steel"}],
        "steps": [{
            "name": "modes",
            "analysis": "frequency",
            "modes": 4,
            "conditions": [
                {"region": "root", "condition": "fixed", "axes": ["x", "y", "z"]},
                {"region": "sides", "condition": "free"}
            ]
        }],
        "outputs": [{
            "name": "first",
            "quantity": "natural_frequency",
            "mode": 1,
            "relative_accuracy": 0.02,
            "expected": {"value": 32.8, "relative_tolerance": 0.02, "source": "Euler-Bernoulli"}
        }]
    })
}

fn edited(edit: impl FnOnce(&mut Value)) -> Result<GeneralCase, CaseError> {
    let mut document = modes();
    edit(&mut document);
    GeneralCase::parse(document.to_string().as_bytes())
}

#[test]
fn a_document_survives_reading_and_writing() {
    let case = edited(|_| {}).unwrap();
    assert_eq!(case.capability(), Capability::NaturalFrequencies);
    assert_eq!(serde_json::to_value(&case).unwrap(), modes());
}

fn heat_step() -> Value {
    json!({
        "name": "heating",
        "analysis": "transient_heat",
        "duration_s": 32.0,
        "time_step_s": 1.0,
        "conditions": [{
            "region": "root",
            "condition": "temperature",
            "temperature_k": 373.15,
            "history": [{"time_s": 0.0, "factor": 0.0}, {"time_s": 32.0, "factor": 1.0}]
        }]
    })
}

#[test]
fn steps_and_materials_decide_the_capability() {
    let steel = |document: &mut Value| -> Value { document["materials"][0].clone() };
    let load = |analysis: Value| {
        let mut step = analysis;
        step["name"] = "load".into();
        step["conditions"] = json!([
            {"region": "root", "condition": "fixed", "axes": ["x", "y", "z"]},
            {"region": "tip", "condition": "pressure", "pressure_pa": 1e6}
        ]);
        step
    };
    let linear = json!({"analysis": "static", "displacement": "small"});
    let large = json!({"analysis": "static", "displacement": "large"});
    let buckling = json!({"analysis": "buckling", "modes": 1});
    for (step, plastic, expected) in [
        (&linear, false, Capability::LinearStaticSolid),
        (&large, false, Capability::LargeDisplacement),
        (&linear, true, Capability::MetalPlasticity),
        (&large, true, Capability::MetalPlasticity),
        (&buckling, false, Capability::LinearBuckling),
    ] {
        let case = edited(|document| {
            document["steps"] = json!([load(step.clone())]);
            document["outputs"] = json!([]);
            if plastic {
                let mut material = steel(document);
                material["plastic"] = json!({
                    "hardening": "isotropic",
                    "curve": [{"plastic_strain": 0.0, "true_stress_pa": 2.5e8}]
                });
                document["materials"][0] = material;
            }
        });
        assert_eq!(case.unwrap().capability(), expected);
    }

    let heat = |document: &mut Value| {
        document["materials"][0]["thermal"] =
            json!({"conductivity_w_m_k": 45.0, "specific_heat_j_kg_k": 460.0});
        document["bodies"][0]["initial_temperature_k"] = 273.15.into();
        document["steps"] = json!([heat_step()]);
        document["outputs"] = json!([]);
    };
    assert_eq!(
        edited(heat).unwrap().capability(),
        Capability::TransientConduction
    );
    let stress = edited(|document| {
        heat(document);
        document["materials"][0]["expansion"] =
            json!({"coefficient_per_k": 1.2e-5, "stress_free_temperature_k": 273.15});
        let mut step = load(linear.clone());
        step["after"] = "heating".into();
        document["steps"].as_array_mut().unwrap().push(step);
    });
    assert_eq!(stress.unwrap().capability(), Capability::ThermalStress);
}

#[test]
fn unsuitable_cases_are_refused_with_the_reason() {
    type Edit = fn(&mut Value);
    let refusals: [(&str, Edit); 16] = [
        ("needs density_kg_m3", |d| {
            d["materials"][0]
                .as_object_mut()
                .unwrap()
                .remove("density_kg_m3");
        }),
        ("uses an unsupported unit, use density_kg_m3", |d| {
            let material = d["materials"][0].as_object_mut().unwrap();
            material.remove("density_kg_m3");
            material.insert("density_g_cm3".into(), 7.85.into());
        }),
        ("refers to brass", |d| {
            d["bodies"][0]["material"] = "brass".into();
        }),
        ("unknown field steps[0].damping", |d| {
            d["steps"][0]["damping"] = 0.1.into();
        }),
        ("a load does not change the frequencies", |d| {
            d["steps"][0]["conditions"][1] =
                json!({"region": "sides", "condition": "pressure", "pressure_pa": 1.0});
        }),
        ("contradict each other", |d| {
            d["steps"][0]["conditions"][1]["region"] = "root".into();
        }),
        ("would ignore yielding", |d| {
            d["materials"][0]["plastic"] = json!({
                "hardening": "isotropic",
                "curve": [{"plastic_strain": 0.0, "true_stress_pa": 2.5e8}]
            });
        }),
        ("true stress that never falls", |d| {
            d["materials"][0]["plastic"] = json!({
                "hardening": "isotropic",
                "curve": [
                    {"plastic_strain": 0.0, "true_stress_pa": 2.5e8},
                    {"plastic_strain": 0.1, "true_stress_pa": 2.0e8}
                ]
            });
        }),
        ("a step has at least two of them", |d| {
            d["steps"][0] = json!({
                "name": "bend", "analysis": "static", "displacement": "large",
                "increments": {"first": 1.0, "smallest": 0.1, "largest": 1.0, "limit": 5},
                "conditions": []
            });
        }),
        ("does not give", |d| d["outputs"][0]["mode"] = 9.into()),
        ("no bonded interaction", |d| {
            let bodies = d["bodies"].as_array_mut().unwrap();
            bodies.push(json!({"name": "other", "regions": ["other"], "material": "steel"}));
        }),
        ("needs a frequency step before it", |d| {
            d["steps"][0] = json!({
                "name": "sweep", "analysis": "harmonic", "from_hz": 1.0, "to_hz": 9.0,
                "points": 5, "damping_ratio": 0.02
            });
        }),
        ("it needs \"after\": \"modes\"", |d| {
            let mut second = d["steps"][0].clone();
            second["name"] = "again".into();
            d["steps"].as_array_mut().unwrap().push(second);
        }),
        ("the step sequence frequency, then frequency", |d| {
            let mut second = d["steps"][0].clone();
            second["name"] = "again".into();
            second["after"] = "modes".into();
            d["steps"].as_array_mut().unwrap().push(second);
        }),
        ("does not use it", |d| {
            d["engine"] = json!({"open_foam": {
                "iterations": 10, "non_orthogonal_correctors": 0,
                "pressure_relaxation": 0.3, "velocity_relaxation": 0.7
            }});
        }),
        ("two bodies are named beam", |d| {
            let copy = d["bodies"][0].clone();
            d["bodies"].as_array_mut().unwrap().push(copy);
        }),
    ];
    for (reason, edit) in refusals {
        let error = edited(edit).expect_err(reason).to_string();
        assert!(error.contains(reason), "{reason}: {error}");
    }
}

#[test]
fn a_large_document_is_read_and_an_excessive_one_refused() {
    let many = edited(|document| {
        let conditions = document["steps"][0]["conditions"].as_array_mut().unwrap();
        conditions.extend(
            (0..2000).map(|index| json!({"region": format!("face{index}"), "condition": "free"})),
        );
    });
    assert_eq!(many.unwrap().steps()[0].conditions.len(), 2002);
    let file = tempfile::NamedTempFile::new().unwrap();
    fs::write(file.path(), " ".repeat((1 << 20) + 1)).unwrap();
    assert!(matches!(
        CaseDocument::read(file.path()),
        Err(SolveError::Case(CaseError::TooLarge { .. }))
    ));
}

#[test]
fn annulus_accepts_tangential_wall_motion_and_refuses_normal_motion() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/capabilities/laminar-flow-general/rotating-annular-couette");
    let mesh = fixture.join("mesh.json");
    let bytes = fs::read(fixture.join("case.json")).unwrap();
    let case = CaseDocument::parse(&bytes).unwrap();
    let rotating = solver_input(case, Some(&mesh));
    let field = std::str::from_utf8(&rotating[Path::new("0/U")]).unwrap();
    assert!(field.contains("inner { type fixedValue; value nonuniform List<vector> 40"));
    let solution = std::str::from_utf8(&rotating[Path::new("system/fvSolution")]).unwrap();
    assert!(solution.contains("pRefCell 0; pRefValue 0;"));

    let mut case: Value = serde_json::from_slice(&bytes).unwrap();
    let conditions = &mut case["steps"][0]["conditions"];
    conditions[0] = json!({"region": "inner", "moving_wall": {"velocity_m_s": [0, 0, 0.01]}});
    let translating = solver_input(
        CaseDocument::parse(case.to_string().as_bytes()).unwrap(),
        Some(&mesh),
    );
    let field = std::str::from_utf8(&translating[Path::new("0/U")]).unwrap();
    assert!(field.contains("(0e0 0e0 1e-2)"));

    case["steps"][0]["conditions"][0]["moving_wall"]["velocity_m_s"] = json!([0.01, 0, 0]);
    let case = CaseDocument::parse(case.to_string().as_bytes()).unwrap();
    assert!(matches!(
        PreparedCase::new(case, Some(&mesh), &Default::default()),
        Err(SolveError::Case(CaseError::UnsuitableRegion { detail, .. })) if detail.contains("tangent")
    ));
}

fn capability_case(case: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/capabilities")
        .join(case)
}

fn deck_of(case: &str) -> String {
    let folder = capability_case(case);
    let document = CaseDocument::parse(&fs::read(folder.join("case.json")).unwrap()).unwrap();
    let files = solver_input(document, Some(&folder.join("mesh.json")));
    String::from_utf8(files[Path::new("beam.inp")].clone()).unwrap()
}

#[test]
fn a_shaking_base_pushes_the_whole_body_the_other_way() {
    let deck = deck_of("harmonic-response/cantilever-titanium-beam-base-excitation");
    let push = "SECTION0,GRAV,1.0000000000e1,-0.0000000000e0,-0.0000000000e0,-1.0000000000e0";
    assert!(deck.contains(push), "{deck}");
}

fn refusal_with_divisions(case: &str, along: [u32; 2], layers: u32) -> String {
    let folder = capability_case(case);
    let mut mesh: Value =
        serde_json::from_slice(&fs::read(folder.join("mesh.json")).unwrap()).unwrap();
    mesh["block"]["divisions"] = json!(along);
    mesh["block"]["layers"][0]["divisions"] = layers.into();
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("mesh.json");
    fs::write(&path, mesh.to_string()).unwrap();
    let document = CaseDocument::parse(&fs::read(folder.join("case.json")).unwrap()).unwrap();
    PreparedCase::new(document, Some(&path), &Default::default())
        .and_then(|case| case.write_input(&root.path().join("input")))
        .expect_err("a mesh that is too coarse")
        .to_string()
}

#[test]
fn a_single_row_of_elements_is_refused_in_a_nonlinear_step() {
    let case = "large-displacement/cantilever-elastica-titanium-alpha4";
    assert!(refusal_with_divisions(case, [20, 1], 1).contains("single row"));
}

#[test]
fn a_moment_on_one_element_over_the_height_is_refused() {
    let case = "large-displacement/cantilever-elastica-tip-moment";
    assert!(refusal_with_divisions(case, [40, 2], 1).contains("one element over the height"));
}

#[test]
fn a_plastic_part_moves_back_slightly_before_its_release() {
    let deck = deck_of("metal-plasticity/uniaxial-tension-unload-steel");
    assert_eq!(deck.matches("*STEP").count(), 3);
    assert!(deck.contains(",1,1,2.0000000000e-3"));
    assert!(deck.contains(",1,1,1.9980000000e-3"));
}
