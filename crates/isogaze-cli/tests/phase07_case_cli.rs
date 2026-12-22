#[path = "../../isogaze-pipeline/tests/support/mod.rs"]
mod support;

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!("isogaze-case-{tag}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn isogaze(args: &[&Path]) -> (i32, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .args(args)
        .output()
        .unwrap();
    (
        output.status.code().unwrap(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn case_write_validates_and_generates_input_for_both_templates() {
    let root = Scratch::new("templates");
    let meshes = [
        (
            "laminar-pipe",
            support::template_pipe_mesh(root.path()),
            "0/U",
        ),
        (
            "linear-cantilever",
            support::template_beam_mesh(root.path()),
            "beam.inp",
        ),
    ];
    for (template, mesh, generated) in meshes {
        let (code, document, _) =
            isogaze(&["case".as_ref(), "template".as_ref(), template.as_ref()]);
        assert_eq!(code, 0);
        let case = root.path().join(format!("{template}.json"));
        let output = root.path().join(template);
        fs::write(&case, &document).unwrap();
        let write = |case: &Path| {
            isogaze(&[
                "case".as_ref(),
                "write".as_ref(),
                case,
                "--mesh".as_ref(),
                &mesh,
                "--out".as_ref(),
                &output,
            ])
        };

        let refused = root.path().join("refused.json");
        fs::write(&refused, document.replacen("\"regions\"", "\"region\"", 1)).unwrap();
        let (code, _, message) = write(&refused);
        assert_eq!(code, 2);
        assert!(message.contains("regions"), "{message}");
        assert!(!output.exists());

        let (code, summary, message) = write(&case);
        assert_eq!(code, 0, "{message}");
        assert!(summary.contains("\"mesh_sha256\""), "{summary}");
        assert!(output.join(generated).is_file());
        assert_eq!(write(&case).0, 5);

        fs::write(&refused, document.replacen("2", "9", 1)).unwrap();
        assert_eq!(write(&refused).0, 3);
    }
}

#[test]
fn case_write_accepts_version_one_without_a_mesh() {
    let root = Scratch::new("structured");
    let case = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase06/cantilever.json");
    let output = root.path().join("input");
    let (code, _, message) = isogaze(&[
        "case".as_ref(),
        "write".as_ref(),
        &case,
        "--out".as_ref(),
        &output,
    ]);
    assert_eq!(code, 0, "{message}");
    assert!(
        fs::read_to_string(output.join("beam.inp"))
            .unwrap()
            .contains("C3D8I")
    );
}
