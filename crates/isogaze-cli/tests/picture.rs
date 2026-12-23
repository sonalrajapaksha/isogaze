use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/phase-02")
        .join(name)
}

fn isogaze(command: &str, source: &Path, options: &[&str], out: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .arg(command)
        .arg(source)
        .arg("--out")
        .arg(out)
        .args(options)
        .output()
        .unwrap()
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn a_picture_is_written_at_the_asked_size_and_never_replaced_without_leave() {
    let folder = tempfile::tempdir().unwrap();
    let out = folder.path().join("view.png");
    let options = ["--size", "120x90", "--processor", "--samples", "1"];
    let written = isogaze("picture", &fixture("f-mesh.vtu"), &options, &out);
    assert!(written.status.success(), "{}", text(&written));
    let bytes = fs::read(&out).unwrap();
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&bytes[16..24], &[0, 0, 0, 120, 0, 0, 0, 90]);
    let refused = isogaze("picture", &fixture("f-cube.vtu"), &options, &out);
    assert!(!refused.status.success());
    assert_eq!(fs::read(&out).unwrap(), bytes);
}

#[test]
fn a_saved_project_draws_its_builtin_slice() {
    let folder = tempfile::tempdir().unwrap();
    let source = fixture("f-cube.vtu");
    let project = folder.path().join("slice.json");
    let created = isogaze(
        "save-project",
        &source,
        &[
            "--slice-field",
            "pressure",
            "--slice-normal",
            "0,0,1",
            "--slice-offset",
            "0.4",
            "--contour-field",
            "pressure",
            "--contour-value",
            "10000",
        ],
        &project,
    );
    assert!(created.status.success(), "{}", text(&created));

    let options = [
        "--processor",
        "--size",
        "160x120",
        "--camera",
        "65,55,1",
        "--field",
        "pressure",
        "--no-axes",
        "--no-legend",
    ];
    let plain = folder.path().join("plain.png");
    let sliced = folder.path().join("sliced.png");
    for (input, output) in [(&source, &plain), (&project, &sliced)] {
        let result = isogaze("picture", input, &options, output);
        assert!(result.status.success(), "{}", text(&result));
    }
    assert_ne!(fs::read(plain).unwrap(), fs::read(sliced).unwrap());
}

#[test]
fn a_volume_names_its_grid() {
    let folder = tempfile::tempdir().unwrap();
    let out = folder.path().join("volume.png");
    let options = [
        "--size",
        "80x60",
        "--processor",
        "--samples",
        "1",
        "--volume",
        "24",
    ];
    let written = isogaze("picture", &fixture("f-cube.vtu"), &options, &out);
    assert!(
        text(&written).contains("Volume sampled on 24"),
        "{}",
        text(&written)
    );
}

#[test]
fn a_movie_shows_every_time_step_once() {
    let folder = tempfile::tempdir().unwrap();
    let out = folder.path().join("steps");
    let options = [
        "--time-steps",
        "--size",
        "60x40",
        "--processor",
        "--samples",
        "1",
    ];
    let written = isogaze("movie", &fixture("time-series/f-time.pvd"), &options, &out);
    assert!(written.status.success(), "{}", text(&written));
    let mut names: Vec<_> = fs::read_dir(&out)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        ["frame_00001.png", "frame_00002.png", "frame_00003.png"]
    );
}

#[test]
fn impossible_requests_are_refused_in_plain_words() {
    let folder = tempfile::tempdir().unwrap();
    let out = folder.path().join("view.png");
    let mesh = fixture("f-mesh.vtu");
    for (command, options, reason) in [
        ("picture", vec!["--size", "9000x100"], "7680"),
        (
            "picture",
            vec!["--field", "nothing"],
            "no field named 'nothing'",
        ),
        ("picture", vec!["--time", "7"], "no time step at 7"),
        (
            "picture",
            vec!["--volume", "24", "--field", "none"],
            "needs a field",
        ),
        ("movie", vec!["--orbit"], "folder"),
    ] {
        let refused = isogaze(command, &mesh, &options, &out);
        assert!(!refused.status.success(), "{options:?}");
        assert!(text(&refused).contains(reason), "{}", text(&refused));
        assert!(!out.exists());
    }
}
