#![cfg(unix)]

use std::{fs, path::Path, process::Command};

use isogaze_core::confinement::FilesystemConfinement;
use tempfile::tempdir;

#[test]
fn explicit_plugins_are_typed_enabled_supervised_and_bounded() {
    if !FilesystemConfinement::available() {
        return;
    }
    let temp = tempdir().unwrap();
    let root = temp.path();
    let program = root.join("reader.c");
    let private = root.join("outside");
    let input = root.join("sample.vtu");
    let output = root.join("result.vtu");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
    fs::copy(fixture, &input).unwrap();
    fs::write(&private, "outside").unwrap();
    fs::write(
        &program,
        r#"
#include <stdio.h>
#include <string.h>
#include <unistd.h>

int main(void) {
    char line[65536];
    if (!fgets(line, sizeof(line), stdin)) return 2;
    char *input = strstr(line, "\"input\":\"");
    char *secret = strstr(line, "\"secret\":\"");
    if (!input || !secret) return 3;
    input += 9;
    secret += 10;
    *strchr(input, '"') = 0;
    *strchr(secret, '"') = 0;
    FILE *outside = fopen(secret, "r");
    if (outside) return 4;
    if (strstr(secret, "/wait/")) for (;;) sleep(1);
    FILE *data = fopen(input, "r");
    FILE *output = fopen("result.vtu", "w");
    if (!data || !output) return 5;
    int byte;
    while ((byte = fgetc(data)) != EOF) if (fputc(byte, output) == EOF) return 6;
    return fclose(data) || fclose(output);
}
"#,
    )
    .unwrap();
    let result = Command::new("cc")
        .arg(&program)
        .arg("-o")
        .arg(root.join("reader"))
        .status()
        .unwrap();
    assert!(result.success());
    let plugin = root.join("plugin.json");
    let params = root.join("params.json");
    let parameters = |value: serde_json::Value| {
        fs::write(
            &params,
            serde_json::to_vec(&serde_json::json!({"secret": value})).unwrap(),
        )
        .unwrap();
    };
    let command = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_isogaze"))
            .env("ISOGAZE_PLUGIN_ROOT", root.join("registry"))
            .arg("plugin")
            .args(args)
            .output()
            .unwrap()
    };
    let install = |name: &str, timeout_ms: u64| {
        let manifest = serde_json::json!({
            "version": 1,
            "name": name,
            "executable": "reader",
            "kind": "reader",
            "parameters": {"secret": "string"},
            "timeout_ms": timeout_ms,
            "memory_mib": 256,
        });
        fs::write(&plugin, manifest.to_string()).unwrap();
        let result = command(&["install", plugin.to_str().unwrap()]);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    let fixture = [
        "run",
        "test-reader",
        input.to_str().unwrap(),
        output.to_str().unwrap(),
        params.to_str().unwrap(),
    ];
    install("test-reader", 60_000);
    parameters(serde_json::json!(private));
    assert!(!command(&fixture).status.success());
    assert!(command(&["enable", "test-reader"]).status.success());
    parameters(serde_json::json!(3));
    assert!(!command(&fixture).status.success());
    parameters(serde_json::json!(private));
    let result = command(&fixture);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(output.is_file());
    assert!(command(&["disable", "test-reader"]).status.success());
    assert!(!command(&fixture).status.success());

    install("time-limited-reader", 500);
    assert!(command(&["enable", "time-limited-reader"]).status.success());
    parameters(serde_json::json!(root.join("wait").join("outside")));
    let unfinished = root.join("unfinished.vtu");
    let timeout = command(&[
        "run",
        "time-limited-reader",
        input.to_str().unwrap(),
        unfinished.to_str().unwrap(),
        params.to_str().unwrap(),
    ]);
    assert!(!timeout.status.success());
    assert!(String::from_utf8_lossy(&timeout.stderr).contains("time limit"));
    assert!(!unfinished.exists());
}
