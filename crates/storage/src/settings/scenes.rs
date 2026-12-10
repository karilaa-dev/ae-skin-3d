use super::{SceneKind, Settings, native_paths};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::PathBuf};

#[derive(Debug, Clone, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneId {
    Studio,
    Plains,
    Superflat,
    Custom(#[serde(with = "native_paths::single")] PathBuf),
}

impl SceneId {
    pub fn supports_placement(&self) -> bool {
        matches!(self, Self::Custom(_))
    }

    pub fn supports_rotation(&self) -> bool {
        !matches!(self, Self::Studio)
    }

    pub fn kind(&self) -> SceneKind {
        match self {
            Self::Studio => SceneKind::Studio,
            Self::Plains => SceneKind::Plains,
            Self::Superflat => SceneKind::Superflat,
            Self::Custom(_) => SceneKind::Litematica,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SceneOptions {
    pub time: u16,
    pub position: [f32; 3],
    /// Explicit placement can point at the origin even when the world's spawn is elsewhere.
    pub position_set: bool,
    /// Rotation about the skin's X, Y and Z axes, in degrees.
    pub rotation: [f32; 3],
    pub light_locked: bool,
    pub show_mobs: bool,
}

impl Default for SceneOptions {
    fn default() -> Self {
        Self {
            time: 6_000,
            position: [0.; 3],
            position_set: false,
            rotation: [0.; 3],
            light_locked: true,
            show_mobs: true,
        }
    }
}

impl SceneOptions {
    pub fn resolved_position(&self, spawn: [f32; 3]) -> [f32; 3] {
        if self.position_set || self.position != [0.; 3] {
            self.position
        } else {
            spawn
        }
    }

    pub fn set_position(&mut self, position: [f32; 3]) {
        self.position = position;
        self.position_set = true;
    }

    fn normalized(self, id: &SceneId) -> Self {
        let finite = |v: f32| if v.is_finite() { v } else { 0. };
        Self {
            time: self.time % 24_000,
            position: self.position.map(finite),
            rotation: self.rotation.map(finite),
            position_set: self.position_set || matches!(id, SceneId::Custom(_)),
            ..self
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct SceneEntry {
    id: SceneId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    display_name: Option<String>,
    /// The active scene's options live in the top-level fields used by the viewport and quick controls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    options: Option<SceneOptions>,
}

impl Settings {
    pub fn active_scene(&self) -> SceneId {
        match self.scene {
            SceneKind::Studio => SceneId::Studio,
            SceneKind::Plains => SceneId::Plains,
            SceneKind::Superflat => SceneId::Superflat,
            SceneKind::Litematica => self
                .litematic_path
                .clone()
                .map_or(SceneId::Studio, SceneId::Custom),
        }
    }

    pub fn custom_scene_paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.custom_scenes().map(|(path, _)| path)
    }

    pub fn custom_scenes(&self) -> impl Iterator<Item = (&PathBuf, Option<&str>)> {
        self.scene_catalog
            .iter()
            .filter_map(|entry| match &entry.id {
                SceneId::Custom(path) => Some((path, entry.display_name.as_deref())),
                _ => None,
            })
    }

    pub fn register_custom_scene(&mut self, path: PathBuf, spawn: [f32; 3]) {
        let id = SceneId::Custom(path);
        if !self.scene_catalog.iter().any(|entry| entry.id == id) {
            let options = SceneOptions {
                position: spawn,
                position_set: true,
                ..Default::default()
            }
            .normalized(&id);
            self.scene_catalog.push(SceneEntry {
                id,
                display_name: None,
                options: Some(options),
            });
        }
    }

    pub fn custom_scene_name(&self, id: &SceneId) -> Option<&str> {
        self.scene_catalog
            .iter()
            .find(|entry| &entry.id == id)
            .and_then(|entry| entry.display_name.as_deref())
    }

    pub fn remove_custom_scene(&mut self, id: &SceneId) -> bool {
        let SceneId::Custom(path) = id else {
            return false;
        };
        let Some(index) = self.scene_catalog.iter().position(|entry| &entry.id == id) else {
            return false;
        };
        if self.active_scene() == *id {
            self.activate_scene(&SceneId::Studio);
        }
        self.scene_catalog.remove(index);
        if self.litematic_path.as_ref() == Some(path) {
            self.litematic_path = None;
        }
        true
    }

    pub fn rename_custom_scene(&mut self, id: &SceneId, name: &str) -> Result<()> {
        ensure!(
            matches!(id, SceneId::Custom(_)),
            "Only custom scenes can be renamed"
        );
        let name = name.trim();
        ensure!(!name.is_empty(), "Enter a scene name");
        ensure!(
            !name.chars().any(char::is_control),
            "Use a single line for the scene name"
        );
        let entry = self
            .scene_catalog
            .iter_mut()
            .find(|entry| &entry.id == id)
            .context("The custom scene is no longer in the catalog")?;
        entry.display_name = Some(name.to_owned());
        Ok(())
    }

    pub fn scene_options(&self, id: &SceneId) -> SceneOptions {
        if *id == self.active_scene() {
            self.active_options()
        } else {
            self.scene_catalog
                .iter()
                .find(|entry| &entry.id == id)
                .and_then(|entry| entry.options)
                .unwrap_or_default()
        }
    }

    pub fn set_scene_options(&mut self, id: &SceneId, options: SceneOptions) {
        let options = options.normalized(id);
        if *id == self.active_scene() {
            self.apply_options(options);
        } else if let Some(entry) = self.scene_catalog.iter_mut().find(|entry| &entry.id == id) {
            entry.options = Some(options);
        }
    }

    pub fn activate_scene(&mut self, id: &SceneId) {
        let previous = self.active_scene();
        if previous == *id {
            return;
        }
        let next = if let Some(entry) = self.scene_catalog.iter_mut().find(|entry| &entry.id == id)
        {
            entry.options.take().unwrap_or_default()
        } else {
            return;
        };
        let saved = self.active_options();
        if let Some(entry) = self
            .scene_catalog
            .iter_mut()
            .find(|entry| entry.id == previous)
        {
            entry.options = Some(saved);
        }
        self.scene = id.kind();
        if let SceneId::Custom(path) = id {
            self.litematic_path = Some(path.clone());
        }
        self.apply_options(next);
    }

    fn active_options(&self) -> SceneOptions {
        SceneOptions {
            time: self.scene_time,
            position: self.scene_position,
            position_set: self.scene_position_set,
            rotation: self.scene_rotation,
            light_locked: self.scene_light_locked,
            show_mobs: self.scene_show_mobs,
        }
    }

    fn apply_options(&mut self, options: SceneOptions) {
        self.scene_time = options.time;
        self.scene_position = options.position;
        self.scene_position_set = options.position_set;
        self.scene_rotation = options.rotation;
        self.scene_light_locked = options.light_locked;
        self.scene_show_mobs = options.show_mobs;
    }

    pub(super) fn builtin_scenes(options: SceneOptions) -> Vec<SceneEntry> {
        [SceneId::Studio, SceneId::Plains, SceneId::Superflat]
            .map(|id| SceneEntry {
                options: (id != SceneId::Studio).then_some(options),
                display_name: None,
                id,
            })
            .into()
    }

    pub(super) fn restore_scene_catalog(&mut self) {
        let active = self.active_scene();
        let mut current = self.active_options().normalized(&active);
        self.scene = active.kind();
        if self.scene_catalog.is_empty() {
            // The old format shared one clock across all environments and kept the last
            // schematic's placement even after returning to the studio or a built-in scene.
            self.scene_catalog = Self::builtin_scenes(SceneOptions {
                position: [0.; 3],
                position_set: false,
                rotation: [0.; 3],
                ..current
            });
            if let Some(path) = &self.litematic_path {
                self.scene_catalog.push(SceneEntry {
                    id: SceneId::Custom(path.clone()),
                    display_name: None,
                    options: Some(SceneOptions {
                        position_set: true,
                        ..current
                    }),
                });
            }
            if self.litematic_path.is_some() && !matches!(active, SceneId::Custom(_)) {
                current.position = [0.; 3];
                current.position_set = false;
            }
        }
        // Older timed built-ins could inherit a schematic's pitch and roll.
        // They had no rotation settings, so restore an upright stance once.
        let upgrade_rotation = self.scene_rotation_version == 0;
        let upright_builtin = |id: &SceneId, opts: &mut SceneOptions| {
            if upgrade_rotation && matches!(id, SceneId::Plains | SceneId::Superflat) {
                opts.rotation = [0., opts.rotation[1], 0.];
            }
        };
        upright_builtin(&active, &mut current);
        self.apply_options(current);
        let mut ids = HashSet::new();
        self.scene_catalog.retain_mut(|entry| {
            if !ids.insert(entry.id.clone()) {
                return false;
            }
            entry.options = if entry.id == active {
                None
            } else {
                entry.options.map(|options| {
                    let mut options = options.normalized(&entry.id);
                    upright_builtin(&entry.id, &mut options);
                    options
                })
            };
            true
        });
        for id in [SceneId::Studio, SceneId::Plains, SceneId::Superflat] {
            if !ids.contains(&id) {
                self.scene_catalog.push(SceneEntry {
                    id,
                    options: None,
                    display_name: None,
                });
            }
        }
        if matches!(active, SceneId::Custom(_)) && !ids.contains(&active) {
            self.scene_catalog.push(SceneEntry {
                id: active,
                options: None,
                display_name: None,
            });
        }
        self.scene_rotation_version = self.scene_rotation_version.max(1);
    }
}
