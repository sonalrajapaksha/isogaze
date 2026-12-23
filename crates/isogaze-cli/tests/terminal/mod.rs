#![allow(dead_code)]

use std::{
    fs::File,
    io::{Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::process::ExitStatusExt,
    },
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

const PROMPT: &str = "to record it: ";
const LIMIT: Duration = Duration::from_secs(60);

struct Session {
    child: Child,
    controller: File,
    shown: String,
}

impl Session {
    fn open(command: &mut Command) -> Self {
        let (controller, terminal) = pseudo_terminal();
        let side = || Stdio::from(terminal.try_clone().unwrap());
        let child = command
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
        let mut session = Self {
            child,
            controller,
            shown: String::new(),
        };
        while !session.shown.contains(PROMPT) && session.read() {}
        session
    }

    fn read(&mut self) -> bool {
        let mut waiting = libc::pollfd {
            fd: self.controller.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let ready = unsafe { libc::poll(&mut waiting, 1, LIMIT.as_millis() as i32) };
        assert!(
            ready > 0,
            "no output for {LIMIT:?}, shown so far: {}",
            self.shown
        );
        let mut buffer = [0; 4096];
        match self.controller.read(&mut buffer) {
            Ok(count) if count > 0 => {
                self.shown
                    .push_str(&String::from_utf8_lossy(&buffer[..count]));
                true
            }
            _ => false,
        }
    }

    fn answer(&mut self, text: &str) {
        writeln!(self.controller, "{text}").unwrap();
    }

    fn wait(&mut self) -> ExitStatus {
        let deadline = Instant::now() + LIMIT;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "still running after {LIMIT:?}, shown so far: {}",
                self.shown
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn converse(command: &mut Command, answer: impl FnOnce(&str) -> String) -> (bool, String) {
    let mut session = Session::open(command);
    if session.shown.contains(PROMPT) {
        let text = answer(&session.shown);
        session.answer(&text);
        while session.read() {}
    }
    (session.wait().success(), std::mem::take(&mut session.shown))
}

pub fn confirm_and_kill_when(command: &mut Command, mut reached: impl FnMut() -> bool) -> bool {
    let mut session = Session::open(command);
    let code = requested_code(&session.shown);
    session.answer(&code);
    let deadline = Instant::now() + LIMIT;
    while !reached() {
        assert!(Instant::now() < deadline, "{}", session.shown);
        if session.child.try_wait().unwrap().is_some() {
            return false;
        }
    }
    session.child.kill().unwrap();
    session.wait().signal() == Some(libc::SIGKILL)
}

pub fn requested_code(shown: &str) -> String {
    let (_, rest) = shown
        .rsplit_once("Type ")
        .unwrap_or_else(|| panic!("no code was requested: {shown}"));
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
