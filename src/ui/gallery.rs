mod menus;
use super::*;
use crate::panels::{FileDialog, Thumbnail};
use gpui_kit::component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
    menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem},
    switch::Switch,
};
use image::{Frame, RgbaImage};
use mcskin_editor::project::Project;
use mcskin_library::Entry;
use mcskin_renderer::Camera;
use mcskin_storage::{GalleryCardSize, IconSet};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Instant, SystemTime},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum GallerySort {
    #[default]
    NameAsc,
    NameDesc,
}

impl GallerySort {
    fn label(self) -> &'static str {
        match self {
            Self::NameAsc => "Name A–Z",
            Self::NameDesc => "Name Z–A",
        }
    }

    fn next(self) -> Self {
        match self {
            Self::NameAsc => Self::NameDesc,
            Self::NameDesc => Self::NameAsc,
        }
    }
}

pub(super) struct LoadedPreview {
    pub(super) path: PathBuf,
    pub(super) modified: Option<SystemTime>,
    pub(super) image: Arc<RgbaImage>,
    pub(super) model_id: String,
    project: Option<Project>,
    preset: Option<usize>,
    open_revision: Option<(mcskin_editor::DocId, u64)>,
}

impl LoadedPreview {
    fn preset_name(&self) -> Option<&str> {
        Some(&self.project.as_ref()?.presets.get(self.preset?)?.name)
    }

    fn show_preset(&mut self, name: Option<&str>) {
        let Some(project) = &self.project else { return };
        let preset = name.and_then(|name| project.presets.iter().position(|p| p.name == name));
        if self.preset == preset {
            return;
        }
        self.image = Arc::new(match preset {
            Some(i) => project.composite_preset(&project.presets[i]),
            None => project.composite(None),
        });
        self.preset = preset;
    }
}

#[derive(Clone, Copy)]
enum GalleryAction {
    Skin,
    Project,
    Folder,
    Import,
    Download,
}

impl GalleryAction {
    const ALL: [Self; 5] = [
        Self::Skin,
        Self::Project,
        Self::Folder,
        Self::Import,
        Self::Download,
    ];

    fn item(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Skin => ("gallery-new-skin", "new", "New skin"),
            Self::Project => ("gallery-new-project", "project", "New project"),
            Self::Folder => ("gallery-new-folder", "folder-plus", "New folder"),
            Self::Import => ("gallery-import", "import", "Import skins"),
            Self::Download => ("gallery-download", "download", "Download player skin"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PreviewMode {
    Body,
    Head,
    SkinMap,
}

#[derive(Clone, Copy)]
pub(super) struct PreviewDrag {
    last: Point<Pixels>,
    pan: bool,
}

pub(crate) struct GalleryState {
    pub(crate) current_folder: Option<PathBuf>,
    pub(crate) selected_skin: Option<PathBuf>,
    pub(crate) checked: BTreeSet<PathBuf>,
    tree_open: bool,
    tree_expanded: HashSet<PathBuf>,
    tree_hover_expand: Option<(PathBuf, std::time::Instant)>,
    search: Entity<InputState>,
    sort: GallerySort,
    model_filter: Option<String>,
    pub(super) camera: Camera,
    pub(super) map_view: sheet::SheetView,
    pub(super) map_grid: bool,
    pub(super) preview_mode: PreviewMode,
    pub(super) animation_start: Option<Instant>,
    pub(super) lighting: bool,
    preview_width: Option<Rems>,
    pub(super) outer_layers: bool,
    pub(super) loaded: Option<LoadedPreview>,
    loading_key: Option<Arc<(PathBuf, Option<SystemTime>)>>,
    pub(super) load_error: Option<String>,
    pub(super) preview_image: Option<Arc<RenderImage>>,
    pub(super) preview_size: [u32; 2],
    pub(super) preview_bounds: Bounds<Pixels>,
    pub(super) preview_generation: u64,
    pub(super) rendered_generation: u64,
    pub(super) preview_drag: Option<PreviewDrag>,
    _subscription: Subscription,
}

impl GalleryState {
    pub(super) fn new(map_grid: bool, window: &mut Window, cx: &mut Context<EditorWindow>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Filter skins…"));
        let subscription = cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            current_folder: None,
            selected_skin: None,
            checked: BTreeSet::new(),
            tree_open: false,
            tree_expanded: HashSet::new(),
            tree_hover_expand: None,
            search,
            sort: GallerySort::NameAsc,
            model_filter: None,
            camera: default_gallery_camera(false),
            map_view: sheet::SheetView::default(),
            map_grid,
            preview_mode: PreviewMode::Body,
            animation_start: None,
            lighting: true,
            preview_width: None,
            outer_layers: true,
            loaded: None,
            loading_key: None,
            load_error: None,
            preview_image: None,
            preview_size: [0, 0],
            preview_bounds: Bounds::default(),
            preview_generation: 1,
            rendered_generation: 0,
            preview_drag: None,
            _subscription: subscription,
        }
    }

    pub(crate) fn invalidate_preview(&mut self) {
        self.preview_generation = self.preview_generation.wrapping_add(1);
    }

    pub(super) fn show_created(
        &mut self,
        path: &Path,
        w: &mut Window,
        cx: &mut Context<EditorWindow>,
    ) {
        self.current_folder = path.parent().map(Path::to_owned);
        self.model_filter = None;
        self.checked.clear();
        self.search
            .update(cx, |input, cx| input.set_value("", w, cx));
        self.select_skin(Some(path.to_owned()));
    }

    fn install_preview(&mut self, mut preview: LoadedPreview) {
        // Keep the displayed outfit across a save or model change, even
        // when a preset was inserted or deleted before it.
        if let Some(old) = &self.loaded
            && old.path == preview.path
            && let Some(name) = old.preset_name()
        {
            preview.show_preset(Some(name));
        }
        self.loaded = Some(preview);
        self.load_error = None;
        self.loading_key = None;
        self.invalidate_preview();
    }

    pub(crate) fn select_skin(&mut self, path: Option<PathBuf>) {
        if self.selected_skin != path {
            self.selected_skin = path;
            self.loaded = None;
            self.loading_key = None;
            self.load_error = None;
            self.map_view = sheet::SheetView::default();
            self.preview_drag = None;
            self.invalidate_preview();
        }
    }

    pub(crate) fn remap_moved(&mut self, from: &Path, to: &Path) {
        if let Some(current) = &self.current_folder
            && let Ok(rel) = current.strip_prefix(from)
        {
            self.current_folder = Some(if rel.as_os_str().is_empty() {
                to.to_owned()
            } else {
                to.join(rel)
            });
        }
        if let Some(selected) = &self.selected_skin
            && let Ok(rel) = selected.strip_prefix(from)
        {
            let next = if rel.as_os_str().is_empty() {
                to.to_owned()
            } else {
                to.join(rel)
            };
            self.select_skin(Some(next));
        }
    }

    pub(super) fn reset_camera(&mut self) {
        if self.preview_mode == PreviewMode::SkinMap {
            self.map_view = sheet::SheetView::default();
        } else {
            self.camera = default_gallery_camera(self.preview_mode == PreviewMode::Head);
        }
        self.invalidate_preview();
    }

    fn set_preview_mode(&mut self, mode: PreviewMode) {
        if self.preview_mode != mode {
            self.preview_mode = mode;
            self.preview_drag = None;
            self.animation_start = None;
            self.reset_camera();
        }
    }

    pub(super) fn begin_preview_drag(&mut self, pos: Point<Pixels>, pan: bool) {
        self.preview_drag = Some(PreviewDrag { last: pos, pan });
    }

    pub(super) fn map_delta(&self, delta: Point<Pixels>) -> [f32; 2] {
        let bounds = self.preview_bounds.size;
        [
            f32::from(delta.x) * self.preview_size[0] as f32 / f32::from(bounds.width).max(1.),
            f32::from(delta.y) * self.preview_size[1] as f32 / f32::from(bounds.height).max(1.),
        ]
    }

    pub(super) fn drag_preview(&mut self, pos: Point<Pixels>) -> bool {
        let Some(drag) = &mut self.preview_drag else {
            return false;
        };
        let delta = pos - drag.last;
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        drag.last = pos;
        if dx == 0. && dy == 0. {
            return false;
        }
        if self.preview_mode == PreviewMode::SkinMap {
            self.map_view.pan_by(self.map_delta(delta));
        } else if drag.pan {
            self.camera.pan(dx, dy);
        } else {
            let width = f32::from(self.preview_bounds.size.width).max(1.);
            self.camera.orbit_drag(width, dx, dy);
        }
        self.invalidate_preview();
        true
    }

    pub(super) fn replace_preview_bgra(
        &mut self,
        bgra: RgbaImage,
        generation: u64,
        w: &mut Window,
    ) {
        let image = Arc::new(RenderImage::new(vec![Frame::new(bgra)]));
        self.rendered_generation = generation;
        if let Some(old) = self.preview_image.replace(image) {
            let _ = w.drop_image(old);
        }
    }

    pub(super) fn clear_preview_image(&mut self, w: &mut Window) {
        if let Some(old) = self.preview_image.take() {
            let _ = w.drop_image(old);
        }
    }

    /// Keep current folder, selected skin, checked set and tree expansion valid after library edits.
    pub(crate) fn reconcile(&mut self, entries: &[Entry], roots: &[PathBuf]) {
        let existing_dirs: HashSet<&Path> = entries
            .iter()
            .filter(|e| e.is_dir)
            .map(|e| e.path.as_path())
            .collect();
        let existing_files: HashSet<&Path> = entries
            .iter()
            .filter(|e| !e.is_dir)
            .map(|e| e.path.as_path())
            .collect();

        self.tree_expanded
            .retain(|p| existing_dirs.contains(p.as_path()));
        for root in roots {
            self.tree_expanded.insert(root.clone());
        }
        self.checked.retain(|p| {
            existing_files.contains(p.as_path()) || existing_dirs.contains(p.as_path())
        });

        if let Some(current) = &self.current_folder
            && !existing_dirs.contains(current.as_path())
        {
            self.current_folder = current
                .ancestors()
                .skip(1)
                .find(|a| existing_dirs.contains(a))
                .map(Path::to_owned)
                .or_else(|| roots.first().cloned());
        }
        if self.current_folder.is_none() {
            self.current_folder = roots.first().cloned();
        }

        if let Some(sel) = &self.selected_skin
            && !existing_files.contains(sel.as_path())
        {
            let fallback = self.current_folder.as_deref().and_then(|folder| {
                entries
                    .iter()
                    .find(|e| !e.is_dir && e.path.parent() == Some(folder))
                    .or_else(|| {
                        entries
                            .iter()
                            .find(|e| !e.is_dir && e.path.starts_with(folder))
                    })
                    .map(|e| e.path.clone())
            });
            self.select_skin(fallback);
        }
    }
}

fn default_gallery_camera(head_only: bool) -> Camera {
    let mut camera = Camera::default();
    camera.orbit(-32., 14.);
    if head_only {
        camera.zoom(24.);
    } else {
        camera.zoom(4.);
    }
    camera
}

#[derive(Clone)]
struct GalleryDrag {
    paths: Vec<PathBuf>,
    label: String,
    is_dir: bool,
    modified: Option<SystemTime>,
    icons: IconSet,
}

impl Render for GalleryDrag {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let thumb = (!self.is_dir)
            .then(|| {
                let source = Thumbnail::Skin(self.paths[0].clone(), self.modified);
                window.use_asset::<Thumbnail>(&source, cx).flatten()
            })
            .flatten();
        let theme = cx.theme();
        let icon = if self.is_dir {
            crate::assets::icon("folder", self.icons, theme.foreground, 16.)
        } else {
            match thumb {
                Some(thumb) => img(thumb)
                    .size(ui_size(18.))
                    .flex_shrink_0()
                    .rounded(px(2.))
                    .bg(theme.muted)
                    .into_any_element(),
                None => crate::assets::icon("image", self.icons, theme.muted_foreground, 16.),
            }
        };
        let label = if self.paths.len() > 1 {
            format!("{} (+{} more)", self.label, self.paths.len() - 1)
        } else {
            self.label.clone()
        };
        div()
            .flex()
            .items_center()
            .gap(ui_size(6.))
            .max_w(ui_size(300.))
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .text_size(ui_size(chrome::TEXT))
            .border_1()
            .border_color(theme.drag_border)
            .rounded(ui_size(chrome::RADIUS))
            .shadow_md()
            .px_2()
            .py_1()
            .child(icon)
            .child(div().min_w_0().truncate().child(label))
    }
}

struct FolderStats {
    subfolders: usize,
    total_skins: usize,
    preview_skins: Vec<(PathBuf, Option<SystemTime>)>,
}

fn card_width(size: GalleryCardSize) -> f32 {
    match size {
        GalleryCardSize::Small => 96.,
        GalleryCardSize::Medium => 128.,
        GalleryCardSize::Large => 168.,
        GalleryCardSize::ExtraLarge => 224.,
    }
}

fn folder_columns(size: GalleryCardSize) -> u16 {
    (card_width(size) / 40.) as u16
}

fn compute_folder_stats(entries: &[Entry], preview_limit: usize) -> HashMap<PathBuf, FolderStats> {
    let mut stats: HashMap<PathBuf, FolderStats> = entries
        .iter()
        .filter(|e| e.is_dir)
        .map(|e| {
            (
                e.path.clone(),
                FolderStats {
                    subfolders: 0,
                    total_skins: 0,
                    preview_skins: Vec::new(),
                },
            )
        })
        .collect();

    for entry in entries {
        if entry.is_dir {
            if entry.depth > 0
                && let Some(parent) = entry.path.parent()
                && let Some(s) = stats.get_mut(parent)
            {
                s.subfolders += 1;
            }
        } else {
            for ancestor in entry.path.ancestors().skip(1) {
                let Some(s) = stats.get_mut(ancestor) else {
                    break;
                };
                s.total_skins += 1;
                if s.preview_skins.len() < preview_limit {
                    s.preview_skins.push((entry.path.clone(), entry.modified));
                }
            }
        }
    }
    stats
}

fn breadcrumb_trail(current: &Path, roots: &[PathBuf]) -> Vec<(String, PathBuf)> {
    let root = roots
        .iter()
        .filter(|r| current.starts_with(r))
        .max_by_key(|r| r.components().count());
    let Some(root) = root else {
        let label = current
            .file_name()
            .unwrap_or(current.as_os_str())
            .to_string_lossy()
            .into_owned();
        return vec![(label, current.to_owned())];
    };
    let mut trail = vec![(
        root.file_name()
            .unwrap_or(root.as_os_str())
            .to_string_lossy()
            .into_owned(),
        root.clone(),
    )];
    if let Ok(rel) = current.strip_prefix(root) {
        let mut cursor = root.clone();
        for comp in rel.components() {
            cursor.push(comp);
            trail.push((
                comp.as_os_str().to_string_lossy().into_owned(),
                cursor.clone(),
            ));
        }
    }
    trail
}

fn gallery_visible_items<'a>(
    entries: &'a [Entry],
    folder: &Path,
    query: &str,
    sort: GallerySort,
    model_filter: Option<&str>,
    models: &HashMap<&'a Path, String>,
) -> (Vec<&'a Entry>, Vec<&'a Entry>) {
    let mut folders = Vec::new();
    let mut skins = Vec::new();

    for entry in entries {
        let in_scope = if query.is_empty() {
            entry.path.parent() == Some(folder)
        } else {
            entry.path != folder
                && entry.path.starts_with(folder)
                && entry.name.to_lowercase().contains(query)
        };
        if !in_scope {
            continue;
        }
        if entry.is_dir {
            folders.push(entry);
        } else if model_filter
            .is_none_or(|id| models.get(entry.path.as_path()).is_some_and(|m| m == id))
        {
            skins.push(entry);
        }
    }

    match sort {
        GallerySort::NameAsc => {
            folders.sort_by_cached_key(|a| a.name.to_lowercase());
            skins.sort_by_cached_key(|a| a.name.to_lowercase());
        }
        GallerySort::NameDesc => {
            folders.sort_by_cached_key(|a| std::cmp::Reverse(a.name.to_lowercase()));
            skins.sort_by_cached_key(|a| std::cmp::Reverse(a.name.to_lowercase()));
        }
    }

    (folders, skins)
}

fn model_short_label(model_id: &str) -> String {
    model_id.rsplit('/').next().unwrap_or(model_id).to_owned()
}

fn model_filter_choices(ids: BTreeSet<&String>) -> Vec<(String, String)> {
    let mut by_label = std::collections::BTreeMap::<_, Vec<_>>::new();
    for id in ids {
        by_label.entry(model_short_label(id)).or_default().push(id);
    }
    let mut choices = Vec::new();
    for (label, ids) in by_label {
        let duplicate = ids.len() > 1;
        for id in ids {
            let name = match id.rsplit_once('/') {
                Some((parent, _)) if duplicate => format!("{label} · {parent}"),
                _ => label.clone(),
            };
            choices.push((id.clone(), name));
        }
    }
    choices
}

fn model_is_slim(model_id: Option<&str>) -> Option<bool> {
    match model_id? {
        "Players/Alex" | "Players/Alex (Minimal)" => Some(true),
        "Players/Steve" | "Players/Steve (Minimal)" => Some(false),
        _ => None,
    }
}

fn card_model_label(model_id: &str) -> String {
    match model_is_slim(Some(model_id)) {
        Some(true) => "Slim".into(),
        Some(false) => "Classic".into(),
        None => model_short_label(model_id),
    }
}

fn relative_display_path(path: &Path, roots: &[PathBuf]) -> String {
    if let Some(root) = roots
        .iter()
        .filter(|r| path.starts_with(r))
        .max_by_key(|r| r.components().count())
        && let Ok(rel) = path.strip_prefix(root)
    {
        let root_name = root
            .file_name()
            .unwrap_or(root.as_os_str())
            .to_string_lossy();
        let parts: Vec<_> = std::iter::once(root_name.into_owned())
            .chain(
                rel.components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned()),
            )
            .collect();
        return parts.join(" / ");
    }
    path.display().to_string()
}

fn can_drop_onto(sources: &[PathBuf], destination: &Path) -> bool {
    !sources.is_empty()
        && sources
            .iter()
            .any(|src| src != destination && !destination.starts_with(src))
}

impl EditorWindow {
    pub(crate) fn open_gallery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        if self.placement_active() {
            self.set_placement_tool(None, cx);
        }
        self.app.editor.end();
        self.viewport.end_placement_gesture();
        self.scenes_open = false;
        self.layers_open = false;
        self.lighting_open = false;
        self.gallery_open = true;

        for root in &self.app.library {
            self.gallery.tree_expanded.insert(root.clone());
        }
        if self.gallery.current_folder.is_none() {
            let active_parent = self
                .app
                .skin()
                .filter(|f| !f.read_only)
                .and_then(|f| f.path.parent())
                .filter(|p| self.app.library.iter().any(|r| p.starts_with(r)))
                .map(Path::to_owned);
            self.gallery.current_folder =
                active_parent.or_else(|| self.app.library.first().cloned());
        }
        if let Some(folder) = &self.gallery.current_folder {
            for ancestor in folder.ancestors() {
                if self.app.library.iter().any(|r| ancestor.starts_with(r)) {
                    self.gallery.tree_expanded.insert(ancestor.to_owned());
                }
            }
        }
        if self.gallery.selected_skin.is_none() {
            let active_skin = self
                .app
                .skin()
                .filter(|f| !f.read_only && self.app.library.iter().any(|r| f.path.starts_with(r)))
                .map(|f| f.path.clone());
            self.gallery.select_skin(active_skin);
        }
        self.gallery.invalidate_preview();
        self.focus.focus(window, cx);
        self.scan_if_needed(cx);
        cx.notify();
    }

    pub(super) fn close_gallery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.gallery_open = false;
        // Release the gallery's copy of the stack while painting.
        self.gallery.loaded = None;
        self.gallery.loading_key = None;
        self.gallery.animation_start = None;
        self.gallery.preview_drag = None;
        self.menu = None;
        self.focus.focus(window, cx);
        self.changed(cx);
    }

    fn open_gallery_skin_in_editor(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.app.editor.end();
        let result = self.app.load_path(path);
        self.report(result);
        self.close_gallery(window, cx);
    }

    fn navigate_gallery_folder(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        self.gallery.current_folder = Some(folder.clone());
        self.gallery.checked.clear();
        for ancestor in folder.ancestors() {
            if self.app.library.iter().any(|r| ancestor.starts_with(r)) {
                self.gallery.tree_expanded.insert(ancestor.to_owned());
            }
        }
        // If current selection isn't inside the new folder, auto-select the first skin here.
        let keep_selection = self
            .gallery
            .selected_skin
            .as_ref()
            .is_some_and(|p| p.parent() == Some(folder.as_path()));
        if !keep_selection {
            let first = self
                .panels
                .entries
                .iter()
                .find(|e| !e.is_dir && e.path.parent() == Some(folder.as_path()))
                .map(|e| e.path.clone());
            if first.is_some() {
                self.gallery.select_skin(first);
            }
        }
        cx.notify();
    }

    fn drop_gallery_entries(
        &mut self,
        sources: &[PathBuf],
        destination: &Path,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !can_drop_onto(sources, destination) {
            return;
        }
        let moved = self.drag_library_entries(sources, destination, w, cx);
        if !moved.is_empty() {
            self.gallery.checked.clear();
            self.gallery.tree_expanded.insert(destination.to_owned());
            for (old, new) in &moved {
                self.gallery.remap_moved(old, new);
            }
            cx.notify();
        }
    }

    fn ensure_gallery_preview_loaded(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.gallery.selected_skin.clone() else {
            return;
        };
        let modified = self.panels.modified.get(&path).copied();

        // If this skin is open in an editor tab, show its live in-memory texture directly.
        if let Some((id, doc, model_id)) = self.app.open_skin_document(&path) {
            let revision = Some((id, doc.revision()));
            let unchanged = self.gallery.loaded.as_ref().is_some_and(|loaded| {
                loaded.open_revision == revision
                    && loaded.path == path
                    && loaded.model_id == model_id
            });
            if !unchanged {
                self.gallery.install_preview(LoadedPreview {
                    path,
                    modified,
                    image: Arc::new(doc.image().clone()),
                    model_id: model_id.to_owned(),
                    project: doc
                        .project()
                        .filter(|p| !p.presets.is_empty())
                        .map(|p| Project {
                            overlays: Vec::new(),
                            ..p.clone()
                        }),
                    preset: None,
                    open_revision: revision,
                });
            }
            return;
        }

        if self.gallery.loaded.as_ref().is_some_and(|loaded| {
            loaded.open_revision.is_none() && loaded.path == path && loaded.modified == modified
        }) {
            return;
        }
        let key = (path.clone(), modified);
        if self.gallery.loading_key.as_deref() == Some(&key) {
            return;
        }
        // A model change can restart a load without changing the PNG's timestamp.
        let key = Arc::new(key);
        self.gallery.loading_key = Some(key.clone());
        let model_id = (!path.is_dir()).then(|| {
            self.app
                .resolve_skin_model(&path)
                .unwrap_or_else(|_| "Players/Steve".to_owned())
        });
        let load_path = path.clone();
        let task = cx.background_executor().spawn(async move {
            if let Some(model_id) = model_id {
                let bytes = std::fs::read(&load_path)?;
                return anyhow::Ok((mcskin_editor::decode_png(&bytes)?, model_id, None));
            }
            let (project, model) = crate::session::projects::preview(&load_path)?;
            let image = project.composite(None);
            Ok((
                image,
                model,
                (!project.presets.is_empty()).then_some(project),
            ))
        });
        cx.spawn(async move |this, cx| {
            let decoded = task.await;
            let _ = this.update(cx, |this, cx| {
                if !this
                    .gallery
                    .loading_key
                    .as_ref()
                    .is_some_and(|pending| Arc::ptr_eq(pending, &key))
                    || this.gallery.selected_skin.as_ref() != Some(&path)
                {
                    return;
                }
                this.gallery.loading_key = None;
                match decoded {
                    Ok((image, model_id, project)) => {
                        this.gallery.install_preview(LoadedPreview {
                            path,
                            modified,
                            image: Arc::new(image),
                            model_id,
                            project,
                            preset: None,
                            open_revision: None,
                        });
                    }
                    Err(err) => {
                        this.gallery.loaded = None;
                        this.gallery.load_error = Some(format!("{err:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn gallery_action(
        &mut self,
        action: GalleryAction,
        dir: &Path,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            GalleryAction::Skin | GalleryAction::Project => {
                let result = self.new_document_dialog(
                    dir.to_owned(),
                    matches!(action, GalleryAction::Project),
                    w,
                    cx,
                );
                self.report(result);
            }
            GalleryAction::Folder => self.begin_dialog(FileDialog::Folder(dir.to_owned()), w, cx),
            GalleryAction::Import => self.pick_library_paths(Some(dir.to_owned()), cx),
            GalleryAction::Download => {
                self.panels.show_download = true;
                self.panels.dialog_error.clear();
                self.panels.focus_modal(w, cx);
            }
        }
        cx.notify();
    }

    fn gallery_background_menu(
        &self,
        dir: PathBuf,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let owner = cx.weak_entity();
        let icons = self.app.settings.icons;
        let items = GalleryAction::ALL.map(|action| {
            let (_, key, label) = action.item();
            (action, key, self.app.tr(label))
        });
        move |mut menu, _, _| {
            for (action, key, label) in items.clone() {
                if matches!(action, GalleryAction::Import) {
                    menu = menu.separator();
                }
                let owner = owner.clone();
                let dir = dir.clone();
                let title = label.clone();
                menu = menu.item(
                    PopupMenuItem::element(move |_, cx| {
                        div()
                            .flex()
                            .gap_2()
                            .items_center()
                            .child(crate::assets::icon(key, icons, cx.theme().foreground, 15.))
                            .child(label.clone())
                    })
                    .accessibility_label(title)
                    .on_click(move |_, w, cx| {
                        let _ =
                            owner.update(cx, |this, cx| this.gallery_action(action, &dir, w, cx));
                    }),
                );
            }
            menu
        }
    }

    fn gallery_header(&self, current_folder: Option<&PathBuf>, cx: &Context<Self>) -> AnyElement {
        let t = cx.theme();
        let target_dir = current_folder
            .cloned()
            .or_else(|| self.app.library.first().cloned());

        let mut actions = div().flex().items_center().gap(px(2.));
        if let Some(dir) = target_dir {
            for action in GalleryAction::ALL {
                let dir = dir.clone();
                let (id, icon, label) = action.item();
                actions = actions.child(
                    self.panel_icon_button(id, icon, label, false, false, cx)
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.gallery_action(action, &dir, w, cx);
                        })),
                );
            }
        }

        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .gap_3()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(t.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.app.tr("Gallery")),
                    )
                    .child(chrome::divider(cx).mx_1())
                    .child(
                        chrome::button(
                            "gallery-toggle-tree",
                            chrome::Look::Ghost,
                            self.gallery.tree_open,
                            false,
                            cx,
                        )
                        .aria_toggled(chrome::toggled(self.gallery.tree_open))
                        .child(self.glyph("sidebar", t.foreground, chrome::LABEL_ICON))
                        .child(self.app.tr("Folder tree"))
                        .accessibility_label(self.app.tr("Toggle folder tree"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.gallery.tree_open = !this.gallery.tree_open;
                            cx.notify();
                        })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(actions)
                    .child(chrome::divider(cx))
                    .child(
                        chrome::button(
                            "back-from-gallery",
                            chrome::Look::Outline,
                            false,
                            false,
                            cx,
                        )
                        .child(self.glyph("arrow-left", t.foreground, chrome::LABEL_ICON))
                        .child(self.app.tr("Back to editor"))
                        .accessibility_label(self.app.tr("Back to editor"))
                        .on_click(cx.listener(|this, _, w, cx| this.close_gallery(w, cx))),
                    ),
            )
            .into_any_element()
    }

    fn gallery_folder_tree(
        &self,
        current_folder: Option<&PathBuf>,
        stats: &HashMap<PathBuf, FolderStats>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let t = cx.theme();
        let drop_bg = t.drop_target;
        let drop_border = t.drag_border;

        let mut list = div()
            .id("gallery-tree-list")
            .role(Role::Tree)
            .aria_label(self.app.tr("Skin folders"))
            .flex()
            .flex_col()
            .gap(px(1.))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_2()
            .pb_3();

        let mut hidden_depth: Option<usize> = None;
        for (idx, entry) in self.panels.entries.iter().enumerate() {
            if !entry.is_dir {
                continue;
            }
            if hidden_depth.is_some_and(|depth| entry.depth > depth) {
                continue;
            }
            hidden_depth = None;
            let expanded = self.gallery.tree_expanded.contains(&entry.path);
            if !expanded {
                hidden_depth = Some(entry.depth);
            }
            let has_subfolders = stats.get(&entry.path).is_some_and(|s| s.subfolders > 0);
            let skin_count = stats.get(&entry.path).map_or(0, |s| s.total_skins);
            let selected = current_folder.is_some_and(|c| c == &entry.path);
            let path = entry.path.clone();
            let toggle_path = entry.path.clone();
            let drop_path = entry.path.clone();
            let file_drop_path = entry.path.clone();

            let chevron = if has_subfolders {
                chrome::button(
                    ("gallery-tree-expand", idx),
                    chrome::Look::Ghost,
                    false,
                    false,
                    cx,
                )
                .size(ui_size(18.))
                .px_0()
                .child(self.glyph(
                    if expanded {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    },
                    t.muted_foreground,
                    11.,
                ))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if !this.gallery.tree_expanded.remove(&toggle_path) {
                        this.gallery.tree_expanded.insert(toggle_path.clone());
                    }
                    cx.notify();
                }))
                .into_any_element()
            } else {
                div().w(ui_size(18.)).flex_shrink_0().into_any_element()
            };

            let mut row = chrome::list_row(("gallery-tree-row", idx), selected, cx)
                .role(Role::TreeItem)
                .aria_label(entry.name.clone())
                .gap(ui_size(4.))
                .pl(ui_size(4. + 12. * entry.depth as f32))
                .pr(ui_size(6.))
                .border_1()
                .border_color(transparent_black())
                .child(chevron)
                .child(self.glyph(
                    if expanded { "folder-open" } else { "folder" },
                    t.muted_foreground,
                    14.,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(entry.name.clone()),
                )
                .when(skin_count > 0, |row| {
                    row.child(
                        div()
                            .flex_shrink_0()
                            .text_size(ui_size(11.))
                            .text_color(t.muted_foreground)
                            .child(skin_count.to_string()),
                    )
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.navigate_gallery_folder(path.clone(), cx);
                }))
                .drag_over::<GalleryDrag>(move |s, _, _, _| s.bg(drop_bg).border_color(drop_border))
                .drag_over::<ExternalPaths>(move |s, _, _, _| {
                    s.bg(drop_bg).border_color(drop_border)
                })
                .on_drop(cx.listener(move |this, drag: &GalleryDrag, w, cx| {
                    this.drop_gallery_entries(&drag.paths, &drop_path, w, cx);
                }))
                .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                    this.import_dropped(paths.paths(), &file_drop_path, cx);
                }));

            if has_subfolders && !expanded {
                let hover_path = entry.path.clone();
                row = row.on_drag_move(cx.listener(
                    move |this, event: &DragMoveEvent<GalleryDrag>, _, cx| {
                        if !event.bounds.contains(&event.event.position) {
                            return;
                        }
                        if let Some((path, since)) = &this.gallery.tree_hover_expand
                            && path == &hover_path
                        {
                            if since.elapsed() >= std::time::Duration::from_millis(450) {
                                this.gallery.tree_expanded.insert(hover_path.clone());
                                this.gallery.tree_hover_expand = None;
                                cx.notify();
                            }
                        } else {
                            this.gallery.tree_hover_expand =
                                Some((hover_path.clone(), std::time::Instant::now()));
                        }
                    },
                ));
            }
            if entry.depth > 0 {
                let drag_item = GalleryDrag {
                    paths: vec![entry.path.clone()],
                    label: entry.name.clone(),
                    is_dir: true,
                    modified: None,
                    icons: self.app.settings.icons,
                };
                row = row.on_drag(drag_item, |item, _, _, cx| cx.new(|_| item.clone()));
            }
            list = list.child(row.context_menu(self.entry_menu(entry.path.clone(), true, cx)));
        }

        let new_parent = current_folder
            .cloned()
            .or_else(|| self.app.library.first().cloned());

        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(ui_size(210.))
            .h_full()
            .min_h_0()
            .bg(t.sidebar)
            .border_r_1()
            .border_color(t.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_2()
                    .child(
                        div()
                            .text_size(ui_size(chrome::SMALL_TEXT))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.muted_foreground)
                            .child(self.app.tr("Folders")),
                    )
                    .when_some(new_parent, |head, parent| {
                        head.child(
                            self.panel_icon_button(
                                "gallery-tree-new-folder",
                                "folder-plus",
                                "New folder",
                                false,
                                false,
                                cx,
                            )
                            .size(ui_size(24.))
                            .on_click(cx.listener(
                                move |this, _, w, cx| {
                                    this.begin_dialog(FileDialog::Folder(parent.clone()), w, cx);
                                },
                            )),
                        )
                    }),
            )
            .child(list)
            .into_any_element()
    }

    fn gallery_card_caption(
        &self,
        index: usize,
        entry: &Entry,
        subtitle: impl IntoElement,
        cx: &Context<Self>,
    ) -> Div {
        let muted = cx.theme().muted_foreground;
        div()
            .px(ui_size(6.))
            .py(ui_size(4.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(1.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_h(ui_size(18.))
                    .gap(ui_size(3.))
                    .when(entry.is_dir, |row| {
                        row.child(self.glyph("folder", muted, 12.))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(ui_size(12.))
                            .child(entry.name.clone()),
                    )
                    .when(entry.is_dir, |row| {
                        row.child(
                            Button::new(("gallery-folder-menu", index))
                                .ghost()
                                .xsmall()
                                .size(ui_size(18.))
                                .p_0()
                                .accessibility_label(self.app.tr("Folder actions"))
                                .child(self.glyph("more", muted, 13.))
                                .dropdown_menu(self.entry_menu(entry.path.clone(), true, cx)),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(ui_size(19.))
                    .text_size(ui_size(11.))
                    .text_color(muted)
                    .child(subtitle),
            )
    }

    fn gallery_folder_card(
        &self,
        index: usize,
        entry: &Entry,
        stats: Option<&FolderStats>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let previews = stats.map(|s| s.preview_skins.as_slice()).unwrap_or(&[]);
        let thumbs = previews
            .iter()
            .map(|(skin_path, modified)| {
                window
                    .use_asset::<Thumbnail>(&Thumbnail::Skin(skin_path.clone(), *modified), cx)
                    .flatten()
            })
            .collect::<Vec<_>>();
        let t = cx.theme();
        let hover = chrome::hover_fill(t);
        let drop_bg = t.drop_target;
        let drop_border = t.drag_border;
        let stage_bg = if self.app.settings.theme == Theme::Light {
            t.muted
        } else {
            t.background.blend(t.foreground.opacity(0.035))
        };
        let cell_bg = t.background.blend(t.foreground.opacity(0.06));
        let nav_path = entry.path.clone();
        let drop_path = entry.path.clone();
        let file_drop_path = entry.path.clone();
        let sub_count = stats.map_or(0, |s| s.subfolders);
        let skin_count = stats.map_or(0, |s| s.total_skins);

        let card_size = self.app.settings.gallery_card_size;
        let preview = if thumbs.is_empty() {
            self.glyph("folder", t.muted_foreground, 24.)
        } else {
            let columns = (thumbs.len() as f32).sqrt().ceil() as u16;
            let columns = columns.min(folder_columns(card_size));
            div()
                .grid()
                .grid_cols(columns)
                .grid_rows((thumbs.len() as u16).div_ceil(columns))
                .gap(ui_size(3.))
                .size_full()
                .children(thumbs.into_iter().map(|thumb| {
                    div()
                        .relative()
                        .min_w_0()
                        .min_h_0()
                        .overflow_hidden()
                        .rounded(ui_size(3.))
                        .bg(cell_bg)
                        .when_some(thumb, |el, thumb| {
                            el.child(
                                canvas(
                                    |_, _, _| (),
                                    move |bounds, _, w, _| {
                                        let fitted =
                                            ObjectFit::Contain.get_bounds(bounds, thumb.size(0));
                                        let _ = w.paint_image(
                                            bounds,
                                            fitted,
                                            Corners::default(),
                                            thumb,
                                            0,
                                            false,
                                        );
                                    },
                                )
                                .absolute()
                                .inset_0(),
                            )
                        })
                }))
                .into_any_element()
        };

        let skins = format!(
            "{skin_count} {}",
            self.app.tr(if skin_count == 1 { "skin" } else { "skins" })
        );
        let subtitle = if sub_count > 0 {
            format!(
                "{skins} · {sub_count} {}",
                self.app
                    .tr(if sub_count == 1 { "folder" } else { "folders" })
            )
        } else if skin_count == 0 {
            self.app.tr("Empty")
        } else {
            skins
        };
        let drag_item = GalleryDrag {
            paths: vec![entry.path.clone()],
            label: entry.name.clone(),
            is_dir: true,
            modified: None,
            icons: self.app.settings.icons,
        };

        div()
            .id(("gallery-folder", index))
            .size(ui_size(card_width(card_size)))
            .max_w_full()
            .role(Role::Button)
            .aria_label(entry.name.clone())
            .cursor_pointer()
            .rounded(ui_size(chrome::RADIUS))
            .border_1()
            .border_color(t.border)
            .bg(t.background)
            .overflow_hidden()
            .flex()
            .flex_col()
            .hover(move |s| s.bg(hover))
            .drag_over::<GalleryDrag>(move |s, _, _, _| s.bg(drop_bg).border_color(drop_border))
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(drop_bg).border_color(drop_border))
            .on_drag(drag_item, |item, _, _, cx| cx.new(|_| item.clone()))
            .on_drop(cx.listener(move |this, drag: &GalleryDrag, w, cx| {
                this.drop_gallery_entries(&drag.paths, &drop_path, w, cx);
            }))
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                this.import_dropped(paths.paths(), &file_drop_path, cx);
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.navigate_gallery_folder(nav_path.clone(), cx);
            }))
            .context_menu(self.entry_menu(entry.path.clone(), true, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .bg(stage_bg)
                    .border_b_1()
                    .border_color(t.border)
                    .p(ui_size(7.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(preview),
            )
            .child(self.gallery_card_caption(index, entry, div().truncate().child(subtitle), cx))
            .into_any_element()
    }

    fn gallery_skin_card(
        &self,
        index: usize,
        entry: &Entry,
        model_id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let path = entry.path.clone();
        let source = if self.app.settings.gallery_skin_maps {
            Thumbnail::SkinMap(path.clone(), entry.modified)
        } else {
            Thumbnail::SkinBody(path.clone(), entry.modified, model_is_slim(model_id))
        };
        let thumb = window.use_asset::<Thumbnail>(&source, cx).flatten();
        let t = cx.theme();
        let hover = chrome::hover_fill(t);
        let selected_bg = chrome::pressed_fill(t);
        let stage_bg = if self.app.settings.theme == Theme::Light {
            t.muted
        } else {
            t.background.blend(t.foreground.opacity(0.05))
        };
        let selected = self.gallery.selected_skin.as_ref() == Some(&path);
        let checked = self.gallery.checked.contains(&path);
        let any_checked = !self.gallery.checked.is_empty();

        let group = SharedString::from(format!("gallery-skin-card-{index}"));

        let drag_paths = if checked {
            self.gallery.checked.iter().cloned().collect()
        } else {
            vec![path.clone()]
        };
        let drag_item = GalleryDrag {
            paths: drag_paths,
            label: entry.name.clone(),
            is_dir: false,
            modified: entry.modified,
            icons: self.app.settings.icons,
        };

        let check_path = path.clone();
        let click_path = path.clone();
        let model =
            self.gallery_model_picker(("gallery-card-model", index), &path, model_id, true, cx);

        let checkbox = div()
            .id(("gallery-skin-check", index))
            .absolute()
            .top(ui_size(6.))
            .left(ui_size(6.))
            .size(ui_size(17.))
            .rounded(px(4.))
            .border_1()
            .border_color(if checked { t.primary } else { t.input })
            .bg(if checked {
                t.primary
            } else {
                t.background.opacity(0.85)
            })
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .when(!checked && !any_checked, |el| {
                el.invisible().group_hover(group.clone(), |el| el.visible())
            })
            .when(checked, |el| {
                el.child(crate::assets::icon(
                    "check",
                    IconSet::Lucid,
                    t.primary_foreground,
                    11.,
                ))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                if !this.gallery.checked.remove(&check_path) {
                    this.gallery.checked.insert(check_path.clone());
                }
                cx.notify();
            }));

        div()
            .id(("gallery-skin", index))
            .size(ui_size(card_width(self.app.settings.gallery_card_size)))
            .max_w_full()
            .group(group)
            .role(Role::ListBoxOption)
            .aria_label(entry.name.clone())
            .aria_selected(selected)
            .cursor_pointer()
            .rounded(ui_size(chrome::RADIUS))
            .border_1()
            .border_color(if selected || checked {
                t.primary
            } else {
                t.border
            })
            .bg(if selected || checked {
                selected_bg
            } else {
                t.background
            })
            .overflow_hidden()
            .flex()
            .flex_col()
            .when(!selected && !checked, |card| {
                card.hover(move |s| s.bg(hover))
            })
            .on_drag(drag_item, |item, _, _, cx| cx.new(|_| item.clone()))
            .external_drag_payload(|item: &GalleryDrag, _, _| {
                Some(ExternalDragPayload::Files(FileDragPaths::new(
                    item.paths.iter().map(|p| (p.clone(), p.is_dir())),
                )))
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, w, cx| {
                if event.modifiers().control || event.modifiers().platform {
                    if !this.gallery.checked.remove(&click_path) {
                        this.gallery.checked.insert(click_path.clone());
                    }
                    cx.notify();
                } else if event.click_count() >= 2 {
                    this.open_gallery_skin_in_editor(&click_path, w, cx);
                } else {
                    this.gallery.select_skin(Some(click_path.clone()));
                    cx.notify();
                }
            }))
            .when(entry.is_project, |card| {
                let target = path.clone();
                let external = path.clone();
                let bg = t.drop_target;
                card.drag_over::<GalleryDrag>(move |s, _, _, _| s.bg(bg))
                    .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(bg))
                    .on_drop(cx.listener(move |this, drag: &GalleryDrag, _, cx| {
                        this.drop_project_images(&target, &drag.paths, false, cx)
                    }))
                    .on_drop(cx.listener(move |this, files: &ExternalPaths, _, cx| {
                        this.drop_project_images(&external, files.paths(), false, cx)
                    }))
            })
            .context_menu(self.entry_menu(path, false, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .p(ui_size(6.))
                    .w_full()
                    .bg(stage_bg)
                    .border_b_1()
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(match thumb {
                        Some(thumb) => img(thumb)
                            .size_full()
                            .object_fit(ObjectFit::Contain)
                            .into_any_element(),
                        None => self.glyph("image", t.muted_foreground, 24.),
                    })
                    .when(entry.is_project, |stage| {
                        stage.child(
                            div()
                                .absolute()
                                .top_2()
                                .right_2()
                                .child(self.glyph("project", t.primary, 15.)),
                        )
                    })
                    .child(checkbox),
            )
            .child(self.gallery_card_caption(index, entry, model, cx))
            .into_any_element()
    }

    fn gallery_inspector(&mut self, cx: &Context<Self>) -> AnyElement {
        let t = cx.theme();
        let stage_bg = if self.app.settings.theme == Theme::Light {
            t.muted
        } else {
            t.background.blend(t.foreground.opacity(0.035))
        };

        let selected = self.gallery.selected_skin.clone();
        let title = selected
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.app.tr("No skin selected"));
        let subtitle = selected
            .as_ref()
            .map(|p| relative_display_path(p, &self.app.library))
            .unwrap_or_default();

        let dims_text = self
            .gallery
            .loaded
            .as_ref()
            .map(|l| format!("{} × {}", l.image.width(), l.image.height()))
            .unwrap_or_else(|| "—".into());
        let model_id = self
            .gallery
            .loaded
            .as_ref()
            .map(|l| l.model_id.clone())
            .or_else(|| selected.as_ref().and_then(|p| self.app.cached_model(p)));
        let folder_text = selected
            .as_ref()
            .and_then(|p| p.parent())
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "—".into());

        let has_head = model_id.as_deref().is_none_or(|id| {
            self.with_model(id, |m| {
                m.parts
                    .iter()
                    .any(|p| matches!(p.kind.as_str(), "Head" | "Helmet"))
            })
            .unwrap_or(false)
        });
        if self.gallery.preview_mode == PreviewMode::Head && !has_head {
            self.gallery.set_preview_mode(PreviewMode::Body);
        }

        let header = div()
            .flex()
            .items_start()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .truncate()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .when(!subtitle.is_empty(), |col| {
                        col.child(
                            div()
                                .id("gallery-insp-path")
                                .truncate()
                                .text_size(ui_size(chrome::SMALL_TEXT))
                                .text_color(t.muted_foreground)
                                .tooltip(chrome::tip(subtitle.clone().into()))
                                .child(subtitle),
                        )
                    }),
            )
            .when_some(selected.clone(), |row, path| {
                row.child(
                    Button::new("gallery-inspector-more")
                        .ghost()
                        .small()
                        .w(ui_size(chrome::CONTROL))
                        .h(ui_size(chrome::CONTROL))
                        .p_0()
                        .tooltip(self.app.tr("Skin actions"))
                        .accessibility_label(self.app.tr("Skin actions"))
                        .child(self.glyph("more", t.foreground, chrome::ICON))
                        .dropdown_menu(self.entry_menu(path, false, cx)),
                )
            });

        let skin_map = self.gallery.preview_mode == PreviewMode::SkinMap;
        let playing = self.gallery.animation_start.is_some();
        let overlay_button = |id: &'static str, icon, label: &str, pressed| {
            let label = SharedString::from(self.app.tr(label));
            let ring = t.ring;
            gpui_kit::base::Button::new(id)
                .size(ui_size(chrome::CONTROL))
                .flex_shrink_0()
                .rounded(ui_size(chrome::RADIUS))
                .selected(pressed)
                .disabled(selected.is_none())
                .accessibility_label(label.clone())
                .tooltip(chrome::tip(label))
                .when(selected.is_some(), |b| {
                    b.cursor_pointer().hover(|s| s.opacity(0.75))
                })
                .focus_visible(move |s| s.shadow(chrome::focus_ring(ring)))
                .child(self.glyph(icon, t.foreground, chrome::ICON))
        };
        let preview_box = div()
            .relative()
            .w_full()
            .flex_1()
            .min_h(ui_size(240.))
            .overflow_hidden()
            .rounded(ui_size(chrome::RADIUS))
            .border_1()
            .border_color(t.border)
            .child(self.gallery_preview_stage(stage_bg, cx))
            .children(self.gallery_preset_picker(cx))
            .child(
                div().absolute().top_2().right_2().child(
                    chrome::button(
                        "gallery-reset-camera",
                        chrome::Look::Outline,
                        false,
                        selected.is_none(),
                        cx,
                    )
                    .bg(t.background.opacity(0.9))
                    .child(self.glyph("reset", t.foreground, chrome::LABEL_ICON))
                    .child(self.app.tr("Reset"))
                    .accessibility_label(self.app.tr(if skin_map {
                        "Fit skin map"
                    } else {
                        "Reset camera"
                    }))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.gallery.reset_camera();
                        cx.notify();
                    })),
                ),
            )
            .when(!skin_map, |stage| {
                stage
                    .when(self.gallery.preview_mode == PreviewMode::Body, |stage| {
                        stage.child(
                            div().absolute().left_2().bottom_2().child(
                                overlay_button(
                                    "gallery-play",
                                    if playing { "pause" } else { "play" },
                                    if playing { "Pause" } else { "Play" },
                                    playing,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.gallery.animation_start = this
                                            .gallery
                                            .animation_start
                                            .is_none()
                                            .then(Instant::now);
                                        this.gallery.invalidate_preview();
                                        cx.notify();
                                    },
                                )),
                            ),
                        )
                    })
                    .child(
                        div().absolute().right_2().bottom_2().child(
                            overlay_button(
                                "gallery-lighting",
                                "brightness",
                                "Minecraft lighting",
                                self.gallery.lighting,
                            )
                            .when(!self.gallery.lighting, |b| b.opacity(0.48))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.gallery.lighting = !this.gallery.lighting;
                                this.gallery.invalidate_preview();
                                cx.notify();
                            })),
                        ),
                    )
            });

        let switch_label = self.app.tr(if skin_map {
            "Grid and guides"
        } else {
            "Outer layers"
        });
        let controls = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .flex_wrap()
            .child(
                chrome::segmented(true, cx)
                    .child(
                        chrome::segment(
                            "gallery-mode-full",
                            self.gallery.preview_mode == PreviewMode::Body,
                            selected.is_none(),
                            true,
                            cx,
                        )
                        .child(self.app.tr("Full body"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.gallery.set_preview_mode(PreviewMode::Body);
                            cx.notify();
                        })),
                    )
                    .child(
                        chrome::segment(
                            "gallery-mode-head",
                            self.gallery.preview_mode == PreviewMode::Head && has_head,
                            selected.is_none() || !has_head,
                            true,
                            cx,
                        )
                        .child(self.app.tr("Head"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.gallery.set_preview_mode(PreviewMode::Head);
                            cx.notify();
                        })),
                    )
                    .child(
                        chrome::segment("gallery-mode-map", skin_map, selected.is_none(), true, cx)
                            .child(self.app.tr("Skin map"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.gallery.set_preview_mode(PreviewMode::SkinMap);
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_size(ui_size(chrome::SMALL_TEXT))
                            .text_color(t.foreground)
                            .child(switch_label.clone()),
                    )
                    .child(
                        Switch::new(if skin_map {
                            "gallery-map-grid"
                        } else {
                            "gallery-outer-layers"
                        })
                        .small()
                        .checked(if skin_map {
                            self.gallery.map_grid
                        } else {
                            self.gallery.outer_layers
                        })
                        .disabled(selected.is_none())
                        .accessibility_label(switch_label)
                        .on_change(cx.listener(
                            move |this, enabled, _, cx| {
                                if skin_map {
                                    this.gallery.map_grid = *enabled;
                                } else {
                                    this.gallery.outer_layers = *enabled;
                                }
                                this.gallery.invalidate_preview();
                                cx.notify();
                            },
                        )),
                    ),
            );

        let metric = |icon: &'static str, label: &str, value: String| {
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_size(ui_size(11.))
                        .text_color(t.muted_foreground)
                        .child(self.glyph(icon, t.muted_foreground, 13.))
                        .child(self.app.tr(label)),
                )
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(ui_size(12.))
                        .child(value),
                )
        };

        let metrics = div()
            .flex()
            .items_start()
            .gap_3()
            .pt_2()
            .border_t_1()
            .border_color(t.border)
            .child(metric("image", "Texture", dims_text))
            .child(match selected.as_deref() {
                Some(path) => div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(ui_size(11.))
                            .text_color(t.muted_foreground)
                            .child(self.app.tr("Model")),
                    )
                    .child(self.gallery_model_picker(
                        "gallery-preview-model",
                        path,
                        model_id.as_deref(),
                        false,
                        cx,
                    )),
                None => metric("user", "Model", "—".into()),
            })
            .child(metric("folder", "Folder", folder_text));

        let move_path = selected.clone();
        let open_path = selected.clone();
        let footer = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                chrome::text_button(
                    "gallery-move-selected",
                    chrome::Look::Outline,
                    self.app.tr("Move to…"),
                    move_path.is_none(),
                    cx,
                )
                .on_click(cx.listener(move |this, _, w, cx| {
                    if let Some(source) = &move_path {
                        let parent = source.parent().unwrap_or(source).to_owned();
                        this.begin_dialog(
                            FileDialog::Move {
                                source: source.clone(),
                                parent,
                            },
                            w,
                            cx,
                        );
                    }
                })),
            )
            .child(
                chrome::text_button(
                    "gallery-open-editor",
                    chrome::Look::Primary,
                    self.app.tr("Open in editor"),
                    open_path.is_none(),
                    cx,
                )
                .flex_1()
                .on_click(cx.listener(move |this, _, w, cx| {
                    if let Some(path) = &open_path {
                        this.open_gallery_skin_in_editor(path, w, cx);
                    }
                })),
            );

        div()
            .id("gallery-inspector")
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .size_full()
            .overflow_y_scroll()
            .min_w_0()
            .min_h_0()
            .child(header)
            .child(preview_box)
            .child(controls)
            .child(metrics)
            .child(footer)
            .into_any_element()
    }

    fn gallery_model_filter_button(
        &self,
        models: &HashMap<&Path, String>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let filter = self.gallery.model_filter.clone();
        let all = self.app.tr("All models");
        let label = self.app.tr("Filter by model");
        let models = model_filter_choices(models.values().chain(filter.iter()).collect());
        let button_text = models
            .iter()
            .find_map(|(id, name)| (Some(id) == filter.as_ref()).then_some(name))
            .unwrap_or(&all)
            .clone();
        let choices: Vec<_> = std::iter::once((None, all))
            .chain(models.into_iter().map(|(id, name)| (Some(id), name)))
            .collect();
        let owner = cx.weak_entity();
        Button::new("gallery-model-filter")
            .small()
            .h(ui_size(chrome::CONTROL))
            .child(self.glyph("model", cx.theme().foreground, 14.))
            .child(
                div()
                    .min_w_0()
                    .max_w(ui_size(128.))
                    .truncate()
                    .child(button_text.clone()),
            )
            .accessibility_label(format!("{label} · {button_text}"))
            .tooltip(label)
            .dropdown_menu(move |mut menu, _, _| {
                for (id, name) in &choices {
                    let owner = owner.clone();
                    let id = id.clone();
                    menu = menu.item(
                        PopupMenuItem::new(name.clone())
                            .checked(id == filter)
                            .on_click(move |_, _, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    if this.gallery.model_filter != id {
                                        this.gallery.model_filter = id.clone();
                                        this.gallery.checked.clear();
                                        cx.notify();
                                    }
                                });
                            }),
                    );
                }
                menu.scrollable(true)
            })
            .into_any_element()
    }

    pub(super) fn gallery_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.scan_if_needed(cx);
        if self.gallery.current_folder.is_none() {
            self.gallery.current_folder = self.app.library.first().cloned();
        }
        let (bg, fg, border, muted_fg, popover, input_border, drop_bg, drop_border) = {
            let t = cx.theme();
            (
                t.background,
                t.foreground,
                t.border,
                t.muted_foreground,
                t.popover,
                t.input,
                t.drop_target,
                t.drag_border,
            )
        };
        let rem = window.rem_size();
        let viewport_w = f32::from(window.viewport_size().width) / f32::from(rem) * 16.;
        let compact = viewport_w < 740.;
        let show_tree = self.gallery.tree_open && !compact;

        let current_folder = self.gallery.current_folder.clone();
        let card_size = self.app.settings.gallery_card_size;
        let preview_limit = usize::from(folder_columns(card_size)).pow(2);
        let stats = compute_folder_stats(&self.panels.entries, preview_limit);
        let query = self.gallery.search.read(cx).value().trim().to_lowercase();

        // Collect fast non-blocking model hints for visible skins
        let mut model_map: HashMap<&Path, String> = HashMap::new();
        for entry in &self.panels.entries {
            if !entry.is_dir
                && let Some(model) = self.app.cached_model(&entry.path)
            {
                model_map.insert(entry.path.as_path(), model);
            }
        }

        let (folders, skins) = match &current_folder {
            Some(folder) => gallery_visible_items(
                &self.panels.entries,
                folder,
                &query,
                self.gallery.sort,
                self.gallery.model_filter.as_deref(),
                &model_map,
            ),
            None => (Vec::new(), Vec::new()),
        };
        if self.gallery.selected_skin.is_none()
            || (self.gallery.model_filter.is_some()
                && !skins
                    .iter()
                    .any(|skin| self.gallery.selected_skin.as_ref() == Some(&skin.path)))
        {
            self.gallery
                .select_skin(skins.first().map(|entry| entry.path.clone()));
        }

        // Breadcrumbs + multi-root switcher when >1 library root exists
        let mut crumbs = div()
            .id("gallery-breadcrumbs")
            .flex()
            .items_center()
            .gap(px(3.))
            .flex_1()
            .min_w_0()
            .overflow_x_scroll();

        if let Some(folder) = &current_folder {
            let trail = breadcrumb_trail(folder, &self.app.library);
            if trail.len() > 1 {
                let parent_path = trail[trail.len() - 2].1.clone();
                let up_drop = parent_path.clone();
                let up_file_drop = parent_path.clone();
                crumbs = crumbs.child(
                    chrome::button("gallery-up", chrome::Look::Outline, false, false, cx)
                        .h(ui_size(24.))
                        .px(ui_size(7.))
                        .mr_1()
                        .child(self.glyph("arrow-up", fg, 12.))
                        .child(self.app.tr("Up"))
                        .drag_over::<GalleryDrag>(move |s, _, _, _| {
                            s.bg(drop_bg).border_color(drop_border)
                        })
                        .drag_over::<ExternalPaths>(move |s, _, _, _| {
                            s.bg(drop_bg).border_color(drop_border)
                        })
                        .on_drop(cx.listener(move |this, drag: &GalleryDrag, w, cx| {
                            this.drop_gallery_entries(&drag.paths, &up_drop, w, cx);
                        }))
                        .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                            this.import_dropped(paths.paths(), &up_file_drop, cx);
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.navigate_gallery_folder(parent_path.clone(), cx);
                        })),
                );
            }
            for (idx, (label, path)) in trail.iter().enumerate() {
                if idx > 0 {
                    crumbs = crumbs.child(div().text_color(muted_fg).child(self.glyph(
                        "chevron-right",
                        muted_fg,
                        12.,
                    )));
                }
                let is_last = idx + 1 == trail.len();
                if is_last {
                    crumbs = crumbs.child(
                        div()
                            .px(ui_size(4.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .whitespace_nowrap()
                            .child(label.clone()),
                    );
                } else {
                    let nav_p = path.clone();
                    let drop_p = path.clone();
                    let file_drop_p = path.clone();
                    crumbs = crumbs.child(
                        chrome::button(
                            ("gallery-crumb", idx),
                            chrome::Look::Ghost,
                            false,
                            false,
                            cx,
                        )
                        .h(ui_size(24.))
                        .px(ui_size(6.))
                        .text_color(muted_fg)
                        .border_1()
                        .border_color(transparent_black())
                        .child(label.clone())
                        .drag_over::<GalleryDrag>(move |s, _, _, _| {
                            s.bg(drop_bg).border_color(drop_border)
                        })
                        .drag_over::<ExternalPaths>(move |s, _, _, _| {
                            s.bg(drop_bg).border_color(drop_border)
                        })
                        .on_drop(cx.listener(move |this, drag: &GalleryDrag, w, cx| {
                            this.drop_gallery_entries(&drag.paths, &drop_p, w, cx);
                        }))
                        .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                            this.import_dropped(paths.paths(), &file_drop_p, cx);
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.navigate_gallery_folder(nav_p.clone(), cx);
                        })),
                    );
                }
            }
        }

        let mut summary_parts = Vec::new();
        if !folders.is_empty() {
            summary_parts.push(if folders.len() == 1 {
                format!("1 {}", self.app.tr("folder"))
            } else {
                format!("{} {}", folders.len(), self.app.tr("folders"))
            });
        }
        summary_parts.push(if skins.len() == 1 {
            format!("1 {}", self.app.tr("skin"))
        } else {
            format!("{} {}", skins.len(), self.app.tr("skins"))
        });
        let counts_text = summary_parts.join(" · ");

        // Optional multi-root library tabs when user configured >1 skin folder and tree is closed
        let root_strip = (self.app.library.len() > 1 && !show_tree).then(|| {
            let mut row = div()
                .id("gallery-root-tabs")
                .flex()
                .items_center()
                .gap_1()
                .overflow_x_scroll();
            for (idx, root) in self.app.library.iter().enumerate() {
                let active = current_folder.as_ref().is_some_and(|c| c.starts_with(root));
                let label = root
                    .file_name()
                    .unwrap_or(root.as_os_str())
                    .to_string_lossy()
                    .into_owned();
                let nav_root = root.clone();
                let drop_root = root.clone();
                row = row.child(
                    chrome::button(
                        ("gallery-root-tab", idx),
                        chrome::Look::Outline,
                        active,
                        false,
                        cx,
                    )
                    .h(ui_size(24.))
                    .px(ui_size(8.))
                    .child(self.glyph("library", muted_fg, 12.))
                    .child(label)
                    .drag_over::<GalleryDrag>(move |s, _, _, _| {
                        s.bg(drop_bg).border_color(drop_border)
                    })
                    .on_drop(cx.listener(move |this, drag: &GalleryDrag, w, cx| {
                        this.drop_gallery_entries(&drag.paths, &drop_root, w, cx);
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.navigate_gallery_folder(nav_root.clone(), cx);
                    })),
                );
            }
            row
        });

        let view_label = self.app.tr("Gallery view");
        let size_options = [
            (GalleryCardSize::Small, self.app.tr("Small cards")),
            (GalleryCardSize::Medium, self.app.tr("Medium cards")),
            (GalleryCardSize::Large, self.app.tr("Large cards")),
            (
                GalleryCardSize::ExtraLarge,
                self.app.tr("Extra large cards"),
            ),
        ];
        let maps_label = self.app.tr("Show 2D skin maps");
        let show_maps = self.app.settings.gallery_skin_maps;
        let owner = cx.weak_entity();
        let filter_button = self.gallery_model_filter_button(&model_map, cx);
        let filter_row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                div().flex_1().min_w(ui_size(110.)).child(
                    chrome::search_field(Input::new(&self.gallery.search), cx)
                        .aria_label(self.app.tr("Filter skins")),
                ),
            )
            .child(filter_button)
            .child(
                chrome::button("gallery-sort", chrome::Look::Outline, false, false, cx)
                    .child(self.glyph(
                        if self.gallery.sort == GallerySort::NameDesc {
                            "sort-desc"
                        } else {
                            "sort-asc"
                        },
                        fg,
                        14.,
                    ))
                    .child(self.app.tr(self.gallery.sort.label()))
                    .tooltip(chrome::tip(self.app.tr("Cycle sort order").into()))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.gallery.sort = this.gallery.sort.next();
                        cx.notify();
                    })),
            )
            .child(
                Button::new("gallery-card-size")
                    .small()
                    .h(ui_size(chrome::CONTROL))
                    .child(self.glyph("gallery", fg, 14.))
                    .child(self.app.tr("View"))
                    .accessibility_label(view_label.clone())
                    .tooltip(view_label)
                    .dropdown_menu(move |mut menu, _, _| {
                        for (size, label) in &size_options {
                            let size = *size;
                            let owner = owner.clone();
                            menu = menu.item(
                                PopupMenuItem::new(label.clone())
                                    .checked(card_size == size)
                                    .on_click(move |_, _, cx| {
                                        let _ = owner.update(cx, |this, cx| {
                                            this.app.settings.gallery_card_size = size;
                                            this.persist_ui(cx);
                                        });
                                    }),
                            );
                        }
                        let owner = owner.clone();
                        menu.separator().item(
                            PopupMenuItem::new(maps_label.clone())
                                .checked(show_maps)
                                .on_click(move |_, _, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        this.app.settings.gallery_skin_maps =
                                            !this.app.settings.gallery_skin_maps;
                                        this.persist_ui(cx);
                                    });
                                }),
                        )
                    }),
            );

        let mut grid = div()
            .id("gallery-card-grid")
            .role(Role::ListBox)
            .aria_label(self.app.tr("Skins and folders"))
            .flex()
            .flex_wrap()
            .gap_2()
            .content_start()
            .w_full();

        for (i, folder) in folders.iter().enumerate() {
            grid = grid.child(self.gallery_folder_card(
                i,
                folder,
                stats.get(&folder.path),
                window,
                cx,
            ));
        }
        for (i, skin) in skins.iter().enumerate() {
            let model_id = model_map.get(skin.path.as_path()).map(String::as_str);
            grid = grid.child(self.gallery_skin_card(i, skin, model_id, window, cx));
        }

        let empty_msg = if !self.panels.error.is_empty() {
            Some(self.panels.error.clone())
        } else if self.panels.loading && self.panels.entries.is_empty() {
            Some(self.app.tr("Loading skins…"))
        } else if folders.is_empty() && skins.is_empty() {
            Some(if query.is_empty() && self.gallery.model_filter.is_none() {
                self.app
                    .tr("This folder is empty — drag skins here or create a subfolder.")
            } else {
                self.app.tr("No matching skins or folders")
            })
        } else {
            None
        };

        let mut grid_scroll = div()
            .id("gallery-grid-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_3()
            .when(!self.gallery.checked.is_empty(), |el| el.pb(ui_size(58.)))
            .when_some(empty_msg, |el, msg| {
                el.child(
                    div()
                        .p_4()
                        .rounded(ui_size(chrome::RADIUS))
                        .border_1()
                        .border_color(border)
                        .text_color(muted_fg)
                        .child(msg),
                )
            })
            .when(folders.len() + skins.len() > 0, |el| el.child(grid));

        if let Some(dest) = current_folder.clone() {
            let file_dest = dest.clone();
            grid_scroll = grid_scroll
                .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                    this.import_dropped(paths.paths(), &file_dest, cx);
                }))
                .on_drop(cx.listener(move |this, drag: &GalleryDrag, w, cx| {
                    this.drop_gallery_entries(&drag.paths, &dest, w, cx);
                }));
        }

        let grid_scroll = match current_folder.as_ref() {
            Some(dir) => grid_scroll
                .context_menu(self.gallery_background_menu(dir.clone(), cx))
                .into_any_element(),
            None => grid_scroll.into_any_element(),
        };

        let checked_count = self.gallery.checked.len();
        let batch_bar = (checked_count > 0).then(|| {
            let label = if checked_count == 1 {
                format!("1 {}", self.app.tr("item selected"))
            } else {
                format!("{checked_count} {}", self.app.tr("items selected"))
            };
            let move_dest = current_folder
                .clone()
                .or_else(|| self.app.library.first().cloned());
            div()
                .id("gallery-batch-bar")
                .absolute()
                .left_3()
                .right_3()
                .bottom_3()
                .h(ui_size(40.))
                .px_3()
                .rounded(ui_size(chrome::RADIUS + 2.))
                .bg(popover)
                .border_1()
                .border_color(input_border)
                .shadow_md()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            chrome::text_button(
                                "gallery-batch-move",
                                chrome::Look::Primary,
                                self.app.tr("Move to…"),
                                move_dest.is_none(),
                                cx,
                            )
                            .on_click(cx.listener(
                                move |this, _, w, cx| {
                                    if let Some(parent) = &move_dest {
                                        let sources: Vec<_> =
                                            this.gallery.checked.iter().cloned().collect();
                                        if sources.len() == 1 {
                                            this.begin_dialog(
                                                FileDialog::Move {
                                                    source: sources.into_iter().next().unwrap(),
                                                    parent: parent.clone(),
                                                },
                                                w,
                                                cx,
                                            );
                                        } else if !sources.is_empty() {
                                            this.begin_dialog(
                                                FileDialog::MoveBatch {
                                                    sources,
                                                    parent: parent.clone(),
                                                },
                                                w,
                                                cx,
                                            );
                                        }
                                    }
                                },
                            )),
                        )
                        .child(
                            chrome::text_button(
                                "gallery-batch-clear",
                                chrome::Look::Ghost,
                                self.app.tr("Clear"),
                                false,
                                cx,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.gallery.checked.clear();
                                cx.notify();
                            })),
                        ),
                )
        });

        let grid_pane = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .when(!compact, |p| p.border_r_1().border_color(border))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(border)
                    .children(root_strip)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(crumbs)
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(ui_size(chrome::SMALL_TEXT))
                                    .text_color(muted_fg)
                                    .child(counts_text),
                            ),
                    )
                    .child(filter_row),
            )
            .child(grid_scroll)
            .children(batch_bar);

        self.ensure_gallery_preview_loaded(cx);
        let inspector = self.gallery_inspector(cx);
        let panes = if compact {
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .w_full()
                .child(grid_pane.h(ui_size(320.)).flex_none())
                .child(
                    div()
                        .h(ui_size(460.))
                        .flex_shrink_0()
                        .border_t_1()
                        .border_color(border)
                        .child(inspector),
                )
                .into_any_element()
        } else {
            let grid_min = ui_size(200.).to_pixels(rem);
            let tree_width = if show_tree { 210. } else { 0. };
            let inspector_min = ui_size(260.).to_pixels(rem);
            let inspector_max = ui_size(viewport_w - tree_width).to_pixels(rem) - grid_min;
            let preferred = self
                .gallery
                .preview_width
                .unwrap_or(ui_size((viewport_w * 0.39).clamp(320., 460.)));
            h_resizable((
                "gallery-columns",
                usize::from(self.app.settings.interface_zoom),
            ))
            .on_resize(cx.listener(|this, state: &Entity<ResizableState>, w, cx| {
                if let Some(width) = state.read(cx).sizes().get(1) {
                    this.gallery.preview_width = Some(Rems::from_pixels(*width, w));
                    cx.notify();
                }
            }))
            .child(
                resizable_panel()
                    .size_range(grid_min..Pixels::MAX)
                    .child(grid_pane.h_full()),
            )
            .child(
                resizable_panel()
                    .size(preferred.to_pixels(rem).clamp(inspector_min, inspector_max))
                    .size_range(inspector_min..inspector_max)
                    .fixed()
                    .child(inspector),
            )
            .into_any_element()
        };

        div()
            .id("gallery-page")
            .flex()
            .flex_col()
            .size_full()
            .min_w_0()
            .min_h_0()
            .bg(bg)
            .text_color(fg)
            .text_size(ui_size(chrome::TEXT))
            .child(self.gallery_header(current_folder.as_ref(), cx))
            .child(
                div()
                    .id("gallery-body")
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .when(compact, |body| body.flex_col().overflow_y_scroll())
                    .when(show_tree, |body| {
                        body.child(self.gallery_folder_tree(current_folder.as_ref(), &stats, cx))
                    })
                    .child(panes),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Entry, GallerySort, HashMap, Path, PathBuf, breadcrumb_trail, can_drop_onto,
        compute_folder_stats, gallery_visible_items,
    };

    fn entry(path: &str, depth: usize, is_dir: bool) -> Entry {
        let p = PathBuf::from(path);
        let name = if is_dir { p.file_name() } else { p.file_stem() }
            .unwrap()
            .to_string_lossy()
            .into_owned();
        Entry {
            is_project: false,
            path: p,
            name,
            is_dir,
            depth,
            modified: None,
        }
    }

    #[test]
    fn gallery_outfits_preview_the_saved_stack_without_applying_it() {
        use super::{Arc, LoadedPreview, Project, RgbaImage};
        let base = RgbaImage::from_pixel(4, 4, image::Rgba([10, 20, 30, 255]));
        let coat = RgbaImage::from_pixel(4, 4, image::Rgba([0, 0, 215, 255]));
        let mut project = Project::new("Base".into(), base.clone());
        project.add_layer("Coat".into(), coat.clone());
        project.presets.push(project.preset("Winter".into()));
        project.move_layer(1, 0);
        let mut preview = LoadedPreview {
            path: "Project".into(),
            modified: None,
            image: Arc::new(project.composite(None)),
            model_id: "Players/Steve".into(),
            project: Some(project),
            preset: None,
            open_revision: None,
        };
        assert_eq!(*preview.image, base);
        preview.show_preset(Some("Winter"));
        assert_eq!(preview.preset_name(), Some("Winter"));
        assert_eq!(*preview.image, coat);
        let project = preview.project.as_ref().unwrap();
        assert_eq!(project.active, 0);
        assert_eq!(project.visible_ids(), [2, 1]);
        preview.show_preset(None);
        assert_eq!(*preview.image, base);
        assert_eq!(preview.preset_name(), None);
        preview.show_preset(Some("Winter"));
        preview.show_preset(Some("Removed"));
        assert_eq!(*preview.image, base);
    }

    #[test]
    fn nested_folder_stats_roll_up_descendant_skins_and_direct_subfolders() {
        let entries = vec![
            entry("Skins", 0, true),
            entry("Skins/PvP", 1, true),
            entry("Skins/PvP/Ranked", 2, true),
            entry("Skins/PvP/Ranked/Eclipse.png", 3, false),
            entry("Skins/PvP/Ranked/Frost.png", 3, false),
            entry("Skins/PvP/Rogue.png", 2, false),
            entry("Skins/Popitosik.png", 1, false),
        ];
        let stats = compute_folder_stats(&entries, 9);
        let root = &stats[Path::new("Skins")];
        assert_eq!(root.subfolders, 1);
        assert_eq!(root.total_skins, 4);
        assert_eq!(root.preview_skins.len(), 4);

        let pvp = &stats[Path::new("Skins/PvP")];
        assert_eq!(pvp.subfolders, 1);
        assert_eq!(pvp.total_skins, 3);
        assert_eq!(pvp.preview_skins.len(), 3);

        let ranked = &stats[Path::new("Skins/PvP/Ranked")];
        assert_eq!(ranked.subfolders, 0);
        assert_eq!(ranked.total_skins, 2);
    }

    #[test]
    fn larger_folder_cards_include_more_heads_without_changing_skin_counts() {
        let mut entries = vec![entry("Skins", 0, true)];
        entries.extend((0..12).map(|index| entry(&format!("Skins/{index}.png"), 1, false)));
        for (size, expected) in [
            (super::GalleryCardSize::Small, 4),
            (super::GalleryCardSize::Medium, 9),
            (super::GalleryCardSize::Large, 12),
        ] {
            let limit = usize::from(super::folder_columns(size)).pow(2);
            let stats = compute_folder_stats(&entries, limit);
            let root = &stats[Path::new("Skins")];
            assert_eq!(root.preview_skins.len(), expected);
            assert_eq!(root.total_skins, 12);
        }
    }

    #[test]
    fn breadcrumbs_trace_nested_folders_from_library_root() {
        let roots = vec![PathBuf::from("/lib/Skins")];
        let trail = breadcrumb_trail(Path::new("/lib/Skins/PvP/Ranked"), &roots);
        assert_eq!(
            trail,
            vec![
                ("Skins".into(), PathBuf::from("/lib/Skins")),
                ("PvP".into(), PathBuf::from("/lib/Skins/PvP")),
                ("Ranked".into(), PathBuf::from("/lib/Skins/PvP/Ranked")),
            ]
        );
    }

    #[test]
    fn gallery_items_list_direct_children_and_search_recursively() {
        let entries = vec![
            entry("Skins", 0, true),
            entry("Skins/PvP", 1, true),
            entry("Skins/PvP/Ranked", 2, true),
            entry("Skins/PvP/Ranked/Eclipse.png", 3, false),
            entry("Skins/Popitosik.png", 1, false),
        ];
        let models = HashMap::new();
        let (folders, skins) = gallery_visible_items(
            &entries,
            Path::new("Skins"),
            "",
            GallerySort::NameAsc,
            None,
            &models,
        );
        assert_eq!(folders.len(), 1);
        assert_eq!(folders[0].name, "PvP");
        assert_eq!(skins.len(), 1);
        assert_eq!(skins[0].name, "Popitosik");

        let (q_folders, q_skins) = gallery_visible_items(
            &entries,
            Path::new("Skins"),
            "eclipse",
            GallerySort::NameAsc,
            None,
            &models,
        );
        assert!(q_folders.is_empty());
        assert_eq!(q_skins.len(), 1);
        assert_eq!(q_skins[0].name, "Eclipse");
    }

    #[test]
    fn card_labels_show_only_the_arm_style_for_player_models() {
        for (model, label) in [
            ("Players/Steve", "Classic"),
            ("Players/Steve (Minimal)", "Classic"),
            ("Players/Alex", "Slim"),
            ("Players/Alex (Minimal)", "Slim"),
            ("Players/Cape", "Cape"),
            ("Custom/Alex", "Alex"),
        ] {
            assert_eq!(super::card_model_label(model), label);
        }
    }

    #[test]
    fn model_filter_labels_identify_legacy_skins_and_names_shared_by_models() {
        let ids = [
            "Players/Alex",
            "Players/Alex (Minimal)",
            "Custom/Wolf",
            "Mobs/Wolf",
        ]
        .map(String::from);
        let choices = super::model_filter_choices(ids.iter().collect());
        let labels = choices
            .iter()
            .map(|(_, label)| label.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            labels,
            ["Alex", "Alex (Minimal)", "Wolf · Custom", "Wolf · Mobs"]
        );
    }

    #[test]
    fn model_filter_keeps_folders_and_combines_with_search_and_name_order() {
        let entries = [
            entry("Skins/Sub", 1, true),
            entry("Skins/Pup.png", 1, false),
            entry("Skins/Pup 2.png", 1, false),
            entry("Skins/Sub/Pup 3.png", 2, false),
        ];
        let mut models = HashMap::from([
            (entries[1].path.as_path(), "Mobs/Wolf".to_owned()),
            (entries[2].path.as_path(), "Players/Alex".to_owned()),
        ]);
        let filtered = |query, models: &_| {
            gallery_visible_items(
                &entries,
                Path::new("Skins"),
                query,
                GallerySort::NameDesc,
                Some("Mobs/Wolf"),
                models,
            )
        };
        let (folders, skins) = filtered("", &models);
        assert_eq!(folders[0].name, "Sub");
        assert_eq!(
            skins.iter().map(|e| &e.name[..]).collect::<Vec<_>>(),
            ["Pup"]
        );
        models.insert(entries[3].path.as_path(), "Mobs/Wolf".to_owned());
        let (_, skins) = filtered("pup", &models);
        assert_eq!(
            skins.iter().map(|e| &e.name[..]).collect::<Vec<_>>(),
            ["Pup 3", "Pup"]
        );
        assert_eq!(GallerySort::NameAsc.next().next(), GallerySort::NameAsc);
    }

    #[test]
    fn drop_validation_blocks_dropping_folder_into_itself_or_descendant() {
        assert!(!can_drop_onto(
            &[PathBuf::from("Skins/PvP")],
            Path::new("Skins/PvP")
        ));
        assert!(!can_drop_onto(
            &[PathBuf::from("Skins/PvP")],
            Path::new("Skins/PvP/Ranked")
        ));
        assert!(can_drop_onto(
            &[PathBuf::from("Skins/PvP")],
            Path::new("Skins/Roleplay")
        ));
    }
}
