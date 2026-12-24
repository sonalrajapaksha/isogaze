use std::{
    fs,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use isogaze_agent::{Agent, ErrorCode, ToolResult};
use isogaze_core::workflow::{default_project_for_source, open_source};
use serde_json::{Value, json};

async fn complete(agent: &Agent, job: ToolResult) -> Value {
    for _ in 0..1000 {
        let status = agent
            .call("job_status", json!({"job_id":job.data["job_id"]}))
            .await
            .unwrap();
        match status.data["state"].as_str().unwrap() {
            "running" => tokio::time::sleep(Duration::from_millis(2)).await,
            "completed" => return status.data["result"]["data"].clone(),
            _ => panic!("{}", status.data),
        }
    }
    panic!("job did not finish")
}

#[test]
fn fixture_tools_return_summary_values_and_journal_requests() {
    let root = std::env::temp_dir().join(format!(
        "isogaze-agent-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&root).unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02");
    let cube = root.join("cube.vtu");
    fs::copy(fixtures.join("f-cube.vtu"), &cube).unwrap();
    let project = root.join("project.json");
    default_project_for_source(&open_source(&cube).unwrap(), &project)
        .unwrap()
        .save_atomic(&project)
        .unwrap();
    let mut document: Value = serde_json::from_slice(&fs::read(&project).unwrap()).unwrap();
    document["agent_scope"] = json!({
        "readable_roots":[root,fixtures],
        "writable_roots":[root],
        "allowed_tools":isogaze_agent::definitions().iter().map(|tool|tool.name).collect::<Vec<_>>(),
        "budget":{"memory_bytes":536870912_u64,"disk_bytes":16777216,"wall_time_ms":30000,"concurrent_processes":2},
        "approval":{"starts_process_requires_approval":true},
    });
    fs::write(&project, document.to_string()).unwrap();
    let agent = Agent::open(&project).unwrap();
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        for (name,args,key,expected) in [
            ("catalog_inspect",json!({"path":cube}),"point_count",8),
            ("dataset_validate",json!({"path":cube}),"cell_count",1),
            ("operator_slice",json!({"path":cube,"field":"pressure","normal":[0,0,1],"offset":0.5}),"polygon_count",1),
            ("operator_contour",json!({"path":cube,"field":"pressure","isovalue":135}),"polygon_count",1),
            ("operator_threshold",json!({"path":cube,"field":"pressure","minimum":130,"maximum":140}),"selected_count",1),
            ("operator_probe",json!({"path":cube,"point":[0.5,0.5,0.5]}),"cell_index",0),
            ("operator_surface",json!({"path":cube}),"boundary_faces",6),
            ("project_read",json!({}),"schema_version",1),
        ] {
            assert_eq!(agent.call(name,args).await.unwrap().data[key],expected,"{name}");
        }
        let job = agent.call("field_stats",json!({"path":cube,"field":"pressure"})).await.unwrap();
        assert_eq!(complete(&agent,job).await["count"],8);
        let job = agent.call("series_history",json!({"path":fixtures.join("time-series/f-time.pvd"),"field":"pressure","point":[0.5,0.5,0.5]})).await.unwrap();
        assert_eq!(complete(&agent,job).await["samples"].as_array().unwrap().len(),3);
        let job = agent.call("export_result",json!({"destination":root.join("slice.csv"),"format":"slice_csv"})).await.unwrap();
        assert_eq!(complete(&agent,job).await["status"],"exported");
        assert!(root.join("slice.csv").is_file());
        let chain = agent.call("operator_chain",json!({"path":cube,"steps":[
            {"operation":{"kind":"slice","field":"pressure","normal":[0,0,1],"offset":0.5}},
            {"operation":{"kind":"contour","field":"pressure","value":135}},
            {"operation":{"kind":"surface"},"input":0}
        ]})).await.unwrap();
        let steps = chain.data["steps"].as_array().unwrap();
        assert_eq!((&steps[1]["filter"],&steps[1]["cell_count"]),(&json!("contour"),&json!(2)));
        assert_eq!(steps[2]["result"]["boundary_faces"],6);
        let partial = agent.call("operator_chain", json!({"path":cube,"steps":[
            {"operation":{"kind":"contour","field":"absent","value":135}},
            {"operation":{"kind":"surface"}},
            {"operation":{"kind":"surface"},"input":0}
        ]})).await.unwrap();
        let steps = partial.data["steps"].as_array().unwrap();
        assert_eq!(steps[0]["result"]["status"], "failed");
        assert!(steps[0]["result"]["reason"].as_str().unwrap().contains("absent"));
        assert_eq!(steps[1]["result"]["status"], "skipped");
        assert_eq!(steps[1]["result"]["input_step"], 1);
        assert_eq!(steps[2]["result"]["boundary_faces"], 6);
        let later = agent.call("operator_chain",json!({"path":cube,"steps":[{"operation":{"kind":"surface"},"input":3}]})).await.unwrap_err();
        assert_eq!(later.code,ErrorCode::InvalidInput);
        let registry = agent.call("capability_list",json!({})).await.unwrap();
        assert!(registry.data["capabilities"].as_array().unwrap().iter().any(|entry| entry["id"]=="linear-static-solid"));
        let draft = json!({"draft":{"requirement":{"quantity":"tip_displacement_m","unit":"m","limit":{"at_most":0.003},"load_case":"full load","safety_factor":1.5,"source":"specification"}}});
        let proposed = agent.call("product_propose",draft).await.unwrap();
        assert_eq!((&proposed.data["id"],proposed.data.get("confirmed")),(&json!("requirement-1"),None));
        let forged = json!({"draft":{"assumption":{"statement":"a","reason":"b","effect":"c","confirmed":{"engineer":"x","at":"now"}}}});
        assert_eq!(agent.call("product_propose",forged).await.unwrap_err().code,ErrorCode::InvalidInput);
        let claim = agent.call("product_propose",json!({"draft":{"claim":{"requirement":"requirement-1"}}})).await.unwrap_err();
        assert!(claim.message.contains("has not confirmed"),"{}",claim.message);
        assert_eq!(agent.call("product_read",json!({})).await.unwrap().data["entries"].as_array().unwrap().len(),1);
        let bad = agent.call("operator_slice",json!({"path":cube})).await.unwrap_err();
        assert_eq!(bad.code,ErrorCode::InvalidInput);
    });
    let journal = fs::read_to_string(root.join("project.json.agent.jsonl")).unwrap();
    assert!(journal.contains("\"decision\":\"allowed\""));
    assert!(journal.contains("\"decision\":\"refused\""));
    fs::remove_dir_all(root).unwrap();
}
