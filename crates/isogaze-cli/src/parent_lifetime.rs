use std::io::{self, Read};

pub(super) fn on_input_end(callback: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        let _ = io::stdin().lock().read_exact(&mut [0_u8; 1]);
        callback();
    });
}

#[cfg(unix)]
pub(super) fn stop_on_closed_output() {
    use std::os::fd::AsRawFd;

    std::thread::spawn(|| {
        let mut output = libc::pollfd {
            fd: io::stdout().as_raw_fd(),
            events: 0,
            revents: 0,
        };
        loop {
            let result = unsafe { libc::poll(&mut output, 1, -1) };
            if result > 0 && output.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0
            {
                std::process::exit(1);
            }
            if result < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                break;
            }
        }
    });
}

#[cfg(not(unix))]
pub(super) fn stop_on_closed_output() {}
