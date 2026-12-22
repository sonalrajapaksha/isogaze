#![allow(dead_code)]

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};

pub const TEST_ADAPTER_MEMORY_BYTES: &str = "268435456";
pub const SOLVER_TEST_MEMORY_BUDGET_BYTES: &str = "1073741824";

pub struct Project {
    pub root: PathBuf,
    pub manifest: PathBuf,
    pub source: PathBuf,
}

impl Project {
    pub fn new() -> Self {
        let serial = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        static NEXT_PROJECT: AtomicU64 = AtomicU64::new(0);
        let sequence = NEXT_PROJECT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "isogaze-mcp-{}-{serial}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let source = root.join("cube.vtu");
        fs::copy(fixtures().join("phase-02/f-cube.vtu"), &source).unwrap();
        let manifest = root.join("project.json");
        cli(&[
            "save-project",
            source.to_str().unwrap(),
            "--out",
            manifest.to_str().unwrap(),
        ]);
        let mut document: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
        document["agent_scope"] = json!({
            "readable_roots":[root,fixtures()],
            "writable_roots":[root],
            "allowed_tools":isogaze_agent::definitions().iter().map(|tool|tool.name).collect::<Vec<_>>(),
            "budget":{"memory_bytes":536870912_u64,"disk_bytes":16777216,"wall_time_ms":30000,"concurrent_processes":2},
            "approval":{"starts_process_requires_approval":true},
        });
        fs::write(&manifest, document.to_string()).unwrap();
        Self {
            root,
            manifest,
            source,
        }
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .canonicalize()
        .unwrap()
}

pub fn cli(args: &[&str]) -> Value {
    cli_with(args, |_| {})
}

pub fn solver_cli(args: &[&str]) -> Value {
    cli_with(args, |command| {
        command.env(
            "ISOGAZE_MEMORY_BUDGET_BYTES",
            SOLVER_TEST_MEMORY_BUDGET_BYTES,
        );
    })
}

pub fn solver_client(project: &Project) -> Client {
    Client::open_with(project, |command| {
        command.env(
            "ISOGAZE_MEMORY_BUDGET_BYTES",
            SOLVER_TEST_MEMORY_BUDGET_BYTES,
        );
    })
}

pub fn cli_with(args: &[&str], configure: impl FnOnce(&mut Command)) -> Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_isogaze"));
    command
        .args(args)
        .env("ISOGAZE_WORKER_MEMORY_BYTES", TEST_ADAPTER_MEMORY_BYTES);
    configure(&mut command);
    let output = command.output().unwrap();
    let summary: Value = serde_json::from_slice(&output.stdout).unwrap_or_default();
    let failed = summary["verification_verdict"] == "fail";
    assert_eq!(
        output.status.code(),
        Some(if failed { 7 } else { 0 }),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    summary
}

pub struct Client {
    pub process: Child,
    pub stdin: Option<ChildStdin>,
    pub responses: Receiver<Value>,
    pub id: u64,
    pub notifications: Vec<Value>,
}

impl Client {
    pub fn open(project: &Project) -> Self {
        Self::open_with(project, |_| {})
    }

    pub fn open_with(project: &Project, configure: impl FnOnce(&mut Command)) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_isogaze"));
        command.env("ISOGAZE_WORKER_MEMORY_BYTES", TEST_ADAPTER_MEMORY_BYTES);
        configure(&mut command);
        let mut process = command
            .args(["agent", "serve", "--project"])
            .arg(&project.manifest)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = process.stdin.take();
        let stdout = process.stdout.take().unwrap();
        let (sender, responses) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let line = line.unwrap();
                if sender.send(serde_json::from_str(&line).unwrap()).is_err() {
                    break;
                }
            }
        });
        let mut client = Self {
            process,
            stdin,
            responses,
            id: 0,
            notifications: vec![],
        };
        let init = client.request("initialize",json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"phase05-test","version":"1"}}));
        assert_eq!(init["protocolVersion"], "2025-06-18");
        client.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
        client
    }

    pub fn send(&mut self, message: Value) {
        writeln!(self.stdin.as_mut().unwrap(), "{message}").unwrap();
    }

    pub fn request(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let id = self.id;
        self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}));
        loop {
            let reply = self
                .responses
                .recv_timeout(Duration::from_secs(10))
                .unwrap();
            if reply.get("id").is_none() {
                self.notifications.push(reply);
                continue;
            }
            assert_eq!(reply["id"], id);
            assert!(reply.get("error").is_none(), "{reply}");
            return reply["result"].clone();
        }
    }

    pub fn tool(&mut self, name: &str, arguments: Value) -> Value {
        let result = self.request(
            "tools/call",
            json!({"name":name,"arguments":arguments,"_meta":{"progressToken":self.id+1}}),
        );
        assert_ne!(result["isError"], true, "{result}");
        if name == "job_status" || name == "job_cancel" {
            serde_json::from_value::<
                isogaze_agent::ToolResult<isogaze_agent::JobResult<isogaze_agent::CompletedData>>,
            >(result["structuredContent"].clone())
            .unwrap_or_else(|error| panic!("{error}: {result}"));
        }
        result["structuredContent"]["data"].clone()
    }

    pub fn complete(&mut self, job: Value) -> Value {
        self.complete_with_timeout(job, Duration::from_secs(10))
    }

    pub fn complete_with_timeout(&mut self, job: Value, timeout: Duration) -> Value {
        let deadline = Instant::now() + timeout;
        loop {
            let result = self.tool("job_status", job.clone());
            match result["state"].as_str().unwrap() {
                "running" | "cancel_requested" => {
                    assert!(Instant::now() < deadline, "{result}");
                    std::thread::sleep(Duration::from_millis(5));
                }
                _ => return result,
            }
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.stdin.take();
        let deadline = Instant::now() + Duration::from_secs(2);
        while self.process.try_wait().ok().flatten().is_none() {
            if Instant::now() >= deadline {
                let _ = self.process.kill();
                let _ = self.process.wait();
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

pub fn comparable(value: &Value, expected: &Value) {
    if let (Some(a), Some(b)) = (value.as_f64(), expected.as_f64()) {
        assert!(
            (a - b).abs() <= 1e-12 * a.abs().max(b.abs()).max(1.0),
            "{a} != {b}"
        );
    } else if let (Some(a), Some(b)) = (value.as_object(), expected.as_object()) {
        for (key, value) in a {
            comparable(value, &b[key]);
        }
    } else if let (Some(a), Some(b)) = (value.as_array(), expected.as_array()) {
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(b) {
            comparable(x, y);
        }
    } else {
        assert_eq!(value, expected);
    }
}

pub fn journal(project: &Project) -> Vec<Value> {
    fs::read_to_string(project.root.join("project.json.agent.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

pub fn authorize_solves(project: &Project) {
    let mut manifest: Value =
        serde_json::from_slice(&fs::read(&project.manifest).unwrap()).unwrap();
    manifest["agent_scope"]["approval"]["starts_process_requires_approval"] = json!(false);
    manifest["agent_scope"]["budget"]["disk_bytes"] = json!(134217728);
    manifest["agent_scope"]["budget"]["wall_time_ms"] = json!(120000);
    fs::write(&project.manifest, manifest.to_string()).unwrap();
}

pub fn solver_available(solver: isogaze_pipeline::Solver) -> bool {
    use isogaze_pipeline::{Docker, SolveError};

    match Docker::local().and_then(|docker| docker.discover(solver, &Default::default())) {
        Ok(_) => true,
        Err(error @ (SolveError::Unavailable(_) | SolveError::Unsupported(_))) => {
            isogaze_test_support::skip(format!("Docker {solver:?} test: {error}"));
            false
        }
        Err(error) => panic!("{error}"),
    }
}
