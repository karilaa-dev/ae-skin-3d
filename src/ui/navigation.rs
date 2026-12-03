//! The application menu uses the same commands, icons, state, and key bindings on every platform.
use super::{
    controls::{Action, TOOLS},
    *,
};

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
    Menu::View,
    Menu::Tools,
    Menu::Help,
];

impl Menu {
    pub(super) fn navigation(self) -> Option<(&'static str, &'static str)> {
        Some(match self {
            #[cfg(target_os = "macos")]
            Self::Application => ("AE Skin 3D", "settings"),
            Self::File => ("File", "folder"),
            Self::Edit => ("Edit", "pencil"),
            Self::Skin => ("Skin", "skin-cape"),
            Self::View => ("View", "eye"),
            Self::Tools => ("Tools", "controls"),
            Self::Help => ("Help", "help"),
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
    pub(super) fn menu_icon(&self, active_model: Option<&str>) -> &'static str {
        use Action::*;
        match self {
            New | QuickNew => "new",
            Open => "open",
            Import | CustomModel | PaletteFile(false) => "import",
            #[cfg(target_family = "wasm")]
            DownloadSkin => "export-skin",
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
            SwatchEdit | Wheel => "palette",
            ResizeExact => "resize",
            Mode(ViewMode::Perspective) => "view-3d",
            Menu(super::Menu::Model) => active_model.map_or("view-3d", model_picker::model_icon),
            Mode(ViewMode::Texture) => "view-2d",
            Mode(ViewMode::Hybrid) => "hybrid",
            Mode(ViewMode::FirstPerson) => "first-person",
            InterfaceZoom(shortcuts::Zoom::In) => "zoom-in",
            InterfaceZoom(shortcuts::Zoom::Out) => "zoom-out",
            Reset | InterfaceZoom(shortcuts::Zoom::Reset) => "reset",
            PartPanel => "parts",
            Grid => "grid",
            Checker => "checker",
            Guide | Overlay(_) | Menu(super::Menu::Overlays) => "image",
            Grass => "grass",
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
            Menu(super::Menu::Brushes) | BrushFile => "brush",
            #[cfg(not(target_family = "wasm"))]
            SavedBrush(_) => "brush",
            Settings => "settings",
            Shortcuts => "keyboard",
            #[cfg(not(target_family = "wasm"))]
            LanguageEditor => "languages",
            #[cfg(not(target_family = "wasm"))]
            Update | AutoUpdate => "refresh",
            Licenses => "credits",
            HelpLink(_) => "external",
            Model(target) => target.icon(),
            _ => "controls",
        }
    }
}

impl EditorWindow {
    pub(super) fn menu_entry(&self, label: String, action: Action) -> MenuEntry {
        use Action::*;
        let s = &self.app.settings;
        let active_model = self.app.skin().map(|skin| skin.model.as_str());
        let checked = match &action {
            Mode(mode) => s.view_mode == *mode,
            Tool(tool) => *tool == (!self.camera_tool).then_some(self.options.tool),
            Model(target) => target.is_selected(active_model),
            #[cfg(not(target_family = "wasm"))]
            AutoUpdate => s.auto_update,
            PartPanel => self.layers_open,
            Grid => s.grid,
            Checker => s.checkerboard,
            Guide => s.texture_overlay,
            Ghost => s.ghost,
            Grass => s.grass,
            Lighting => s.minecraft_lighting,
            Layers => s.skin_layers_3d,
            Combine => self.app.combined,
            Wheel => s.square_color_picker,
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
        let (title, _) = menu.navigation()?;
        let groups = match menu {
            #[cfg(target_os = "macos")]
            super::Menu::Application => vec![
                vec![("Settings…", Settings), ("Keyboard shortcuts…", Shortcuts)],
                vec![("Quit AE Skin 3D", Quit)],
            ],
            super::Menu::File => vec![
                vec![("New skin…", New), ("Open PNG…", Open)],
                vec![
                    ("Import skins…", Import),
                    ("Import Minecraft player…", Download),
                ],
                vec![
                    ("Save", Save),
                    ("Save as…", SaveAs),
                    ("Save all", SaveAll),
                    #[cfg(target_family = "wasm")]
                    ("Download skin", DownloadSkin),
                ],
                vec![
                    ("Copy screenshot", Capture(false)),
                    ("Save screenshot…", Capture(true)),
                ],
                #[cfg(not(target_family = "wasm"))]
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
                    ("Square color picker", Wheel),
                ],
                #[cfg(not(target_os = "macos"))]
                vec![("Settings…", Settings), ("Keyboard shortcuts…", Shortcuts)],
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
                vec![
                    ("Zoom interface in", InterfaceZoom(shortcuts::Zoom::In)),
                    ("Zoom interface out", InterfaceZoom(shortcuts::Zoom::Out)),
                    (
                        "Reset interface zoom",
                        InterfaceZoom(shortcuts::Zoom::Reset),
                    ),
                ],
                vec![
                    ("3D", Mode(ViewMode::Perspective)),
                    ("2D", Mode(ViewMode::Texture)),
                    ("Hybrid", Mode(ViewMode::Hybrid)),
                    ("First person", Mode(ViewMode::FirstPerson)),
                    ("Reset camera", Reset),
                ],
                vec![
                    ("Grid", Grid),
                    ("Checkerboard", Checker),
                    ("Texture guide", Guide),
                    ("Texture guide style…", Menu(super::Menu::Overlays)),
                ],
                vec![
                    ("Grass", Grass),
                    ("Ghost hidden parts", Ghost),
                    ("Minecraft lighting", Lighting),
                    ("Raised outer layer", Layers),
                ],
            ],
            super::Menu::Tools => vec![
                TOOLS
                    .iter()
                    .map(|(_, label, tool)| {
                        (label.split(" (").next().unwrap_or(label), Tool(*tool))
                    })
                    .collect(),
                vec![("Brush presets…", Menu(super::Menu::Brushes))],
                #[cfg(not(target_family = "wasm"))]
                vec![("Language editor…", LanguageEditor)],
            ],
            super::Menu::Help => vec![
                #[cfg(not(target_family = "wasm"))]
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
                        .map(|(label, action)| self.menu_entry(self.app.tr(label), action))
                        .collect()
                })
                .collect(),
        })
    }
}
