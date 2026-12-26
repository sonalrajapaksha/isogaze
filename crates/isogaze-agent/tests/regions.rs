use isogaze_agent::{Agent, ErrorCode, ToolResult};
use isogaze_core::{
    graph::CancellationToken,
    project::PreviewProject,
    workflow::{default_project_for_source, open_source},
};
use isogaze_pipeline::{
    Docker, FaceId, FaceOrigins, GeometryDocument, Pipeline, PipelineDocument, ProductStore,
    Region, RegionDocument, SolveError,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

const REPOSITORY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

struct Design {
    folder: tempfile::TempDir,
    project: PathBuf,
}

fn shape(name: &str) -> PathBuf {
    Path::new(REPOSITORY)
        .join("fixtures/phase13/regions")
        .join(name)
}

fn design(new_shape: &str) -> Design {
    let folder = tempfile::tempdir_in(REPOSITORY).unwrap();
    let root = folder.path().canonicalize().unwrap();
    let cube = root.join("cube.vtu");
    fs::copy(
        Path::new(REPOSITORY).join("fixtures/phase-02/f-cube.vtu"),
        &cube,
    )
    .unwrap();
    let project = root.join("project.json");
    default_project_for_source(&open_source(&cube).unwrap(), &project)
        .unwrap()
        .save_atomic(&project)
        .unwrap();
    let write = |name: &str, value: Value| fs::write(root.join(name), value.to_string()).unwrap();
    let regions = [("root", "face-1"), ("tip", "face-2")]
        .map(|(name, face)| Region {
            name: name.into(),
            faces: vec![FaceId(face.into())],
        })
        .to_vec();
    let before = GeometryDocument::read(&shape("cantilever.geometry.json")).unwrap();
    write(
        "regions.json",
        json!(RegionDocument::record(before, FaceOrigins::new(), regions).unwrap()),
    );
    for (from, to) in [("geometry.json", "geometry.json"), ("step", "shape.step")] {
        fs::copy(shape(&format!("{new_shape}.{from}")), root.join(to)).unwrap();
    }
    write(
        "mesh.json",
        json!({
            "version": 1, "geometry": "shape.step", "solver": "calculix", "maximum_size_m": 0.02,
            "boundaries": [{"name": "root", "select": {"by": "region"}}],
            "volumes": [{"name": "beam", "select": {"by": "remaining"}}]
        }),
    );
    fs::copy(
        Path::new(REPOSITORY).join("crates/isogaze-pipeline/templates/linear-cantilever.json"),
        root.join("case.json"),
    )
    .unwrap();
    let mut document: Value = serde_json::from_slice(&fs::read(&project).unwrap()).unwrap();
    document["pipeline"] = json!({
        "version": 1, "mesh": "mesh.json", "case": "case.json",
        "regions": {"record": "regions.json", "geometry": "geometry.json"}
    });
    document["agent_scope"] = json!({
        "readable_roots": [root], "writable_roots": [root],
        "allowed_tools": isogaze_agent::definitions().iter().map(|tool| tool.name).collect::<Vec<_>>(),
        "budget": {"memory_bytes": 8_589_934_592_u64, "disk_bytes": 4_294_967_296_u64, "wall_time_ms": 300_000, "concurrent_processes": 1},
        "approval": {"starts_process_requires_approval": false},
    });
    fs::write(&project, document.to_string()).unwrap();
    Design { folder, project }
}

fn wait(call: impl Future<Output = Value>) -> Value {
    tokio::runtime::Runtime::new().unwrap().block_on(call)
}

async fn complete(agent: &Agent, job: ToolResult) -> Result<Value, String> {
    loop {
        let status = agent
            .call("job_status", json!({"job_id": job.data["job_id"]}))
            .await
            .unwrap();
        match status.data["state"].as_str().unwrap() {
            "running" => tokio::time::sleep(Duration::from_millis(50)).await,
            "completed" => return Ok(status.data["result"]["data"].clone()),
            _ => return Err(status.data["error"].to_string()),
        }
    }
}

fn states(data: &Value, list: &str) -> Vec<String> {
    data[list]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["state"].as_str().unwrap().into())
        .collect()
}

#[test]
fn an_agent_sees_lost_regions_and_only_the_engineer_puts_them_back() {
    let design = design("housing");
    let agent = Agent::open(&design.project).unwrap();
    let entry = wait(async {
        let seen = agent.call("region_read", json!({})).await.unwrap().data;
        assert_eq!(states(&seen, "regions"), ["lost", "lost"]);
        assert_eq!(seen["faces"].as_array().unwrap().len(), seen["all_faces"]);
        let wrong = json!({"regions": {"root": ["face-99"], "tip": ["face-2"]}, "reason": "new"});
        let refused = agent.call("region_propose", wrong).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidInput);
        let half = json!({"regions": {"root": ["face-3"]}, "reason": "new"});
        let refused = agent.call("region_propose", half).await.unwrap_err();
        assert!(
            refused.message.contains("tip is lost"),
            "{}",
            refused.message
        );
        let good = json!({
            "regions": {"root": ["face-3"], "tip": ["face-2"], "bore": ["face-4"]},
            "reason": "The part is a pipe now"
        });
        let entry = agent.call("region_propose", good).await.unwrap().data;
        let seen = agent.call("region_read", json!({})).await.unwrap().data;
        assert_eq!(states(&seen, "regions"), ["lost", "lost"]);
        entry
    });
    let store = ProductStore::new(&design.project);
    let reviewed = store.read().unwrap().entries[0].clone();
    assert_eq!(entry["id"], reviewed.id);
    let record = design.folder.path().join("regions.json");
    let before = fs::read(&record).unwrap();
    let journal = PathBuf::from(format!("{}.agent.jsonl", design.project.display()));
    let aside = design.folder.path().join("aside.jsonl");
    fs::rename(&journal, &aside).unwrap();
    fs::create_dir(&journal).unwrap();
    assert!(store.confirm(&reviewed, "A. Engineer").is_err());
    assert!(store.read().unwrap().entries[0].confirmed.is_none());
    assert_eq!(fs::read(&record).unwrap(), before);
    let left = fs::read_dir(design.folder.path()).unwrap().flatten();
    let left: Vec<_> = left.map(|entry| entry.file_name()).collect();
    assert!(
        !left
            .iter()
            .any(|name| name.to_string_lossy().contains("regions.json.")),
        "{left:?}"
    );
    fs::remove_dir(&journal).unwrap();
    fs::rename(&aside, &journal).unwrap();

    store.confirm(&reviewed, "A. Engineer").unwrap();
    let agent = Agent::open(&design.project).unwrap();
    let seen = wait(async { agent.call("region_read", json!({})).await.unwrap().data });
    assert_eq!(states(&seen, "regions"), ["kept", "kept", "kept"]);
    let record = RegionDocument::read(&design.folder.path().join("regions.json")).unwrap();
    assert_eq!(record.assignments.len(), 3);
    assert!(
        record
            .assignments
            .iter()
            .all(|made| made.engineer == "A. Engineer")
    );
}

#[test]
fn contacts_wait_for_the_engineer_and_the_case_must_treat_them_as_accepted() {
    match Docker::local().and_then(|docker| docker.discover_gmsh(&CancellationToken::default())) {
        Ok(_) => {}
        Err(error @ (SolveError::Unavailable(_) | SolveError::Unsupported(_))) => {
            isogaze_test_support::skip(format!("contact tools: {error}"));
            return;
        }
        Err(error) => panic!("{error}"),
    }
    let design = design("blocks");
    let agent = Agent::open(&design.project).unwrap();
    let found = wait(async {
        let choices = json!({"choices": [{
            "first_body": "body-3", "second_body": "body-1", "model": "bonded", "reason": "Glued"
        }]});
        let job = agent.call("contact_propose", choices).await.unwrap();
        let first = complete(&agent, job).await.unwrap();
        let job = agent.call("contact_propose", json!({})).await.unwrap();
        let again = complete(&agent, job).await.unwrap();
        assert_eq!(again["proposed"], json!([]));
        first
    });
    assert_eq!(
        found["proposed"],
        json!(["contact-1", "contact-2", "contact-3"])
    );
    let models: Vec<&str> = found["contacts"]["contacts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|view| view["contact"]["model"].as_str().unwrap())
        .collect();
    assert_eq!(models, ["bonded", "bonded", "contact"]);

    let store = ProductStore::new(&design.project);
    let solvable = || {
        let raw = fs::read_to_string(&design.project).unwrap();
        let project = PreviewProject::from_json(&raw).unwrap();
        let document = PipelineDocument::of_project(&project).unwrap().unwrap();
        Pipeline::new(&document, design.folder.path())
            .unwrap()
            .require_solvable_contacts(&project)
            .map_err(|error| error.to_string())
    };
    assert_eq!(solvable(), Ok(()));
    let entry = |index: usize| store.read().unwrap().entries[index].clone();
    store.confirm(&entry(2), "A. Engineer").unwrap();
    let refusal = solvable().unwrap_err();
    assert!(
        refusal.contains("contact-3") && refusal.contains("no frictionless or friction contact"),
        "{refusal}"
    );
    store
        .withdraw(&entry(2), "A. Engineer", "They are welded")
        .unwrap();
    assert_eq!(solvable(), Ok(()));
    store.confirm(&entry(0), "A. Engineer").unwrap();
    assert!(solvable().unwrap_err().contains("no bonded interaction"));
    let glued = &found["contacts"]["contacts"][0]["contact"];
    let bodies = json!([glued["first_body"], glued["second_body"]]);
    let case = json!({
        "version": 3,
        "intent": "Two glued blocks",
        "materials": [{"name": "steel", "elastic": {"young_modulus_pa": 210e9, "poisson_ratio": 0.3}}],
        "bodies": [
            {"name": bodies[0], "regions": ["one"], "material": "steel"},
            {"name": bodies[1], "regions": ["two"], "material": "steel"},
        ],
        "interactions": [{"kind": "bonded", "bodies": bodies}],
        "steps": [{
            "name": "press", "analysis": "static", "displacement": "small",
            "conditions": [
                {"region": "foot", "condition": "fixed", "axes": ["x", "y", "z"]},
                {"region": "head", "condition": "surface_force", "force_n": [0.0, 0.0, -10.0]},
            ],
        }],
    });
    fs::write(design.folder.path().join("case.json"), case.to_string()).unwrap();
    assert!(solvable().unwrap_err().contains("does not join the bodies"));
    let mesh = design.folder.path().join("mesh.json");
    let mut request: Value = serde_json::from_slice(&fs::read(&mesh).unwrap()).unwrap();
    request["joins_bodies"] = json!(true);
    fs::write(&mesh, request.to_string()).unwrap();
    assert_eq!(solvable(), Ok(()));
    request["joins_bodies"] = json!(false);
    fs::write(&mesh, request.to_string()).unwrap();
    let mut tied = case;
    tied["interactions"] = json!([{
        "kind": "contact", "name": "glue", "bodies": bodies,
        "surfaces": ["one_top", "two_foot"], "behaviour": "bonded",
    }]);
    let path = design.folder.path().join("case.json");
    fs::write(&path, tied.to_string()).unwrap();
    assert_eq!(solvable(), Ok(()));
    tied["interactions"][0]["behaviour"] = json!("frictionless");
    fs::write(&path, tied.to_string()).unwrap();
    assert!(solvable().unwrap_err().contains("no bonded interaction"));

    let agent = Agent::open(&design.project).unwrap();
    let seen = wait(async { agent.call("contact_read", json!({})).await.unwrap().data });
    assert_eq!(
        states(&seen, "contacts"),
        ["accepted", "proposed", "refused"]
    );
    fs::copy(
        shape("housing.step"),
        design.folder.path().join("shape.step"),
    )
    .unwrap();
    assert!(solvable().unwrap_err().contains("the shape changed"));
}
