use super::{controls::Action, *};
use gpui_kit::component::{
    Sizable,
    button::{Button, ButtonVariants},
};
use mcskin_editor::Tool;
use mcskin_storage::Transparency;

#[derive(Default)]
pub(super) struct ShortcutEditor {
    pub open: bool,
    recording: Option<&'static str>,
    message: String,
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

// Keep the fork's editing keys available across desktop platforms. "Mod" is Command on macOS.
fn commands() -> Vec<Shortcut> {
    use Action as A;
    use Command::*;
    let mut bindings = vec![
        ("New skin", "mod-shift-m", Run(A::QuickNew)),
        ("Open PNG", "", Run(A::Open)),
        ("Import skins", "mod-i", Run(A::Import)),
        ("Save", "mod-s", Run(A::Save)),
        ("Save as", "mod-shift-s", Run(A::SaveAs)),
        ("Save all", "mod-shift-a", Run(A::SaveAll)),
        ("Undo", "mod-z", Run(A::Undo)),
        ("Redo", "mod-y", Run(A::Redo)),
        ("3D view", "mod-q", Run(A::Mode(ViewMode::Perspective))),
        ("2D view", "mod-w", Run(A::Mode(ViewMode::Texture))),
        ("Hybrid view", "mod-h", Run(A::Mode(ViewMode::Hybrid))),
        ("First-person view", "", Run(A::Mode(ViewMode::FirstPerson))),
        ("Cycle view", "mod-v", CycleView),
        ("Reset camera", "mod-shift-r", Run(A::Reset)),
        ("Grass", "mod-g", Run(A::Grass)),
        ("Ghost hidden parts", "mod-shift-g", Run(A::Ghost)),
        ("Checkerboard", "mod-a", Run(A::Checker)),
        ("Texture overlay", "mod-o", Run(A::Guide)),
        ("Cycle transparency", "shift-u", Transparency(None)),
        (
            "Opaque",
            "mod-shift-j",
            Transparency(Some(mcskin_storage::Transparency::Off)),
        ),
        (
            "Helmet transparency",
            "mod-shift-o",
            Transparency(Some(mcskin_storage::Transparency::Helmet)),
        ),
        (
            "All transparency",
            "mod-shift-p",
            Transparency(Some(mcskin_storage::Transparency::All)),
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
        ("Right sleeve", "mod-0", "RightArmArmor"),
        ("Left trouser layer", "mod--", "LeftLegArmor"),
        ("Right trouser layer", "mod-=", "RightLegArmor"),
    ] {
        bindings.push((label, key, PartKind(kind)));
    }
    bindings
        .into_iter()
        .map(|(name, key, command)| Shortcut { name, key, command })
        .collect()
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

fn display(key: &str) -> String {
    if key.is_empty() {
        return "Unassigned".into();
    }
    let modifier = if cfg!(target_os = "macos") {
        "Cmd+"
    } else {
        "Ctrl+"
    };
    key.replace("mod-", modifier)
        .replace("shift-", "Shift+")
        .replace("alt-", "Alt+")
        .replace("ctrl-", "Ctrl+")
        .replace("super-", "Super+")
}

impl EditorWindow {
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
                    self.shortcuts.open = false;
                }
            } else if let Some(name) = self.shortcuts.recording {
                let key = if k.key == "backspace" {
                    String::new()
                } else {
                    chord(k)
                };
                let conflict = commands().into_iter().find(|c| {
                    !key.is_empty()
                        && c.name != name
                        && self
                            .app
                            .settings
                            .shortcuts
                            .get(c.name)
                            .map(String::as_str)
                            .unwrap_or(c.key)
                            == key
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
                    let result = self.app.persist_settings();
                    self.report(result);
                }
            }
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if !(self.focus.is_focused(w)
            || self.panels.explorer_focused(w)
            || self.swatches_focused(w))
            || self.panels.modal_open()
        {
            return;
        }
        if k.key == "escape" {
            self.menu = None;
            cx.notify();
            return;
        }
        let key = chord(k);
        let action = commands().into_iter().find(|c| {
            if matches!(c.command, Command::SwatchZoom(_)) && !self.swatches_focused(w) {
                return false;
            }
            let bound = self
                .app
                .settings
                .shortcuts
                .get(c.name)
                .map(String::as_str)
                .unwrap_or(c.key);
            bound == key
                || (matches!(c.command, Command::SwatchZoom(true))
                    && bound == "="
                    && matches!(key.as_str(), "+" | "shift-+" | "shift-="))
        });
        let Some(binding) = action else {
            if key == "mod-shift-z" && !self.app.settings.shortcuts.contains_key("Redo") {
                self.act(Action::Redo, w, cx);
                cx.stop_propagation();
            }
            return;
        };
        cx.stop_propagation();
        match binding.command {
            Command::Run(action) => self.act(action, w, cx),
            Command::SwatchZoom(grow) => self.zoom_swatches(grow, cx),
            Command::CycleView => self.act(
                Action::Mode(match self.app.settings.view_mode {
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

    pub(super) fn shortcut_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut list = div()
            .id("shortcut-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        for (i, command) in commands().into_iter().enumerate() {
            let name = command.name;
            let binding = self
                .app
                .settings
                .shortcuts
                .get(name)
                .map(String::as_str)
                .unwrap_or(command.key);
            let label = if self.shortcuts.recording == Some(name) {
                "Press keys…".into()
            } else {
                display(binding)
            };
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .py_1()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(self.app.tr(name))
                    .child(Button::new(("shortcut", i)).small().label(label).on_click(
                        cx.listener(move |this, _, w, cx| {
                            this.shortcuts.message.clear();
                            this.shortcuts.recording = Some(name);
                            this.focus.focus(w, cx);
                            cx.notify();
                        }),
                    )),
            );
        }
        let message = if self.shortcuts.message.is_empty() {
            "Select a command to change its shortcut. Backspace clears it and Esc cancels."
        } else {
            &self.shortcuts.message
        };
        let panel = div()
            .id("shortcuts")
            .occlude()
            .role(Role::Dialog)
            .aria_label("Keyboard shortcuts")
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .w(px(525.))
            .max_w(relative(0.9))
            .h(relative(0.8))
            .rounded_lg()
            .shadow_lg()
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_lg().child("Keyboard shortcuts"))
            .child(list)
            .child(div().text_sm().child(message.to_string()))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(
                        Button::new("reset-shortcuts")
                            .small()
                            .label("Restore defaults")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.app.settings.shortcuts.clear();
                                this.shortcuts.recording = None;
                                this.shortcuts.message.clear();
                                this.persist(cx);
                            })),
                    )
                    .child(
                        Button::new("close-shortcuts")
                            .small()
                            .primary()
                            .label("Done")
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.shortcuts = Default::default();
                                this.focus.focus(w, cx);
                                cx.notify();
                            })),
                    ),
            );
        div()
            .id("shortcut-modal")
            .occlude()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000068))
            .child(panel)
            .into_any_element()
    }
}
