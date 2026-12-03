mod dialogs;
mod drag_navigation;
mod menu;
#[cfg(any(target_os = "linux", windows))]
mod native_drag;
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu};
mod settings;
mod thumbnails;
use thumbnails::Thumbnail;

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
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Appearance,
    Canvas,
    Layers,
    Lighting,
    #[cfg(not(target_family = "wasm"))]
    Library,
}

#[derive(Clone)]
enum FileDialog {
    #[cfg(target_family = "wasm")]
    Open,
    Rename(PathBuf),
    Folder(PathBuf),
    Delete(PathBuf),
    Move {
        source: PathBuf,
        parent: PathBuf,
    },
}

pub(crate) struct PanelState {
    pub show_settings: bool,
    pub show_capes: bool,
    pub show_download: bool,
    page: Page,
    color_inputs:
        HashMap<&'static str, Entity<gpui_kit::component::color_picker::ColorPickerState>>,
    scale_inputs: HashMap<&'static str, Entity<InputState>>,
    search: Entity<InputState>,
    cape_search: Entity<InputState>,
    name: Entity<InputState>,
    username: Entity<InputState>,
    entries: Vec<Entry>,
    #[cfg(not(target_family = "wasm"))]
    modified: HashMap<PathBuf, std::time::SystemTime>,
    #[cfg(target_family = "wasm")]
    thumbnails: HashMap<PathBuf, Thumbnail>,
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
    loading: bool,
    error: String,
    sort_reverse: bool,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
    dialog: Option<FileDialog>,
    dialog_error: String,
    downloading: bool,
    selected_cape: Option<usize>,
    move_return: Option<PathBuf>,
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
                    this.submit_file_dialog(w, cx);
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
            page: Page::Appearance,
            color_inputs: HashMap::new(),
            scale_inputs: HashMap::new(),
            search,
            cape_search,
            name,
            username,
            entries: Vec::new(),
            #[cfg(not(target_family = "wasm"))]
            modified: HashMap::new(),
            #[cfg(target_family = "wasm")]
            thumbnails: HashMap::new(),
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
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn explorer_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    pub(crate) fn modal_open(&self) -> bool {
        self.show_settings || self.show_capes || self.show_download || self.dialog.is_some()
    }
}

#[derive(Clone)]
struct DraggedPath(PathBuf);

impl Render for DraggedPath {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .bg(cx.theme().background)
            .border_1()
            .border_color(cx.theme().border)
            .rounded_md()
            .px_2()
            .py_1()
            .child(
                self.0
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            )
    }
}

impl EditorWindow {
    #[cfg(not(target_family = "wasm"))]
    fn scan_if_needed(&mut self, cx: &mut Context<Self>) {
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
                entries.push(root_entry(root));
                match mcskin_library::scan(root) {
                    Ok(children) => {
                        append_children(&mut entries, root, children, reverse);
                    }
                    Err(e) => errors.push(format!("{} — {e}", root.display())),
                }
            }
            let modified: HashMap<_, _> = entries
                .iter()
                .filter(|e| !e.is_dir)
                .filter_map(|e| {
                    let stamp = e.path.metadata().ok()?.modified().ok()?;
                    Some((e.path.clone(), stamp))
                })
                .collect();
            (roots, entries, modified, errors.join("\n"))
        });
        cx.spawn(async move |this, cx| {
            let (roots, entries, modified, error) = scan.await;
            let _ = this.update(cx, |this, cx| {
                if this.panels.version != Some(version) || this.panels.sort_reverse != reverse {
                    return;
                }
                for (path, stamp) in &this.panels.modified {
                    if modified.get(path) != Some(stamp) {
                        cx.remove_asset::<Thumbnail>(&Thumbnail::Skin(path.clone(), Some(*stamp)));
                    }
                }
                this.panels.modified = modified;
                this.apply_scan(roots, entries);
                this.panels.loading = false;
                this.panels.error = error;
                cx.notify();
            });
        })
        .detach();
    }

    #[cfg(target_family = "wasm")]
    fn scan_if_needed(&mut self, cx: &mut Context<Self>) {
        let version = self.app.library_version;
        if self.panels.version == Some(version) {
            return;
        }
        self.panels.version = Some(version);
        for (_, old) in self.panels.thumbnails.drain() {
            cx.remove_asset::<Thumbnail>(&old);
        }
        let roots = self.app.library.clone();
        let mut entries = Vec::new();
        for root in &roots {
            entries.push(root_entry(root));
            append_children(
                &mut entries,
                root,
                self.app.entries(root),
                self.panels.sort_reverse,
            );
        }
        for entry in entries.iter().filter(|entry| !entry.is_dir) {
            if let Some(bytes) = self.app.png_bytes(&entry.path) {
                let source = Thumbnail::BrowserSkin(entry.path.clone(), version, bytes.into());
                self.panels.thumbnails.insert(entry.path.clone(), source);
            }
        }
        self.apply_scan(roots, entries);
    }

    fn apply_scan(&mut self, roots: Vec<PathBuf>, entries: Vec<Entry>) {
        let roots: HashSet<_> = roots.into_iter().collect();
        self.panels
            .expanded
            .extend(roots.difference(&self.panels.known_roots).cloned());
        self.panels.known_roots = roots;
        self.panels.entries = entries;
        self.panels.filtered_query = None;
    }

    fn library_is_dir(&self, path: &Path) -> bool {
        #[cfg(target_family = "wasm")]
        {
            self.app.is_dir(path)
        }
        #[cfg(not(target_family = "wasm"))]
        {
            path.is_dir()
        }
    }

    fn library_exists(&self, path: &Path) -> bool {
        #[cfg(target_family = "wasm")]
        {
            self.app.exists(path)
        }
        #[cfg(not(target_family = "wasm"))]
        {
            path.exists()
        }
    }

    fn explorer_icon(&self, key: &'static str, color: Hsla, size: f32) -> AnyElement {
        icon(key, self.app.settings.icons, color, size)
    }

    fn library_parent(&self) -> Option<PathBuf> {
        self.panels
            .selected
            .as_ref()
            .and_then(|p| {
                if self.library_is_dir(p) {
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
        self.icon_button(id, key, title, None, false, cx)
            .size(ui_size(chrome::CONTROL))
            .on_click(cx.listener(move |this, _, w, cx| handle(this, w, cx)))
    }

    pub(crate) fn explorer(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.scan_if_needed(cx);
        let active = self
            .app
            .skin()
            .filter(|f| !f.read_only)
            .map(|f| f.path.clone());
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
            .or_else(|| {
                self.app
                    .skin()
                    .filter(|s| !s.read_only)
                    .map(|s| s.path.clone())
            })
            .or_else(|| self.library_parent());
        if let Some(path) = action_path {
            let directory = self.library_is_dir(&path);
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
            .on_key_down(cx.listener(Self::tree_keys));
        #[cfg(not(target_family = "wasm"))]
        {
            content = content.on_drag_move(cx.listener(Self::track_tree_drag::<ExternalPaths>));
        }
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
            #[cfg(not(target_family = "wasm"))]
            {
                let files_dest = dest.clone();
                content =
                    content.on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                        this.import_dropped(paths.paths(), &files_dest, cx)
                    }));
            }
            content = content.on_drop(cx.listener(move |this, source: &DraggedPath, w, cx| {
                this.drag_library_entry(&source.0, &dest, w, cx)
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
                        chrome::field(Input::new(&self.panels.search))
                            .cleanable(true)
                            .aria_label("Filter skins")
                            .prefix(self.explorer_icon("search", cx.theme().muted_foreground, 14.)),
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
            .on_click(cx.listener(move |this, _, w, cx| {
                this.panels.focus.focus(w, cx);
                this.open_entry(activate.clone(), is_dir, cx);
            }));
        if is_dir {
            row = row
                .child(self.explorer_icon(
                    if expanded {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    },
                    fg,
                    12.,
                ))
                .child(self.explorer_icon(
                    if expanded { "folder-open" } else { "folder" },
                    fg,
                    16.,
                ));
        } else {
            #[cfg(not(target_family = "wasm"))]
            let thumb = window
                .use_asset::<Thumbnail>(
                    &Thumbnail::Skin(p.clone(), self.panels.modified.get(p).copied()),
                    cx,
                )
                .flatten();
            #[cfg(target_family = "wasm")]
            let thumb = self
                .panels
                .thumbnails
                .get(p)
                .and_then(|source| window.use_asset::<Thumbnail>(source, cx).flatten());
            let size = f32::from(self.app.settings.explorer_row_height.saturating_sub(4)).min(256.);
            let image = if let Some(thumb) = thumb {
                img(thumb).size(ui_size(size)).into_any_element()
            } else {
                self.explorer_icon("image", cx.theme().muted_foreground, size)
            };
            row = row.child(div().w(ui_size(12.))).child(image);
        }
        let target = if is_dir {
            p.clone()
        } else {
            p.parent().unwrap_or(p).to_owned()
        };
        #[cfg(not(target_family = "wasm"))]
        let file_target = target.clone();
        row = row
            .drag_over::<DraggedPath>(move |s, _, _, _| s.bg(active))
            .on_drop(cx.listener(move |this, src: &DraggedPath, w, cx| {
                this.drag_library_entry(&src.0, &target, w, cx)
            }));
        #[cfg(not(target_family = "wasm"))]
        {
            row = row
                .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(active))
                .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                    this.import_dropped(paths.paths(), &file_target, cx)
                }));
        }
        if entry.depth > 0 {
            row = row.on_drag(DraggedPath(p.clone()), |item, _, _, cx| {
                cx.new(|_| item.clone())
            });
            #[cfg(not(target_family = "wasm"))]
            {
                row = row.external_drag_payload(move |item: &DraggedPath, _, _| {
                    Some(ExternalDragPayload::Files(FileDragPaths::new([(
                        item.0.clone(),
                        is_dir,
                    )])))
                });
            }
        }
        row.child(div().min_w_0().truncate().child(label))
            .context_menu(self.entry_menu(p.clone(), is_dir, cx))
            .into_any_element()
    }

    fn open_entry(&mut self, path: PathBuf, directory: bool, cx: &mut Context<Self>) {
        self.panels.selected = Some(path.clone());
        if directory {
            if !self.panels.expanded.remove(&path) {
                self.panels.expanded.insert(path);
            }
        } else {
            self.app.editor.end();
            let r = self.app.load_path(&path);
            self.report(r);
        }
        self.changed(cx);
    }

    fn zoom_library(&mut self, increase: bool, cx: &mut Context<Self>) {
        let height = self.app.settings.explorer_row_height;
        self.app.settings.explorer_row_height = if increase {
            height.saturating_add(1)
        } else {
            height.saturating_sub(1)
        }
        .clamp(12, 32766);
        let r = self.app.persist_settings();
        self.report(r);
        cx.notify();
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
        let Some(path) = self.panels.selected.clone().or_else(|| {
            self.app
                .skin()
                .filter(|s| !s.read_only)
                .map(|s| s.path.clone())
        }) else {
            return;
        };
        if self.app.library.contains(&path) {
            return;
        }
        match command {
            "rename" => self.begin_dialog(FileDialog::Rename(path), window, cx),
            "delete" => self.begin_dialog(FileDialog::Delete(path), window, cx),
            "duplicate" if !self.library_is_dir(&path) => {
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
                self.open_entry(e.path, e.is_dir, cx);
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
                let result = self.app.load_path(&path);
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

    fn drag_library_entry(
        &mut self,
        source: &Path,
        parent: &Path,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let copy = w.modifiers().control || (cfg!(target_os = "macos") && w.modifiers().alt);
        if source == parent || parent.starts_with(source) {
            return;
        }
        if !copy && source.parent() == Some(parent) {
            return;
        }
        let result = if copy {
            self.app.copy_to(source, parent)
        } else {
            let mut dest = parent.join(source.file_name().unwrap_or_default());
            if !self.library_is_dir(source) && self.library_exists(&dest) {
                let mut stem = source
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                let suffix = self.app.tr("Moved");
                while self.library_exists(&dest) {
                    stem.push_str(" - ");
                    stem.push_str(&suffix);
                    dest = parent.join(format!("{stem}.png"));
                }
                self.app.move_named(source, parent, &stem).map(|_| dest)
            } else {
                self.app.move_to(source, parent).map(|_| dest)
            }
        };
        match result {
            Ok(path) => {
                self.panels.selected = Some(path);
                self.panels.expanded.insert(parent.to_owned());
            }
            Err(e) => self.report(Err(e)),
        }
        self.changed(cx);
    }

    #[cfg(not(target_family = "wasm"))]
    fn import_dropped(&mut self, paths: &[PathBuf], parent: &Path, cx: &mut Context<Self>) {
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

    #[cfg(target_family = "wasm")]
    pub(crate) fn pick_library_paths(
        &mut self,
        destination: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let Some(parent) = destination else { return };
        let picker = crate::browser::pick_files(".png,image/png", true);
        cx.spawn(async move |this, cx| {
            let files = picker.await;
            let _ = this.update(cx, |this, cx| {
                let result = files.and_then(|files| {
                    for (name, png) in files {
                        this.app.import_png(&parent, &name, &png)?;
                    }
                    this.panels.expanded.insert(parent);
                    Ok(())
                });
                this.report(result);
                this.changed(cx);
            });
        })
        .detach();
    }

    #[cfg(not(target_family = "wasm"))]
    fn pick_library_paths(&mut self, destination: Option<PathBuf>, cx: &mut Context<Self>) {
        let library = destination.is_none();
        let picker = cx.prompt_for_paths(PathPromptOptions {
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
        });
        cx.spawn(async move |this, cx| {
            let result: anyhow::Result<Option<Vec<PathBuf>>> = async { Ok(picker.await??) }.await;
            let _ = this.update(cx, |this, cx| {
                let r = result.and_then(|picked| {
                    for path in picked.into_iter().flatten() {
                        if let Some(dir) = &destination {
                            this.app.import_into(&path, dir)?;
                        } else {
                            this.app.add_root(&path)?;
                            this.panels.expanded.insert(path);
                        }
                    }
                    Ok(())
                });
                this.report(r);
                this.changed(cx);
            });
        })
        .detach();
    }
}

fn root_entry(path: &Path) -> Entry {
    Entry {
        path: path.to_owned(),
        name: path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned(),
        is_dir: true,
        depth: 0,
    }
}

fn append_children(entries: &mut Vec<Entry>, root: &Path, children: Vec<Entry>, reverse: bool) {
    let children = if reverse {
        reverse_siblings(children, root)
    } else {
        children
    };
    entries.extend(children.into_iter().map(|mut child| {
        child.depth += 1;
        child
    }));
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
            name: path.file_name().unwrap().to_string_lossy().into_owned(),
            path,
            depth,
            is_dir: dir,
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
