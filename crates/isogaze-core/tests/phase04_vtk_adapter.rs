use isogaze_core::{Association, vtk_xml::read_vtu_ascii};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

fn json_string(value: &str) -> String {
    let mut result = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => result.push_str("\\\""),
            '\\' => result.push_str("\\\\"),
            c if c <= '\u{1f}' => result.push_str(&format!("\\u{:04x}", c as u32)),
            c => result.push(c),
        }
    }
    result.push('"');
    result
}

#[test]
fn optional_vtk_worker_outputs_are_read_by_core() {
    let Some(python) = std::env::var_os("ISOGAZE_VTK_PYTHON") else {
        isogaze_test_support::skip(
            "the VTK adapter test: set ISOGAZE_VTK_PYTHON to the VTK-enabled interpreter",
        );
        return;
    };
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = std::env::temp_dir().join(format!(
        "isogaze-adapter-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    let cases = [
        (
            "openfoam",
            "openfoam-cube/case.foam",
            "internalMesh",
            "p",
            1.0,
            150.0,
        ),
        (
            "openfoam",
            "openfoam-binary/case.foam",
            "internalMesh",
            "p",
            1.0,
            150.0,
        ),
        (
            "openfoam_decomposed",
            "openfoam-decomposed/case.foam",
            "internalMesh",
            "p",
            0.0,
            135.0,
        ),
        ("vtkhdf", "cube.vtkhdf", "", "pressure", 0.0, 135.0),
        ("exodus", "cube-time.e", "internalMesh", "p", 1.0, 150.0),
    ];
    for (index, (kind, source, block, field, time, expected)) in cases.into_iter().enumerate() {
        let source = root.join("fixtures/phase-04").join(source);
        let output = dir.join(format!("{index}.vtu"));
        let time_option = if kind == "vtkhdf" {
            String::new()
        } else {
            format!(",\"time\":{time}")
        };
        let request = format!(
            "{{\"format\":{},\"source\":{},\"output\":{},\"block\":{},\"point_arrays\":[],\"cell_arrays\":[{}]{time_option}}}",
            json_string(kind),
            json_string(source.to_str().unwrap()),
            json_string(output.to_str().unwrap()),
            json_string(block),
            json_string(field)
        );
        let mut child = Command::new(&python)
            .arg(root.join("tools/vtk-adapter/worker.py"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(request.as_bytes())
            .unwrap();
        let result = child.wait_with_output().unwrap();
        assert!(
            result.status.success(),
            "{} {}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        let data = read_vtu_ascii(&output, 9).unwrap();
        assert_eq!(data.fields.len(), 1);
        assert_eq!(
            data.field(Association::Cell, field)
                .unwrap()
                .values
                .value_f64(0),
            Some(expected)
        );
        assert_eq!(data.source_generation, 9);
    }
    fs::remove_dir_all(dir).unwrap();
}
