use std::{
    fs::File,
    io::{Read, Write},
    os::fd::{FromRawFd, OwnedFd},
    process::{Command, Stdio},
};

pub fn converse(command: &mut Command, answer: impl FnOnce(&str) -> String) -> (bool, String) {
    let (mut controller, terminal) = pseudo_terminal();
    let side = || Stdio::from(terminal.try_clone().unwrap());
    let mut child = command
        .stdin(side())
        .stderr(side())
        .stdout(side())
        .spawn()
        .unwrap();
    command
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::null());
    drop(terminal);
    let mut shown = String::new();
    let mut buffer = [0; 4096];
    while !shown.contains("to record it: ") {
        match controller.read(&mut buffer) {
            Ok(count) if count > 0 => {
                shown.push_str(&String::from_utf8_lossy(&buffer[..count]));
            }
            _ => return (child.wait().unwrap().success(), shown),
        }
    }
    writeln!(controller, "{}", answer(&shown)).unwrap();
    while let Ok(count) = controller.read(&mut buffer) {
        if count == 0 {
            break;
        }
        shown.push_str(&String::from_utf8_lossy(&buffer[..count]));
    }
    (child.wait().unwrap().success(), shown)
}

pub fn requested_code(shown: &str) -> String {
    let (_, rest) = shown.rsplit_once("Type ").unwrap();
    rest.split_once(' ').unwrap().0.into()
}

fn pseudo_terminal() -> (File, OwnedFd) {
    let (mut controller, mut terminal) = (0, 0);
    let opened = unsafe {
        libc::openpty(
            &mut controller,
            &mut terminal,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(opened, 0);
    unsafe {
        (
            File::from_raw_fd(controller),
            OwnedFd::from_raw_fd(terminal),
        )
    }
}
