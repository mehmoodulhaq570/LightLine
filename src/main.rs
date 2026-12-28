#![cfg_attr(windows, windows_subsystem = "windows")]

// `--cfg port_ui` compiles the UI for Linux and macOS too, to count what is
// still missing there (docs/port/STEP3.md, rule 3).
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
    eprintln!("LightLine currently supports Windows only.");
}
