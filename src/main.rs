#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]
//! The desktop entry point also accepts PNGs passed via the command line.
mod assets;
mod language;
#[cfg(not(target_family = "wasm"))]
mod language_editor;
#[cfg_attr(target_family = "wasm", path = "network/browser.rs")]
mod network;
mod panels;
#[cfg_attr(target_family = "wasm", path = "session_web.rs")]
mod session;
#[cfg(not(target_family = "wasm"))]
mod startup;
mod ui;
#[cfg(not(target_family = "wasm"))]
mod updates;
#[cfg(not(target_family = "wasm"))]
mod watch;

#[cfg(target_family = "wasm")]
mod browser;

#[cfg(target_family = "wasm")]
fn main() {}

#[cfg(not(target_family = "wasm"))]
fn main() -> std::process::ExitCode {
    startup::launch()
}
