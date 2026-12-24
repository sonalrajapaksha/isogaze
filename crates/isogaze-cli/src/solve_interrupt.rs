use isogaze_core::graph::CancellationToken;
use isogaze_pipeline::SolveError;

#[cfg(unix)]
mod unix {
    use super::*;
    use std::{
        io,
        sync::{
            atomic::{AtomicBool, Ordering},
            mpsc::{self, RecvTimeoutError},
        },
        thread,
        time::Duration,
    };

    static INTERRUPTED: AtomicBool = AtomicBool::new(false);

    extern "C" fn interrupt(_: libc::c_int) {
        INTERRUPTED.store(true, Ordering::Relaxed);
    }

    pub(super) fn run<T>(
        token: &CancellationToken,
        solve: impl FnOnce() -> Result<T, SolveError>,
    ) -> Result<T, SolveError> {
        let restore = SignalHandler::install()?;
        let (done, wait) = mpsc::channel::<()>();
        let result = thread::scope(|scope| {
            scope.spawn(move || {
                while wait.recv_timeout(Duration::from_millis(10)) == Err(RecvTimeoutError::Timeout)
                {
                    if INTERRUPTED.load(Ordering::Relaxed) {
                        token.cancel();
                        return;
                    }
                }
            });
            let result = solve();
            drop(done);
            result
        });
        drop(restore);
        result
    }

    struct SignalHandler(libc::sighandler_t);

    impl SignalHandler {
        fn install() -> io::Result<Self> {
            INTERRUPTED.store(false, Ordering::Relaxed);
            let previous =
                unsafe { libc::signal(libc::SIGINT, interrupt as *const () as libc::sighandler_t) };
            if previous == libc::SIG_ERR {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(previous))
        }
    }

    impl Drop for SignalHandler {
        fn drop(&mut self) {
            unsafe { libc::signal(libc::SIGINT, self.0) };
        }
    }
}

pub(crate) fn with_interrupt<T>(
    _token: &CancellationToken,
    solve: impl FnOnce() -> Result<T, SolveError>,
) -> Result<T, SolveError> {
    #[cfg(unix)]
    return unix::run(_token, solve);
    #[cfg(not(unix))]
    solve()
}
