//! Small things only the system knows.

/// What an AppImage's runtime tells the program in it. zsh takes an exported
/// ARGV0 for the name of every program it starts, and then cargo and all else
/// that rustup stands in for don't know what they are.
#[cfg(target_os = "linux")]
const OF_THE_APPIMAGE: [&str; 4] = ["ARGV0", "APPDIR", "APPIMAGE", "OWD"];

/// Keeps what an AppImage's runtime set from the programs LightLine starts.
/// At the very start: the environment can only be changed safely while there
/// is one thread.
#[cfg(target_os = "linux")]
pub(super) fn leave_appimage() {
    if std::env::var_os("APPIMAGE").is_none() {
        return;
    }
    for name in OF_THE_APPIMAGE {
        // SAFETY: no other thread runs yet.
        unsafe { std::env::remove_var(name) };
    }
}

/// Whether the desktop lets things move on screen.
pub(in crate::windows_app) fn system_animations() -> bool {
    lightline::skia_canvas::desktop_animations()
}

/// Milliseconds since this process was created (for the "Started in" pill),
/// or None if the system doesn't say.
pub(in crate::windows_app) fn process_age_ms() -> Option<u32> {
    started_ms_ago()
}

/// From /proc, in steps of the kernel's clock (10 ms).
#[cfg(not(target_os = "macos"))]
fn started_ms_ago() -> Option<u32> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let started = started_ticks(&stat)?;
    let ticks_a_second = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).ok()?;
    let started = started.checked_mul(1000)?.checked_div(ticks_a_second)?;
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // The clock that `started` counts on: since the computer started, with
    // the time it was asleep.
    if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now) } != 0 {
        return None;
    }
    let now = u64::try_from(now.tv_sec).ok()? * 1000 + u64::try_from(now.tv_nsec).ok()? / 1_000_000;
    u32::try_from(now.checked_sub(started)?).ok()
}

/// When the process of /proc/<id>/stat started: its 22nd field. The second
/// is the program's name in brackets, which may have spaces and brackets.
#[cfg(any(test, not(target_os = "macos")))]
fn started_ticks(stat: &str) -> Option<u64> {
    let (_, after_name) = stat.rsplit_once(')')?;
    after_name.split_whitespace().nth(19)?.parse().ok()
}

#[cfg(target_os = "macos")]
fn started_ms_ago() -> Option<u32> {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let read = unsafe {
        libc::proc_pidinfo(
            libc::getpid(),
            libc::PROC_PIDTBSDINFO,
            0,
            (&raw mut info).cast(),
            size,
        )
    };
    if read != size {
        return None;
    }
    let started = std::time::Duration::from_secs(info.pbi_start_tvsec)
        + std::time::Duration::from_micros(info.pbi_start_tvusec);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    u32::try_from(now.checked_sub(started)?.as_millis()).ok()
}

/// Minutes since 1970 in local time: `ms` since 1970, with the time zone and
/// daylight saving there were then.
pub(in crate::windows_app) fn local_minutes(ms: u64) -> i64 {
    let seconds = (ms / 1000) as i64;
    let mut local: libc::tm = unsafe { std::mem::zeroed() };
    let time = seconds as libc::time_t;
    let known = !unsafe { libc::localtime_r(&time, &mut local) }.is_null();
    let offset = if known { local.tm_gmtoff } else { 0 };
    (seconds + offset).div_euclid(60)
}

/// Neither desktop has voice typing that a program can start.
pub(in crate::windows_app) fn start_voice_typing() {}

/// How far the mouse moves with a button held, in pixels, before it's a drag:
/// what Windows uses. winit doesn't say what the desktop's own is.
pub(in crate::windows_app) fn drag_distance() -> i32 {
    4
}

/// Whether the key of LightLine's shortcuts is the Control key itself.
pub(in crate::windows_app) const COMMAND_IS_CONTROL: bool = !cfg!(target_os = "macos");

/// What the shell is sent instead of a key, where the system has keys of its
/// own to move and delete with.
#[cfg(target_os = "macos")]
pub(in crate::windows_app) use super::mac_keys::shell_text;

#[cfg(not(target_os = "macos"))]
pub(in crate::windows_app) fn shell_text(
    _key: u32,
    _command: bool,
    _alt: bool,
) -> Option<&'static str> {
    None
}

/// What showing a file in the system's file manager is called.
pub(in crate::windows_app) const REVEAL_LABEL: &str = if cfg!(target_os = "macos") {
    "Reveal in Finder"
} else {
    "Open Containing Folder"
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_start_is_the_field_after_the_name() {
        let stat = "42 (a (b) c d) S 1 42 42 0 -1 4194304 100 0 0 0 7 8 0 0 20 0 3 0 98765 1 2 3";
        assert_eq!(started_ticks(stat), Some(98765));
        assert_eq!(started_ticks("42 (x) S 1"), None);
        assert_eq!(started_ticks(""), None);
    }

    #[test]
    fn this_process_started_lately() {
        // Tests run for minutes at most.
        assert!(started_ms_ago().is_some_and(|age| age < 3_600_000));
    }

    #[test]
    fn local_time_is_within_a_day_of_utc() {
        let minutes = 29_000_000;
        let local = local_minutes(minutes * 60_000);
        assert!((local - minutes as i64).abs() <= 14 * 60);
        assert_eq!(local_minutes(minutes * 60_000 + 59_999), local);
        assert_eq!(local_minutes((minutes + 1) * 60_000), local + 1);
    }
}

/// Throwaway: when a stage of the start is reached.
pub(super) fn mark(what: &str) {
    if std::env::var_os("LIGHTLINE_MARKS").is_some() {
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
        unsafe {
            libc::proc_pidinfo(libc::getpid(), libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size);
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64() * 1000.0;
        let age = now - info.pbi_start_tvsec as f64 * 1000.0 - info.pbi_start_tvusec as f64 / 1000.0;
        eprintln!("MARK {what} {age:.1}");
    }
}
