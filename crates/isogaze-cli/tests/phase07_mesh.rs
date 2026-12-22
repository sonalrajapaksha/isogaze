use isogaze_pipeline::{Docker, MeshResult, SolveError};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/phase07/mesh")
        .join(name)
}

fn isogaze(arguments: &[&Path]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .arg("mesh")
        .args(arguments)
        .output()
        .unwrap()
}

fn gmsh_available() -> bool {
    let token = isogaze_core::graph::CancellationToken::default();
    match Docker::local().and_then(|docker| docker.discover_gmsh(&token)) {
        Ok(_) => true,
        Err(error @ (SolveError::Unavailable(_) | SolveError::Unsupported(_))) => {
            isogaze_test_support::skip(format!("gmsh CLI: {error}"));
            false
        }
        Err(error) => panic!("{error}"),
    }
}

#[test]
fn mesh_publishes_an_artifact_and_a_solver_export() {
    if !gmsh_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    for (request, wall, exported) in [
        ("pipe.json", Some("wall"), "constant/polyMesh/boundary"),
        ("cantilever.json", None, "mesh.inp"),
    ] {
        let artifact = root.path().join(request);
        let export = root.path().join(request.replace(".json", ""));
        let request = fixture(request);
        let mut arguments = vec![
            request.as_path(),
            Path::new("--out"),
            &artifact,
            Path::new("--export"),
            &export,
        ];
        if let Some(wall) = wall {
            arguments.extend([Path::new("--wall"), Path::new(wall)]);
        }
        let output = isogaze(&arguments);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let summary: Value = serde_json::from_slice(&output.stdout).unwrap();
        println!("{summary}");
        let stored = MeshResult::read(&artifact).unwrap();
        assert_eq!(summary["status"], "meshed");
        assert_eq!(summary["cells"], stored.mesh.cells().len());
        let exported = std::fs::read_to_string(export.join(exported)).unwrap();
        for region in stored.mesh.boundaries() {
            assert!(exported.contains(&region.name));
        }
        if let Some(wall) = wall {
            assert!(exported.contains(&format!("{wall} {{ type wall;")));
        }

        let repeated = isogaze(&arguments);
        assert!(!repeated.status.success());
        assert!(String::from_utf8_lossy(&repeated.stderr).contains("already exists"));
    }
}

#[test]
fn mesh_without_docker_reports_the_tool_unavailable() {
    let root = tempfile::tempdir().unwrap();
    let artifact = root.path().join("mesh.json");
    let output = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .env("PATH", root.path())
        .arg("mesh")
        .arg(fixture("pipe.json"))
        .arg("--out")
        .arg(&artifact)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("unavailable"));
    assert!(!artifact.exists());
}

#[test]
fn mesh_refuses_a_geometry_script_that_runs_commands() {
    let root = tempfile::tempdir().unwrap();
    let request = root.path().join("request.json");
    std::fs::write(
        root.path().join("hostile.geo"),
        "SystemCall \"touch /tmp/owned\";",
    )
    .unwrap();
    std::fs::write(
        &request,
        r#"{"version":1,"geometry":"hostile.geo","solver":"calculix","maximum_size_m":0.1,"volumes":[{"name":"body","select":{"by":"remaining"}}]}"#,
    )
    .unwrap();
    let output = isogaze(&[&request]);
    assert!(!output.status.success());
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(
        message.contains("SystemCall is outside the accepted geometry commands"),
        "{message}"
    );
}

#[test]
fn a_mesh_that_cannot_be_published_leaves_no_export_and_can_be_retried() {
    if !gmsh_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let request = fixture("cantilever.json");
    let export = root.path().join("export");
    let artifact = root.path().join("missing/mesh.json");
    let run = || {
        isogaze(&[
            &request,
            Path::new("--out"),
            &artifact,
            Path::new("--export"),
            &export,
        ])
    };
    assert!(!run().status.success());
    assert!(!export.exists());

    std::fs::create_dir(root.path().join("missing")).unwrap();
    let retried = run();
    assert!(
        retried.status.success(),
        "{}",
        String::from_utf8_lossy(&retried.stderr)
    );
    assert!(export.join("mesh.inp").exists() && artifact.exists());
}

#[cfg(unix)]
#[test]
fn equal_or_nested_destinations_are_refused_before_meshing() {
    let root = tempfile::tempdir().unwrap();
    let at = |name: &str| root.path().join(name);
    std::fs::create_dir(at("real")).unwrap();
    std::os::unix::fs::symlink(at("real"), at("link")).unwrap();
    for (artifact, export) in [
        ("same", "same"),
        ("case/mesh.json", "case"),
        ("mesh", "mesh/case"),
        ("link/case/mesh.json", "real/case"),
        ("real/./same", "link/same"),
        ("real/../same", "same"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_isogaze"))
            .env("PATH", root.path())
            .arg("mesh")
            .arg(fixture("cantilever.json"))
            .arg("--out")
            .arg(at(artifact))
            .arg("--export")
            .arg(at(export))
            .output()
            .unwrap();
        let message = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{artifact}: {message}");
        assert!(message.contains("separate"), "{artifact}: {message}");
    }
    let output = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .env("PATH", root.path())
        .arg("mesh")
        .arg(fixture("cantilever.json"))
        .arg("--out")
        .arg(at("mesh.json"))
        .arg("--export")
        .arg(at("mesh"))
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&output.stderr).contains("unavailable"));
}
