#![cfg(unix)]

mod mcp;

use isogaze_pipeline::{Docker, ProposalState, ProposalStore, SolveError, Solver};
use mcp::{SOLVER_TEST_MEMORY_BUDGET_BYTES, solver_available};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    time::Duration,
};

const TEST_ENGINEER: &str = "Automated test";
const TEST_REASON: &str = "Test decision, not an engineer approval for 08D";
const DECIDED_AGAINST: i32 = 3;
const QUANTITIES_ONLY: i32 = 3;

static CONTAINERS: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Study {
    name: &'static str,
    mesh: &'static str,
    other_mesh: (&'static str, Value),
    root: tempfile::TempDir,
}

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    command.env(
        "ISOGAZE_MEMORY_BUDGET_BYTES",
        SOLVER_TEST_MEMORY_BUDGET_BYTES,
    );
    command
}

fn isogaze(arguments: &[&Path]) {
    let status = command(env!("CARGO_BIN_EXE_isogaze"))
        .args(arguments)
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "{arguments:?}");
}

fn compare(reference: &Path, other: &Path) -> Output {
    Command::new("python3")
        .arg(repository().join("tools/compare_results.py"))
        .args([reference, other])
        .output()
        .unwrap()
}

impl Study {
    fn new(name: &'static str, mesh: &'static str, other_mesh: (&'static str, Value)) -> Self {
        let study = Self {
            name,
            mesh,
            other_mesh,
            root: tempfile::tempdir().unwrap(),
        };
        let prepared = command("python3")
            .arg(repository().join("studies/prepare.py"))
            .arg(name)
            .arg(study.path("work"))
            .args(["--isogaze", env!("CARGO_BIN_EXE_isogaze")])
            .status()
            .unwrap();
        assert!(prepared.success());
        study
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn agent(&self) -> Child {
        command("python3")
            .arg(repository().join("studies/agent.py"))
            .arg(self.name)
            .arg(self.path("work/project.json"))
            .args(["--isogaze", env!("CARGO_BIN_EXE_isogaze")])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn drive(&self, decide: impl Fn(&ProposalStore, &isogaze_pipeline::Proposal)) -> Output {
        let store = ProposalStore::new(&self.path("work/project.json")).unwrap();
        let mut agent = self.agent();
        while agent.try_wait().unwrap().is_none() {
            for proposal in store.list().unwrap().proposals {
                if proposal.status == ProposalState::Pending {
                    decide(&store, &proposal);
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let output = agent.wait_with_output().unwrap();
        println!("{}", String::from_utf8_lossy(&output.stdout));
        eprintln!("{}", String::from_utf8_lossy(&output.stderr));
        output
    }

    fn design(&self) -> Vec<Vec<u8>> {
        let mut files: Vec<_> = fs::read_dir(self.path("work/design"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        files.sort();
        files.iter().map(|path| fs::read(path).unwrap()).collect()
    }

    fn complete(&self) {
        let before = self.design();
        let rejected = self.drive(|store, proposal| {
            store
                .reject(&proposal.id, TEST_ENGINEER, TEST_REASON)
                .unwrap();
        });
        assert_eq!(rejected.status.code(), Some(DECIDED_AGAINST));
        assert_eq!(self.design(), before);

        let approved = self.drive(|store, proposal| {
            store
                .approve(proposal, TEST_ENGINEER, Some(TEST_REASON))
                .unwrap();
        });
        assert!(approved.status.success());
        let store = ProposalStore::new(&self.path("work/project.json")).unwrap();
        let states: Vec<_> = store
            .list()
            .unwrap()
            .proposals
            .iter()
            .map(|proposal| proposal.status.name())
            .collect();
        assert_eq!(states, ["rejected", "applied", "applied", "applied"]);
        for step in 0..=3 {
            let result = self.result(step);
            assert_eq!(result["verification_verdict"], "pass", "step {step}");
        }
        self.require_tools_without_decisions();
        self.reproduce();
    }

    fn require_comparison(&self, result: &Path, expected: i32) {
        let output = compare(&self.path("work/results/step-3.json"), result);
        println!("{}", String::from_utf8_lossy(&output.stdout));
        assert_eq!(output.status.code(), Some(expected));
    }

    fn result(&self, step: usize) -> Value {
        let path = self.path(&format!("work/results/step-{step}.json"));
        serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
    }

    fn require_tools_without_decisions(&self) {
        let journal = fs::read_to_string(self.path("work/project.json.agent.jsonl")).unwrap();
        for row in journal.lines() {
            let row: Value = serde_json::from_str(row).unwrap();
            if row["actor"] != "engineer"
                && let Some(tool) = row["tool"].as_str()
            {
                assert!(
                    ["proposal_submit", "proposal_status", "verify_report"].contains(&tool),
                    "{row}"
                );
                assert_ne!(row["decision"], "refused", "{row}");
            }
        }
    }

    fn reproduce(&self) {
        let second = self.path("second");
        fs::create_dir_all(second.join("design")).unwrap();
        for name in ["project.json", "placeholder.vtu"] {
            fs::copy(self.path("work").join(name), second.join(name)).unwrap();
        }
        for entry in fs::read_dir(self.path("work/design")).unwrap() {
            let entry = entry.unwrap();
            fs::copy(entry.path(), second.join("design").join(entry.file_name())).unwrap();
        }
        let result = second.join("result.json");
        let project = second.join("project.json");
        isogaze(&[Path::new("run"), &project, Path::new("--out"), &result]);
        self.require_comparison(&result, 0);

        let approved_mesh = self
            .path("work/project.json.stages/mesh/export")
            .join(self.mesh);
        let solved = second.join("approved-mesh.json");
        isogaze(&[
            Path::new("solve"),
            &second.join("design/case.json"),
            Path::new("--mesh"),
            &approved_mesh,
            Path::new("--out"),
            &solved,
        ]);
        self.require_comparison(&solved, 0);

        let request = second.join("design/mesh.json");
        let mut mesh: Value = serde_json::from_slice(&fs::read(&request).unwrap()).unwrap();
        *mesh.pointer_mut(self.other_mesh.0).unwrap() = self.other_mesh.1.clone();
        fs::write(&request, mesh.to_string()).unwrap();
        let remeshed = second.join("other-mesh.json");
        isogaze(&[Path::new("run"), &project, Path::new("--out"), &remeshed]);
        self.require_comparison(&remeshed, QUANTITIES_ONLY);

        let approved = self.path("work/results/step-3.json");

        let mut changed: Value = serde_json::from_slice(&fs::read(&result).unwrap()).unwrap();
        let dataset = &mut changed["dataset"];
        let values = if dataset["solved_cells"].is_object() {
            &mut dataset["solved_cells"]["p"]
        } else {
            &mut dataset["fields"][0]["values"]
        };
        let largest = values
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_f64)
            .fold(0., |largest: f64, value| largest.max(value.abs()));
        values[0] = json!(values[0].as_f64().unwrap() + 3e-5 * largest);
        fs::write(&result, changed.to_string()).unwrap();
        assert_eq!(compare(&approved, &result).status.code(), Some(1));
        let earlier = self.path("work/results/step-2.json");
        assert_eq!(compare(&approved, &earlier).status.code(), Some(1));
    }
}

fn tools_available(solver: Solver) -> bool {
    match Docker::local().and_then(|docker| docker.discover_gmsh(&Default::default())) {
        Ok(_) => solver_available(solver),
        Err(error @ (SolveError::Unavailable(_) | SolveError::Unsupported(_))) => {
            isogaze_test_support::skip(format!("Docker gmsh test: {error}"));
            false
        }
        Err(error) => panic!("{error}"),
    }
}

#[test]
fn an_external_agent_completes_the_cantilever_study() {
    let _containers = CONTAINERS.lock().unwrap_or_else(|error| error.into_inner());
    if tools_available(Solver::Calculix) {
        Study::new("cantilever", "mesh.inp", ("/maximum_size_m", json!(0.0145))).complete();
    }
}

#[test]
fn an_external_agent_completes_the_pipe_study() {
    let _containers = CONTAINERS.lock().unwrap_or_else(|error| error.into_inner());
    if tools_available(Solver::OpenFoam) {
        Study::new("pipe", "constant/polyMesh", ("/sweep/layers", json!(16))).complete();
    }
}
