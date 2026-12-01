//! Filesystem library operations, bundled reference art and Minecraft account imports.

mod files;
mod network;
mod update;

pub use files::*;
pub use network::*;
pub use update::*;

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
