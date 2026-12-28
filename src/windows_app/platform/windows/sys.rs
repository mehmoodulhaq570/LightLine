//! The names the files of this folder share: Win32's, and what goes with them.

pub(super) use lightline::geometry::Size;
pub(super) use std::mem::{size_of, zeroed};
pub(super) use std::ptr::{null, null_mut};
pub(super) use windows_sys::Win32::Foundation::*;
pub(super) use windows_sys::Win32::Graphics::Gdi::*;
pub(super) use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
};
pub(super) use windows_sys::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, CTRL_BREAK_EVENT, CTRL_C_EVENT, GetConsoleWindow,
    SetConsoleCtrlHandler,
};
pub(super) use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
pub(super) use windows_sys::Win32::UI::Controls::Dialogs::*;
pub(super) use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
pub(super) use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
pub(super) use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetKeyState, GetKeyboardLayout, GetKeyboardState, MAPVK_VK_TO_VSC,
    MapVirtualKeyExW, SetFocus, ToUnicodeEx,
};
pub(super) use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// `text` as Windows takes it: UTF-16, ended by a zero.
pub(super) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}
