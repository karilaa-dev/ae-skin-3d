use super::{chrome::Look, controls::Action, *};
use mcskin_editor::Tool;
use mcskin_storage::Transparency;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct ShortcutEditor {
    pub open: bool,
    recording: Option<&'static str>,
    message: String,
}

impl ShortcutEditor {
    pub(super) fn is_recording(&self) -> bool {
        self.recording.is_some()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Zoom {
    In,
    Out,
    Reset,
}

impl Zoom {
    fn percent(self, current: u16) -> u16 {
        const LEVELS: &[u16] = &[75, 90, 100, 110, 125, 150, 175, 200];
        match self {
            Self::In => LEVELS.iter().copied().find(|&n| n > current).unwrap_or(200),
            Self::Out => LEVELS
                .iter()
                .copied()
                .rev()
                .find(|&n| n < current)
                .unwrap_or(75),
            Self::Reset => 100,
        }
    }
}

pub(super) fn apply_interface_zoom(percent: u16, cx: &mut App) {
    let rem = px(16. * f32::from(percent) / 100.);
    if cx.theme().font_size != rem {
        KitTheme::update(cx, |theme| theme.font_size = rem);
    }
}

#[derive(Clone)]
enum Command {
    Run(Action),
    CycleView,
    SwatchZoom(bool),
    Transparency(Option<Transparency>),
    Explore(&'static str),
    PartKind(&'static str),
}

struct Shortcut {
    name: &'static str,
    key: &'static str,
    command: Command,
}

impl Shortcut {
    fn binding<'a>(&self, custom: &'a BTreeMap<String, String>) -> &'a str {
        if let Some(key) = custom.get(self.name) {
            return key;
        }
        // A new default must not take a key already assigned in an older profile.
        if custom.values().any(|assigned| assigned == self.key) {
            return "";
        }
        self.key
    }
}

// Keep the fork's editing keys available across desktop platforms. "Mod" is Command on macOS.
fn commands() -> &'static [Shortcut] {
    static COMMANDS: std::sync::LazyLock<Vec<Shortcut>> =
        std::sync::LazyLock::new(default_commands);
    &COMMANDS
}

fn default_commands() -> Vec<Shortcut> {
    use Action as A;
    use Command::*;
    use Zoom as Z;
    use mcskin_storage::Transparency as T;
    let mut bindings = vec![
        ("New skin", "mod-shift-m", Run(A::QuickNew)),
        ("Open PNG", "", Run(A::Open)),
        ("Import skins", "mod-i", Run(A::Import)),
        ("Save", "mod-s", Run(A::Save)),
        ("Save as", "mod-shift-s", Run(A::SaveAs)),
        ("Save all", "mod-shift-a", Run(A::SaveAll)),
        ("Undo", "mod-z", Run(A::Undo)),
        ("Redo", "mod-y", Run(A::Redo)),
        ("3D view", "alt-1", Run(A::Mode(ViewMode::Perspective))),
        ("2D view", "alt-2", Run(A::Mode(ViewMode::Texture))),
        ("Hybrid view", "mod-h", Run(A::Mode(ViewMode::Hybrid))),
        ("Toggle 3D preview window", "", Run(A::TogglePreview)),
        ("First-person view", "", Run(A::Mode(ViewMode::FirstPerson))),
        ("Skin gallery", "", Run(A::OpenGallery)),
        ("Cycle view", "mod-v", CycleView),
        ("Zoom interface in", "mod-=", Run(A::InterfaceZoom(Z::In))),
        ("Zoom interface out", "mod--", Run(A::InterfaceZoom(Z::Out))),
        (
            "Reset interface zoom",
            "mod-0",
            Run(A::InterfaceZoom(Z::Reset)),
        ),
        ("Reset camera", "mod-shift-r", Run(A::Reset)),
        ("Grass", "mod-g", Run(A::Grass)),
        ("Ghost hidden parts", "mod-shift-g", Run(A::Ghost)),
        ("Checkerboard", "mod-a", Run(A::Checker)),
        ("Texture overlay", "mod-o", Run(A::Guide)),
        ("Cycle transparency", "shift-u", Transparency(None)),
        ("Opaque", "mod-shift-j", Transparency(Some(T::Off))),
        (
            "Helmet transparency",
            "mod-shift-o",
            Transparency(Some(T::Helmet)),
        ),
        (
            "All transparency",
            "mod-shift-p",
            Transparency(Some(T::All)),
        ),
        ("Copy screenshot", "mod-b", Run(A::Capture(false))),
        ("Save screenshot", "mod-shift-b", Run(A::Capture(true))),
        ("Delete selection", "delete", Explore("delete")),
        ("Duplicate skin", "mod-c", Explore("duplicate")),
        ("Rename selection", "mod-r", Explore("rename")),
        ("New folder", "mod-shift-n", Explore("new-folder")),
        ("Increase explorer row size", "", Explore("zoom-in")),
        ("Decrease explorer row size", "", Explore("zoom-out")),
        ("Swap colors", "s", Run(A::Swap)),
        ("Increase swatch size", "=", SwatchZoom(true)),
        ("Decrease swatch size", "-", SwatchZoom(false)),
        ("Edit swatches", "shift-s", Run(A::SwatchEdit)),
        ("Add swatch", "shift-a", Run(A::SwatchAdd)),
        ("Remove swatch", "shift-r", Run(A::SwatchRemove)),
        ("Double resolution", "mod-shift-i", Run(A::Resize(true))),
        ("Halve resolution", "mod-shift-d", Run(A::Resize(false))),
        ("Close window", "mod-w", Run(A::Close)),
        ("Quit AE Skin 3D", "mod-q", Run(A::Quit)),
        ("Settings", "mod-,", Run(A::Settings)),
        ("Smaller brush", "[", Run(A::Brush(-1))),
        ("Larger brush", "]", Run(A::Brush(1))),
        ("Camera", "c", Run(A::Tool(None))),
    ];
    for (label, key, tool) in [
        ("Pencil", "p", Tool::Pencil),
        ("Eraser", "e", Tool::Eraser),
        ("Eyedropper", "d", Tool::Dropper),
        ("Dodge / Burn", "b", Tool::DodgeBurn),
        ("Darken / Lighten", "l", Tool::DarkenLighten),
        ("Fill", "f", Tool::Fill),
        ("Noise", "n", Tool::Noise),
        ("Stamp", "m", Tool::Stamp),
    ] {
        bindings.push((label, key, Run(A::Tool(Some(tool)))));
    }
    for (label, key, kind) in [
        ("Head", "mod-1", "Head"),
        ("Torso", "mod-2", "Chest"),
        ("Left arm", "mod-3", "LeftArm"),
        ("Right arm", "mod-4", "RightArm"),
        ("Left leg", "mod-5", "LeftLeg"),
        ("Right leg", "mod-6", "RightLeg"),
        ("Hat", "mod-7", "Helmet"),
        ("Jacket", "mod-8", "ChestArmor"),
        ("Left sleeve", "mod-9", "LeftArmArmor"),
        ("Right sleeve", "mod-alt-0", "RightArmArmor"),
        ("Left trouser layer", "mod-alt--", "LeftLegArmor"),
        ("Right trouser layer", "mod-alt-=", "RightLegArmor"),
    ] {
        bindings.push((label, key, PartKind(kind)));
    }
    bindings
        .into_iter()
        .map(|(name, key, command)| Shortcut { name, key, command })
        .collect()
}

fn interface_zoom_shortcut(key: &str, custom: &BTreeMap<String, String>) -> Option<Zoom> {
    // Layouts and backends deliver the plus key either as "+" or as shifted "=".
    // An explicit assignment to one of those keys takes precedence over the alias.
    let key = if custom.values().any(|binding| binding == key) {
        key
    } else {
        match key {
            "mod-+" | "mod-shift-+" | "mod-shift-=" | "mod-add" => "mod-=",
            "mod-subtract" => "mod--",
            _ => key,
        }
    };
    commands()
        .iter()
        .find_map(|shortcut| match shortcut.command {
            Command::Run(Action::InterfaceZoom(zoom)) if shortcut.binding(custom) == key => {
                Some(zoom)
            }
            _ => None,
        })
}

fn chord(k: &Keystroke) -> String {
    let m = k.modifiers;
    let mut text = String::new();
    if (cfg!(target_os = "macos") && m.platform) || (!cfg!(target_os = "macos") && m.control) {
        text.push_str("mod-");
    }
    if cfg!(target_os = "macos") && m.control {
        text.push_str("ctrl-");
    }
    if !cfg!(target_os = "macos") && m.platform {
        text.push_str("super-");
    }
    if m.alt {
        text.push_str("alt-");
    }
    if m.shift {
        text.push_str("shift-");
    }
    text.push_str(&k.key.to_lowercase());
    text
}

pub(super) fn display(key: &str) -> String {
    if key.is_empty() {
        return "Unassigned".into();
    }
    let modifier = if cfg!(target_os = "macos") {
        "Cmd+"
    } else {
        "Ctrl+"
    };
    let mut label = key
        .replace("mod-", modifier)
        .replace("shift-", "Shift+")
        .replace("alt-", "Alt+")
        .replace("ctrl-", "Ctrl+")
        .replace("super-", "Super+");
    let key_start = label.rfind('+').map_or(0, |index| index + 1);
    if let Some(first) = label.get_mut(key_start..key_start + 1) {
        first.make_ascii_uppercase();
    }
    label
}

impl EditorWindow {
    // Kit dialogs and the language editor have their own focus roots.
    pub(super) fn intercept_editor_key(
        &mut self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(windows)]
        if self.screen_pick.is_some() {
            if event.keystroke.key == "escape" {
                self.screen_pick = None;
                cx.notify();
            }
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        if self.walkthrough_key_down(&event.keystroke.key, window, cx) {
            return;
        }
        let modifiers = event.keystroke.modifiers;
        if self.shortcuts.is_recording()
            || !(modifiers.control || modifiers.platform || modifiers.alt)
            || event.input_preference == InputPreference::CharacterInput
        {
            return;
        }
        if let Some(zoom) =
            interface_zoom_shortcut(&chord(&event.keystroke), &self.app.settings.shortcuts)
        {
            self.zoom_interface(zoom, cx);
            cx.stop_propagation();
        }
    }

    pub(super) fn zoom_interface(&mut self, zoom: Zoom, cx: &mut Context<Self>) {
        let percent = zoom.percent(self.app.settings.interface_zoom);
        if percent != self.app.settings.interface_zoom {
            self.app.settings.interface_zoom = percent;
            apply_interface_zoom(percent, cx);
            self.app.status = format!("Interface zoom {percent}%");
            self.persist_ui(cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn shortcut_for(&self, action: &Action) -> &str {
        commands()
            .iter()
            .find(|binding| matches!(&binding.command, Command::Run(a) if a == action))
            .map_or("", |binding| binding.binding(&self.app.settings.shortcuts))
    }

    pub(super) fn application_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let modifiers = event.keystroke.modifiers;
        if self.shortcuts.recording.is_some()
            || !(modifiers.platform || modifiers.control || modifiers.alt)
        {
            return;
        }
        let key = chord(&event.keystroke);
        if let Some(action) = [Action::Close, Action::Quit, Action::Settings]
            .into_iter()
            .find(|action| self.shortcut_for(action) == key)
        {
            if matches!(action, Action::Settings)
                && (self.panels.modal_open() || self.shortcuts.open || self.model_dialog.is_some())
            {
                return;
            }
            cx.stop_propagation();
            self.act(action, window, cx);
        }
    }

    pub(crate) fn open_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shortcuts = ShortcutEditor {
            open: true,
            ..Default::default()
        };
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn handle_shortcut(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let k = &event.keystroke;
        if self.shortcuts.open {
            if k.key == "escape" {
                if self.shortcuts.recording.take().is_none() {
                    self.close_shortcuts(w, cx);
                }
            } else if let Some(name) = self.shortcuts.recording {
                let key = if k.key == "backspace" {
                    String::new()
                } else {
                    chord(k)
                };
                let conflict = commands().iter().find(|c| {
                    !key.is_empty()
                        && c.name != name
                        && c.binding(&self.app.settings.shortcuts) == key
                });
                if let Some(other) = conflict {
                    self.shortcuts.message = format!(
                        "{} is assigned to {}. Clear that binding first.",
                        display(&key),
                        other.name
                    );
                } else {
                    self.app.settings.shortcuts.insert(name.to_owned(), key);
                    self.shortcuts.recording = None;
                    self.shortcuts.message.clear();
                    self.persist_ui(cx);
                }
            }
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if self.scenes_open {
            if k.key == "escape" && !self.panels.modal_open() && !w.has_active_dialog(cx) {
                self.close_scenes(w, cx);
                cx.stop_propagation();
            }
            return;
        }
        if self.gallery_open {
            if k.key == "escape" && !self.panels.modal_open() && !w.has_active_dialog(cx) {
                if !self.gallery.checked.is_empty() {
                    self.gallery.checked.clear();
                    cx.notify();
                } else {
                    self.close_gallery(w, cx);
                }
                cx.stop_propagation();
            }
            return;
        }
        let editor_focused = self.focus.is_focused(w)
            || self.parameter_controls.track_focused(w, cx)
            || self.panels.explorer_focused(w)
            || self.swatches_focused(w);
        if !(editor_focused || self.parts_focus.contains_focused(w, cx)) || self.panels.modal_open()
        {
            return;
        }
        if k.key == "escape" {
            self.menu = None;
            self.layers_open = false;
            self.close_palette(w, cx);
            cx.notify();
            return;
        }
        let key = chord(k);
        let action = commands().iter().find(|c| {
            if !editor_focused && !matches!(c.command, Command::PartKind(_)) {
                return false;
            }
            if matches!(c.command, Command::SwatchZoom(_)) && !self.swatches_focused(w) {
                return false;
            }
            let bound = c.binding(&self.app.settings.shortcuts);
            bound == key
                || (matches!(c.command, Command::SwatchZoom(true))
                    && bound == "="
                    && matches!(key.as_str(), "+" | "shift-+" | "shift-="))
        });
        let Some(binding) = action else {
            if editor_focused
                && key == "mod-shift-z"
                && !self.app.settings.shortcuts.contains_key("Redo")
            {
                self.act(Action::Redo, w, cx);
                cx.stop_propagation();
            }
            return;
        };
        cx.stop_propagation();
        match binding.command.clone() {
            Command::Run(action) => self.act(action, w, cx),
            Command::SwatchZoom(grow) => self.zoom_swatches(grow, cx),
            Command::CycleView => self.act(
                Action::Mode(match self.view_mode() {
                    ViewMode::Perspective => ViewMode::Texture,
                    ViewMode::Texture => ViewMode::Hybrid,
                    _ => ViewMode::Perspective,
                }),
                w,
                cx,
            ),
            Command::Transparency(mode) => {
                self.app.settings.transparency =
                    mode.unwrap_or(match self.app.settings.transparency {
                        Transparency::Off => Transparency::Helmet,
                        Transparency::Helmet => Transparency::All,
                        Transparency::All => Transparency::Off,
                    });
                self.persist(cx);
            }
            Command::Explore(action) => self.explorer_command(action, w, cx),
            Command::PartKind(kind) => {
                if let Some(model) = self.view_model() {
                    for part in model
                        .parts
                        .iter()
                        .filter(|p| p.kind.eq_ignore_ascii_case(kind))
                    {
                        if !self.hidden.remove(&part.name) {
                            self.hidden.insert(part.name.clone());
                        }
                    }
                    self.changed(cx);
                }
            }
        }
    }

    fn close_shortcuts(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.shortcuts = Default::default();
        // Settings stays open beneath this dialog when it opened it, so Esc
        // closes Settings next, as it does after any other dialog.
        if self.panels.modal_open() {
            self.panels.focus_modal(w, cx);
        } else {
            self.focus.focus(w, cx);
        }
        cx.notify();
    }

    pub(super) fn shortcut_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut list = div()
            .id("shortcut-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .pr_2();
        for (i, command) in commands().iter().enumerate() {
            let name = command.name;
            let binding = command.binding(&self.app.settings.shortcuts);
            let recording = self.shortcuts.recording == Some(name);
            let label = if recording {
                self.app.tr("Press keys…")
            } else {
                display(binding)
            };
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .min_h(ui_size(36.))
                    .py(ui_size(4.))
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(div().flex_1().min_w_0().child(self.app.tr(name)))
                    .child(
                        chrome::button(("shortcut", i), Look::Outline, recording, false, cx)
                            .min_w(ui_size(96.))
                            .justify_center()
                            .aria_toggled(chrome::toggled(recording))
                            .accessibility_label(format!("{}: {label}", self.app.tr(name)))
                            .when(binding.is_empty() && !recording, |button| {
                                button.text_color(cx.theme().muted_foreground)
                            })
                            .child(label)
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.shortcuts.message.clear();
                                this.shortcuts.recording = Some(name);
                                this.focus.focus(w, cx);
                                cx.notify();
                            })),
                    ),
            );
        }
        let message = if self.shortcuts.message.is_empty() {
            self.app
                .tr("Select a command to change its shortcut. Backspace clears it and Esc cancels.")
        } else {
            self.shortcuts.message.clone()
        };
        let panel = chrome::modal_card("shortcuts", cx)
            .role(Role::Dialog)
            .aria_label(self.app.tr("Keyboard shortcuts"))
            .w(ui_size(525.))
            .max_w(relative(0.9))
            .h(relative(0.8))
            .gap_3()
            .child(self.dialog_header(
                "Keyboard shortcuts",
                |this, w, cx| this.close_shortcuts(w, cx),
                cx,
            ))
            .child(list)
            .child(chrome::hint(message, cx))
            .child(
                chrome::dialog_footer()
                    .child(
                        chrome::text_button(
                            "reset-shortcuts",
                            Look::Outline,
                            self.app.tr("Restore defaults"),
                            false,
                            cx,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.app.settings.shortcuts.clear();
                            this.shortcuts.recording = None;
                            this.shortcuts.message.clear();
                            this.persist(cx);
                        })),
                    )
                    .child(div().flex_1())
                    .child(
                        chrome::text_button(
                            "close-shortcuts",
                            Look::Primary,
                            self.app.tr("Done"),
                            false,
                            cx,
                        )
                        .on_click(cx.listener(|this, _, w, cx| this.close_shortcuts(w, cx))),
                    ),
            );
        chrome::modal_scrim("shortcut-modal")
            .child(panel)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{BTreeMap, Zoom, commands, interface_zoom_shortcut};

    #[test]
    fn zoom_keys_are_unambiguous_and_preserve_custom_bindings() {
        let defaults = BTreeMap::new();
        for (key, direction) in [
            ("mod-=", Zoom::In),
            ("mod-+", Zoom::In),
            ("mod-shift-=", Zoom::In),
            ("mod-shift-+", Zoom::In),
            ("mod--", Zoom::Out),
            ("mod-add", Zoom::In),
            ("mod-subtract", Zoom::Out),
            ("mod-0", Zoom::Reset),
        ] {
            assert!(interface_zoom_shortcut(key, &defaults) == Some(direction));
        }
        let custom = BTreeMap::from([
            ("Right sleeve".into(), "mod-0".into()),
            ("Head".into(), "mod-shift-=".into()),
        ]);
        assert!(interface_zoom_shortcut("mod-0", &custom).is_none());
        assert!(interface_zoom_shortcut("mod-shift-=", &custom).is_none());
        assert!(interface_zoom_shortcut("=", &defaults).is_none());
        assert_eq!(Zoom::In.percent(200), 200);
        assert_eq!(Zoom::Out.percent(75), 75);
        assert_eq!(Zoom::Reset.percent(175), 100);
    }

    #[test]
    fn window_shortcuts_respect_existing_assignments() {
        let defaults = BTreeMap::new();
        let old_profile = BTreeMap::from([("2D view".to_string(), "mod-w".to_string())]);
        for (name, key) in [
            ("Close window", "mod-w"),
            ("Quit AE Skin 3D", "mod-q"),
            ("Settings", "mod-,"),
        ] {
            let matches: Vec<_> = commands()
                .iter()
                .filter(|item| item.binding(&defaults) == key)
                .map(|item| item.name)
                .collect();
            assert_eq!(matches, [name]);
        }
        let matched: Vec<_> = commands()
            .iter()
            .filter(|item| item.binding(&old_profile) == "mod-w")
            .map(|item| item.name)
            .collect();
        assert_eq!(matched, ["2D view"]);
    }
}
