#![cfg(unix)]

use std::{fs, path::Path, process::Command};

use isogaze_core::confinement::FilesystemConfinement;

#[test]
fn killing_the_plugin_coordinator_stops_its_confined_process() {
    if !FilesystemConfinement::available() {
        return;
    }
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let staging = root.join("staging");
    fs::create_dir(&staging).unwrap();
    let input = root.join("input.vtu");
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu"),
        &input,
    )
    .unwrap();
    let source = root.join("wait.c");
    let program = root.join("wait");
    fs::write(
        &source,
        r#"
#include <stdio.h>
#include <unistd.h>
int main(void) {
    FILE *marker = fopen("worker.pid", "w");
    if (!marker) return 1;
    fprintf(marker, "%d\n", (int)getpid());
    fclose(marker);
    for (;;) sleep(1);
}
"#,
    )
    .unwrap();
    assert!(
        Command::new("cc")
            .arg(source)
            .arg("-o")
            .arg(program)
            .status()
            .unwrap()
            .success()
    );
    let manifest = root.join("plugin.json");
    fs::write(&manifest, r#"{"version":1,"name":"wait","executable":"wait","kind":"reader","timeout_ms":30000,"memory_mib":128,"parameters":{}}"#).unwrap();
    let command = || {
        let mut child = Command::new(env!("CARGO_BIN_EXE_isogaze"));
        child
            .env("TMPDIR", &staging)
            .env("ISOGAZE_PLUGIN_ROOT", root.join("registry"));
        child
    };
    assert!(
        command()
            .args(["plugin", "install"])
            .arg(manifest)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(
        command()
            .args(["plugin", "enable", "wait"])
            .output()
            .unwrap()
            .status
            .success()
    );

    let destination = root.join("result.vtu");
    let mut parent = command()
        .args(["plugin", "run", "wait"])
        .arg(input)
        .arg(&destination)
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let pid = loop {
        let pid = fs::read_dir(&staging).unwrap().flatten().find_map(|entry| {
            fs::read_to_string(entry.path().join("worker.pid"))
                .ok()
                .and_then(|text| text.trim().parse::<i32>().ok())
        });
        if let Some(pid) = pid {
            break pid;
        }
        if Instant::now() >= deadline {
            let _ = parent.kill();
            let _ = parent.wait();
            panic!("plugin did not start");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    parent.kill().unwrap();
    assert!(!parent.wait().unwrap().success());
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if unsafe { libc::kill(pid, 0) } == -1 {
            assert_eq!(
                std::io::Error::last_os_error().raw_os_error(),
                Some(libc::ESRCH)
            );
            break;
        }
        if Instant::now() >= deadline {
            let _ = unsafe { libc::kill(pid, libc::SIGKILL) };
            panic!("plugin outlived its coordinator");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!destination.exists());
}
