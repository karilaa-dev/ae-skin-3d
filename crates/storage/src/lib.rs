//! Local preferences and skin identity for AE Skin 3D.
#[cfg(not(target_family = "wasm"))]
mod database;
mod legacy;
mod settings;

#[cfg(not(target_family = "wasm"))]
pub use database::MetadataDb;
pub use legacy::model_from_png;
pub use settings::{
    AppPaths, EditorLayout, IconSet, Settings, Theme, Transparency, UpdateChannel, ViewMode,
};
