#![cfg_attr(windows, windows_subsystem = "windows")]

// The Linux and macOS versions are a preview (docs/LINUX_MACOS.md): they are
// built with `--cfg port_ui`, until they are released.
#[cfg(any(windows, port_ui))]
mod windows_app;

#[cfg(any(windows, port_ui))]
fn main() {
    if let Err(error) = windows_app::run() {
        eprintln!("LightLine: {error}");
    }
}

#[cfg(not(any(windows, port_ui)))]
fn main() {
    eprintln!(
        "LightLine for this system is a preview: build it with \
         RUSTFLAGS=\"--cfg port_ui\" (docs/LINUX_MACOS.md)."
    );
}
