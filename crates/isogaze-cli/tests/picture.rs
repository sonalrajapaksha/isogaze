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
    let source = folder.path().join("f-cube.vtu");
    fs::copy(fixture("f-cube.vtu"), &source).unwrap();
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

const SMALL: [&str; 5] = ["--size", "60x40", "--processor", "--samples", "1"];

fn with(options: &[&'static str]) -> Vec<&'static str> {
    [&SMALL[..], options].concat()
}

fn quads(folder: &Path, extra: &str) -> PathBuf {
    let path = folder.join("quad.vtu");
    let text = format!(
        r#"<VTKFile type="UnstructuredGrid" version="1.0" byte_order="LittleEndian"><UnstructuredGrid><Piece NumberOfPoints="4" NumberOfCells="1"><Points><DataArray type="Float64" NumberOfComponents="3" format="ascii">0 0 0 1 0 0 1 1 0 0 1 0</DataArray></Points><Cells><DataArray type="Int64" Name="connectivity" format="ascii">0 1 2 3</DataArray><DataArray type="Int64" Name="offsets" format="ascii">4</DataArray><DataArray type="UInt8" Name="types" format="ascii">9</DataArray></Cells><PointData>{extra}</PointData></Piece></UnstructuredGrid></VTKFile>"#
    );
    fs::write(&path, text).unwrap();
    path
}

#[test]
fn a_binary_vtu_is_drawn_like_the_same_ascii_file() {
    let folder = tempfile::tempdir().unwrap();
    let ascii = quads(
        folder.path(),
        r#"<DataArray type="UInt8" Name="level" format="ascii">1 2 3 4</DataArray>"#,
    );
    let binary = folder.path().join("binary.vtu");
    fs::write(
        &binary,
        fs::read_to_string(&ascii).unwrap().replace(
            r#"Name="level" format="ascii">1 2 3 4<"#,
            r#"Name="level" format="binary">BAAAAAECAwQ=<"#,
        ),
    )
    .unwrap();
    let pictures = [&ascii, &binary].map(|source| {
        let out = source.with_extension("png");
        let written = isogaze("picture", source, &SMALL, &out);
        assert!(written.status.success(), "{}", text(&written));
        fs::read(out).unwrap()
    });
    assert_eq!(pictures[0], pictures[1]);
    let written = isogaze(
        "movie",
        &binary,
        &with(&["--orbit", "--frames", "2"]),
        &folder.path().join("turn"),
    );
    assert!(written.status.success(), "{}", text(&written));
}

#[test]
fn every_calculix_step_can_be_drawn() {
    let folder = tempfile::tempdir().unwrap();
    for name in ["tetra-ascii", "tetra-binary"] {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/frd")
            .join(name)
            .with_extension("frd");
        let steps = folder.path().join(name);
        let written = isogaze("movie", &source, &with(&["--time-steps"]), &steps);
        assert!(written.status.success(), "{}", text(&written));
        assert_eq!(steps.read_dir().unwrap().count(), 2);
        let missing = isogaze(
            "picture",
            &source,
            &with(&["--time", "12345"]),
            &folder.path().join("none.png"),
        );
        assert!(!missing.status.success());
        let listed = text(&missing);
        let times = listed.split("The steps are ").nth(1).unwrap();
        let last = times.trim().split(", ").nth(1).unwrap();
        let mut options = SMALL.to_vec();
        options.extend(["--time", last]);
        let out = folder.path().join(format!("{name}.png"));
        let written = isogaze("picture", &source, &options, &out);
        assert!(written.status.success(), "{}", text(&written));
    }
}

#[test]
fn a_component_that_the_field_does_not_have_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let source = quads(
        folder.path(),
        r#"<DataArray type="Float64" Name="uv" NumberOfComponents="2" format="ascii">1 2 3 4 5 6 7 8</DataArray>"#,
    );
    let out = folder.path().join("z.png");
    let options = with(&["--field", "uv", "--component", "z"]);
    let refused = isogaze("picture", &source, &options, &out);
    assert!(!refused.status.success() && !out.exists());
    assert!(
        text(&refused).contains("two components"),
        "{}",
        text(&refused)
    );
    let options = with(&["--field", "uv", "--component", "y"]);
    let written = isogaze("picture", &source, &options, &out);
    assert!(written.status.success(), "{}", text(&written));
}

#[test]
fn a_range_with_the_minimum_above_the_maximum_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let out = folder.path().join("view.png");
    let source = fixture("f-cube.vtu");
    let refused = isogaze("picture", &source, &with(&["--range", "100,0"]), &out);
    assert!(!refused.status.success() && !out.exists());
    assert!(text(&refused).contains("--range"), "{}", text(&refused));
    let written = isogaze("picture", &source, &with(&["--range", "0,100"]), &out);
    assert!(written.status.success(), "{}", text(&written));
}

#[test]
fn a_huge_frame_rate_gives_the_frame_rate_error() {
    let folder = tempfile::tempdir().unwrap();
    let options = with(&["--orbit", "--fps", "1000000000"]);
    let out = folder.path().join("turn.gif");
    let refused = isogaze("movie", &fixture("f-cube.vtu"), &options, &out);
    assert!(
        text(&refused).contains("1 to 60 frames"),
        "{}",
        text(&refused)
    );
}

#[test]
fn a_transparent_mp4_is_refused_before_anything_is_written() {
    let folder = tempfile::tempdir().unwrap();
    let options = with(&["--orbit", "--background", "transparent"]);
    let out = folder.path().join("turn.mp4");
    let refused = isogaze("movie", &fixture("f-cube.vtu"), &options, &out);
    assert!(!refused.status.success() && !out.exists());
    assert!(text(&refused).contains("transparent"), "{}", text(&refused));
}
