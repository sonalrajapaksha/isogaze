use isogaze_agent::Agent;
use isogaze_pipeline::draft::{Draft, DraftBudget, create_project};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn project(root: &Path) -> PathBuf {
    let project = root.join("project.json");
    let scope = json!({
        "readable_roots": [root], "writable_roots": [root],
        "allowed_tools": ["part_read", "part_look", "part_start"],
        "budget": {"memory_bytes": 1_073_741_824_u64, "disk_bytes": 268_435_456_u64, "wall_time_ms": 60_000, "concurrent_processes": 1},
        "approval": {"starts_process_requires_approval": false},
    });
    create_project(&project, "Links", &scope).unwrap();
    project
}

fn call(project: &Path, tool: &str, args: Value) -> Result<Value, isogaze_agent::ToolError> {
    let agent = Agent::open(project).unwrap();
    tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(agent.call(tool, args))
        .map(|result| result.data)
}

#[test]
fn a_read_removes_nothing_and_needs_no_lock() {
    let folder = tempfile::tempdir().unwrap();
    let project = project(&folder.path().canonicalize().unwrap());
    let budget = DraftBudget::default();
    drop(Draft::start(&project, "demo", "Hold 50 kg", None, budget).unwrap());
    let draft = Draft::directory(&project, "demo").unwrap();
    let work = draft.join(".work-old");
    fs::create_dir(&work).unwrap();
    fs::remove_file(draft.join("lock")).unwrap();

    let read = call(&project, "part_read", json!({"draft": "demo"})).unwrap();
    assert_eq!(read["request"], "Hold 50 kg");
    assert!(call(&project, "part_look", json!({"draft": "demo"})).is_err());
    assert!(work.is_dir() && !draft.join("lock").exists());

    drop(Draft::start(&project, "demo", "Hold 50 kg", None, budget).unwrap());
    assert!(!work.exists() && draft.join("lock").exists());
}

#[cfg(unix)]
#[test]
fn no_part_tool_follows_a_link_out_of_the_permitted_roots() {
    use std::os::unix::fs::symlink;
    let folder = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let project = project(&folder.path().canonicalize().unwrap());
    let other = Draft::directory(&outside.path().join("project.json"), "demo").unwrap();
    fs::create_dir_all(other.join(".work-old")).unwrap();
    let record = json!({"request": "Private", "state": "running"}).to_string();
    fs::write(other.join("draft.json"), &record).unwrap();
    let drafts = Draft::directory(&project, "demo").unwrap();
    let drafts = drafts.parent().unwrap();
    let refused = |place: &str| {
        for tool in ["part_read", "part_look", "part_start"] {
            let mut args = json!({"draft": "demo"});
            if tool == "part_start" {
                args["request"] = json!("Hold 50 kg");
            }
            let error = call(&project, tool, args).unwrap_err();
            assert!(error.message.contains("link"), "{place} {tool}: {error:?}");
        }
        assert!(other.join(".work-old").is_dir(), "{place}");
        assert!(!other.join("lock").exists(), "{place}");
        assert_eq!(
            fs::read_to_string(other.join("draft.json")).unwrap(),
            record
        );
    };

    symlink(other.parent().unwrap(), drafts).unwrap();
    refused("the folder of all drafts");
    fs::remove_file(drafts).unwrap();
    fs::create_dir(drafts).unwrap();
    symlink(&other, drafts.join("demo")).unwrap();
    refused("the draft");
    fs::remove_file(drafts.join("demo")).unwrap();
    fs::create_dir(drafts.join("demo")).unwrap();
    symlink(other.join("draft.json"), drafts.join("demo/draft.json")).unwrap();
    refused("the record");
}

#[test]
fn an_agent_cannot_waive_the_mesh_check() {
    let folder = tempfile::tempdir().unwrap();
    let project = project(&folder.path().canonicalize().unwrap());
    assert!(
        isogaze_agent::ToolArgs::parse(
            "part_start",
            json!({"draft":"demo","request":"Plate","mesh_decision":{"waived":true}})
        )
        .is_err()
    );
    assert!(
        call(
            &project,
            "part_start",
            json!({"draft":"demo","request":"Plate","mesh_waiver":true})
        )
        .is_err()
    );
    assert!(
        call(
            &project,
            "part_edit",
            json!({"draft":"demo","change":{"solve":true,"mesh_waiver":true}})
        )
        .is_err()
    );
    assert!(call(&project, "part_mesh_check", json!({"waive":true})).is_err());
    assert!(
        serde_json::from_value::<isogaze_pipeline::draft::Change>(
            json!({"solve":true,"mesh_waiver":true})
        )
        .is_err()
    );
}
