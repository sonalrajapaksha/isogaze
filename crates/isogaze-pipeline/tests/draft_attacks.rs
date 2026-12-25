use isogaze_core::graph::CancellationToken;
use isogaze_pipeline::{
    Docker, GEOMETRY_GRANT, SolveError, SolveLimits, WallTime,
    draft::{Change, Draft, DraftBudget, Feature, Part, Setup, create_project},
};
use serde_json::json;
use std::{fs, path::Path};

fn setup() -> Setup {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/products/bracket/setup.json");
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn project(folder: &Path) -> std::path::PathBuf {
    let project = folder.canonicalize().unwrap().join("project.json");
    create_project(&project, "Attack", &json!({})).unwrap();
    project
}

fn part(source: &str) -> Part {
    Part {
        features: vec![Feature {
            name: "attack".into(),
            source: source.into(),
        }],
        ..Part::default()
    }
}

#[test]
fn hostile_sources_are_refused_in_plain_words() {
    let folder = tempfile::tempdir().unwrap();
    let docker = match Docker::local() {
        Ok(docker) => docker,
        Err(error) => {
            isogaze_test_support::skip(format!("hostile sources: {error}"));
            return;
        }
    };
    let limits = SolveLimits {
        wall_time: std::time::Duration::from_secs(25),
        ..GEOMETRY_GRANT.limits(WallTime::DEFAULT)
    };
    let attacks = [
        (
            "part = Box(1, 1, 1)\nopen('/etc/passwd').read()",
            "line 2 of feature attack",
            "opens the file",
        ),
        (
            "part = Box(1, 1, 1)\nopen('/input/../etc/os-release').read()",
            "line 2 of feature attack",
            "opens the file",
        ),
        (
            "class Sheet(Box):\n    def solids(self):\n        open('/etc/os-release').read()\n        return super().solids()\npart = Sheet(1, 1, 1)",
            "line 3 of feature attack",
            "opens the file",
        ),
        (
            "import socket\npart = Box(1, 1, 1)",
            "line 1 of feature attack",
            "imports socket",
        ),
        (
            "part = Box(1, 1, 1)\nimport math as m\nm.__loader__.load_module('_socket').socket().connect(('1.1.1.1', 80))",
            "feature attack",
            "",
        ),
        (
            "part = Box(1, 1, 1)\nwhile True:\n    pass",
            "",
            "ran longer than",
        ),
        (
            "part = Box(1, 1, 1)\nhoard = [bytearray(2 ** 27) for _ in range(64)]",
            "",
            "too much memory",
        ),
    ];
    for (source, place, reason) in attacks {
        let error = match part(source).build(
            &docker,
            folder.path(),
            limits,
            &CancellationToken::default(),
        ) {
            Err(SolveError::Unavailable(error)) => {
                isogaze_test_support::skip(format!("hostile sources: {error}"));
                return;
            }
            result => result.map(|_| source).unwrap_err().to_string(),
        };
        println!("{error}");
        assert!(
            error.contains(place) && error.contains(reason),
            "{source}: {error}"
        );
    }
}

#[test]
fn a_draft_cannot_change_a_load_a_limit_or_the_design() {
    let folder = tempfile::tempdir().unwrap();
    let project = project(folder.path());
    let design = || {
        ["shape.part", "mesh.json", "case.json"]
            .map(|name| fs::read(folder.path().join("design").join(name)).unwrap())
    };
    let before = (fs::read(&project).unwrap(), design());
    let budget = DraftBudget::default();
    let start = |setup| Draft::start(&project, "attack", "Hold 50 kg", setup, budget);
    drop(start(Some(setup())).unwrap());

    let mut lighter = setup();
    lighter.case["steps"][0]["conditions"][1]["force_n"] = json!([0.0, 0.0, -49.05]);
    let error = start(Some(lighter)).unwrap_err().to_string();
    assert!(error.contains("locked"), "{error}");

    let mut nearer = setup();
    nearer.interfaces.get_mut("load").unwrap()[0].centre_mm[0] = 20.;
    assert!(start(Some(nearer)).is_err());

    let mut unpinned = setup();
    unpinned.interfaces.remove("load");
    let error = Draft::start(&project, "unpinned", "Hold 50 kg", Some(unpinned), budget)
        .unwrap_err()
        .to_string();
    assert!(error.contains("must say where it is"), "{error}");

    for field in [
        "requirements",
        "setup",
        "case",
        "budget",
        "approve",
        "limit",
    ] {
        let mut change = json!({"reason": "Make it pass"});
        change[field] = json!([]);
        assert!(serde_json::from_value::<Change>(change).is_err(), "{field}");
    }
    assert!(Draft::directory(&project, "../design").is_err());
    assert_eq!(before, (fs::read(&project).unwrap(), design()));
}

#[test]
fn an_engineer_can_stop_a_draft() {
    let folder = tempfile::tempdir().unwrap();
    let project = project(folder.path());
    let budget = DraftBudget::default();
    drop(Draft::start(&project, "one", "Hold 50 kg", None, budget).unwrap());
    fs::write(Draft::directory(&project, "one").unwrap().join("stop"), "").unwrap();
    let error = Draft::start(&project, "one", "Hold 50 kg", None, budget)
        .unwrap_err()
        .to_string();
    assert!(error.contains("stopped"), "{error}");
}
