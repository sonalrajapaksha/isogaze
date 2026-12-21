use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};

struct Project {
    root: PathBuf,
    manifest: PathBuf,
    source: PathBuf,
}

impl Project {
    fn new() -> Self {
        let serial = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("isogaze-mcp-{serial}"));
        fs::create_dir(&root).unwrap();
        let source = root.join("cube.vtu");
        fs::copy(fixtures().join("phase-02/f-cube.vtu"), &source).unwrap();
        let manifest = root.join("project.json");
        cli(&[
            "save-project",
            source.to_str().unwrap(),
            "--out",
            manifest.to_str().unwrap(),
        ]);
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

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .canonicalize()
        .unwrap()
}

fn cli(args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

struct Client {
    process: Child,
    stdin: Option<ChildStdin>,
    responses: Receiver<Value>,
    id: u64,
    notifications: Vec<Value>,
}

impl Client {
    fn open(project: &Project) -> Self {
        let mut process = Command::new(env!("CARGO_BIN_EXE_isogaze"))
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

    fn send(&mut self, message: Value) {
        writeln!(self.stdin.as_mut().unwrap(), "{message}").unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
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

    fn tool(&mut self, name: &str, arguments: Value) -> Value {
        let result = self.request(
            "tools/call",
            json!({"name":name,"arguments":arguments,"_meta":{"progressToken":self.id+1}}),
        );
        assert_ne!(result["isError"], true, "{result}");
        result["structuredContent"]["data"].clone()
    }

    fn complete(&mut self, job: Value) -> Value {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let result = self.tool("job.status", job.clone());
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

fn comparable(value: &Value, expected: &Value) {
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

#[test]
fn mcp_stdio_session_matches_cli() {
    let p = Project::new();
    let manifest: Value = serde_json::from_slice(&fs::read(&p.manifest).unwrap()).unwrap();
    let executed = cli(&["execute", p.manifest.to_str().unwrap()]);
    let mut mcp = Client::open(&p);
    let tools = mcp.request("tools/list", json!({}));
    let tools = tools["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 13);
    assert!(
        tools
            .iter()
            .all(|tool| tool["inputSchema"]["type"] == "object"
                && tool["outputSchema"]["type"] == "object")
    );
    let inspect = mcp.tool("catalog.inspect", json!({"path":p.source}));
    comparable(&inspect, &cli(&["inspect", p.source.to_str().unwrap()]));
    let slice = &manifest["slice"];
    let result = mcp.tool("operator.slice",json!({"path":p.source,"field":slice["field"],"normal":slice["normal"],"offset":slice["offset"]}));
    comparable(&result, &executed["outputs"]["slice"]);
    let result = mcp.tool(
        "operator.probe",
        json!({"path":p.source,"point":manifest["probe_point"]}),
    );
    comparable(&result, &executed["outputs"]["probe"]);
    let dest = p.root.join("mcp.csv");
    let job = mcp.tool(
        "export.result",
        json!({"destination":dest,"format":"slice_csv"}),
    );
    let exported = mcp.complete(job);
    assert_eq!(exported["state"], "completed", "{exported}");
    let cli_destination = p.root.join("cli.csv");
    let expected = cli(&[
        "export",
        p.manifest.to_str().unwrap(),
        "--slice-csv",
        cli_destination.to_str().unwrap(),
    ]);
    let actual = &exported["result"]["data"]["artifacts"][0];
    assert_eq!(actual["sha256"], expected["artifacts"][0]["sha256"]);
    assert_eq!(fs::read(dest).unwrap(), fs::read(cli_destination).unwrap());

    for (tool, args, key) in [
        ("operator.surface", json!({"path":p.source}), "surface"),
        (
            "operator.contour",
            json!({"path":p.source,"field":manifest["contour"]["field"],"isovalue":manifest["contour"]["isovalue"]}),
            "contour",
        ),
        (
            "operator.threshold",
            json!({"path":p.source,"field":manifest["threshold"]["field"],"minimum":manifest["threshold"]["minimum"],"maximum":manifest["threshold"]["maximum"]}),
            "threshold",
        ),
    ] {
        comparable(&mcp.tool(tool, args), &executed["outputs"][key]);
    }
    comparable(
        &mcp.tool("dataset.validate", json!({"path":p.source})),
        &cli(&["validate", p.source.to_str().unwrap()]),
    );
    let result = mcp.tool("project.read", json!({}));
    comparable(&manifest, &result);
    let stats = mcp.tool("field.stats", json!({"path":p.source,"field":"pressure"}));
    let stats = mcp.complete(stats);
    let expected = cli(&[
        "field-stats",
        p.source.to_str().unwrap(),
        "--field",
        "pressure",
    ]);
    for key in [
        "count",
        "min",
        "max",
        "sum",
        "mean",
        "non_finite",
        "components",
    ] {
        comparable(&stats["result"]["data"][key], &expected[key]);
    }
    for series in [
        "phase-02/time-series/f-time.pvd",
        "phase-03/openfoam-channel/channel.pvd",
    ] {
        let path = fixtures().join(series);
        comparable(
            &mcp.tool("catalog.inspect", json!({"path":path})),
            &cli(&["inspect", path.to_str().unwrap()]),
        );
        comparable(
            &mcp.tool("dataset.validate", json!({"path":path})),
            &cli(&["validate", path.to_str().unwrap()]),
        );
    }
    let series = fixtures().join("phase-02/time-series/f-time.pvd");
    let job = mcp.tool(
        "series.history",
        json!({"path":series,"field":"pressure","point":[0.5,0.5,0.5]}),
    );
    let actual = mcp.complete(job);
    comparable(
        &actual["result"]["data"],
        &cli(&["history", series.to_str().unwrap()]),
    );

    let vtm = p.root.join("cube.vtm");
    fs::write(&vtm,r#"<VTKFile type="vtkMultiBlockDataSet"><vtkMultiBlockDataSet><DataSet index="0" name="cube" file="cube.vtu"/></vtkMultiBlockDataSet></VTKFile>"#).unwrap();
    comparable(
        &mcp.tool("catalog.inspect", json!({"path":vtm})),
        &cli(&["inspect", vtm.to_str().unwrap()]),
    );
    comparable(
        &mcp.tool("dataset.validate", json!({"path":vtm})),
        &cli(&["validate", vtm.to_str().unwrap()]),
    );
    assert!(
        mcp.notifications
            .iter()
            .any(|notification| notification["method"] == "notifications/progress")
    );
}

#[test]
fn mcp_cancel_meets_b09_native_targets() {
    let p = Project::new();
    let large = p.root.join("large.vtu");
    let mut w = std::io::BufWriter::new(fs::File::create(&large).unwrap());
    write!(w,r#"<VTKFile type="UnstructuredGrid"><UnstructuredGrid><Piece NumberOfPoints="16000000" NumberOfCells="0"><PointData><DataArray type="Float64" Name="pressure" format="ascii">"#).unwrap();
    let chunk = "123.456 ".repeat(16_000);
    for _ in 0..1000 {
        w.write_all(chunk.as_bytes()).unwrap();
    }
    writeln!(
        w,
        "</DataArray></PointData></Piece></UnstructuredGrid></VTKFile>"
    )
    .unwrap();
    drop(w);
    let mut mcp = Client::open(&p);
    let mut acknowledgements = Vec::new();
    let mut stopping = Vec::new();
    for _ in 0..20 {
        let job = mcp.tool("field.stats", json!({"path":large,"field":"pressure"}));
        assert_eq!(mcp.tool("job.status", job.clone())["state"], "running");
        let start = Instant::now();
        let ack = mcp.tool("job.cancel", job.clone());
        acknowledgements.push(start.elapsed());
        assert!(
            matches!(
                ack["state"].as_str(),
                Some("cancel_requested" | "cancelled")
            ),
            "{ack}"
        );
        assert_eq!(mcp.complete(job)["state"], "cancelled");
        stopping.push(start.elapsed());
    }
    acknowledgements.sort();
    let p95 = acknowledgements[18];
    let stop = stopping.into_iter().max().unwrap();
    println!("B09 acknowledgement p95 {p95:?}, longest stop {stop:?}");
    assert!(p95 <= Duration::from_millis(100));
    assert!(stop <= Duration::from_secs(2));
}
