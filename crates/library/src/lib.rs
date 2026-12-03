//! Filesystem library operations, bundled reference art and Minecraft account imports.

use std::path::PathBuf;

#[cfg(not(target_family = "wasm"))]
mod files;
mod network;
#[cfg(not(target_family = "wasm"))]
mod update;

#[cfg(not(target_family = "wasm"))]
pub use files::*;
pub use network::*;
#[cfg(not(target_family = "wasm"))]
pub use update::*;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    /// The folder name or skin stem as displayed by the original explorer.
    pub name: String,
    pub is_dir: bool,
    pub depth: usize,
}

/// The same initial player texture shipped inside the fork's Steve model.
pub const STARTER_SKIN: &[u8] = include_bytes!("../assets/Steve.png");

/// Embedded artwork lives outside all editable document collections.
#[derive(Debug, Clone, Copy)]
pub struct OfficialCape {
    pub id: &'static str,
    pub name: &'static str,
    pub released: &'static str,
    pub sha256: &'static str,
    pub png: &'static [u8],
}

include!(concat!(env!("OUT_DIR"), "/capes.rs"));
