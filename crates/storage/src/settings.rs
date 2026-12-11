mod native_paths;
mod scenes;
pub use scenes::{SceneId, SceneOptions};

use anyhow::{Context, Result};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufReader, ErrorKind, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub settings: PathBuf,
    pub database: PathBuf,
    pub skins: PathBuf,
}

impl AppPaths {
    pub fn discover() -> Result<Self> {
        let dirs = ProjectDirs::from("org", "MCSkin3D", "MCSkin3D")
            .context("The user's application data directory is unavailable")?;
        Ok(Self {
            settings: dirs.config_dir().join("settings.json"),
            database: dirs.data_local_dir().join("library.sqlite3"),
            skins: dirs.data_local_dir().join("Skins"),
        })
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Light,
    Dark,
    Gray,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    Stable,
    PreRelease,
    Nightly,
}

impl UpdateChannel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Stable => "Stable",
            Self::PreRelease => "Pre-release",
            Self::Nightly => "Nightly",
        }
    }

    /// Defaults new and legacy preferences to the channel this binary shipped on.
    pub fn installed() -> Self {
        match option_env!("AE_SKIN_BUILD_CHANNEL") {
            Some("nightly") => Self::Nightly,
            Some("prerelease") => Self::PreRelease,
            _ => Self::Stable,
        }
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IconSet {
    #[serde(alias = "lucide", alias = "skin_studio")]
    Lucid,
    #[serde(alias = "original")]
    Classic,
}

/// How the editor arranges its tools around the canvas.
#[derive(Debug, Clone, Copy, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditorLayout {
    /// A toolbar and an options bar above the canvas.
    #[default]
    Toolbars,
    /// Tools and view controls float over an inset canvas.
    Floating,
}

#[derive(Debug, Clone, Copy, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GalleryCardSize {
    Small,
    #[default]
    Medium,
    Large,
    ExtraLarge,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewMode {
    Perspective,
    Texture,
    Hybrid,
    FirstPerson,
}

/// Position of the model relative to the texture sheet in hybrid view.
#[derive(Debug, Clone, Copy, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewSide {
    #[default]
    Top,
    Bottom,
    Left,
    Right,
}

impl PreviewSide {
    pub fn horizontal(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    pub fn model_first(self) -> bool {
        matches!(self, Self::Top | Self::Left)
    }
}

#[derive(Debug, Clone, Copy, Default, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneKind {
    #[default]
    Studio,
    Plains,
    Superflat,
    Litematica,
}

impl SceneKind {
    pub fn has_time(self) -> bool {
        self != Self::Studio
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Transparency {
    Off,
    Helmet,
    All,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: Theme,
    pub accent_color: Option<[u8; 4]>,
    pub interface_zoom: u16,
    pub render_benchmark: bool,
    pub infinite_mouse: bool,
    pub overlay: Option<String>,
    pub use_texture_bases: bool,
    #[serde(with = "native_paths::list")]
    pub imported_installations: Vec<PathBuf>,
    pub shortcuts: BTreeMap<String, String>,
    pub auto_update: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_channel: Option<UpdateChannel>,
    pub skipped_update_version: Option<String>,
    pub language: String,
    pub icons: IconSet,
    pub layout: EditorLayout,
    pub view_mode: ViewMode,
    pub preview_side: PreviewSide,
    pub preview_fraction: f32,
    #[serde(with = "native_paths::list")]
    pub skin_directories: Vec<PathBuf>,
    #[serde(with = "native_paths::optional")]
    pub last_skin: Option<PathBuf>,
    pub transparency: Transparency,
    pub layer_parts: u8,
    pub pixel_scale: f32,
    pub head_scale: f32,
    pub body_width: f32,
    pub layer_fast_render: bool,
    pub swatch_names: Vec<String>,
    pub swatch_size: u16,
    pub saved_palettes: BTreeMap<String, Vec<([u8; 4], String)>>,
    pub swatch_palette: String,
    pub grid: bool,
    pub explorer_row_height: u16,
    pub gallery_card_size: GalleryCardSize,
    pub gallery_skin_maps: bool,
    pub preview_skin_tabs: bool,
    pub grass: bool,
    pub ghost: bool,
    pub texture_overlay: bool,
    pub checkerboard: bool,
    pub checkerboard_colors: [[u8; 4]; 2],
    pub minecraft_lighting: bool,
    pub smooth_lighting: bool,
    pub scene: SceneKind,
    #[serde(default)]
    scene_catalog: Vec<scenes::SceneEntry>,
    /// Version 1 stores intentional three-axis rotations for the timed built-in scenes.
    #[serde(default)]
    scene_rotation_version: u8,
    /// Minecraft ticks since sunrise, in a 24,000-tick day.
    pub scene_time: u16,
    pub scene_light_locked: bool,
    pub scene_show_mobs: bool,
    /// Feet position in the active scene's block coordinates.
    pub scene_position: [f32; 3],
    scene_position_set: bool,
    pub scene_rotation: [f32; 3],
    #[serde(with = "native_paths::optional")]
    pub litematic_path: Option<PathBuf>,
    pub light_level: u8,
    pub light_angle: i16,
    pub light_surroundings: bool,
    pub preview_resolution: u16,
    pub first_person_left_hand: bool,
    pub first_person_fov: u8,
    pub skin_layers_mod: bool,
    pub skin_layers_3d: bool,
    pub square_color_picker: bool,
    pub background_color: [u8; 4],
    pub grid_color: [u8; 4],
    pub guide_line_color: [u8; 4],
    pub guide_text_color: [u8; 4],
    pub guide_line_size: u8,
    pub guide_text_size: u8,
    pub brush_size: u32,
    pub brush_circle: bool,
    pub pencil_incremental: bool,
    pub dodge_burn_incremental: bool,
    pub darken_lighten_incremental: bool,
    pub dodge_burn_exposure: f32,
    pub darken_lighten_exposure: f32,
    pub noise_saturation: f32,
    pub flood_fill_threshold: f32,
    pub swatches: Vec<[u8; 4]>,
    // Retain preferences written by newer versions when changing individual settings.
    #[serde(flatten)]
    other: BTreeMap<String, serde_json::Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::Light,
            accent_color: None,
            interface_zoom: 100,
            render_benchmark: false,
            infinite_mouse: true,
            overlay: None,
            use_texture_bases: true,
            imported_installations: Vec::new(),
            shortcuts: BTreeMap::new(),
            auto_update: true,
            update_channel: None,
            skipped_update_version: None,
            language: "English".into(),
            icons: IconSet::Lucid,
            layout: EditorLayout::Toolbars,
            view_mode: ViewMode::Perspective,
            preview_side: PreviewSide::Top,
            preview_fraction: 0.5,
            skin_directories: Vec::new(),
            last_skin: None,
            transparency: Transparency::Helmet,
            layer_parts: 63,
            pixel_scale: 1.15,
            head_scale: 1.18,
            body_width: 1.05,
            layer_fast_render: true,
            swatch_names: Vec::new(),
            swatch_size: 24,
            saved_palettes: BTreeMap::new(),
            swatch_palette: String::new(),
            grid: false,
            explorer_row_height: 25,
            gallery_card_size: GalleryCardSize::Medium,
            gallery_skin_maps: false,
            preview_skin_tabs: true,
            grass: true,
            ghost: false,
            texture_overlay: true,
            checkerboard: true,
            checkerboard_colors: [[127, 127, 127, 255], [80, 80, 80, 255]],
            minecraft_lighting: true,
            smooth_lighting: true,
            scene: SceneKind::Studio,
            scene_catalog: Self::builtin_scenes(SceneOptions::default()),
            scene_rotation_version: 1,
            scene_time: 6000,
            scene_light_locked: true,
            scene_show_mobs: true,
            scene_position: [0.; 3],
            scene_position_set: false,
            scene_rotation: [0.; 3],
            litematic_path: None,
            light_level: 15,
            light_angle: 0,
            light_surroundings: true,
            preview_resolution: 100,
            first_person_left_hand: false,
            first_person_fov: 70,
            skin_layers_mod: true,
            skin_layers_3d: false,
            square_color_picker: true,
            background_color: [135, 206, 235, 255],
            grid_color: [255, 255, 255, 127],
            guide_line_color: [255; 4],
            guide_text_color: [255; 4],
            guide_line_size: 1,
            guide_text_size: 1,
            brush_size: 1,
            brush_circle: false,
            pencil_incremental: false,
            dodge_burn_incremental: false,
            darken_lighten_incremental: false,
            dodge_burn_exposure: 0.70,
            darken_lighten_exposure: 0.25,
            noise_saturation: 0.20,
            flood_fill_threshold: 0.0,
            swatches: Vec::new(),
            other: BTreeMap::new(),
        }
    }
}

impl Settings {
    pub fn set_skin_layers_mod(&mut self, enabled: bool) {
        self.skin_layers_mod = enabled;
        self.skin_layers_3d &= enabled;
    }

    pub fn set_minecraft_lighting(&mut self, enabled: bool) {
        if enabled && !self.minecraft_lighting && self.scene.has_time() {
            self.scene_light_locked = true;
        }
        self.minecraft_lighting = enabled;
    }

    pub fn scene_lighting_locked(&self) -> bool {
        self.scene_time_visible() && self.scene_light_locked
    }

    pub fn scene_time_visible(&self) -> bool {
        self.minecraft_lighting && self.scene.has_time()
    }

    /// Follow the installed build until the user explicitly chooses a channel.
    pub fn update_channel(&self) -> UpdateChannel {
        self.update_channel.unwrap_or_else(UpdateChannel::installed)
    }

    pub fn load(path: &Path) -> Result<Self> {
        let file = match fs::File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e).with_context(|| format!("Reading {}", path.display())),
        };
        let mut settings: Self = serde_json::from_reader(BufReader::new(file))
            .with_context(|| format!("Invalid settings in {}", path.display()))?;
        settings.interface_zoom = settings.interface_zoom.clamp(75, 200);
        settings.preview_fraction = settings.preview_fraction.clamp(0.15, 0.85);
        settings.set_skin_layers_mod(settings.skin_layers_mod);
        settings.layer_parts &= 63;
        settings.pixel_scale = settings.pixel_scale.clamp(1.001, 1.4);
        settings.head_scale = settings.head_scale.clamp(1.001, 1.25);
        settings.body_width = settings.body_width.clamp(1.001, 1.4);
        // These retired keys otherwise round-trip through the unknown-preference map.
        settings.other.remove("layer_distance");
        settings.other.remove("multisamples");
        settings.light_level = settings.light_level.min(15);
        settings.first_person_fov = settings.first_person_fov.clamp(30, 110);
        settings.restore_scene_catalog();
        settings.light_angle %= 180;
        if settings.light_angle > 90 {
            settings.light_angle -= 180;
        }
        if settings.light_angle < -90 {
            settings.light_angle += 180;
        }
        settings.preview_resolution = settings.preview_resolution.clamp(50, 200);
        settings.swatch_size = settings.swatch_size.clamp(11, 128);
        settings.brush_size = settings.brush_size.clamp(1, 256);
        settings.guide_line_size = settings.guide_line_size.clamp(1, 16);
        settings.guide_text_size = settings.guide_text_size.clamp(1, 16);
        settings.explorer_row_height = settings.explorer_row_height.clamp(12, 32766);
        settings.dodge_burn_exposure = settings.dodge_burn_exposure.clamp(0.0, 1.0);
        settings.darken_lighten_exposure = settings.darken_lighten_exposure.clamp(0.0, 1.0);
        settings.noise_saturation = settings.noise_saturation.clamp(0.0, 1.0);
        settings.flood_fill_threshold = settings.flood_fill_threshold.clamp(0.0, 1.0);
        Ok(settings)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let directory = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(directory)?;
        let mut bytes = serde_json::to_vec_pretty(self)?;
        bytes.push(b'\n');
        let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
        temporary.write_all(&bytes)?;
        temporary.as_file().sync_all()?;
        temporary
            .persist(path)
            .with_context(|| format!("Saving {}", path.display()))?;
        Ok(())
    }
}
