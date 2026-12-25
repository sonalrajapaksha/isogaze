use isogaze_core::{graph::CancellationToken, project::PreviewProject};
use isogaze_pipeline::{
    Docker, Limit, MeshJob, Pipeline, PipelineDocument, ProductDraft, ProductStore, ProposalStore,
    Requirement, SolveError, SolveLimits, StageStore, Submitter,
    draft::{Change, Draft, DraftBudget, Outcome, Setup, create_project},
};
use serde_json::{Value, json};
use std::{fs, num::NonZeroU64, path::Path, time::Duration};

fn limits() -> SolveLimits {
    SolveLimits {
        memory_bytes: NonZeroU64::new(1 << 30).unwrap(),
        wall_time: Duration::from_secs(600),
        ..SolveLimits::DEFAULT
    }
}

fn docker() -> Option<Docker> {
    match Docker::local().and_then(|docker| {
        docker.discover_gmsh(&CancellationToken::default())?;
        Ok(docker)
    }) {
        Ok(docker) => Some(docker),
        Err(error @ (SolveError::Unavailable(_) | SolveError::Unsupported(_))) => {
            isogaze_test_support::skip(format!("draft loop: {error}"));
            None
        }
        Err(error) => panic!("{error}"),
    }
}

fn setup() -> Setup {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/products/bracket/setup.json");
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn require(project: &Path, quantity: &str, unit: &str, limit: f64, safety_factor: f64) {
    let requirement = Requirement {
        quantity: quantity.into(),
        unit: unit.into(),
        limit: Limit::AtMost(limit),
        load_case: "50 kg at 80 mm from the wall".into(),
        safety_factor,
        source: "the request".into(),
    };
    ProductStore::new(project)
        .propose(ProductDraft::Requirement(requirement), "test")
        .unwrap();
}

fn run_design(project: &Path) -> f64 {
    let loaded = PreviewProject::load_safe(project).unwrap();
    let document = PipelineDocument::of_project(&loaded.project)
        .unwrap()
        .unwrap();
    let pipeline = Pipeline::new(&document, project.parent().unwrap()).unwrap();
    let store = StageStore::open(&StageStore::path_for(project)).unwrap();
    let run = pipeline
        .run(
            Docker::local,
            &store,
            |_, _| Ok(None),
            &CancellationToken::default(),
            |_| {},
        )
        .unwrap();
    let evidence = serde_json::to_value(&run.result.solution.evidence).unwrap();
    evidence["maximum_displacement_m"].as_f64().unwrap()
}

fn change(value: Value) -> Change {
    serde_json::from_value(value).unwrap()
}

fn flat_arm() -> Value {
    json!({
        "reason": "Start with a plate and a flat arm",
        "solve": true,
        "mesh_size_mm": 5.0,
        "parameters": {
            "plate": {"unit": "mm", "min": 3.0, "max": 12.0, "value": 6.0},
            "arm": {"unit": "mm", "min": 3.0, "max": 12.0, "value": 5.0},
        },
        "features": [
            {"name": "plate", "source": "part = Pos(plate / 2, 0, 0) * Box(plate, 60, 80)"},
            {"name": "arm", "source": "part += Pos(47.5, 0, 10 - arm / 2) * Box(95, 30, arm)"},
            {"name": "holes", "source": "for y in (-20, 20):\n    for z in (-30, 30):\n        part -= Pos(0, y, z) * Rot(0, 90, 0) * Cylinder(3.3, 60)\npart -= Pos(80, 0, 10) * Cylinder(5, 30)"},
        ],
        "regions": {"top": "part.faces().sort_by(Axis.Z)[-1]"},
    })
}

#[test]
fn a_scripted_loop_takes_a_failing_bracket_to_one_proposal() {
    let Some(docker) = docker() else { return };
    let folder = tempfile::tempdir().unwrap();
    let project = folder.path().canonicalize().unwrap().join("project.json");
    create_project(&project, "Wall bracket", &json!({})).unwrap();
    require(&project, "stress_outside_support_zone_pa", "Pa", 276e6, 2.0);
    require(&project, "maximum_displacement_m", "m", 0.001, 1.0);
    let before = fs::read(folder.path().join("design/shape.part")).unwrap();
    let token = CancellationToken::default();
    let budget = DraftBudget {
        iterations: 5,
        solve_ms: 600_000,
    };
    isogaze_pipeline::draft::MeshDecision::record(
        &project,
        true,
        "Test engineer",
        "Separate bench comparison",
    )
    .unwrap();
    let request = "A wall bracket for 50 kg on four M6 bolts";
    let mut draft = Draft::start(&project, "bracket", request, Some(setup()), budget).unwrap();
    let step = |draft: &mut Draft, value: Value| -> Result<Outcome, SolveError> {
        draft.edit(&change(value), &docker, limits(), &token)
    };

    let flat = match step(&mut draft, flat_arm()) {
        Err(SolveError::Unavailable(error)) => {
            isogaze_test_support::skip(format!("draft loop: {error}"));
            return;
        }
        flat => flat.unwrap().iteration.result,
    };
    assert!(flat["asked"]["accuracy"].is_null());
    println!("{flat:#}");
    assert_eq!(flat["solved"], true);
    assert_eq!(flat["meets_requirements"], false);
    assert!(flat["margin"].as_f64().unwrap() < 0.);
    assert!(flat["worst"]["why"].as_str().unwrap().contains("arm"));

    let moved = step(
        &mut draft,
        json!({"reason": "Bring the load closer", "features": [{"name": "holes", "source": "part -= Pos(60, 0, 10) * Cylinder(5, 30)"}]}),
    )
    .unwrap()
    .iteration
    .result;
    assert!(
        moved["error"]
            .as_str()
            .unwrap()
            .contains("cannot move a load"),
        "{moved}"
    );
    let refused = draft
        .finish(0, "Try it", Submitter::new("test", 1))
        .unwrap_err();
    assert!(refused.to_string().contains("does not meet"), "{refused}");

    let ribbed = step(
        &mut draft,
        json!({
            "reason": "The arm bends at the plate. A rib under it adds height there",
            "undo": 0,
            "solve": true,
            "parameters": {"rib": {"unit": "mm", "min": 3.0, "max": 12.0, "value": 6.0}},
            "features": [
                {"name": "rib", "source": "outline = Polyline((0, 10 - arm / 2), (72, 10 - arm / 2), (72, 10 - arm - 4), (plate / 2, -36), (0, -36), close=True)\npart += extrude(Plane.XZ * make_face(outline), amount=rib / 2, both=True)"},
                {"name": "rounding", "source": "around = [edge for edge in part.edges() if abs(edge.center().X - plate) < 0.01 and edge.bounding_box().size.X < 0.01 and abs(edge.center().Y) < 15.01 and -36 < edge.center().Z < 10.01]\npart = fillet(around, 3)"},
            ],
        }),
    )
    .unwrap()
    .iteration
    .result;
    println!("{ribbed:#}");
    assert_eq!(ribbed["meets_requirements"], true);

    let proposal = draft
        .finish(2, "A rib carries the bending", Submitter::new("test", 1))
        .unwrap();
    assert!(
        proposal
            .rationale
            .lines()
            .next()
            .unwrap()
            .contains("MESH CHECK WAIVED by Test engineer")
    );
    println!("{}", proposal.rationale);
    assert_eq!(
        fs::read(folder.path().join("design/shape.part")).unwrap(),
        before,
        "a draft must not touch the design"
    );
    assert!(step(&mut draft, flat_arm()).is_err());
    drop(draft);

    let store = ProposalStore::new(&project).unwrap();
    store.approve(&proposal, "A. Engineer", None).unwrap();
    MeshJob::read(&folder.path().join("design/mesh.json")).unwrap();
    let next = Draft::start(&project, "lighter", "Make it lighter", None, budget).unwrap();
    let start = next.record.start.as_ref().unwrap();
    assert!(start.from_design);
    assert_eq!(start.part.features.len(), 5);

    let drafted = ribbed["requirements"]
        .as_array()
        .unwrap()
        .iter()
        .find(|judged| judged["quantity"] == "maximum_displacement_m")
        .and_then(|judged| judged["value"].as_f64())
        .unwrap();
    let sag = run_design(&project);
    assert!(
        (sag - drafted).abs() < 1e-3 * drafted,
        "draft {drafted} m, pipeline {sag} m"
    );
}

#[test]
fn a_region_on_another_face_stops_the_iteration_until_the_agent_chooses_it() {
    let Some(docker) = docker() else { return };
    let folder = tempfile::tempdir().unwrap();
    let project = folder.path().canonicalize().unwrap().join("project.json");
    create_project(&project, "Wall bracket", &json!({})).unwrap();
    require(&project, "maximum_displacement_m", "m", 0.001, 1.0);
    let token = CancellationToken::default();
    let budget = DraftBudget::default();
    let mut draft = Draft::start(&project, "faces", "A bracket", Some(setup()), budget).unwrap();
    let mut step = |value: Value| -> Result<Value, SolveError> {
        let outcome = draft.edit(&change(value), &docker, limits(), &token)?;
        println!("{:#}", outcome.iteration.result);
        Ok(outcome.iteration.result)
    };
    let mut first = flat_arm();
    first["solve"] = json!(false);
    let first = match step(first) {
        Err(SolveError::Unavailable(error)) => {
            isogaze_test_support::skip(format!("draft regions: {error}"));
            return;
        }
        first => first.unwrap(),
    };
    assert!(first["error"].is_null() && first["region_state"].is_null());

    let thicker = step(json!({"reason": "Stiffen the arm", "values": {"arm": 8.0}})).unwrap();
    assert_eq!(thicker["region_state"], json!({"top": "kept"}));

    let mast = json!({"name": "mast", "source": "part += Pos(40, 0, 30) * Box(10, 30, 60)"});
    let stopped = step(json!({"reason": "Add a mast", "features": [mast]})).unwrap();
    let error = stopped["error"].as_str().unwrap();
    assert!(
        error.contains("top: its expression gives") && error.contains("give the same regions"),
        "{error}"
    );

    let top = json!({"top": "part.faces().sort_by(Axis.Z)[-1]"});
    let chosen = step(json!({"reason": "The mast carries the lamp", "regions": top})).unwrap();
    assert_eq!(chosen["region_state"], json!({"top": "assigned"}));
    let assigned = &chosen["regions_assigned"][0];
    assert_eq!(assigned["reason"], "The mast carries the lamp");
    assert_ne!(assigned["old_faces"], assigned["new_faces"]);

    let holes = "for y in (-20, 20):\n    for z in (-30, 30):\n        part -= Pos(0, y, z) * Rot(0, 90, 0) * Cylinder(3.3, 60)\npart -= Pos(77, 0, 10) * Cylinder(5, 30)";
    let moved = step(json!({
        "reason": "Bring the load closer",
        "features": [{"name": "holes", "source": holes}],
    }))
    .unwrap();
    let error = moved["error"].as_str().unwrap();
    assert!(
        error.contains("cannot move a load")
            && error.contains("moved its centre by (-3.000, 0.000, 0.000) mm"),
        "{error}"
    );

    let back = step(json!({"reason": "Leave the load", "undo": 1})).unwrap();
    assert_eq!(back["region_state"], json!({"top": "kept"}));
}

#[test]
fn two_mated_parts_share_the_load_like_the_hand_calculation() {
    let Some(docker) = docker() else { return };
    let folder = tempfile::tempdir().unwrap();
    let project = folder.path().canonicalize().unwrap().join("project.json");
    create_project(&project, "Column", &json!({})).unwrap();
    require(&project, "maximum_displacement_m", "m", 1e-5, 1.0);
    let material = |name: &str, density: f64, modulus: f64| {
        json!({
            "name": name,
            "density_kg_m3": density,
            "elastic": {"young_modulus_pa": modulus, "poisson_ratio": 0.0},
        })
    };
    let setup = serde_json::from_value(json!({
        "case": {
            "version": 3,
            "intent": "A force of 4 kN presses a steel block with an aluminium block on it",
            "materials": [material("steel", 7850., 210e9), material("aluminium", 2700., 70e9)],
            "bodies": [
                {"name": "lower", "regions": ["lower"], "material": "steel"},
                {"name": "upper", "regions": ["upper"], "material": "aluminium"},
            ],
            "interactions": [{"kind": "bonded", "bodies": ["lower", "upper"]}],
            "steps": [{
                "name": "press",
                "analysis": "static",
                "displacement": "small",
                "conditions": [
                    {"region": "foot", "condition": "fixed", "axes": ["x", "y", "z"]},
                    {"region": "head", "condition": "surface_force", "force_n": [0.0, 0.0, -4000.0]},
                ],
            }],
        },
        "interfaces": {
            "foot": [{"centre_mm": [0.0, 0.0, 0.0], "direction": [0.0, 0.0, -1.0]}],
            "head": [{"centre_mm": [0.0, 0.0, 60.0], "direction": [0.0, 0.0, 1.0]}],
        },
        "support_zone_mm": 2.0,
    }))
    .unwrap();
    let token = CancellationToken::default();
    let budget = DraftBudget::default();
    let mut draft = Draft::start(&project, "column", "A column", Some(setup), budget).unwrap();
    let source = "lower = Pos(0, 0, 15) * Box(20, 20, 30)\nupper = Box(20, 20, 30)\nassembly = Assembly()\nassembly.add('lower', lower)\nassembly.add('upper', upper)\nassembly.face_to_face('upper', upper.faces().sort_by(Axis.Z)[0], 'lower', lower.faces().sort_by(Axis.Z)[-1])\npart = assembly.compound()";
    let built = draft.edit(
        &change(json!({"reason": "Stack two blocks", "source": source, "solve": true, "mesh_size_mm": 5.0})),
        &docker,
        limits(),
        &token,
    );
    let result = match built {
        Err(SolveError::Unavailable(error)) => {
            isogaze_test_support::skip(format!("column: {error}"));
            return;
        }
        built => built.unwrap().iteration.result,
    };
    let shortening = 10e6 * 0.03 * (1. / 210e9 + 1. / 70e9);
    let value = result["value"]
        .as_f64()
        .unwrap_or_else(|| panic!("{result:#}"));
    assert!((value - shortening).abs() < 1e-4 * shortening, "{result:#}");
    let stress = result["worst"]["von_mises_pa"].as_f64().unwrap();
    assert!((stress - 10e6).abs() < 1e4, "{result:#}");

    let little_memory = SolveLimits {
        memory_bytes: NonZeroU64::new(288 << 20).unwrap(),
        ..limits()
    };
    let small_elements = draft
        .edit(
            &change(json!({"reason": "Use small elements", "solve": true, "mesh_size_mm": 2.0})),
            &docker,
            little_memory,
            &token,
        )
        .unwrap()
        .iteration
        .result;
    let value = small_elements["value"]
        .as_f64()
        .unwrap_or_else(|| panic!("{small_elements:#}"));
    assert!(
        (value - shortening).abs() < 1e-4 * shortening,
        "{small_elements:#}"
    );
    let mass = result["mass"].as_f64().unwrap();
    assert!((mass - 12e-6 * (7850. + 2700.)).abs() < 1e-9, "{result:#}");
}
