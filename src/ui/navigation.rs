//! The application menu uses the same commands, icons, state, and key bindings on every platform.
use super::{
    controls::{Action, PLACEMENT_TOOLS, TOOLS},
    *,
};
use mcskin_storage::{IconSet, SceneId, Settings as EditorSettings};
use std::{collections::HashMap, path::Path};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub(super) use macos::{NativeMenu, decorate_startup_menu, dispatch_native};

pub(super) const TOP_MENUS: &[Menu] = &[
    #[cfg(target_os = "macos")]
    Menu::Application,
    Menu::File,
    Menu::Edit,
    Menu::Skin,
    Menu::Scenes,
    Menu::View,
    Menu::Tools,
    Menu::Help,
];

impl Menu {
    pub(super) fn navigation(self) -> Option<&'static str> {
        Some(match self {
            #[cfg(target_os = "macos")]
            Self::Application => "AE Skin 3D",
            Self::File => "File",
            Self::Edit => "Edit",
            Self::Skin => "Skin",
            Self::Scenes => "Scenes",
            Self::View => "View",
            Self::Tools => "Tools",
            Self::Help => "Help",
            _ => return None,
        })
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct MenuSection {
    pub title: String,
    pub items: Vec<Vec<MenuEntry>>,
}

#[derive(Clone, PartialEq)]
pub(super) struct MenuEntry {
    pub label: String,
    pub icon: &'static str,
    pub action: Action,
    pub checked: bool,
    pub enabled: bool,
    pub shortcut: String,
}

impl Action {
    /// Match the corresponding toolbar buttons for tools, view modes, and display options.
    /// General navigation and settings use the interface's line icons.
    pub(super) fn menu_icon_set(&self, selected: IconSet) -> IconSet {
        match self {
            Self::Tool(_)
            | Self::Mode(_)
            | Self::Layers
            | Self::Lighting
            | Self::Combine
            | Self::Capes => selected,
            _ => IconSet::Lucid,
        }
    }

    pub(super) fn menu_icon(&self, active_model: Option<&str>) -> &'static str {
        use Action::*;
        match self {
            New | QuickNew => "new",
            Open => "open",
            Import | CustomModel | PaletteFile(false) => "import",
            OpenScenes => "grass",
            OpenGallery => "gallery",
            SelectScene(scene) => match scene {
                SceneId::Studio => "view-3d",
                SceneId::Superflat => "grid",
                SceneId::Plains => "grass",
                SceneId::Custom(_) => "model",
            },
            SceneSettings(_) => "settings",
            Download => "download",
            Save => "save",
            SaveAll => "save-all",
            SaveAs | PaletteFile(true) => "save-as",
            Undo | History { redo: false, .. } => "undo",
            Redo | History { redo: true, .. } => "redo",
            Close | ClearCape => "x",
            Quit => "quit",
            Swap => "swap",
            SwatchAdd | Resize(true) => "plus",
            SwatchRemove | Resize(false) => "minus",
            SwatchEdit => "palette",
            ResizeExact => "resize",
            Mode(ViewMode::Perspective) => "view-3d",
            FinishPlacement => "check",
            Place(tool) => PLACEMENT_TOOLS
                .iter()
                .find(|(_, _, t)| t == tool)
                .map_or("surface", |&(icon, _, _)| icon),
            TimePreset(_) => "brightness",
            Menu(super::Menu::Model) => active_model.map_or("model", model_picker::model_icon),
            Mode(ViewMode::Texture) => "view-2d",
            Mode(ViewMode::Hybrid) => "hybrid",
            Split(PreviewSide::Top) => "arrow-up",
            Split(PreviewSide::Bottom) => "arrow-down",
            Split(PreviewSide::Left) => "arrow-left",
            Split(PreviewSide::Right) => "arrow-right",
            DefaultLayout => "reset",
            Menu(super::Menu::PreviewLayout) => "hybrid",
            TogglePreview => "external",
            Mode(ViewMode::FirstPerson) => "first-person",
            InterfaceZoom(shortcuts::Zoom::In) => "zoom-in",
            InterfaceZoom(shortcuts::Zoom::Out) => "zoom-out",
            Reset | InterfaceZoom(shortcuts::Zoom::Reset) => "reset",
            Walk => "walk",
            PartPanel => "parts",
            Grid => "grid",
            Checker => "checker",
            Guide | Overlay(_) | Menu(super::Menu::Overlays) => "image",
            Grass => "grass",
            ShowMobs => "model",
            Ghost => "ghost",
            Lighting => "lighting",
            Layers => "skin-layers",
            Combine | SelectFile(_, false) => "skin-cape",
            Capes | SelectFile(_, true) => "capes",
            Capture(_) => "screenshot",
            Tool(selected) => TOOLS
                .iter()
                .find(|(_, _, tool)| tool == selected)
                .map_or("brush", |(icon, _, _)| icon),
            Menu(super::Menu::Brushes) | BrushFile | BrushPreset(_) | SavedBrush(_) => "brush",
            Settings => "settings",
            Shortcuts => "keyboard",
            LanguageEditor => "languages",
            Update | AutoUpdate => "refresh",
            Licenses => "credits",
            HelpLink(_) => "external",
            Model(target) => target.icon(),
            _ => "controls",
        }
    }
}

fn scene_file_stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

pub(crate) fn custom_scene_title(path: &Path, name: Option<&str>) -> String {
    name.map_or_else(|| scene_file_stem(path), str::to_owned)
}

fn scene_label_path(file: &Path, use_filename: bool) -> &Path {
    if use_filename {
        file
    } else {
        file.parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(file)
    }
}

/// Distinguish matching labels with the shortest unique filename or parent suffix.
pub(super) fn custom_scene_labels(settings: &EditorSettings) -> Vec<(&PathBuf, String)> {
    let scenes: Vec<_> = settings
        .custom_scenes()
        .map(|(path, name)| (path, custom_scene_title(path, name)))
        .collect();
    let mut duplicates: HashMap<&str, Vec<&Path>> = HashMap::new();
    for (path, name) in &scenes {
        duplicates.entry(name).or_default().push(path);
    }
    scenes
        .iter()
        .map(|&(path, ref name)| {
            let others = &duplicates[name.as_str()];
            let label = if others.len() == 1 {
                name.clone()
            } else {
                let use_filename = others
                    .iter()
                    .any(|other| other.file_name() != path.file_name());
                let origin = scene_label_path(path, use_filename);
                let suffix = origin
                    .ancestors()
                    .skip(1)
                    .filter_map(|ancestor| origin.strip_prefix(ancestor).ok())
                    .find(|suffix| {
                        others.iter().all(|other| {
                            *other == path
                                || !scene_label_path(other, use_filename).ends_with(suffix)
                        })
                    })
                    .unwrap_or(origin);
                format!("{name} · {}", suffix.display())
            };
            (path, label)
        })
        .collect()
}

fn builtin_scene_title(scene: &SceneId) -> Option<&'static str> {
    match scene {
        SceneId::Studio => Some("Classic editor"),
        SceneId::Superflat => Some("Superflat"),
        SceneId::Plains => Some("Vanilla plains"),
        SceneId::Custom(_) => None,
    }
}

fn scene_menu_groups(
    settings: &EditorSettings,
    tr: impl Fn(&str) -> String,
) -> Vec<Vec<(String, Action)>> {
    let open = tr("Open Scenes…");
    let builtins: Vec<_> = [SceneId::Studio, SceneId::Superflat, SceneId::Plains]
        .into_iter()
        .map(|id| {
            (
                tr(builtin_scene_title(&id).expect("built-in scene")),
                Action::SelectScene(id),
            )
        })
        .collect();
    let custom: Vec<_> = custom_scene_labels(settings)
        .into_iter()
        .map(|(path, name)| {
            // A user can also rename an import to the title of a built-in or command.
            let name = if name == open || builtins.iter().any(|(title, _)| *title == name) {
                format!(
                    "{name} · {}",
                    path.file_name()
                        .unwrap_or(path.as_os_str())
                        .to_string_lossy()
                )
            } else {
                name
            };
            (name, Action::SelectScene(SceneId::Custom(path.clone())))
        })
        .collect();
    let mut groups = vec![vec![(open, Action::OpenScenes)], builtins];
    if !custom.is_empty() {
        groups.push(custom);
    }
    groups
}

impl EditorWindow {
    pub(crate) fn scene_name(&self, scene: &SceneId) -> String {
        match scene {
            SceneId::Custom(path) => custom_scene_labels(&self.app.settings)
                .into_iter()
                .find(|(candidate, _)| *candidate == path)
                .map_or_else(|| scene_file_stem(path), |(_, name)| name),
            _ => self
                .app
                .tr(builtin_scene_title(scene).expect("built-in scene")),
        }
    }

    pub(super) fn menu_entry(&self, label: String, action: Action) -> MenuEntry {
        use Action::*;
        let s = &self.app.settings;
        let active_model = self.app.skin().map(|skin| skin.model.as_str());
        let checked = match &action {
            SelectScene(id) => *id == s.active_scene(),
            OpenGallery => self.gallery_open,
            Mode(mode) => self.view_mode() == *mode,
            Split(side) => self.view_mode() == ViewMode::Hybrid && s.preview_side == *side,
            Place(tool) => self.placement_tool == Some(*tool),
            TimePreset(time) => s.scene_time == *time,
            Tool(tool) => {
                !self.placement_active()
                    && *tool == (!self.camera_tool).then_some(self.options.tool)
            }
            Model(target) => target.is_selected(active_model),
            AutoUpdate => s.auto_update,
            PartPanel => self.layers_open,
            BrushPreset(preset) => self.preset_selected(*preset),
            SavedBrush(path) => self.custom_brush.as_ref() == Some(path),
            Grid => s.grid,
            Checker => s.checkerboard,
            Guide => s.texture_overlay,
            Ghost => s.ghost,
            Grass => s.grass,
            ShowMobs => s.scene_show_mobs,
            Lighting => s.minecraft_lighting,
            Layers => s.skin_layers_3d,
            Combine => self.app.combined,
            Overlay(name) => s.texture_overlay && *name == s.overlay,
            _ => false,
        };
        let modal = self.panels.modal_open() || self.model_dialog.is_some() || self.shortcuts.open;
        MenuEntry {
            label,
            checked,
            icon: action.menu_icon(active_model),
            enabled: !self.action_disabled(&action)
                && (!modal || matches!(action, Close | Quit | InterfaceZoom(_))),
            shortcut: if self.shortcuts.is_recording() {
                String::new()
            } else {
                self.shortcut_for(&action).to_owned()
            },
            action,
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn navigation_sections(&self) -> Vec<MenuSection> {
        TOP_MENUS
            .iter()
            .filter_map(|&m| self.navigation_section(m))
            .collect()
    }

    pub(super) fn navigation_section(&self, menu: Menu) -> Option<MenuSection> {
        use Action::*;
        use shortcuts::Zoom;
        let title = menu.navigation()?;
        let groups = match menu {
            #[cfg(target_os = "macos")]
            super::Menu::Application => vec![
                vec![("Settings…", Settings), ("Keyboard shortcuts…", Shortcuts)],
                vec![("Quit AE Skin 3D", Quit)],
            ],
            super::Menu::Scenes => {
                let groups = scene_menu_groups(&self.app.settings, |title| self.app.tr(title));
                return Some(MenuSection {
                    title: self.app.tr(title),
                    items: groups
                        .into_iter()
                        .map(|group| {
                            group
                                .into_iter()
                                .map(|(label, action)| self.menu_entry(label, action))
                                .collect()
                        })
                        .collect(),
                });
            }
            super::Menu::File => vec![
                vec![("New skin…", New), ("Open PNG…", Open)],
                vec![
                    ("Import skins…", Import),
                    ("Import Minecraft player…", Download),
                ],
                vec![("Save", Save), ("Save as…", SaveAs), ("Save all", SaveAll)],
                vec![
                    ("Copy screenshot", Capture(false)),
                    ("Save screenshot…", Capture(true)),
                ],
                vec![
                    ("Close window", Close),
                    #[cfg(not(target_os = "macos"))]
                    ("Quit AE Skin 3D", Quit),
                ],
            ],
            super::Menu::Edit => vec![
                vec![("Undo", Undo), ("Redo", Redo)],
                vec![
                    ("Swap colors", Swap),
                    ("Edit swatches", SwatchEdit),
                    ("Add swatch", SwatchAdd),
                    ("Remove selected swatch", SwatchRemove),
                ],
                vec![
                    ("Import palette…", PaletteFile(false)),
                    ("Export palette…", PaletteFile(true)),
                ],
                #[cfg(not(target_os = "macos"))]
                vec![("Keyboard shortcuts…", Shortcuts)],
            ],
            super::Menu::Skin => vec![
                vec![
                    #[cfg(not(target_os = "macos"))]
                    ("Choose model…", Menu(super::Menu::Model)),
                    #[cfg(target_os = "macos")]
                    ("Model", Menu(super::Menu::Model)),
                    ("Import custom model…", CustomModel),
                    ("Visible parts", PartPanel),
                ],
                vec![("Skin + Cape", Combine), ("Official capes…", Capes)],
                vec![
                    ("Resize texture…", ResizeExact),
                    ("Double resolution", Resize(true)),
                    ("Halve resolution", Resize(false)),
                ],
            ],
            super::Menu::View => vec![
                vec![("Skin gallery", OpenGallery)],
                vec![
                    ("Zoom interface in", InterfaceZoom(Zoom::In)),
                    ("Zoom interface out", InterfaceZoom(Zoom::Out)),
                    ("Reset interface zoom", InterfaceZoom(Zoom::Reset)),
                ],
                vec![
                    ("3D", Mode(ViewMode::Perspective)),
                    ("2D", Mode(ViewMode::Texture)),
                    ("Hybrid", Mode(ViewMode::Hybrid)),
                    ("First person", Mode(ViewMode::FirstPerson)),
                    ("Reset camera", Reset),
                ],
                vec![
                    ("3D preview layout…", Menu(super::Menu::PreviewLayout)),
                    (self.preview_window_label(), TogglePreview),
                ],
                vec![
                    ("Grid", Grid),
                    ("Checkerboard", Checker),
                    ("Texture guide", Guide),
                    ("Texture guide style…", Menu(super::Menu::Overlays)),
                ],
                vec![
                    ("Grass", Grass),
                    ("Show mobs", ShowMobs),
                    ("Ghost hidden parts", Ghost),
                    ("Minecraft lighting", Lighting),
                    ("Raised outer layer", Layers),
                ],
            ],
            super::Menu::Tools => {
                let mut groups = Vec::new();
                if self.placement_active() {
                    groups.push(
                        PLACEMENT_TOOLS
                            .into_iter()
                            .map(|(_, label, tool)| (label, Place(tool)))
                            .collect(),
                    );
                } else {
                    groups.push(
                        TOOLS
                            .iter()
                            .map(|(_, label, tool)| {
                                (label.split(" (").next().unwrap_or(label), Tool(*tool))
                            })
                            .collect(),
                    );
                    groups.push(vec![("Brush presets…", Menu(super::Menu::Brushes))]);
                }
                if self.app.settings.scene_time_visible() {
                    let mut clock = vec![(
                        "Time of day…",
                        SceneSettings(self.app.settings.active_scene()),
                    )];
                    clock.extend(
                        sliders::TIME_PRESETS
                            .into_iter()
                            .map(|(name, ticks)| (name, TimePreset(ticks))),
                    );
                    groups.push(clock);
                }
                groups.push(if self.placement_active() {
                    vec![("Done", FinishPlacement)]
                } else {
                    vec![("Language editor…", LanguageEditor)]
                });
                groups
            }
            super::Menu::Help => vec![
                vec![
                    ("Check for updates", Update),
                    ("Check at startup", AutoUpdate),
                ],
                vec![
                    (
                        "AE Skin 3D on GitHub",
                        HelpLink("https://github.com/karilaa-dev/ae-skin-3d"),
                    ),
                    (
                        "Planet Minecraft submission",
                        HelpLink("https://www.planetminecraft.com/mod/mcskin3d/"),
                    ),
                    ("Licenses and credits", Licenses),
                ],
            ],
            _ => unreachable!("navigation menu"),
        };
        Some(MenuSection {
            title: self.app.tr(title),
            items: groups
                .into_iter()
                .map(|group| {
                    group
                        .into_iter()
                        .filter(|(_, action)| self.action_visible(action))
                        .map(|(label, action)| self.menu_entry(self.app.tr(label), action))
                        .collect()
                })
                .collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::custom_scene_labels;
    use std::path::{Path, PathBuf};

    #[test]
    fn scenes_menu_groups_track_catalog_names_and_target_persistent_scene_ids() {
        use super::{Action, SceneId, scene_menu_groups};
        let mut settings = mcskin_storage::Settings::default();
        let menu = |settings: &_| scene_menu_groups(settings, str::to_owned);
        let initial = menu(&settings);
        assert_eq!(initial.len(), 2);
        assert!(matches!(&initial[0][..], [(name, Action::OpenScenes)] if name == "Open Scenes…"));
        assert!(matches!(
            &initial[1][..],
            [
                (_, Action::SelectScene(SceneId::Studio)),
                (_, Action::SelectScene(SceneId::Superflat)),
                (_, Action::SelectScene(SceneId::Plains))
            ]
        ));
        let paths = [
            PathBuf::from("north").join("castle.litematic"),
            PathBuf::from("south").join("castle.litematic"),
        ];
        for path in &paths {
            settings.register_custom_scene(path.clone(), [0.; 3]);
        }
        let custom = menu(&settings).pop().unwrap();
        assert_ne!(custom[0].0, custom[1].0);
        let id = SceneId::Custom(paths[0].clone());
        assert!(custom[0].1 == Action::SelectScene(id.clone()));
        settings.rename_custom_scene(&id, "Superflat").unwrap();
        let renamed = menu(&settings);
        assert_eq!(renamed.len(), 3);
        assert_eq!(renamed[2][0].0, "Superflat · castle.litematic");
        assert!(renamed[2][0].1 == Action::SelectScene(id));
        assert_eq!(renamed[2][1].0, "castle");
    }

    #[test]
    fn imported_scene_labels_distinguish_matching_names_and_keep_their_ids() {
        let paths = [
            PathBuf::from("north")
                .join("builds")
                .join("house.litematic"),
            PathBuf::from("south")
                .join("builds")
                .join("house.litematic"),
            PathBuf::from("castle.litematic"),
        ];
        let mut settings = mcskin_storage::Settings::default();
        for path in &paths {
            settings.register_custom_scene(path.clone(), [0.; 3]);
        }
        let names = custom_scene_labels(&settings);
        assert_eq!(
            names[0],
            (
                &paths[0],
                format!("house · {}", Path::new("north").join("builds").display())
            )
        );
        assert_eq!(
            names[1],
            (
                &paths[1],
                format!("house · {}", Path::new("south").join("builds").display())
            )
        );
        assert_eq!(names[2], (&paths[2], String::from("castle")));
        settings
            .rename_custom_scene(&mcskin_storage::SceneId::Custom(paths[0].clone()), "castle")
            .unwrap();
        let names = custom_scene_labels(&settings);
        assert_eq!(names[1].1, "house");
        assert!(names[0].1.starts_with("castle · "));
        assert!(names[2].1.starts_with("castle · "));
        assert_ne!(names[0].1, names[2].1);
        let workshop = PathBuf::from("north").join("builds").join("mill.litematic");
        settings.register_custom_scene(workshop.clone(), [0.; 3]);
        settings
            .rename_custom_scene(&mcskin_storage::SceneId::Custom(workshop.clone()), "castle")
            .unwrap();
        let names = custom_scene_labels(&settings);
        assert_eq!(
            names[0],
            (&paths[0], String::from("castle · house.litematic"))
        );
        assert_eq!(
            names[2],
            (&paths[2], String::from("castle · castle.litematic"))
        );
        assert_eq!(
            names[3],
            (&workshop, String::from("castle · mill.litematic"))
        );
    }
}
