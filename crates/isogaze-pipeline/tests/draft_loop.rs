use isogaze_core::graph::CancellationToken;
use isogaze_pipeline::{
    Docker, Limit, MeshJob, ProductDraft, ProductStore, ProposalStore, Requirement, SolveError,
    SolveLimits, Submitter,
    draft::{Change, Draft, DraftBudget, Outcome, Setup, create_project},
};
use serde_json::{Value, json};
use std::{fs, path::Path};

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
    let request = "A wall bracket for 50 kg on four M6 bolts";
    let mut draft = Draft::start(&project, "bracket", request, Some(setup()), budget).unwrap();
    let step = |draft: &mut Draft, value: Value| -> Result<Outcome, SolveError> {
        draft.edit(&change(value), &docker, SolveLimits::DEFAULT, &token)
    };

    let flat = match step(&mut draft, flat_arm()) {
        Err(SolveError::Unavailable(error)) => {
            isogaze_test_support::skip(format!("draft loop: {error}"));
            return;
        }
        flat => flat.unwrap().iteration.result,
    };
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
            "mesh_size_mm": 5.0,
            "parameters": {"rib": {"unit": "mm", "min": 3.0, "max": 12.0, "value": 6.0}},
            "features": [
                {"name": "rib", "source": "outline = Polyline((0, 10 - arm / 2), (72, 10 - arm / 2), (72, 10 - arm - 4), (plate / 2, -36), (0, -36), close=True)\npart += extrude(Plane.XZ * make_face(outline), amount=rib / 2, both=True)"},
                {"name": "rounding", "source": "corners = [edge for edge in part.edges().filter_by(Axis.Y) if abs(edge.center().X - plate) < 0.01 and abs(edge.center().Z - 10) < 0.01]\npart = fillet(corners, 4)"},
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
}
