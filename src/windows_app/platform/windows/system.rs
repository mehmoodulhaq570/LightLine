//! Small things only Windows knows.

use super::sys::*;
use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::Storage::FileSystem::FileTimeToLocalFileTime;

/// Only Linux has AppImages.
pub(in crate::windows_app) fn appimage() -> Option<&'static std::path::Path> {
    None
}

/// Windows' "Show animations in Windows" (Accessibility > Visual effects).
pub(in crate::windows_app) fn system_animations() -> bool {
    let mut on: i32 = 1;
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut on as *mut i32).cast(),
            0,
        )
    };
    read == 0 || on != 0
}

/// Milliseconds since this process was created (for the "Started in" pill),
/// or None if Windows doesn't say.
pub(in crate::windows_app) fn process_age_ms() -> Option<u32> {
    // The screenshot check compares two runs, which don't start equally fast.
    #[cfg(debug_assertions)]
    if crate::windows_app::screenshot::checking() {
        return Some(100);
    }
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    let ok = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    };
    if ok == 0 {
        return None;
    }
    // FILETIME counts 100 ns ticks since 1601; Unix time starts 11,644,473,600 s later.
    let created = ((created.dwHighDateTime as u64) << 32) | created.dwLowDateTime as u64;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    let now = (now.as_secs() + 11_644_473_600) * 10_000_000 + u64::from(now.subsec_nanos() / 100);
    u32::try_from(now.checked_sub(created)? / 10_000).ok()
}

// Minutes since 1970 in local time (Windows applies the time zone and
// daylight saving).
pub(in crate::windows_app) fn local_minutes(ms: u64) -> i64 {
    // FILETIME counts 100 ns steps from 1601.
    let ticks = ms * 10_000 + 116_444_736_000_000_000;
    let utc = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut local = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let ticks = if unsafe { FileTimeToLocalFileTime(&utc, &mut local) } != 0 {
        (u64::from(local.dwHighDateTime) << 32) | u64::from(local.dwLowDateTime)
    } else {
        ticks
    };
    (ticks.saturating_sub(116_444_736_000_000_000) / 600_000_000) as i64
}

/// Starts Windows voice typing (the same as Win+H) for the focused box.
pub(in crate::windows_app) fn start_voice_typing() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_LWIN,
    };
    let key = |vk: u16, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [
        key(VK_LWIN, false),
        key(0x48, false),
        key(0x48, true),
        key(VK_LWIN, true),
    ];
    unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    };
}

/// How far the mouse moves with a button held, in pixels, before it's a drag.
pub(in crate::windows_app) fn drag_distance() -> i32 {
    unsafe { GetSystemMetrics(SM_CXDRAG) }.max(1)
}

/// Whether the key of LightLine's shortcuts is the Control key itself.
pub(in crate::windows_app) const COMMAND_IS_CONTROL: bool = true;

/// What the shell is sent instead of a key, where the system has keys of its
/// own to move and delete with: none here.
pub(in crate::windows_app) fn shell_text(
    _key: u32,
    _command: bool,
    _alt: bool,
) -> Option<&'static str> {
    None
}

/// What showing a file in the system's file manager is called.
pub(in crate::windows_app) const REVEAL_LABEL: &str = "Reveal in File Explorer";
