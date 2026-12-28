//! Ending when the system asks: SIGTERM (a shutdown, `kill`), SIGHUP (the
//! terminal LightLine was started from closed) and SIGINT (Ctrl+C there).

use super::win::{Message, send};
use std::sync::atomic::{AtomicI32, Ordering};

/// Where the handler writes: a pipe that a thread waits at. Little else is
/// allowed in a signal handler.
static PIPE: AtomicI32 = AtomicI32::new(-1);

extern "C" fn tell(_signal: libc::c_int) {
    let pipe = PIPE.load(Ordering::Relaxed);
    let byte = 1u8;
    // A handler must leave errno as it was; `write` may change it.
    unsafe {
        let kept = std::io::Error::last_os_error().raw_os_error();
        libc::write(pipe, (&raw const byte).cast(), 1);
        #[cfg(target_os = "linux")]
        if let Some(kept) = kept {
            *libc::__errno_location() = kept;
        }
        #[cfg(target_os = "macos")]
        if let Some(kept) = kept {
            *libc::__error() = kept;
        }
    }
}

/// Has each of them come to the event loop as `Message::Quit`. Programs
/// LightLine starts are not affected: a handler isn't passed on.
pub(super) fn listen() {
    let mut ends = [0; 2];
    if unsafe { libc::pipe(ends.as_mut_ptr()) } != 0 {
        return;
    }
    let [read, write] = ends;
    unsafe {
        for end in ends {
            libc::fcntl(end, libc::F_SETFD, libc::FD_CLOEXEC);
        }
        libc::fcntl(write, libc::F_SETFL, libc::O_NONBLOCK);
    }
    PIPE.store(write, Ordering::Relaxed);
    std::thread::spawn(move || {
        let mut byte = 0u8;
        loop {
            let got = unsafe { libc::read(read, (&raw mut byte).cast(), 1) };
            if got == 1 {
                send(Message::Quit);
            } else if got == 0
                || std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted
            {
                return;
            }
        }
    });
    let handler = tell as extern "C" fn(libc::c_int);
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = handler as libc::sighandler_t;
        action.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut action.sa_mask);
        for signal in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT] {
            // One that LightLine was started to ignore (`nohup`) stays so.
            let mut before: libc::sigaction = std::mem::zeroed();
            libc::sigaction(signal, std::ptr::null(), &mut before);
            if before.sa_sigaction != libc::SIG_IGN {
                libc::sigaction(signal, &action, std::ptr::null_mut());
            }
        }
    }
}
