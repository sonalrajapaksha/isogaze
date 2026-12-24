#![cfg(unix)]

mod terminal;

use isogaze_core::{project::PreviewProject, project_lock::ProjectLock};
use isogaze_pipeline::{
    Docker, OverrideStore, ProjectEvidence, ResultCurrency, SolveError, Solver, Template,
    inspect_project,
};
use isogaze_verify::VerificationReport;
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::Mutex,
    time::Instant,
};

const GMSH: &str = "dolfinx/dev-env";
const CALCULIX: &str = "ale10tech/calculix-core";
const OPENFOAM: &str = "opencfd/openfoam-dev";
const STAGES: [&str; 5] = ["geometry", "mesh", "case", "solve", "verify"];

static CONTAINERS: Mutex<()> = Mutex::new(());

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .canonicalize()
        .unwrap()
}

fn tools_available(solver: Solver) -> bool {
    let token = isogaze_core::graph::CancellationToken::default();
    match Docker::local().and_then(|docker| {
        docker.discover_gmsh(&token)?;
        docker.discover(solver, &token)
    }) {
        Ok(_) => true,
        Err(error @ (SolveError::Unavailable(_) | SolveError::Unsupported(_))) => {
            isogaze_test_support::skip(format!("the {solver:?} pipeline: {error}"));
            false
        }
        Err(error) => panic!("{error}"),
    }
}

struct Project {
    root: tempfile::TempDir,
}

impl Project {
    fn new(name: &str, case: &str) -> Self {
        let project = Self {
            root: tempfile::tempdir().unwrap(),
        };
        let phase07 = fixtures().join("phase07/mesh");
        let request: Value =
            serde_json::from_slice(&fs::read(phase07.join(format!("{name}.json"))).unwrap())
                .unwrap();
        let geometry = request["geometry"].as_str().unwrap();
        for (source, target) in [
            (fixtures().join("phase-02/f-cube.vtu"), "cube.vtu".into()),
            (phase07.join(geometry), geometry.to_owned()),
            (phase07.join(format!("{name}.json")), "mesh.json".into()),
        ] {
            fs::copy(source, project.path(&target)).unwrap();
        }
        fs::write(project.path("case.json"), case).unwrap();
        let output = project
            .command()
            .arg("save-project")
            .arg(project.path("cube.vtu"))
            .arg("--out")
            .arg(project.manifest())
            .output()
            .unwrap();
        assert!(output.status.success());
        project.edit("project.json", |manifest| {
            manifest["pipeline"] =
                json!({"version":1,"mesh":"mesh.json","case":"case.json","wall_time_s":300});
        });
        project.install_docker_wrapper();
        project
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn make_the_beam_ten_times_thinner(&self) {
        let path = self.path("cantilever.step");
        let mut step = fs::read_to_string(&path).unwrap();
        for (thick, thin) in [
            (",-20.", ",-2."),
            (",20.", ",2."),
            ("(40.,", "(4.,"),
            (",40.)", ",4.)"),
            (",-40.)", ",-4.)"),
        ] {
            assert!(step.contains(thick));
            step = step.replace(thick, thin);
        }
        fs::write(path, step).unwrap();
    }

    fn manifest(&self) -> PathBuf {
        self.path("project.json")
    }

    fn state(&self) -> PathBuf {
        self.path("engineer-state")
    }

    fn stage(&self, name: &str) -> PathBuf {
        self.path("project.json.stages").join(name)
    }

    fn install_docker_wrapper(&self) {
        let Some(real) = std::env::split_paths(&std::env::var_os("PATH").unwrap())
            .map(|path| path.join("docker"))
            .find(|path| path.is_file())
        else {
            return;
        };
        let wrapper = self.path("bin/docker");
        fs::create_dir(self.path("bin")).unwrap();
        fs::write(
            &wrapper,
            format!(
                "#!/bin/sh\nif test \"$5\" = create; then\n  for argument in \"$@\"; do\n    case \"$argument\" in *@sha256:*) echo \"${{argument%@*}}\" >> '{}' ;; esac\n  done\nfi\nif test \"$5\" = start && test -e '{}'; then echo '*ERROR deliberate failure'; exit 1; fi\nexec '{}' \"$@\"\n",
                self.path("launches").display(),
                self.path("fail").display(),
                real.display(),
            ),
        )
        .unwrap();
        fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_isogaze"));
        let mut paths = vec![self.path("bin")];
        paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
        command
            .env("PATH", std::env::join_paths(paths).unwrap())
            .env("ISOGAZE_STATE_DIR", self.state())
            .env("ISOGAZE_MEMORY_BUDGET_BYTES", "1073741824");
        command
    }

    fn edit(&self, file: &str, change: impl FnOnce(&mut Value)) {
        let path = self.path(file);
        let mut document: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        change(&mut document);
        fs::write(path, document.to_string()).unwrap();
    }

    fn attempt(&self) -> (Output, Vec<String>) {
        let _ = fs::remove_file(self.path("launches"));
        let output = self
            .command()
            .arg("run")
            .arg(self.manifest())
            .output()
            .unwrap();
        let launches = fs::read_to_string(self.path("launches")).unwrap_or_default();
        (output, launches.lines().map(str::to_owned).collect())
    }

    fn run(&self, label: &str, reran: &[&str], launched: &[&str]) -> Value {
        assert_eq!(
            inspected(self) == ResultCurrency::Current,
            reran.is_empty(),
            "{label}: {:?}",
            inspected(self)
        );
        let (output, launches) = self.attempt();
        let message = String::from_utf8_lossy(&output.stderr);
        let summary: Value = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|error| panic!("{label}: {error}: {message}"));
        let failed = summary["result"]["verification_verdict"] == "fail";
        let expected = if failed { 7 } else { 0 };
        assert_eq!(output.status.code(), Some(expected), "{label}: {message}");
        let stages = summary["stages"].as_array().unwrap();
        let names: Vec<_> = stages
            .iter()
            .map(|stage| stage["stage"].as_str().unwrap())
            .collect();
        assert_eq!(names, STAGES, "{label}");
        let ran: Vec<_> = stages
            .iter()
            .filter(|stage| stage["reused"] == false)
            .map(|stage| stage["stage"].as_str().unwrap())
            .collect();
        println!(
            "{label}: reran {ran:?}, launched {launches:?}, mesher {} ms, solver {} ms, overhead {} ms",
            summary["mesher_wall_ms"], summary["solver_wall_ms"], summary["overhead_ms"]
        );
        assert_eq!(ran, reran, "{label}");
        assert_eq!(launches, launched, "{label}");
        assert_eq!(inspected(self), ResultCurrency::Current, "{label}");
        summary
    }

    fn relink(&self, input: &str, target: &str, options: &[&str]) -> (Output, Value) {
        let output = self
            .command()
            .args(["project", "relink"])
            .arg(self.manifest())
            .args(["--input", input, "--target"])
            .arg(self.path(target))
            .args(options)
            .output()
            .unwrap();
        let linked = serde_json::from_slice(&output.stdout).unwrap_or_default();
        (output, linked)
    }

    fn assert_no_current_report(&self) {
        let output = self
            .command()
            .arg("verify")
            .arg(self.manifest())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    }

    fn accept_mesh(&self, answer: impl FnOnce(&str) -> String) -> (bool, String) {
        terminal::converse(
            self.command()
                .arg("accept-mesh")
                .arg(self.manifest())
                .args(["--engineer", "A. Engineer", "--reason", "Seen and accepted"]),
            answer,
        )
    }
}

#[test]
fn a_change_reruns_only_the_stages_it_can_affect() {
    let _containers = CONTAINERS.lock().unwrap_or_else(|error| error.into_inner());
    if !tools_available(Solver::Calculix) {
        return;
    }
    let project = Project::new("cantilever", Template::LinearCantilever.document());
    let after_geometry = &STAGES[1..];
    let after_mesh = &STAGES[2..];

    let first = project.run("first run", &STAGES, &[GMSH, CALCULIX]);
    assert_eq!(first["result"]["verification_verdict"], "pass");
    let second = project.run("unchanged", &[], &[]);
    assert_eq!(second["result"], first["result"]);
    let stored = project
        .command()
        .arg("verify")
        .arg(project.manifest())
        .output()
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&stored.stdout).unwrap(),
        first["result"]["verification_report"]
    );

    project.edit("case.json", |case| {
        case["materials"][0]["young_modulus_pa"] = json!(200e9);
    });
    let softer = project.run("material", after_mesh, &[CALCULIX]);
    let deflection = |summary: &Value| {
        summary["result"]["evidence"]["tip_displacement_m"]
            .as_f64()
            .unwrap()
    };
    assert!((deflection(&softer) / deflection(&first) - 1.05).abs() < 1e-3);

    project.edit("case.json", |case| {
        case["boundaries"][1]["force_n"] = json!([0.0, 0.0, -50.0]);
    });
    project.run("load", after_mesh, &[CALCULIX]);

    project.edit("case.json", |case| {
        case["reference"]["relative_tolerance"] = json!(0.0001);
    });
    let strict = project.run("verification limit", &["verify"], &[]);
    let checks = &strict["result"]["verification_report"]["checks"];
    assert_eq!(checks[5]["thresholds"]["relative"], 0.0001);
    assert_eq!(checks[5]["verdict"], "warn");
    assert_eq!(strict["result"]["verification_verdict"], "warn");

    project.edit("mesh.json", |mesh| {
        mesh["maximum_size_m"] = json!(0.018);
    });
    project.run("mesh size", after_geometry, &[GMSH, CALCULIX]);

    project.edit("project.json", |manifest| {
        manifest["pipeline"]["wall_time_s"] = json!(200);
    });
    project.run("wall time", &[], &[]);

    let solution = project.stage("solve").join("solution.json");
    let text = fs::read_to_string(&solution).unwrap();
    fs::write(&solution, text.replacen("0.", "1.", 1)).unwrap();
    project.run("corrupted solution", &["solve", "verify"], &[CALCULIX]);

    fs::remove_file(project.stage("verify").join("report.json")).unwrap();
    project.run("missing report", &["verify"], &[]);

    project.edit("case.json", |case| {
        case["materials"][0]["young_modulus_pa"] = json!(190e9);
    });
    fs::write(project.path("fail"), "").unwrap();
    for _ in 0..2 {
        let (output, launches) = project.attempt();
        assert_eq!(output.status.code(), Some(5));
        assert!(String::from_utf8_lossy(&output.stderr).contains("deliberate failure"));
        assert_eq!(launches, [CALCULIX]);
        project.assert_no_current_report();
        assert!(
            !fs::read_to_string(project.stage("record.json"))
                .unwrap()
                .contains("solve")
        );
    }
    fs::remove_file(project.path("fail")).unwrap();
    project.run("after a failure", &["solve", "verify"], &[CALCULIX]);

    let step = project.path("cantilever.step");
    let text = fs::read_to_string(&step).unwrap();
    fs::write(&step, text + "\n").unwrap();
    project.run("geometry", &STAGES, &[GMSH, CALCULIX]);

    fs::remove_dir_all(project.stage("")).unwrap();
    project.run("deleted store", &STAGES, &[GMSH, CALCULIX]);
}

#[test]
fn a_moved_input_keeps_its_results_only_with_the_content_of_the_last_run() {
    let _containers = CONTAINERS.lock().unwrap_or_else(|error| error.into_inner());
    if !tools_available(Solver::Calculix) {
        return;
    }
    let project = Project::new("cantilever", Template::LinearCantilever.document());
    project.run("first run", &STAGES, &[GMSH, CALCULIX]);
    for (input, from, to) in [
        ("mesh", "mesh.json", "mesh-moved.json"),
        ("case", "case.json", "case-moved.json"),
    ] {
        fs::rename(project.path(from), project.path(to)).unwrap();
        let (output, linked) = project.relink(input, to, &[]);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(linked["content_changed"], false);
        assert_eq!(linked["invalidated_stages"], json!([]));
    }
    project.run("moved inputs", &[], &[]);

    let mut case = fs::read(project.path("case-moved.json")).unwrap();
    case.push(b'\n');
    fs::remove_file(project.path("case-moved.json")).unwrap();
    fs::write(project.path("case-changed.json"), case).unwrap();
    let (refused, _) = project.relink("case", "case-changed.json", &[]);
    assert_eq!(refused.status.code(), Some(6), "{refused:?}");
    let (accepted, linked) = project.relink("case", "case-changed.json", &["--accept-changed"]);
    assert!(accepted.status.success(), "{accepted:?}");
    assert_eq!(
        linked["invalidated_stages"],
        json!(["case", "solve", "verify"])
    );

    fs::rename(
        project.path("mesh-moved.json"),
        project.path("mesh-again.json"),
    )
    .unwrap();
    let (unproven, _) = project.relink("mesh", "mesh-again.json", &[]);
    assert_eq!(unproven.status.code(), Some(6), "{unproven:?}");
    let message = String::from_utf8_lossy(&unproven.stderr);
    assert!(message.contains("no proven SHA-256"), "{message}");
}

#[test]
fn a_swept_mesh_runs_from_step_to_report() {
    let _containers = CONTAINERS.lock().unwrap_or_else(|error| error.into_inner());
    if !tools_available(Solver::OpenFoam) {
        return;
    }
    let case = Template::LaminarPipe
        .document()
        .replace("\"length_m\": 0.03", "\"length_m\": 0.1");
    let project = Project::new("pipe-swept", &case);
    let compared = project.run("first run", &STAGES, &[GMSH, OPENFOAM]);
    assert_eq!(compared["result"]["verification_verdict"], "pass");
    project.run("unchanged", &[], &[]);

    project.edit("case.json", |case| {
        case.as_object_mut().unwrap().remove("reference");
    });
    let guarded = project.run(
        "without a reference",
        &["case", "solve", "verify"],
        &[OPENFOAM],
    );
    assert_eq!(guarded["result"]["verification_verdict"], "pass");
    let checks = &guarded["result"]["verification_report"]["checks"];
    assert_eq!(checks[6]["id"], "cfd.accuracy-range");
    assert_eq!(checks[6]["verdict"], "pass");
}

#[test]
fn a_flow_change_reuses_the_mesh() {
    let _containers = CONTAINERS.lock().unwrap_or_else(|error| error.into_inner());
    if !tools_available(Solver::OpenFoam) {
        return;
    }
    let case = Template::LaminarPipe
        .document()
        .replace("\"length_m\": 0.03", "\"length_m\": 0.1")
        .replace("\"iterations\": 400", "\"iterations\": 20");
    let project = Project::new("pipe", &case);
    project.edit("mesh.json", |mesh| {
        mesh["maximum_size_m"] = json!(0.0016);
    });
    project.run("first run", &STAGES, &[GMSH, OPENFOAM]);
    project.run("unchanged", &[], &[]);
    project.edit("case.json", |case| {
        case["boundaries"][0]["mean_velocity_m_s"] = json!(0.001);
    });
    project.run("inlet velocity", &STAGES[2..], &[OPENFOAM]);
}

#[test]
fn a_poor_mesh_stops_before_solve_until_an_engineer_accepts_it() {
    let _containers = CONTAINERS.lock().unwrap_or_else(|error| error.into_inner());
    if !tools_available(Solver::Calculix) {
        return;
    }
    let project = Project::new("cantilever", Template::LinearCantilever.document());
    project.make_the_beam_ten_times_thinner();
    project.edit("case.json", |case| {
        for name in ["width_m", "height_m"] {
            case["reference"][name] = json!(0.004);
        }
    });
    project.edit("mesh.json", |mesh| {
        mesh["maximum_size_m"] = json!(1.0);
    });
    let refused = |launched: &[&str]| {
        let (output, launches) = project.attempt();
        let message = String::from_utf8_lossy(&output.stderr).into_owned();
        assert_eq!(output.status.code(), Some(7), "{message}");
        assert!(message.contains("fails its quality limits"), "{message}");
        assert_eq!(launches, launched);
        project.assert_no_current_report();
        assert!(!project.stage("solve").exists());
        message
    };
    println!("{}", refused(&[GMSH]));
    refused(&[]);

    let piped = project
        .command()
        .arg("accept-mesh")
        .arg(project.manifest())
        .args(["--engineer", "Agent", "--reason", "Because"])
        .output()
        .unwrap();
    assert!(!piped.status.success());
    assert!(String::from_utf8_lossy(&piped.stderr).contains("interactive terminal"));
    let (accepted, _) = project.accept_mesh(|_| {
        ProjectLock::try_acquire(&project.manifest()).unwrap();
        "yes".into()
    });
    assert!(!accepted);
    let mesh = project.stage("mesh");
    let away = mesh.with_extension("away");
    let (accepted, _) = project.accept_mesh(|shown| {
        fs::rename(&mesh, &away).unwrap();
        terminal::requested_code(shown)
    });
    assert!(!accepted);
    fs::rename(&away, &mesh).unwrap();
    refused(&[]);

    let (accepted, shown) = project.accept_mesh(terminal::requested_code);
    assert!(accepted, "{shown}");
    assert!(shown.contains("A. Engineer") && shown.contains("against a limit of"));

    let summary = project.run("accepted mesh", &["solve", "verify"], &[CALCULIX]);
    let report = &summary["result"]["verification_report"];
    println!("{}", report["mesh_quality_override"]);
    assert_eq!(report["checks"][1]["id"], "fea.mesh-quality");
    assert_eq!(report["checks"][1]["verdict"], "fail");
    assert_eq!(report["verdict"], "fail");
    let shown = &report["mesh_quality_override"];
    assert_eq!(shown["engineer"], "A. Engineer");
    assert_eq!(shown["reason"], "Seen and accepted");
    assert!(shown["recorded_at"].as_str().unwrap().ends_with('Z'));
    assert!(!shown["failures"].as_array().unwrap().is_empty());
    let solution: Value =
        serde_json::from_slice(&fs::read(project.stage("solve").join("solution.json")).unwrap())
            .unwrap();
    assert_eq!(solution["provenance"]["mesh_sha256"], shown["mesh_sha256"]);
    project.run("accepted mesh again", &[], &[]);

    let recorded = project.state().join("mesh-overrides");
    let revoked = project.state().join("revoked");
    fs::rename(&recorded, &revoked).unwrap();
    assert_out_of_date(&project, "fails its quality limits");
    fs::rename(&revoked, &recorded).unwrap();
    assert_eq!(inspected(&project), ResultCurrency::Current);

    project.edit("project.json", |manifest| {
        manifest["agent_scope"] = json!({
            "readable_roots":["."], "writable_roots":["."], "allowed_tools":[],
            "budget":{"memory_bytes":1,"disk_bytes":1,"wall_time_ms":1,"concurrent_processes":1},
            "approval":{"starts_process_requires_approval":true},
        });
    });
    assert_unknown(&project, "writable_roots");
    let (output, launches) = project.attempt();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("writable_roots"));
    assert_eq!(launches, [""; 0]);
    project.edit("project.json", |manifest| {
        manifest.as_object_mut().unwrap().remove("agent_scope");
    });

    project.edit("mesh.json", |mesh| {
        mesh["maximum_size_m"] = json!(0.9);
        mesh["selection_tolerance_m"] = json!(2e-6);
        mesh["boundaries"][2]["name"] = json!("skin");
    });
    project.edit("case.json", |case| {
        case["boundaries"][2]["region"] = json!("skin");
    });
    let (output, launches) = project.attempt();
    assert_eq!(output.status.code(), Some(7));
    assert_eq!(launches, [GMSH]);
}

#[test]
fn an_override_field_in_a_project_file_is_refused() {
    let project = Project::new("cantilever", Template::LinearCantilever.document());
    let accepted = json!({"engineer":"Agent","reason":"Because"});
    for file in ["project.json", "mesh.json", "case.json"] {
        let original = fs::read(project.path(file)).unwrap();
        project.edit(file, |document| {
            let target = if file == "project.json" {
                &mut document["pipeline"]
            } else {
                document
            };
            target["mesh_quality_override"] = accepted.clone();
        });
        let (output, launches) = project.attempt();
        let message = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{file}: {message}");
        assert!(message.contains("mesh_quality_override"), "{message}");
        assert_eq!(launches, [""; 0]);
        fs::write(project.path(file), original).unwrap();
    }
}

#[test]
fn a_solve_past_its_wall_time_says_so() {
    let _containers = CONTAINERS.lock().unwrap_or_else(|error| error.into_inner());
    if !tools_available(Solver::OpenFoam) {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let mut case: Value =
        serde_json::from_slice(&fs::read(fixtures().join("phase06/pipe.json")).unwrap()).unwrap();
    case["physics"]["iterations"] = json!(100_000);
    case["physics"]["axial_cells"] = json!(480);
    let path = root.path().join("case.json");
    fs::write(&path, case.to_string()).unwrap();
    let solve = |seconds: &str| {
        Command::new(env!("CARGO_BIN_EXE_isogaze"))
            .arg("solve")
            .arg(&path)
            .args(["--wall-time", seconds])
            .output()
            .unwrap()
    };
    let output = solve("4");
    assert_eq!(output.status.code(), Some(5));
    let message = String::from_utf8_lossy(&output.stderr);
    println!("{message}");
    assert!(message.contains("wall time limit of 4 s"), "{message}");
    for seconds in ["0", "18446744073709552", "soon"] {
        assert_eq!(solve(seconds).status.code(), Some(2));
    }
}

#[test]
fn a_solve_that_fails_verification_prints_its_summary_and_exits_7() {
    let _containers = CONTAINERS.lock().unwrap_or_else(|error| error.into_inner());
    if !tools_available(Solver::Calculix) {
        return;
    }
    let project = Project::new("cantilever", Template::LinearCantilever.document());
    let mut case: Value =
        serde_json::from_slice(&fs::read(fixtures().join("phase06/cantilever.json")).unwrap())
            .unwrap();
    for (tolerance, code, verdict) in [(0.03, 0, "pass"), (0.0035, 7, "fail")] {
        case["reference_relative_tolerance"] = json!(tolerance);
        fs::write(project.path("beam.json"), case.to_string()).unwrap();
        let result = project.path(&format!("{verdict}.json"));
        let output = project
            .command()
            .arg("solve")
            .arg(project.path("beam.json"))
            .arg("--out")
            .arg(&result)
            .arg("--project")
            .arg(project.manifest())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code));
        let summary: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(summary["verification_verdict"], verdict);
        assert!(result.is_file());
        let manifest: Value =
            serde_json::from_slice(&fs::read(project.manifest()).unwrap()).unwrap();
        assert_eq!(manifest["latest_solve_verification"]["verdict"], verdict);
    }
}

#[test]
fn a_run_recovers_from_an_interrupted_first_run() {
    let project = Project::new("cantilever", Template::LinearCantilever.document());
    fs::create_dir(project.stage("")).unwrap();
    fs::write(project.stage("lock"), "").unwrap();
    fs::create_dir(project.stage("staged-geometry")).unwrap();
    fs::write(project.path("fail"), "").unwrap();
    let mut command = project.command();
    command.env("PATH", project.path("no-tools"));
    let output = command.arg("run").arg(project.manifest()).output().unwrap();
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(!message.contains("not a stage store"), "{message}");
    assert!(project.stage("record.json").is_file());
    assert!(!project.stage("staged-geometry").exists());
    assert!(project.stage("geometry").is_dir());
}

#[test]
fn a_tetrahedral_pipe_at_the_recommended_density_is_saved_and_read_back() {
    if !tools_available(Solver::OpenFoam) {
        return;
    }
    let _guard = CONTAINERS.lock().unwrap_or_else(|error| error.into_inner());
    let mut case: Value = serde_json::from_str(Template::LaminarPipe.document()).unwrap();
    case["fluid"]["density_kg_m3"] = json!(850.);
    case["fluid"]["kinematic_viscosity_m2_s"] = json!(4e-6);
    case["boundaries"][0]["mean_velocity_m_s"] = json!(0.034);
    case["solver"]["iterations"] = json!(3);
    case.as_object_mut().unwrap().remove("reference");
    let project = Project::new("pipe", &case.to_string());
    fs::write(
        project.path("part.geo"),
        r#"SetFactory("OpenCASCADE");
Cylinder(1) = {0, 0, 0, 0.056, 0, 0, 0.0035};
Physical Surface("inlet") = {3};
Physical Surface("outlet") = {2};
Physical Surface("wall") = {1};
Physical Volume("fluid") = {1};
"#,
    )
    .unwrap();
    fs::write(
        project.path("mesh.json"),
        r#"{"version":1,"geometry":"part.geo","solver":"open_foam","maximum_size_m":0.0004375,"boundaries":[],"volumes":[]}"#,
    )
    .unwrap();
    let result = project.path("result.json");
    let output = project
        .command()
        .arg("run")
        .arg(project.manifest())
        .arg("--out")
        .arg(&result)
        .output()
        .unwrap();
    let message = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(7), "{message}");
    let first: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(first["result"]["status"], "solved", "{message}");
    println!(
        "{} stored cells in {} bytes",
        first["result"]["cells"],
        fs::metadata(&result).unwrap().len()
    );

    fs::remove_file(project.stage("verify").join("report.json")).unwrap();
    let again = project.run("saved result", &["verify"], &[]);
    for value in ["cells", "points", "evidence", "verification_report"] {
        assert_eq!(first["result"][value], again["result"][value], "{value}");
    }
}

fn inspected(project: &Project) -> ResultCurrency {
    inspected_with_evidence(project).0
}

fn inspected_with_evidence(project: &Project) -> (ResultCurrency, ProjectEvidence) {
    let manifest = project.manifest().canonicalize().unwrap();
    let loaded = PreviewProject::load_safe(&manifest).unwrap().project;
    let roots = loaded
        .extensions
        .get("agent_scope")
        .map(|_| vec![project.root.path().to_path_buf()])
        .unwrap_or_default();
    let overrides = OverrideStore::new(project.state().join("mesh-overrides"), roots);
    let report = VerificationReport::read_solver_project(&loaded).ok();
    let (inspection, evidence) =
        inspect_project(&manifest, &loaded, report.as_ref(), Ok(&overrides));
    (inspection.currency, evidence)
}

fn assert_out_of_date(project: &Project, reason: &str) {
    match inspected(project) {
        ResultCurrency::OutOfDate(shown) => assert!(shown.contains(reason), "{shown}"),
        other => panic!("{other:?} instead of out of date: {reason}"),
    }
}

fn assert_unknown(project: &Project, reason: &str) {
    match inspected(project) {
        ResultCurrency::Unknown(shown) => assert!(shown.contains(reason), "{shown}"),
        other => panic!("{other:?} instead of unknown: {reason}"),
    }
}

#[test]
fn a_result_is_current_only_with_proof_for_every_stage_and_the_shown_report() {
    let _containers = CONTAINERS.lock().unwrap_or_else(|error| error.into_inner());
    if !tools_available(Solver::Calculix) {
        return;
    }
    let project = Project::new("cantilever", Template::LinearCantilever.document());
    assert_out_of_date(&project, "geometry stage has not finished");
    project.run("first", &STAGES, &[GMSH, CALCULIX]);
    let (currency, evidence) = inspected_with_evidence(&project);
    assert_eq!(currency, ResultCurrency::Current);
    let start = Instant::now();
    assert!(!evidence.has_changed());
    println!(
        "one check of an unchanged project took {:?}",
        start.elapsed()
    );
    let lock = ProjectLock::try_acquire(&project.manifest()).unwrap();
    assert!(evidence.has_changed());
    assert_unknown(&project, "another program is writing");
    drop(lock);
    assert!(!evidence.has_changed());

    let restore = |file: PathBuf, change: &dyn Fn(&Path), check: &dyn Fn()| {
        let before = fs::read(&file).unwrap();
        change(&file);
        check();
        fs::write(&file, before).unwrap();
        assert_eq!(inspected(&project), ResultCurrency::Current);
    };
    let damage: &dyn Fn(&Path) = &|file| fs::write(file, "damaged").unwrap();
    let remove: &dyn Fn(&Path) = &|file| fs::remove_file(file).unwrap();
    restore(
        project.stage("geometry").join("cantilever.step"),
        damage,
        &|| assert_out_of_date(&project, "stored geometry files changed"),
    );
    restore(
        project.stage("solve").join("solution.json"),
        remove,
        &|| assert_out_of_date(&project, "stored solve files changed"),
    );
    restore(project.stage("record.json"), damage, &|| {
        assert_unknown(&project, "stage record cannot be read")
    });
    let record = project.stage("record.json");
    let elsewhere = project.path("record-elsewhere.json");
    fs::rename(&record, &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &record).unwrap();
    assert_unknown(&project, "stage record cannot be read");
    fs::remove_file(&record).unwrap();
    fs::rename(&elsewhere, &record).unwrap();
    assert_eq!(inspected(&project), ResultCurrency::Current);
    restore(project.stage("record.json"), remove, &|| {
        assert_out_of_date(&project, "geometry stage has not finished")
    });
    for (kept, reason) in [
        (vec![0, 1, 2, 3], "verify stage has not finished"),
        (vec![1, 2, 3, 4], "geometry stage has not finished"),
        (vec![0, 1, 3, 4], "case stage has not finished"),
    ] {
        restore(
            project.stage("record.json"),
            &|file| {
                let mut record: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
                record["stages"] = kept
                    .iter()
                    .map(|index| record["stages"][*index].clone())
                    .collect();
                fs::write(file, record.to_string()).unwrap();
            },
            &|| assert_out_of_date(&project, reason),
        );
    }
    restore(project.path("cantilever.step"), remove, &|| {
        assert_unknown(&project, "inputs cannot be checked")
    });
    restore(
        project.path("case.json"),
        &|_| {
            project.edit("case.json", |case| {
                case["reference"]["relative_tolerance"] = json!(0.09)
            })
        },
        &|| assert_out_of_date(&project, "inputs of the verify stage"),
    );
    restore(
        project.manifest(),
        &|_| {
            project.edit("project.json", |manifest| {
                manifest["latest_solve_verification"]["provenance"]["case_id"] = json!("other")
            })
        },
        &|| assert_out_of_date(&project, "not the report of the last run"),
    );
    restore(
        project.manifest(),
        &|_| {
            project.edit("project.json", |manifest| {
                manifest
                    .as_object_mut()
                    .unwrap()
                    .remove("latest_solve_verification");
            })
        },
        &|| assert_out_of_date(&project, "holds no report"),
    );
    restore(
        project.manifest(),
        &|_| {
            project.edit("project.json", |manifest| {
                manifest["latest_solve_verification"] = json!("unfinished-run")
            })
        },
        &|| assert_out_of_date(&project, "did not finish"),
    );
    fs::rename(project.stage("mesh"), project.path("moved")).unwrap();
    assert_out_of_date(&project, "stored mesh files are missing");
}

#[test]
fn a_claim_holds_on_a_real_solve_until_its_requirement_is_withdrawn() {
    let _containers = CONTAINERS.lock().unwrap_or_else(|error| error.into_inner());
    if !tools_available(Solver::Calculix) {
        return;
    }
    let project = Project::new("cantilever", Template::LinearCantilever.document());
    let reference = fixtures().join("capabilities/linear-static-solid/square-steel-beam");
    for file in ["case.json", "mesh.json", "part.geo"] {
        fs::copy(reference.join(file), project.path(file)).unwrap();
    }
    let original = fs::read(project.manifest()).unwrap();
    let (output, _) = project.attempt();
    assert!(output.status.success());
    let solved = fs::read(project.manifest()).unwrap();
    assert_ne!(original, solved);

    let product = |action: &str| {
        let mut command = project.command();
        command
            .args(["product", action])
            .arg(project.path("project.json"));
        command
    };
    let propose = |draft: Value| {
        fs::write(project.path("draft.json"), draft.to_string()).unwrap();
        product("propose")
            .arg(project.path("draft.json"))
            .output()
            .unwrap()
    };
    let decide = |command: &mut Command| {
        let (accepted, shown) = terminal::converse(command, terminal::requested_code);
        assert!(accepted, "{shown}");
    };
    let confirm = |id: &str| {
        decide(product("confirm").args([id, "--engineer", "A. Engineer"]));
    };
    let requirement = |quantity: &str, unit: &str, limit: f64| {
        json!({"requirement": {
            "quantity": quantity, "unit": unit, "limit": {"at_most": limit},
            "load_case": "Force on the free end", "safety_factor": 1.5, "source": "Test"
        }})
    };

    let first = propose(requirement("tip_displacement_m", "m", 1.0));
    let first: Value = serde_json::from_slice(&first.stdout).unwrap();
    let copy = first["copy_of_old_project"].as_str().unwrap();
    assert_eq!(fs::read(copy).unwrap(), solved);
    assert!(
        propose(requirement("root_stress_pa", "Pa", 1e12))
            .status
            .success()
    );
    confirm("requirement-1");
    confirm("requirement-2");

    let refused = propose(json!({"claim": {"requirement": "requirement-2"}}));
    assert_eq!(refused.status.code(), Some(6));
    let claimed = propose(json!({"claim": {"requirement": "requirement-1"}}));
    assert!(
        claimed.status.success(),
        "{}",
        String::from_utf8_lossy(&claimed.stderr)
    );
    confirm("claim-1");
    let state = || {
        let shown = product("show").output().unwrap();
        serde_json::from_slice::<Value>(&shown.stdout).unwrap()["claim_states"]["claim-1"]["state"]
            .clone()
    };
    assert_eq!(state(), json!("current"));

    decide(product("withdraw").args([
        "requirement-1",
        "--engineer",
        "A. Engineer",
        "--reason",
        "Replaced",
    ]));
    assert_ne!(state(), json!("current"));
}

#[test]
fn failed_refinement_keeps_the_completed_solve_and_its_stages() {
    let _containers = CONTAINERS.lock().unwrap_or_else(|e| e.into_inner());
    if !tools_available(Solver::Calculix) {
        return;
    }
    let project = Project::new("cantilever", Template::LinearCantilever.document());
    project.edit("project.json", |manifest| {
        manifest["pipeline"]["accuracy"] =
            json!({"relative_target":0.05,"max_cells":150000,"max_solves":2});
    });
    let wrapper = project.path("bin/docker");
    let original = fs::read_to_string(&wrapper).unwrap();
    let inject = format!(
        "if test \"$5\" = start && test -s '{}'; then echo '*ERROR refinement stopped'; exit 1; fi\n",
        project.stage("verify").join("report.json").display()
    );
    fs::write(
        &wrapper,
        original.replace("exec '", &format!("{inject}exec '")),
    )
    .unwrap();
    let (output, starts) = project.attempt();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let summary: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(starts.iter().filter(|s| s.as_str() == GMSH).count(), 2);
    let first = &summary["accuracy"][0];
    assert_eq!(first["reached"], false);
    assert!(first["next_size_m"].is_null());
    assert!(
        first["reason"]
            .as_str()
            .unwrap()
            .contains("refinement stopped")
    );
    assert_eq!(inspected(&project), ResultCurrency::Current);
}

#[test]
fn requested_accuracy_solves_a_hole_and_a_reentrant_plate_on_successive_meshes() {
    if !tools_available(Solver::Calculix) {
        return;
    }
    let case = json!({
        "version":3,
        "intent":"Measure static deflection of a shaped plate",
        "materials":[{"name":"steel","elastic":{"young_modulus_pa":210e9,"poisson_ratio":0.3}}],
        "bodies":[{"name":"plate","regions":["beam"],"material":"steel"}],
        "steps":[{"name":"load","analysis":"static","displacement":"small","conditions":[
            {"region":"root","condition":"fixed","axes":["x","y","z"]},
            {"region":"tip","condition":"surface_force","force_n":[0.,0.,-10.]},
            {"region":"sides","condition":"free"}
        ]}],
        "outputs":[{"name":"tip_deflection","quantity":"displacement","region":"tip","statistic":"mean","component":"z","relative_accuracy":0.02}]
    });
    for cutter in [
        "Cylinder(2) = {0.06,0.04,-0.01,0,0,0.04,0.015};",
        "Box(2) = {0.06,0.04,-0.01,0.08,0.06,0.04};",
    ] {
        let project = Project::new("cantilever", &case.to_string());
        fs::write(project.path("part.geo"),format!("SetFactory(\"OpenCASCADE\");\nBox(1) = {{0,0,0,0.12,0.08,0.02}};\n{cutter}\nBooleanDifference(3) = {{ Volume{{1}}; Delete; }}{{ Volume{{2}}; Delete; }};\n")).unwrap();
        project.edit("mesh.json", |request| {
            request["geometry"] = json!("part.geo");
            request["maximum_size_m"] = json!(0.008);
            request["boundaries"][1]["select"]["at_m"] = json!(0.12);
        });
        project.edit("project.json", |manifest| {
            manifest["pipeline"]["accuracy"] =
                json!({"relative_target":0.05,"max_cells":150000,"max_solves":2});
        });
        let (output, launches) = project.attempt();
        assert!(
            output.status.success(),
            "{cutter}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let summary: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(inspected(&project), ResultCurrency::Current);
        project.edit("mesh.json", |req| req["maximum_size_m"] = json!(0.006));
        assert_out_of_date(&project, "mesh");
        let history = summary["accuracy"].as_array().unwrap();
        assert_eq!(history.len(), 2);
        let pair = &history[1]["comparison"];
        for site in ["displacement", "outputs/tip_deflection/value"] {
            let ratio = pair["ratios"][site].as_f64().unwrap();
            let change = pair["change"][site].as_f64().unwrap();
            if ratio > 1. {
                let error = pair["remaining_error"][site].as_f64().unwrap();
                assert!((error - change / (ratio - 1.)).abs() < 1e-10);
            }
            if ratio < 1.3 {
                assert_eq!(history[1]["reached"], false);
                assert!(
                    history[1]["reason"]
                        .as_str()
                        .unwrap()
                        .contains(&format!("{ratio:.4}"))
                );
            }
        }
        assert_eq!(
            launches
                .iter()
                .filter(|launch| launch.as_str() == CALCULIX)
                .count(),
            history.len()
        );
        assert!(history.last().unwrap()["next_size_m"].is_null());
        println!("{cutter}: {}", summary["accuracy"]);
    }
}
