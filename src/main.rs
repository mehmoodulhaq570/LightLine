#![cfg_attr(windows, windows_subsystem = "windows")]

mod windows_app;

fn main() {
    if let Err(error) = windows_app::run() {
        eprintln!("LightLine: {error}");
    }
}
