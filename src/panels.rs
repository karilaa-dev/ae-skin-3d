mod dialogs;
mod drag_navigation;
mod menu;
#[cfg(any(target_os = "linux", windows))]
mod native_drag;
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu};
mod scene;
mod settings;
mod thumbnails;
pub(crate) use thumbnails::Thumbnail;

use crate::{
    assets::icon,
    ui::{EditorWindow, chrome, ui_size},
};
use gpui_kit::component::{
    ActiveTheme, Disableable, Sizable,
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
};
use gpui_kit::{prelude::*, *};
use mcskin_library::Entry;
use mcskin_storage::{IconSet, SceneId};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Appearance,
    Canvas,
    Mods,
    Layers,
    Lighting,
    Library,
}

#[derive(Clone)]
pub(crate) enum FileDialog {
    Project(crate::ui::ProjectPrompt),
    Rename(PathBuf),
    Folder(PathBuf),
    Delete(PathBuf),
    Move {
        source: PathBuf,
        parent: PathBuf,
    },
    MoveBatch {
        sources: Vec<PathBuf>,
        parent: PathBuf,
    },
}

pub(crate) struct PanelState {
    pub show_settings: bool,
    pub show_capes: bool,
    pub show_download: bool,
    pub(crate) scene_settings_target: Option<SceneId>,
    pub(crate) scene_transform_inputs: Option<crate::ui::TransformInputs>,
    pub show_licenses: bool,
    page: Page,
    color_inputs:
        HashMap<&'static str, Entity<gpui_kit::component::color_picker::ColorPickerState>>,
    scale_inputs: HashMap<&'static str, Entity<InputState>>,
    search: Entity<InputState>,
    cape_search: Entity<InputState>,
    name: Entity<InputState>,
    username: Entity<InputState>,
    pub(crate) entries: Vec<Entry>,
    pub(crate) dirs: HashSet<PathBuf>,
    pub(crate) modified: HashMap<PathBuf, std::time::SystemTime>,
    visible: Vec<usize>,
    filtered_query: Option<String>,
    filtered_expansion: HashSet<PathBuf>,
    reveal: Option<PathBuf>,
    drag_position: Option<(Bounds<Pixels>, Point<Pixels>)>,
    expanded: HashSet<PathBuf>,
    known_roots: HashSet<PathBuf>,
    last_active_path: Option<PathBuf>,
    modal_focus: FocusHandle,
    modal_visible: bool,
    move_focus: FocusHandle,
    move_expanded: HashSet<PathBuf>,
    selected: Option<PathBuf>,
    version: Option<u64>,
    pub(crate) loading: bool,
    pub(crate) error: String,
    sort_reverse: bool,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
    dialog: Option<FileDialog>,
    pub(crate) dialog_error: String,
    downloading: bool,
    selected_cape: Option<usize>,
    move_return: Option<Vec<PathBuf>>,
    save_settings_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl PanelState {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<EditorWindow>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Filter skins…"));
        let cape_search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search the catalog…"));
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Name"));
        let username = cx.new(|cx| InputState::new(window, cx).placeholder("Minecraft username"));
        let mut subscriptions = vec![];
        for input in [&search, &cape_search] {
            subscriptions.push(cx.subscribe(input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }));
        }
        subscriptions.push(
            cx.subscribe_in(&name, window, |this, _, event: &InputEvent, w, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    if this.panels.dialog.is_some() {
                        this.submit_file_dialog(w, cx);
                    } else if this.panels.scene_settings_target.is_some() {
                        this.submit_scene_settings(w, cx);
                    }
                }
            }),
        );
        subscriptions.push(cx.subscribe_in(
            &username,
            window,
            |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.download_username(cx);
                }
            },
        ));
        Self {
            show_settings: false,
            show_capes: false,
            show_download: false,
            scene_settings_target: None,
            scene_transform_inputs: None,
            show_licenses: false,
            page: Page::Appearance,
            color_inputs: HashMap::new(),
            scale_inputs: HashMap::new(),
            search,
            cape_search,
            name,
            username,
            entries: Vec::new(),
            dirs: HashSet::new(),
            modified: HashMap::new(),
            visible: Vec::new(),
            filtered_query: None,
            filtered_expansion: HashSet::new(),
            reveal: None,
            drag_position: None,
            expanded: HashSet::new(),
            known_roots: HashSet::new(),
            last_active_path: None,
            modal_focus: cx.focus_handle(),
            modal_visible: false,
            move_focus: cx.focus_handle(),
            move_expanded: HashSet::new(),
            selected: None,
            version: None,
            loading: false,
            error: String::new(),
            sort_reverse: false,
            scroll: Default::default(),
            focus: cx.focus_handle(),
            dialog: None,
            dialog_error: String::new(),
            downloading: false,
            selected_cape: None,
            move_return: None,
            save_settings_task: None,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn explorer_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    pub(crate) fn modal_open(&self) -> bool {
        self.show_settings
            || self.show_capes
            || self.show_download
            || self.show_licenses
            || self.scene_settings_target.is_some()
            || self.dialog.is_some()
    }

    pub(crate) fn show_error(&mut self, message: String) {
        self.dialog_error = message;
    }

    pub(crate) fn focus_modal(&self, window: &mut Window, cx: &mut App) {
        self.modal_focus.focus(window, cx);
    }
}

#[derive(Clone)]
pub(crate) struct DraggedPath {
    pub(crate) path: PathBuf,
    project: bool,
    is_dir: bool,
    modified: Option<std::time::SystemTime>,
    icons: IconSet,
    head_size: f32,
}

impl DraggedPath {
    fn icon(&self, expanded: bool, window: &mut Window, cx: &mut App) -> AnyElement {
        if self.project {
            return icon("project", self.icons, cx.theme().primary, 16.);
        }
        if self.is_dir {
            return icon(
                if expanded { "folder-open" } else { "folder" },
                self.icons,
                cx.theme().foreground,
                16.,
            );
        }
        let source = Thumbnail::Skin(self.path.clone(), self.modified);
        match window.use_asset::<Thumbnail>(&source, cx).flatten() {
            Some(thumb) => img(thumb)
                .size(ui_size(self.head_size))
                .flex_shrink_0()
                .bg(cx.theme().muted)
                .into_any_element(),
            None => icon(
                "image",
                self.icons,
                cx.theme().muted_foreground,
                self.head_size,
            ),
        }
    }
}

impl Render for DraggedPath {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let icon = self.icon(false, window, cx);
        let theme = cx.theme();
        div()
            .flex()
            .items_center()
            .gap(ui_size(6.))
            .max_w(ui_size(360.))
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .text_size(ui_size(chrome::TEXT))
            .border_1()
            .border_color(theme.border)
            .rounded(ui_size(chrome::RADIUS))
            .shadow_md()
            .px_2()
            .py_1()
            .child(icon)
            .child(
                div().min_w_0().truncate().child(
                    self.path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                ),
            )
    }
}

impl EditorWindow {
    pub(crate) fn scan_if_needed(&mut self, cx: &mut Context<Self>) {
        let version = self.app.library_version;
        if self.panels.version == Some(version) {
            return;
        }

        self.panels.version = Some(version);
        self.panels.loading = true;
        let roots = self.app.library.clone();
        let reverse = self.panels.sort_reverse;
        let scan = cx.background_executor().spawn(async move {
            let mut entries = Vec::new();
            let mut errors = Vec::new();
            for root in &roots {
                entries.push(Entry {
                    is_project: false,
                    path: root.clone(),
                    name: root
                        .file_name()
                        .unwrap_or(root.as_os_str())
                        .to_string_lossy()
                        .into_owned(),
                    is_dir: true,
                    depth: 0,
                    modified: None,
                });
                match mcskin_library::scan(root) {
                    Ok(mut children) => {
                        if reverse {
                            children = reverse_siblings(children, root);
                        }
                        entries.extend(children.into_iter().map(|mut e| {
                            e.depth += 1;
                            e
                        }));
                    }
                    Err(e) => errors.push(format!("{} — {e}", root.display())),
                }
            }
            let modified: HashMap<_, _> = entries
                .iter()
                .filter(|e| !e.is_dir)
                .filter_map(|e| Some((e.path.clone(), e.modified?)))
                .collect();
            (roots, entries, modified, errors.join("\n"))
        });
        cx.spawn(async move |this, cx| {
            let (roots, entries, modified, error) = scan.await;
            let _ = this.update(cx, |this, cx| {
                if this.panels.version != Some(version) || this.panels.sort_reverse != reverse {
                    return;
                }
                let roots: HashSet<_> = roots.into_iter().collect();
                this.panels.dirs = entries
                    .iter()
                    .filter(|e| e.is_dir)
                    .map(|e| e.path.clone())
                    .collect();
                this.panels
                    .expanded
                    .retain(|p| this.panels.dirs.contains(p));
                this.panels
                    .move_expanded
                    .retain(|p| this.panels.dirs.contains(p));
                this.panels
                    .expanded
                    .extend(roots.difference(&this.panels.known_roots).cloned());
                this.panels.known_roots = roots;
                for (path, stamp) in &this.panels.modified {
                    if modified.get(path) != Some(stamp) {
                        cx.remove_asset::<Thumbnail>(&Thumbnail::Skin(path.clone(), Some(*stamp)));
                        cx.remove_asset::<Thumbnail>(&Thumbnail::SkinMap(
                            path.clone(),
                            Some(*stamp),
                        ));
                        for slim in [None, Some(true), Some(false)] {
                            cx.remove_asset::<Thumbnail>(&Thumbnail::SkinBody(
                                path.clone(),
                                Some(*stamp),
                                slim,
                            ));
                        }
                    }
                }
                this.panels.modified = modified;
                this.panels.entries = entries;
                this.panels.filtered_query = None;
                this.panels.loading = false;
                this.panels.error = error;
                this.gallery
                    .reconcile(&this.panels.entries, &this.app.library);
                cx.notify();
            });
        })
        .detach();
    }

    fn explorer_icon(&self, key: &'static str, color: Hsla, size: f32) -> AnyElement {
        icon(key, self.app.settings.icons, color, size)
    }

    pub(crate) fn is_entry_dir(&self, path: &Path) -> bool {
        self.panels.dirs.contains(path)
            || self.app.library.iter().any(|r| r == path)
            || (!self.panels.modified.contains_key(path)
                && path.is_dir()
                && !mcskin_library::is_project(path))
    }

    fn library_parent(&self) -> Option<PathBuf> {
        self.panels
            .selected
            .as_ref()
            .and_then(|p| {
                if self.is_entry_dir(p) {
                    Some(p.clone())
                } else {
                    p.parent().map(Path::to_owned)
                }
            })
            .or_else(|| self.app.library.first().cloned())
    }

    fn explore_button(
        &self,
        id: &'static str,
        title: &str,
        key: &'static str,
        cx: &Context<Self>,
        handle: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> gpui_kit::base::Button {
        self.panel_icon_button(id, key, title, false, false, cx)
            .on_click(cx.listener(move |this, _, w, cx| handle(this, w, cx)))
    }

    fn active_editable_path(&self) -> Option<PathBuf> {
        self.app
            .skin()
            .filter(|f| !f.read_only)
            .map(|f| f.path.clone())
    }

    pub(crate) fn explorer(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.scan_if_needed(cx);
        let active = self.active_editable_path();
        if active != self.panels.last_active_path {
            if let Some(p) = &active
                && self.app.library.iter().any(|root| p.starts_with(root))
            {
                self.panels.selected = Some(p.clone());
                self.panels.reveal = Some(p.clone());
                self.panels
                    .expanded
                    .extend(p.ancestors().skip(1).map(Path::to_owned));
            }
            self.panels.last_active_path = active;
        }
        let query = self.panels.search.read(cx).value().trim().to_lowercase();
        if self.panels.filtered_query.as_ref() != Some(&query)
            || self.panels.filtered_expansion != self.panels.expanded
        {
            self.panels.visible =
                visible_entries(&self.panels.entries, &self.panels.expanded, &query);
            self.panels.filtered_query = Some(query.clone());
            self.panels
                .filtered_expansion
                .clone_from(&self.panels.expanded);
        }
        if !self.panels.loading
            && let Some(path) = self.panels.reveal.take()
            && let Some(index) = self
                .panels
                .visible
                .iter()
                .position(|&i| self.panels.entries[i].path == path)
        {
            self.panels
                .scroll
                .scroll_to_item(index, ScrollStrategy::Nearest);
        }
        let title = div()
            .flex()
            .items_center()
            .justify_between()
            .pl(ui_size(12.))
            .pr(ui_size(6.))
            // Matches the document tab row so their rules line up.
            .h(ui_size(36.))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.app.tr("Skin explorer")),
            )
            .child(
                div()
                    .flex()
                    .gap(px(2.))
                    .child(self.explore_button(
                        "open-gallery",
                        "Skin gallery",
                        "gallery",
                        cx,
                        |this, w, cx| this.open_gallery(w, cx),
                    ))
                    .child(self.explore_button(
                        "refresh-library",
                        "Refresh library",
                        "refresh",
                        cx,
                        |this, _, cx| {
                            let r = this.app.refresh();
                            this.report(r);
                            this.panels.version = None;
                            this.changed(cx);
                        },
                    ))
                    .child(self.explore_button(
                        "tree-sort",
                        "Reverse sort order",
                        if self.panels.sort_reverse {
                            "sort-desc"
                        } else {
                            "sort-asc"
                        },
                        cx,
                        |this, _, cx| {
                            this.panels.sort_reverse = !this.panels.sort_reverse;
                            this.panels.version = None;
                            cx.notify();
                        },
                    )),
            );
        let mut actions = div()
            .id("explorer-actions")
            .overflow_x_scroll()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(2.))
            .px(ui_size(8.))
            .pb(ui_size(6.))
            .child(
                self.explore_button("new-skin", "New skin", "new", cx, |this, w, cx| {
                    if let Some(p) = this.library_parent() {
                        let r = this.new_skin_dialog(Some(p), w, cx);
                        this.report(r);
                        this.changed(cx);
                    }
                }),
            )
            .child(self.explore_button(
                "new-folder",
                "New folder",
                "folder-plus",
                cx,
                |this, w, cx| {
                    if let Some(p) = this.library_parent() {
                        this.begin_dialog(FileDialog::Folder(p), w, cx);
                    }
                },
            ))
            .child(self.explore_button(
                "import-skins",
                "Import skins",
                "import",
                cx,
                |this, _, cx| {
                    if let Some(p) = this.library_parent() {
                        this.pick_library_paths(Some(p), cx);
                    }
                },
            ))
            .child(self.explore_button(
                "download-user",
                "Download player skin",
                "download",
                cx,
                |this, w, cx| {
                    this.panels.show_download = true;
                    this.panels.dialog_error.clear();
                    this.panels.username.update(cx, |s, cx| s.focus(w, cx));
                    cx.notify();
                },
            ))
            .child(div().flex_1())
            .child(self.explore_button(
                "tree-smaller",
                "Smaller thumbnails",
                "zoom-out",
                cx,
                |this, _, cx| {
                    this.zoom_library(false, cx);
                },
            ))
            .child(self.explore_button(
                "tree-larger",
                "Larger thumbnails",
                "zoom-in",
                cx,
                |this, _, cx| {
                    this.zoom_library(true, cx);
                },
            ));
        let action_path = self
            .panels
            .selected
            .clone()
            .or_else(|| self.active_editable_path())
            .or_else(|| self.library_parent());
        if let Some(path) = action_path {
            let directory = self.is_entry_dir(&path);
            actions = actions.child(
                Button::new("tree-actions")
                    .ghost()
                    .small()
                    .w(ui_size(chrome::CONTROL))
                    .h(ui_size(chrome::CONTROL))
                    .p_0()
                    .tooltip("Library actions")
                    .accessibility_label("Library actions")
                    .child(self.explorer_icon("more", cx.theme().foreground, chrome::ICON))
                    .dropdown_menu(self.entry_menu(path, directory, cx)),
            );
        }
        let tree = uniform_list(
            "skin-tree",
            self.panels.visible.len(),
            cx.processor(|this, range: std::ops::Range<usize>, w, cx| {
                range
                    .filter_map(|i| {
                        this.panels
                            .visible
                            .get(i)
                            .and_then(|n| this.panels.entries.get(*n))
                            .map(|e| this.tree_row(e, w, cx))
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.panels.scroll)
        .size_full();
        let mut content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .px(ui_size(6.))
            .overflow_hidden()
            .track_focus(&self.panels.focus)
            .on_drag_move(cx.listener(Self::track_tree_drag::<DraggedPath>))
            .on_drag_move(cx.listener(Self::track_tree_drag::<ExternalPaths>))
            .on_key_down(cx.listener(Self::tree_keys));
        #[cfg(any(target_os = "linux", windows))]
        {
            content = content.on_drag_move(cx.listener(Self::promote_drag));
        }
        let message = if !self.panels.error.is_empty() {
            Some(self.panels.error.clone())
        } else if self.panels.loading && self.panels.entries.is_empty() {
            Some("Loading skins…".into())
        } else if self.panels.visible.is_empty() {
            Some(
                if query.is_empty() {
                    "No skin libraries"
                } else {
                    "No matching skins"
                }
                .into(),
            )
        } else {
            None
        };
        if let Some(msg) = message {
            content = content.child(
                div()
                    .p_2()
                    .text_color(cx.theme().muted_foreground)
                    .child(msg),
            );
        }
        if let Some(dest) = self.library_parent() {
            let files_dest = dest.clone();
            content = content
                .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                    this.import_dropped(paths.paths(), &files_dest, cx)
                }))
                .on_drop(cx.listener(move |this, source: &DraggedPath, w, cx| {
                    this.drag_library_entry(&source.path, &dest, w, cx)
                }));
        }
        content = content.child(tree);
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h(ui_size(150.))
            .child(title)
            .child(
                div()
                    .px(ui_size(12.))
                    .pt(ui_size(2.))
                    .pb(ui_size(6.))
                    .child(
                        chrome::search_field(Input::new(&self.panels.search), cx)
                            .aria_label("Filter skins"),
                    ),
            )
            .child(actions)
            .child(content)
            .into_any_element()
    }

    fn tree_row(&self, entry: &Entry, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = &entry.path;
        let expanded =
            self.panels.expanded.contains(p) || !self.panels.search.read(cx).value().is_empty();
        let selected = self.panels.selected.as_ref() == Some(p)
            || self.panels.selected.is_none() && self.app.skin().is_some_and(|s| s.path == *p);
        let fg = cx.theme().foreground;
        let hover = chrome::hover_fill(cx.theme());
        let current = chrome::pressed_fill(cx.theme());
        let active = cx.theme().accent;
        let activate = p.clone();
        let menu = p.clone();
        let is_dir = entry.is_dir;
        let label = entry.name.clone();
        let item = DraggedPath {
            project: entry.is_project,
            path: p.clone(),
            is_dir,
            modified: self.panels.modified.get(p).copied(),
            icons: self.app.settings.icons,
            head_size: f32::from(self.app.settings.explorer_row_height.saturating_sub(4)).min(256.),
        };
        let mut row = div()
            .id(format!("skin:{}", p.display()))
            .role(Role::TreeItem)
            .aria_label(label.clone())
            .w_full()
            .h(ui_size(self.app.settings.explorer_row_height.into()))
            .flex()
            .items_center()
            .gap_1()
            .pl(ui_size(5. + 12. * entry.depth as f32))
            .pr_2()
            .rounded(ui_size(chrome::RADIUS))
            .cursor_pointer()
            .aria_selected(selected)
            .when(selected, |s| {
                s.bg(current).text_color(fg).font_weight(FontWeight::MEDIUM)
            })
            .when(!selected, |s| s.hover(move |s| s.bg(hover)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, _, cx| {
                    this.panels.selected = Some(menu.clone());
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, w, cx| {
                this.panels.focus.focus(w, cx);
                this.open_entry(activate.clone(), is_dir, event.click_count() >= 2, cx);
            }));
        if is_dir {
            row = row.child(self.explorer_icon(
                if expanded {
                    "chevron-down"
                } else {
                    "chevron-right"
                },
                fg,
                12.,
            ));
        } else {
            row = row.child(div().w(ui_size(12.)).flex_shrink_0());
        }
        row = row.child(item.icon(expanded, window, cx));
        let target = if is_dir || entry.is_project {
            p.clone()
        } else {
            p.parent().unwrap_or(p).to_owned()
        };
        let file_target = target.clone();
        row = row
            .drag_over::<DraggedPath>(move |s, _, _, _| s.bg(active))
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(active))
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                this.import_dropped(paths.paths(), &file_target, cx)
            }))
            .on_drop(cx.listener(move |this, src: &DraggedPath, w, cx| {
                this.drag_library_entry(&src.path, &target, w, cx)
            }));
        if entry.depth > 0 {
            row = row
                .on_drag(item, |item, _, _, cx| cx.new(|_| item.clone()))
                .external_drag_payload(|item: &DraggedPath, _, _| {
                    Some(ExternalDragPayload::Files(FileDragPaths::new([(
                        item.path.clone(),
                        item.is_dir || item.project,
                    )])))
                });
        }
        row.child(div().min_w_0().truncate().child(label))
            .context_menu(self.entry_menu(p.clone(), is_dir, cx))
            .into_any_element()
    }

    fn open_entry(
        &mut self,
        path: PathBuf,
        directory: bool,
        keep_open: bool,
        cx: &mut Context<Self>,
    ) {
        self.panels.selected = Some(path.clone());
        if directory {
            if !self.panels.expanded.remove(&path) {
                self.panels.expanded.insert(path);
            }
            cx.notify();
        } else {
            self.app.editor.end();
            let r = if keep_open {
                self.app.load_path(&path)
            } else {
                self.app.preview_path(&path)
            };
            self.report(r);
            self.changed(cx);
        }
    }

    fn zoom_library(&mut self, increase: bool, cx: &mut Context<Self>) {
        let height = self.app.settings.explorer_row_height;
        self.app.settings.explorer_row_height = if increase {
            height.saturating_add(1)
        } else {
            height.saturating_sub(1)
        }
        .clamp(12, 32766);
        self.persist_ui(cx);
    }

    pub(crate) fn explorer_command(
        &mut self,
        command: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if command == "zoom-in" || command == "zoom-out" {
            self.zoom_library(command == "zoom-in", cx);
            return;
        }
        if command == "new-folder" {
            if let Some(p) = self.library_parent() {
                self.begin_dialog(FileDialog::Folder(p), window, cx);
            }
            return;
        }
        let Some(path) = self
            .panels
            .selected
            .clone()
            .or_else(|| self.active_editable_path())
        else {
            return;
        };
        if self.app.library.contains(&path) {
            return;
        }
        match command {
            "rename" => self.begin_dialog(FileDialog::Rename(path), window, cx),
            "delete" => self.begin_dialog(FileDialog::Delete(path), window, cx),
            "duplicate" if !self.is_entry_dir(&path) => {
                let r = self.app.duplicate(&path);
                self.report(r);
                self.changed(cx);
            }
            _ => {}
        }
    }

    fn tree_keys(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.panels.focus.is_focused(window) {
            return;
        }
        let items = &self.panels.visible;
        let current = items
            .iter()
            .position(|&i| self.panels.selected.as_ref() == Some(&self.panels.entries[i].path))
            .unwrap_or(0);
        if items.is_empty() {
            return;
        }
        let e = self.panels.entries[items[current]].clone();
        let next = match event.keystroke.key.as_str() {
            "up" => Some(current.saturating_sub(1)),
            "down" => Some((current + 1).min(items.len() - 1)),
            "home" => Some(0),
            "end" => Some(items.len() - 1),
            "left" => {
                if self.panels.expanded.remove(&e.path) {
                    None
                } else {
                    e.path
                        .parent()
                        .and_then(|p| items.iter().position(|&i| self.panels.entries[i].path == p))
                }
            }
            "right" if e.is_dir && self.panels.expanded.contains(&e.path) => items
                .get(current + 1)
                .filter(|&&i| self.panels.entries[i].path.parent() == Some(&e.path))
                .map(|_| current + 1),
            "right" => {
                if e.is_dir {
                    self.panels.expanded.insert(e.path);
                }
                None
            }
            "enter" => {
                self.open_entry(e.path, e.is_dir, true, cx);
                None
            }
            "f2" if e.depth > 0 => {
                self.begin_dialog(FileDialog::Rename(e.path), window, cx);
                None
            }
            _ => return,
        };
        if let Some(next) = next {
            let entry = &self.panels.entries[self.panels.visible[next]];
            let path = entry.path.clone();
            self.panels.selected = Some(path.clone());
            if !entry.is_dir {
                self.app.editor.end();
                let result = self.app.preview_path(&path);
                self.report(result);
                self.changed(cx);
            }
            self.panels
                .scroll
                .scroll_to_item(next, ScrollStrategy::Nearest);
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(crate) fn move_entry_auto_suffix(
        &mut self,
        source: &Path,
        parent: &Path,
    ) -> anyhow::Result<PathBuf> {
        let mut dest = parent.join(source.file_name().unwrap_or_default());
        if !source.is_dir() && dest.exists() {
            let base_stem = source.file_stem().unwrap_or_default().to_string_lossy();
            let suffix = self.app.tr("Moved");
            let mut stem = format!("{base_stem} - {suffix}");
            dest = parent.join(format!("{stem}.png"));
            let mut n = 2u32;
            while dest.exists() {
                stem = format!("{base_stem} - {suffix} ({n})");
                dest = parent.join(format!("{stem}.png"));
                n += 1;
            }
            self.app.move_named(source, parent, &stem).map(|_| dest)
        } else {
            self.app.move_to(source, parent).map(|_| dest)
        }
    }

    pub(crate) fn drag_library_entries(
        &mut self,
        sources: &[PathBuf],
        parent: &Path,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<(PathBuf, PathBuf)> {
        if mcskin_library::is_project(parent) {
            self.drop_project_images(parent, sources, false, cx);
            return Vec::new();
        }
        let copy = w.modifiers().control || (cfg!(target_os = "macos") && w.modifiers().alt);
        let mut moved = Vec::new();
        for source in sources {
            if source == parent || parent.starts_with(source) {
                continue;
            }
            if !copy && source.parent() == Some(parent) {
                continue;
            }
            let result = if copy {
                self.app.copy_to(source, parent)
            } else {
                self.move_entry_auto_suffix(source, parent)
            };
            match result {
                Ok(path) => {
                    self.panels.selected = Some(path.clone());
                    self.panels.expanded.insert(parent.to_owned());
                    moved.push((source.clone(), path));
                }
                Err(e) => self.report(Err(e)),
            }
        }
        if !moved.is_empty() {
            let verb = if copy { "Copied" } else { "Moved" };
            let target_name = parent
                .file_name()
                .unwrap_or(parent.as_os_str())
                .to_string_lossy();
            self.app.status = if moved.len() == 1 {
                let name = moved[0]
                    .1
                    .file_stem()
                    .or_else(|| moved[0].1.file_name())
                    .unwrap_or_default()
                    .to_string_lossy();
                format!("{verb} {name} to {target_name}")
            } else {
                format!("{verb} {} items to {target_name}", moved.len())
            };
            self.changed(cx);
        }
        moved
    }

    fn drag_library_entry(
        &mut self,
        source: &Path,
        parent: &Path,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = self.drag_library_entries(&[source.to_owned()], parent, w, cx);
    }

    pub(crate) fn import_dropped(
        &mut self,
        paths: &[PathBuf],
        parent: &Path,
        cx: &mut Context<Self>,
    ) {
        if mcskin_library::is_project(parent) {
            self.drop_project_images(parent, paths, false, cx);
            return;
        }
        let mut imported = 0;
        let mut errors = vec![];
        for file in paths {
            if !file.is_file()
                || !file
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("png"))
            {
                errors.push(format!("{} is not a PNG file", file.display()));
                continue;
            }
            match self.app.import_into(file, parent) {
                Ok(()) => imported += 1,
                Err(e) => errors.push(format!("{}: {e:#}", file.display())),
            }
        }
        if imported > 0 {
            self.panels.expanded.insert(parent.to_owned());
        }
        self.app.status = if errors.is_empty() {
            format!("Imported {imported} skin(s) into {}", parent.display())
        } else {
            format!("Imported {imported}. {}", errors.join(" • "))
        };
        self.changed(cx);
    }

    pub(crate) fn pick_library_paths(
        &mut self,
        destination: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let library = destination.is_none();
        self.prompt_paths(
            PathPromptOptions {
                files: !library,
                directories: library,
                multiple: !library,
                prompt: Some(
                    if library {
                        "Add a skin library"
                    } else {
                        "Import PNG skins"
                    }
                    .into(),
                ),
            },
            cx,
            move |this, picked| {
                for path in picked {
                    if let Some(dir) = &destination {
                        this.app.import_into(&path, dir)?;
                    } else {
                        this.app.add_root(&path)?;
                        this.panels.expanded.insert(path);
                    }
                }
                Ok(())
            },
        );
    }
}

// Reverse only sibling names. Each folder remains before its contents and before files.
fn reverse_siblings(entries: Vec<Entry>, root: &Path) -> Vec<Entry> {
    let mut by_parent: HashMap<PathBuf, Vec<Entry>> = HashMap::new();
    for e in entries {
        if let Some(p) = e.path.parent() {
            by_parent.entry(p.to_owned()).or_default().push(e);
        }
    }
    for children in by_parent.values_mut() {
        let files = children.partition_point(|e| e.is_dir);
        children[..files].reverse();
        children[files..].reverse();
    }
    let mut stack = by_parent.remove(root).unwrap_or_default();
    stack.reverse();
    let mut result = Vec::new();
    while let Some(e) = stack.pop() {
        if let Some(children) = by_parent.remove(&e.path) {
            stack.extend(children.into_iter().rev());
        }
        result.push(e);
    }
    result
}

fn visible_entries(entries: &[Entry], expanded: &HashSet<PathBuf>, query: &str) -> Vec<usize> {
    if !query.is_empty() {
        let mut keep: HashSet<&Path> = HashSet::new();
        for e in entries {
            if e.name.to_lowercase().contains(query) {
                keep.extend(e.path.ancestors());
            }
        }
        return entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| keep.contains(e.path.as_path()).then_some(i))
            .collect();
    }
    let mut result = vec![];
    let mut hidden_depth = None;
    for (i, e) in entries.iter().enumerate() {
        if hidden_depth.is_some_and(|depth| e.depth > depth) {
            continue;
        }
        hidden_depth = None;
        result.push(i);
        if e.is_dir && !expanded.contains(&e.path) {
            hidden_depth = Some(e.depth);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{Entry, HashSet, Path, PathBuf, reverse_siblings, visible_entries};
    fn e(path: &str, depth: usize, dir: bool) -> Entry {
        let path = PathBuf::from(path);
        Entry {
            is_project: false,
            name: path.file_name().unwrap().to_string_lossy().into_owned(),
            path,
            depth,
            is_dir: dir,
            modified: None,
        }
    }
    #[test]
    fn filtering_includes_deep_matches_and_their_parents_with_folders_collapsed() {
        let entries = vec![
            e("Skins", 0, true),
            e("Skins/Heroes", 1, true),
            e("Skins/Heroes/Alex", 2, false),
            e("Skins/Steve", 1, false),
        ];
        let expanded = HashSet::from([PathBuf::from("Skins")]);
        assert_eq!(visible_entries(&entries, &expanded, ""), vec![0, 1, 3]);
        assert_eq!(visible_entries(&entries, &expanded, "alex"), vec![0, 1, 2]);
        assert!(visible_entries(&entries, &expanded, "missing").is_empty());
    }
    #[test]
    fn descending_order_keeps_folders_with_their_children_and_above_files() {
        let entries = vec![
            e("Skins/Alpha", 0, true),
            e("Skins/Alpha/Alex", 1, false),
            e("Skins/Beta", 0, true),
            e("Skins/A", 0, false),
            e("Skins/B", 0, false),
        ];
        assert_eq!(
            reverse_siblings(entries, Path::new("Skins"))
                .iter()
                .map(|e| e.name.as_str())
                .collect::<Vec<_>>(),
            ["Beta", "Alpha", "Alex", "B", "A"]
        );
    }
}
