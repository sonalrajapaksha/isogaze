use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};

static WORK_AT_RISK: AtomicBool = AtomicBool::new(false);
static REQUESTED: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuitAnswer {
    Now,
    AskFirst,
}

pub fn answer_quit(work_at_risk: bool) -> QuitAnswer {
    if work_at_risk {
        QuitAnswer::AskFirst
    } else {
        QuitAnswer::Now
    }
}

pub fn set_work_at_risk(at_risk: bool) {
    WORK_AT_RISK.store(at_risk, Ordering::Relaxed);
}

pub fn take_request() -> bool {
    REQUESTED.swap(false, Ordering::Relaxed)
}

pub fn install(ctx: &egui::Context) {
    if let Err(problem) = platform::install(ctx) {
        eprintln!("[QUIT] {problem}");
    }
}

pub fn is_installed() -> bool {
    platform::is_installed()
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use super::*;

    pub fn install(_ctx: &egui::Context) -> Result<(), String> {
        Ok(())
    }

    pub fn is_installed() -> bool {
        true
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use objc2::{
        MainThreadMarker, ffi,
        rc::Retained,
        runtime::{AnyClass, AnyObject, Imp, Sel},
        sel,
    };
    use std::{
        ffi::CStr,
        panic::{AssertUnwindSafe, catch_unwind},
        ptr,
        sync::OnceLock,
    };

    const DELEGATE_CLASS: &CStr = c"WinitApplicationDelegate";
    const ANSWER_SIGNATURE: &CStr = c"Q@:@";
    const TERMINATE_CANCEL: usize = 0;
    const TERMINATE_NOW: usize = 1;

    static CONTEXT: OnceLock<egui::Context> = OnceLock::new();

    pub fn install(ctx: &egui::Context) -> Result<(), String> {
        let _ = CONTEXT.set(ctx.clone());
        let Some(main_thread) = MainThreadMarker::new() else {
            return Err("quitting cannot ask about unsaved work outside the main thread".into());
        };
        let added = catch_unwind(AssertUnwindSafe(|| add_answer(main_thread)))
            .unwrap_or_else(|_| Err("AppKit gave an unexpected answer".into()));
        let Err(problem) = added else {
            return Ok(());
        };
        let menu = catch_unwind(AssertUnwindSafe(|| close_from_menu(main_thread)));
        Err(match menu {
            Ok(true) => format!(
                "{problem}. Quit in the menu asks about unsaved work, but Quit in the Dock and a logout do not"
            ),
            _ => format!("{problem}. Quitting does not ask about unsaved work"),
        })
    }

    pub fn is_installed() -> bool {
        let Some(main_thread) = MainThreadMarker::new() else {
            return false;
        };
        catch_unwind(AssertUnwindSafe(|| {
            delegate(main_thread).is_some_and(|delegate| {
                delegate
                    .class()
                    .instance_method(sel!(applicationShouldTerminate:))
                    .is_some_and(|method| method.implementation() as usize == answer_address())
            })
        }))
        .unwrap_or(false)
    }

    fn application(_main_thread: MainThreadMarker) -> Option<Retained<AnyObject>> {
        let class = AnyClass::get(c"NSApplication")?;
        unsafe { objc2::msg_send![class, sharedApplication] }
    }

    fn delegate(main_thread: MainThreadMarker) -> Option<Retained<AnyObject>> {
        let application = application(main_thread)?;
        unsafe { objc2::msg_send![&*application, delegate] }
    }

    fn add_answer(main_thread: MainThreadMarker) -> Result<(), String> {
        let application = application(main_thread).ok_or("there is no NSApplication")?;
        let delegate = delegate(main_thread).ok_or("the application has no delegate")?;
        let class = delegate.class();
        if class.name() != DELEGATE_CLASS {
            return Err(format!("the application delegate is a {:?}", class.name()));
        }
        if class
            .instance_method(sel!(applicationShouldTerminate:))
            .is_some()
        {
            return if is_installed() {
                Ok(())
            } else {
                Err("the application delegate already answers a quit".into())
            };
        }
        let added = unsafe {
            ffi::class_addMethod(
                ptr::from_ref(class).cast_mut(),
                sel!(applicationShouldTerminate:),
                answer_implementation(),
                ANSWER_SIGNATURE.as_ptr(),
            )
        };
        if !added.as_bool() {
            return Err("the application delegate accepts no new method".into());
        }
        unsafe {
            let _: () = objc2::msg_send![&*application, setDelegate: ptr::null::<AnyObject>()];
            let _: () = objc2::msg_send![&*application, setDelegate: &*delegate];
        }
        Ok(())
    }

    type Answer = extern "C-unwind" fn(&AnyObject, Sel, *const AnyObject) -> usize;

    fn answer_implementation() -> Imp {
        unsafe { std::mem::transmute::<Answer, Imp>(application_should_terminate) }
    }

    fn answer_address() -> usize {
        application_should_terminate as Answer as usize
    }

    extern "C-unwind" fn application_should_terminate(
        _delegate: &AnyObject,
        _command: Sel,
        _sender: *const AnyObject,
    ) -> usize {
        match answer_quit(WORK_AT_RISK.load(Ordering::Relaxed)) {
            QuitAnswer::Now => TERMINATE_NOW,
            QuitAnswer::AskFirst => {
                REQUESTED.store(true, Ordering::Relaxed);
                let _ = catch_unwind(AssertUnwindSafe(|| {
                    if let Some(main_thread) = MainThreadMarker::new() {
                        bring_to_front(main_thread);
                    }
                    if let Some(ctx) = CONTEXT.get() {
                        ctx.request_repaint();
                    }
                }));
                TERMINATE_CANCEL
            }
        }
    }

    fn bring_to_front(main_thread: MainThreadMarker) {
        let Some(application) = application(main_thread) else {
            return;
        };
        unsafe {
            let _: () = objc2::msg_send![&*application, unhide: ptr::null::<AnyObject>()];
            let _: () = objc2::msg_send![&*application, activateIgnoringOtherApps: true];
            let windows: Option<Retained<AnyObject>> = objc2::msg_send![&*application, windows];
            let Some(windows) = windows else {
                return;
            };
            let count: usize = objc2::msg_send![&*windows, count];
            for index in 0..count {
                let window: Option<Retained<AnyObject>> =
                    objc2::msg_send![&*windows, objectAtIndex: index];
                let Some(window) = window else {
                    continue;
                };
                let can_be_key: bool = objc2::msg_send![&*window, canBecomeKeyWindow];
                let minimized: bool = objc2::msg_send![&*window, isMiniaturized];
                if minimized {
                    let _: () = objc2::msg_send![&*window, deminiaturize: ptr::null::<AnyObject>()];
                }
                if can_be_key || minimized {
                    let _: () =
                        objc2::msg_send![&*window, makeKeyAndOrderFront: ptr::null::<AnyObject>()];
                }
            }
        }
    }

    fn close_from_menu(main_thread: MainThreadMarker) -> bool {
        let Some(application) = application(main_thread) else {
            return false;
        };
        unsafe {
            let menu: Option<Retained<AnyObject>> = objc2::msg_send![&*application, mainMenu];
            let Some(menu) = menu else {
                return false;
            };
            let menus: isize = objc2::msg_send![&*menu, numberOfItems];
            for index in 0..menus {
                let item: Option<Retained<AnyObject>> =
                    objc2::msg_send![&*menu, itemAtIndex: index];
                let submenu: Option<Retained<AnyObject>> = match &item {
                    Some(item) => objc2::msg_send![&**item, submenu],
                    None => None,
                };
                let Some(submenu) = submenu else {
                    continue;
                };
                let entry: isize = objc2::msg_send![
                    &*submenu,
                    indexOfItemWithTarget: ptr::null::<AnyObject>(),
                    andAction: sel!(terminate:)
                ];
                if entry < 0 {
                    continue;
                }
                let quit: Option<Retained<AnyObject>> =
                    objc2::msg_send![&*submenu, itemAtIndex: entry];
                if let Some(quit) = quit {
                    let _: () = objc2::msg_send![&*quit, setAction: sel!(performClose:)];
                    return true;
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quit_asks_only_when_work_could_be_lost() {
        assert_eq!(answer_quit(false), QuitAnswer::Now);
        assert_eq!(answer_quit(true), QuitAnswer::AskFirst);
    }
}
