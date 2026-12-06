//! GPUI dispatches system-menu clicks through the focused window. AppKit adds
//! the editor's icon set and keeps menu state in sync without replacing menus
//! while the user works.
use super::{MenuEntry, MenuSection};
use crate::assets::{Assets, classic, icon_path};
use crate::session::Session;
use crate::ui::{
    CloseWindow, EditorWindow, OpenSettings, QuitApplication,
    controls::Action,
    lifecycle::NativeSceneCommand,
    model_picker::{self, Target},
};
use gpui::{AssetSource, Context, Keystroke, Menu, MenuItem, OperatingSystem, Window, point, px};
use mcskin_storage::{IconSet, Theme};
use objc2::{AnyThread, MainThreadMarker, rc::Retained, runtime::Sel};
use objc2_app_kit::{NSApplication, NSEventModifierFlags, NSImage, NSMenu, NSMenuItem};
use objc2_foundation::{NSData, NSSize, NSString};
use std::collections::HashMap;

#[derive(Clone, PartialEq, gpui::Action)]
#[action(no_json, no_register)]
pub(in crate::ui) struct NativeCommand(Action);

pub(in crate::ui) fn dispatch_native(
    editor: &mut EditorWindow,
    command: &NativeCommand,
    window: &mut Window,
    cx: &mut Context<EditorWindow>,
) {
    if matches!(command.0, Action::Menu(_)) {
        editor.menu_anchor = point(px(8.), px(8.));
    }
    editor.act(command.0.clone(), window, cx);
}

#[derive(Default)]
pub(in crate::ui) struct NativeMenu {
    sections: Vec<MenuSection>,
    icon_style: Option<(IconSet, bool)>,
    items: Vec<Option<NativeItem>>,
    model_items: Vec<(Target, NativeItem)>,
    custom_ids: Vec<String>,
    selected_model: Option<String>,
}

struct NativeItem {
    item: Retained<NSMenuItem>,
    selector: Option<Sel>,
}

impl NativeItem {
    fn new(item: Retained<NSMenuItem>) -> Self {
        Self {
            selector: item.action(),
            item,
        }
    }

    fn set_enabled(&self, enabled: bool) {
        // AppKit auto-validates commands against the active window. A nil
        // selector keeps disabled editor commands disabled in that pass.
        // SAFETY: restore only the selector supplied by GPUI for this very item.
        unsafe {
            self.item
                .setAction(if enabled { self.selector } else { None })
        };
        self.item.setEnabled(enabled);
    }
}

impl NativeMenu {
    pub(in crate::ui) fn sync(
        &mut self,
        sections: Vec<MenuSection>,
        session: &Session,
        cx: &mut Context<EditorWindow>,
    ) {
        let icons = session.settings.icons;
        let outlined = icons == IconSet::Classic && session.settings.theme != Theme::Light;
        let icon_style = Some((icons, outlined));
        let selected = session.skin().map(|skin| skin.model.as_str());
        let catalog_changed = !self.custom_ids.iter().eq(session.custom_model_ids());
        if self.icon_style == icon_style
            && self.sections == sections
            && selected == self.selected_model.as_deref()
            && !catalog_changed
        {
            return;
        }
        let rebuild = catalog_changed || !same_commands(&self.sections, &sections);
        if rebuild {
            self.custom_ids = session.custom_model_ids().cloned().collect();
            let models = model_nodes(&session.model_ids(), "");
            cx.set_menus(sections.iter().map(|section| {
                let mut items = Vec::new();
                for group in &section.items {
                    if !items.is_empty() {
                        items.push(MenuItem::separator());
                    }
                    for entry in group {
                        let label = entry.label.clone();
                        let item = match &entry.action {
                            Action::Menu(crate::ui::Menu::Model) => MenuItem::submenu(
                                Menu::new(label).items(models.iter().map(ModelNode::menu_item)),
                            ),
                            Action::OpenScenes => MenuItem::action(label, NativeSceneCommand(None)),
                            Action::SelectScene(id) => {
                                MenuItem::action(label, NativeSceneCommand(Some(id.clone())))
                            }
                            Action::Settings => MenuItem::action(label, OpenSettings),
                            Action::Close => MenuItem::action(label, CloseWindow),
                            Action::Quit => MenuItem::action(label, QuitApplication),
                            action => MenuItem::action(label, NativeCommand(action.clone())),
                        };
                        items.push(item.checked(entry.checked).disabled(!entry.enabled));
                    }
                }
                Menu::new(section.title.clone()).items(items)
            }));
            self.items.clear();
            self.model_items.clear();
            let bar = menu_bar();
            for (index, section) in sections.iter().enumerate() {
                let menu = bar
                    .as_ref()
                    .and_then(|bar| bar.itemAtIndex(index as isize))
                    .and_then(|item| item.submenu());
                let mut row = 0;
                for (group, entries) in section.items.iter().enumerate() {
                    // Scenes are user-named, so look up native rows by position.
                    // Other menus can have items inserted by AppKit (e.g. Help).
                    if group > 0 {
                        row += 1;
                    }
                    for entry in entries {
                        let item = menu.as_ref().and_then(|m| {
                            if matches!(entry.action, Action::SelectScene(_) | Action::OpenScenes) {
                                m.itemAtIndex(row)
                            } else {
                                m.itemWithTitle(&NSString::from_str(&entry.label))
                            }
                        });
                        row += 1;
                        if matches!(entry.action, Action::Menu(crate::ui::Menu::Model))
                            && let Some(menu) = item.as_ref().and_then(|item| item.submenu())
                        {
                            ModelNode::collect_items(&models, &menu, &mut self.model_items);
                        }
                        self.items.push(item.map(NativeItem::new));
                    }
                }
            }
        }
        let mut previous = self.sections.iter().flat_map(|s| s.items.iter().flatten());
        for (native, entry) in self
            .items
            .iter()
            .zip(sections.iter().flat_map(|s| s.items.iter().flatten()))
        {
            let old = previous.next();
            let Some(native) = native else {
                continue;
            };
            let item = &native.item;
            let refresh_icons = rebuild || self.icon_style != icon_style;
            if matches!(entry.action, Action::Menu(crate::ui::Menu::Model))
                && (refresh_icons
                    || selected != self.selected_model.as_deref()
                    || old.is_none_or(|old| old.enabled != entry.enabled))
            {
                let mut model_icons = HashMap::new();
                for (target, row) in &self.model_items {
                    if refresh_icons {
                        let key = target.icon();
                        let image = model_icons
                            .entry(key)
                            .or_insert_with(|| menu_icon(key, IconSet::Lucid, false));
                        row.item.setImage(image.as_deref());
                    }
                    if rebuild || selected != self.selected_model.as_deref() {
                        row.item
                            .setState(if target.is_selected(selected) { 1 } else { 0 });
                    }
                    if rebuild
                        || old.is_none_or(|old| old.enabled != entry.enabled)
                        || selected.is_some() != self.selected_model.is_some()
                    {
                        row.set_enabled(entry.enabled && selected.is_some());
                    }
                }
            }
            if refresh_icons || old.is_none_or(|old| old.icon != entry.icon) {
                let image = menu_icon(entry.icon, entry.action.menu_icon_set(icons), outlined);
                item.setImage(image.as_deref());
            }
            if rebuild || old != Some(entry) {
                item.setState(if entry.checked { 1 } else { 0 });
                native.set_enabled(entry.enabled);
                set_shortcut(item, entry);
            }
        }
        self.selected_model = selected.map(str::to_owned);
        self.sections = sections;
        self.icon_style = icon_style;
    }
}

struct ModelNode {
    label: String,
    target: Target,
    children: Vec<Self>,
}

fn model_nodes(ids: &[String], folder: &str) -> Vec<ModelNode> {
    model_picker::entries(ids, folder, "")
        .into_iter()
        .filter_map(|(label, target)| {
            let children = match &target {
                Target::Back => return None,
                Target::Model(_) => Vec::new(),
                Target::Folder(path) => model_nodes(ids, path),
            };
            Some(ModelNode {
                label,
                target,
                children,
            })
        })
        .collect()
}

impl ModelNode {
    fn menu_item(&self) -> MenuItem {
        match &self.target {
            Target::Folder(_) => MenuItem::submenu(
                Menu::new(self.label.clone()).items(self.children.iter().map(Self::menu_item)),
            ),
            _ => MenuItem::action(
                self.label.clone(),
                NativeCommand(Action::Model(self.target.clone())),
            ),
        }
    }

    fn collect_items(nodes: &[Self], menu: &NSMenu, out: &mut Vec<(Target, NativeItem)>) {
        // These submenus contain only our model entries. Walking by position also
        // supports a custom model and folder that share the same display name.
        for (index, node) in nodes.iter().enumerate() {
            if let Some(item) = menu.itemAtIndex(index as isize) {
                if let Some(submenu) = item.submenu() {
                    Self::collect_items(&node.children, &submenu, out);
                }
                out.push((node.target.clone(), NativeItem::new(item)));
            }
        }
    }
}

fn menu_bar() -> Option<Retained<NSMenu>> {
    let mtm = MainThreadMarker::new().expect("GPUI installs menus on the main thread");
    NSApplication::sharedApplication(mtm).mainMenu()
}

pub(in crate::ui) fn decorate_startup_menu() {
    let Some(bar) = menu_bar() else { return };
    for (index, key) in ["quit", "x"].iter().enumerate() {
        if let Some(item) = bar
            .itemAtIndex(index as isize)
            .and_then(|item| item.submenu())
            .and_then(|menu| menu.itemAtIndex(0))
        {
            item.setImage(menu_icon(key, IconSet::Lucid, false).as_deref());
        }
    }
}

fn same_commands(old: &[MenuSection], new: &[MenuSection]) -> bool {
    old.len() == new.len()
        && old.iter().zip(new).all(|(old, new)| {
            old.title == new.title
                && old.items.len() == new.items.len()
                && old.items.iter().zip(&new.items).all(|(old, new)| {
                    old.len() == new.len()
                        && old
                            .iter()
                            .zip(new)
                            .all(|(a, b)| a.action == b.action && a.label == b.label)
                })
        })
}

fn menu_icon(key: &str, icons: IconSet, outlined: bool) -> Option<Retained<NSImage>> {
    let path = icon_path(key, icons);
    let variant =
        (outlined && path.starts_with("original/")).then(|| classic::outlined_path(path, 16));
    let bytes = Assets.load(variant.as_deref().unwrap_or(path)).ok()??;
    let image = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(&bytes))?;
    let size = if variant.is_some() {
        f64::from(16 + 2 * classic::OUTLINE_WIDTH)
    } else {
        16.
    };
    image.setSize(NSSize::new(size, size));
    image.setTemplate(path.ends_with(".svg"));
    Some(image)
}

fn set_shortcut(item: &NSMenuItem, entry: &MenuEntry) {
    // Editing shortcuts depend on text/explorer focus and are handled by the
    // editor. System-wide equivalents belong to the window and app commands.
    if !matches!(
        entry.action,
        Action::Settings | Action::Quit | Action::Close | Action::InterfaceZoom(_)
    ) {
        return;
    }
    let shortcut = entry.shortcut.replace("mod-", "cmd-");
    let (mut key, mut flags) = (String::new(), NSEventModifierFlags::empty());
    if let Ok(stroke) = Keystroke::parse_with_os(&shortcut, OperatingSystem::Mac)
        && stroke.key.chars().count() == 1
        && (stroke.modifiers.platform || stroke.modifiers.control || stroke.modifiers.alt)
    {
        key = stroke.key;
        for (enabled, flag) in [
            (stroke.modifiers.platform, NSEventModifierFlags::Command),
            (stroke.modifiers.control, NSEventModifierFlags::Control),
            (stroke.modifiers.alt, NSEventModifierFlags::Option),
            (stroke.modifiers.shift, NSEventModifierFlags::Shift),
        ] {
            if enabled {
                flags |= flag;
            }
        }
    }
    item.setKeyEquivalent(&NSString::from_str(&key));
    item.setKeyEquivalentModifierMask(flags);
}
