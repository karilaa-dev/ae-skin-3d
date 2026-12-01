#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]
//! The desktop entry point also accepts PNGs passed via the command line.
mod assets;
mod language;
mod language_editor;
mod network;
mod panels;
mod session;
mod startup;
mod ui;
mod updates;
mod watch;

fn main() -> std::process::ExitCode {
    startup::launch()
}
