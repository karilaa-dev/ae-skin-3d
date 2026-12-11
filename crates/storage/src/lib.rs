//! Local preferences and skin identity for AE Skin 3D.
mod database;
mod legacy;
mod settings;

pub use database::MetadataDb;
pub use settings::{
    AppPaths, EditorLayout, GalleryCardSize, IconSet, PreviewSide, SceneId, SceneKind,
    SceneOptions, Settings, Theme, Transparency, UpdateChannel, ViewMode,
};
