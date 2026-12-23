#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    macos::main();
}

#[cfg(target_os = "macos")]
mod macos {
    use eframe::egui;
    use isogaze_desktop::quit;
    use objc2::{
        class, msg_send,
        rc::Retained,
        runtime::{AnyObject, ClassBuilder},
    };
    use std::{ffi::CString, process::Command, ptr};

    const CASE: &str = "ISOGAZE_TEST_QUIT";
    const STILL_RUNNING: i32 = 7;

    pub fn main() {
        match std::env::var(CASE).as_deref() {
            Ok(case) => quit_once(case),
            Err(_) => {
                expect("WinitApplicationDelegate", "at-risk", STILL_RUNNING);
                expect("WinitApplicationDelegate", "saved", 0);
                expect("AnotherDelegate", "refused", STILL_RUNNING);
                println!("quit: 3 checks passed");
            }
        }
    }

    fn expect(delegate: &str, case: &str, code: i32) {
        let status = Command::new(std::env::current_exe().unwrap())
            .env(CASE, format!("{delegate} {case}"))
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(code), "{delegate} {case}");
    }

    fn quit_once(case: &str) {
        let (name, case) = case.split_once(' ').unwrap();
        let name = CString::new(name).unwrap();
        let class = ClassBuilder::new(&name, class!(NSObject))
            .unwrap()
            .register();
        let application: Retained<AnyObject> =
            unsafe { msg_send![class!(NSApplication), sharedApplication] };
        let delegate: Retained<AnyObject> = unsafe { msg_send![class, new] };
        let _: () = unsafe { msg_send![&*application, setDelegate: &*delegate] };
        quit::install(&egui::Context::default());
        assert_eq!(quit::is_installed(), case != "refused");
        if case == "refused" {
            std::process::exit(STILL_RUNNING);
        }
        quit::set_work_at_risk(case == "at-risk");
        let _: () = unsafe { msg_send![&*application, terminate: ptr::null::<AnyObject>()] };
        assert!(quit::take_request());
        assert!(!quit::take_request());
        std::process::exit(STILL_RUNNING);
    }
}
