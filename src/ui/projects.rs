mod layers;
use super::*;
use crate::panels::{DraggedPath, FileDialog};
use anyhow::{Context as _, ensure};
use gpui_kit::component::menu::ContextMenuExt;
use layers::{LayerCommand, LayerSelection};
use mcskin_editor::{
    DocId, RgbaImage,
    project::{Content, Overlay, Project},
};
use std::{path::Path, sync::Arc};

#[derive(Default, Clone, Copy, PartialEq)]
pub(super) enum Page {
    Library,
    #[default]
    Layers,
    Presets,
    Notes,
}

#[derive(Default, Clone, Copy, PartialEq)]
pub(super) enum NoteTool {
    #[default]
    Pen,
    Erase,
    Text,
    Move,
}

impl NoteTool {
    pub(super) fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::Pen => ("note-ink", "Draw a note"),
            Self::Erase => ("eraser", "Erase a stroke"),
            Self::Text => ("rename", "Text note"),
            Self::Move => ("move-axis", "Move note or reference"),
        }
    }
}

#[derive(Default)]
pub(super) struct ProjectUi {
    id: Option<DocId>,
    pub page: Page,
    pub keep_sheet: bool,
    pub tool: NoteTool,
    layers: LayerSelection,
    pub selected: Option<usize>,
    pub draft: Option<Overlay>,
    thumbnails: Vec<(std::sync::Weak<RgbaImage>, Arc<RenderImage>)>,
}

#[derive(Clone)]
enum ProjectAction {
    Layer(usize),
    Drawing(usize),
    Preset(Option<usize>),
    Text([f32; 2]),
    EditText(usize),
    DeleteLayer(usize),
    Merge(BTreeSet<u64>),
    UpdatePreset(usize),
    DeletePreset(usize),
    DeleteOverlay(usize),
}

#[derive(Clone)]
pub(crate) struct ProjectPrompt {
    pub title: &'static str,
    pub value: String,
    id: DocId,
    revision: u64,
    action: ProjectAction,
}

impl ProjectPrompt {
    pub(crate) fn confirmation(&self) -> Option<&'static str> {
        match self.action {
            ProjectAction::DeleteLayer(_)
            | ProjectAction::DeletePreset(_)
            | ProjectAction::DeleteOverlay(_) => Some("Delete"),
            ProjectAction::Merge(_) => Some("Merge"),
            ProjectAction::UpdatePreset(_) => Some("Update"),
            _ => None,
        }
    }
}

#[derive(Clone)]
struct DragLayer {
    doc: DocId,
    layer: u64,
    name: String,
}

impl Render for DragLayer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(cx.theme().background)
            .child(self.name.clone())
    }
}

impl EditorWindow {
    pub(super) fn sync_project_ui(&mut self) {
        let id = self.app.active.filter(|_| self.app.project().is_some());
        if id != self.project_ui.id {
            let thumbnails = std::mem::take(&mut self.project_ui.thumbnails);
            self.project_ui = ProjectUi {
                id,
                thumbnails,
                ..Default::default()
            };
        }
        if let Some(project) = self.app.project() {
            self.project_ui.layers.sync(project);
        }
    }

    pub(super) fn update_layer_thumbnails(&mut self, window: &mut Window) {
        let cache = &mut self.project_ui.thumbnails;
        let mut count = 0;
        let images = self.app.project().into_iter().flat_map(|p| {
            p.layers
                .iter()
                .map(|l| &l.pixels)
                .chain(p.overlays.iter().filter_map(|o| {
                    if let Content::Reference { image, .. } = &o.content {
                        Some(image)
                    } else {
                        None
                    }
                }))
        });
        for (index, pixels) in images.enumerate() {
            count += 1;
            // A weak reference does not pin pixels in memory and is invalidated
            // automatically on the first Arc::make_mut in a paint stroke.
            let key = Arc::downgrade(pixels);
            if cache.get(index).is_some_and(|cached| cached.0.ptr_eq(&key)) {
                continue;
            }
            let mut bitmap = sheet::background(
                [32, 32],
                [0; 4],
                Some([[133, 130, 125, 255], [162, 160, 156, 255]]),
            );
            let (w, h) = pixels.dimensions();
            let fit = 32. / w.max(h) as f32;
            let [w, h] = [w as f32 * fit, h as f32 * fit];
            sheet::composite_bgra(
                &mut bitmap,
                [(32. - w) / 2., (32. - h) / 2., w, h],
                pixels,
                None,
            );
            let thumb = Arc::new(RenderImage::new(vec![image::Frame::new(bitmap)]));
            if let Some(old) = cache.get_mut(index) {
                let _ = window.drop_image(std::mem::replace(old, (key, thumb)).1);
            } else {
                cache.push((key, thumb));
            }
        }
        for (_, thumb) in cache.drain(count..) {
            let _ = window.drop_image(thumb);
        }
    }

    pub(super) fn notes_mode(&self) -> bool {
        self.project_ui.page == Page::Notes && self.app.project().is_some()
    }

    pub(super) fn leave_notes(&mut self) {
        if self.notes_mode() {
            self.project_ui.page = Page::Layers;
            self.project_ui.draft = None;
        }
    }

    pub(super) fn project_edit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Project)) {
        if let Some(id) = self.app.active {
            let result = self.app.editor.edit_project(id, f);
            self.report(result.map_err(Into::into));
            self.changed(cx);
        }
    }

    pub(crate) fn drop_project_images(
        &mut self,
        folder: &Path,
        paths: &[PathBuf],
        references: bool,
        cx: &mut Context<Self>,
    ) {
        let result = self.app.add_project_images(folder, paths, references);
        if result.is_ok() {
            self.gallery_open = false;
            self.sync_project_ui();
            if references {
                self.project_ui.page = Page::Notes;
                self.project_ui.keep_sheet = true;
                self.project_ui.tool = NoteTool::Move;
                self.project_ui.selected = self
                    .app
                    .project()
                    .and_then(|p| p.overlays.len().checked_sub(1));
                self.viewport.reset_sheet();
            } else {
                self.project_ui.page = Page::Layers;
            }
        }
        self.report(result);
        self.changed(cx);
    }

    fn choose_project_images(&self, references: bool, cx: &mut Context<Self>) {
        let folder = self.app.skin().unwrap().path.clone();
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(
                self.app
                    .tr(if references {
                        "Add references"
                    } else {
                        "Import PNG layers"
                    })
                    .into(),
            ),
        });
        cx.spawn(async move |this, cx| {
            let result: Result<Option<Vec<PathBuf>>> = async { picker.await? }.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(Some(paths)) => this.drop_project_images(&folder, &paths, references, cx),
                Err(err) => {
                    this.report(Err(err));
                    cx.notify();
                }
                _ => {}
            });
        })
        .detach();
    }

    pub(super) fn new_text_note(&mut self, at: [f32; 2], w: &mut Window, cx: &mut Context<Self>) {
        self.project_prompt(ProjectAction::Text(at), w, cx);
    }

    fn project_prompt(&mut self, action: ProjectAction, w: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.app.project() else { return };
        let (title, value) = match action {
            ProjectAction::Layer(i) => ("Rename layer", p.layers[i].name.clone()),
            ProjectAction::Drawing(i) => ("Rename drawing layer", self.overlay_label(p, i)),
            ProjectAction::Preset(None) => ("Save layer order and visibility", String::new()),
            ProjectAction::Preset(Some(i)) => ("Rename preset", p.presets[i].name.clone()),
            ProjectAction::Text(_) => ("Text note", String::new()),
            ProjectAction::EditText(i) => {
                let Content::Text { text, .. } = &p.overlays[i].content else {
                    return;
                };
                ("Edit text", text.clone())
            }
            ProjectAction::DeleteLayer(i) => {
                let layer = &p.layers[i];
                let mut detail = layer.name.clone();
                let affected = p
                    .presets
                    .iter()
                    .filter(|preset| preset.visible.contains(&layer.id))
                    .map(|preset| preset.name.as_str())
                    .collect::<Vec<_>>();
                if !affected.is_empty() {
                    detail.push_str(&format!(
                        "\n{}\n{}",
                        self.app.tr("This also changes the following presets."),
                        affected.join(", ")
                    ));
                }
                ("Delete this layer?", detail)
            }
            ProjectAction::Merge(ref ids) => {
                if !p.can_merge(ids) {
                    return;
                }
                let mut detail = p
                    .layers
                    .iter()
                    .filter(|l| ids.contains(&l.id))
                    .map(|l| l.name.as_str())
                    .collect::<Vec<_>>()
                    .join(" + ");
                detail.push('\n');
                detail.push_str(&self.app.tr(if p.merge_needs_sources(ids) {
                    "Some presets need the original layers. They will stay hidden in the current stack alongside a merged copy."
                } else {
                    "The selected layers will become one in the project and its presets."
                }));
                if !p
                    .visible_ids()
                    .iter()
                    .skip_while(|id| !ids.contains(id))
                    .take(ids.len())
                    .all(|id| ids.contains(id))
                {
                    detail.push('\n');
                    detail.push_str(&self.app.tr("The result goes at the lowest selected layer. Layers in between will appear above it."));
                }
                ("Merge selected layers?", detail)
            }
            ProjectAction::UpdatePreset(i) => (
                "Update layer order and visibility?",
                p.presets[i].name.clone(),
            ),
            ProjectAction::DeletePreset(i) => ("Delete this preset?", p.presets[i].name.clone()),
            ProjectAction::DeleteOverlay(i) => {
                let title = match p.overlays[i].content {
                    Content::Reference { .. } => "Remove this reference?",
                    Content::Text { .. } => "Delete this text note?",
                    _ => "Delete this drawing and all its strokes?",
                };
                (title, self.overlay_label(p, i))
            }
        };
        let id = self.app.active.unwrap();
        let revision = self.app.editor.document(id).unwrap().revision();
        self.begin_dialog(
            FileDialog::Project(ProjectPrompt {
                id,
                revision,
                action,
                title,
                value,
            }),
            w,
            cx,
        );
    }

    pub(crate) fn submit_project_prompt(
        &mut self,
        prompt: ProjectPrompt,
        value: String,
    ) -> Result<()> {
        ensure!(
            prompt.confirmation().is_some() || !value.is_empty(),
            "Enter a value"
        );
        ensure!(
            self.app.active == Some(prompt.id)
                && self
                    .app
                    .editor
                    .document(prompt.id)
                    .is_some_and(|d| d.revision() == prompt.revision),
            "The project changed. Close this dialog and try again"
        );
        let p = self.app.project().context("Project closed")?;
        if let ProjectAction::Preset(index) = prompt.action {
            ensure!(
                !p.presets
                    .iter()
                    .enumerate()
                    .any(|(i, v)| Some(i) != index && v.name == value),
                "A preset with this name already exists"
            );
        }
        let color = self.options.color;
        self.app
            .editor
            .edit_project(prompt.id, |p| match prompt.action {
                ProjectAction::DeleteLayer(i) => p.remove_layer(i),
                ProjectAction::Merge(ids) => p.merge_layers(&ids),
                ProjectAction::UpdatePreset(i) => {
                    p.presets[i] = p.preset(p.presets[i].name.clone())
                }
                ProjectAction::DeletePreset(i) => {
                    p.presets.remove(i);
                }
                ProjectAction::DeleteOverlay(i) => {
                    p.overlays.remove(i);
                    self.project_ui.selected = self
                        .project_ui
                        .selected
                        .filter(|&selected| selected != i)
                        .map(|selected| if selected > i { selected - 1 } else { selected });
                }
                ProjectAction::Layer(i) => p.layers[i].name = value,
                ProjectAction::Drawing(i) => {
                    if let Content::Drawing { name, .. } = &mut p.overlays[i].content {
                        *name = value;
                    }
                }
                ProjectAction::Preset(Some(i)) => p.presets[i].name = value,
                ProjectAction::Preset(None) => p.presets.push(p.preset(value)),
                ProjectAction::Text(position) => {
                    p.show_overlays = true;
                    self.project_ui.selected = Some(p.overlays.len());
                    p.overlays.push(Overlay {
                        visible: true,
                        position,
                        scale: 1.,
                        content: Content::Text { text: value, color },
                    });
                    self.project_ui.tool = NoteTool::Move;
                }
                ProjectAction::EditText(i) => {
                    if let Content::Text { text, .. } = &mut p.overlays[i].content {
                        *text = value;
                    }
                }
            })?;
        Ok(())
    }

    pub(super) fn project_sidebar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let page = self.project_ui.page;
        let mut tabs = chrome::segmented(true, cx);
        for (i, (item, label)) in [
            (Page::Layers, "Layers"),
            (Page::Presets, "Presets"),
            (Page::Notes, "Notes"),
        ]
        .into_iter()
        .enumerate()
        {
            let label = self.app.tr(label);
            tabs = tabs.child(
                chrome::segment(("project-page", i), page == item, false, true, cx)
                    .accessibility_label(label.clone())
                    .child(label)
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.project_ui.page = item;
                        this.project_ui.keep_sheet |= item == Page::Notes;
                        this.focus.focus(w, cx);
                        this.changed(cx);
                    })),
            );
        }
        let header = div()
            .flex()
            .items_center()
            .px_1()
            .py_1()
            .gap_1()
            .flex_shrink_0()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                self.icon_button(
                    "project-files",
                    "folder",
                    "Skin library",
                    page == Page::Library,
                    false,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.project_ui.page = if this.project_ui.page == Page::Library {
                        Page::Layers
                    } else {
                        Page::Library
                    };
                    this.changed(cx);
                })),
            )
            .child(tabs)
            .when(page != Page::Library, |header| {
                let p = self.app.project().unwrap();
                header.when(!p.overlays.is_empty() || page == Page::Notes, |header| {
                    header.child(div().flex_1()).child(
                        self.icon_button(
                            "toggle-notes",
                            eye(p.show_overlays),
                            "Show notes and references",
                            false,
                            false,
                            cx,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.project_edit(cx, |p| p.show_overlays ^= true)
                        })),
                    )
                })
            });
        let body = if page == Page::Library {
            self.explorer(window, cx)
        } else {
            let p = self.app.project().unwrap();
            let (tools, rows) = match page {
                Page::Layers => self.layer_list(p, cx),
                Page::Presets => self.preset_list(p, cx),
                Page::Notes => self.note_list(p, cx),
                _ => unreachable!(),
            };
            let dest = self.app.skin().unwrap().path.clone();
            let target = dest.clone();
            let bg = cx.theme().drop_target;
            div()
                .id("project-body")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .p_1()
                .child(tools)
                .child(
                    div()
                        .id("project-items")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(rows),
                )
                .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(bg))
                .drag_over::<DraggedPath>(move |s, _, _, _| s.bg(bg))
                .on_drop(cx.listener(move |this, files: &ExternalPaths, _, cx| {
                    this.drop_project_images(&dest, files.paths(), page == Page::Notes, cx)
                }))
                .on_drop(cx.listener(move |this, file: &DraggedPath, _, cx| {
                    this.drop_project_images(
                        &target,
                        std::slice::from_ref(&file.path),
                        page == Page::Notes,
                        cx,
                    )
                }))
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .text_size(ui_size(chrome::TEXT))
            .child(header)
            .child(body)
            .into_any_element()
    }

    fn layer_list(&self, p: &Project, cx: &Context<Self>) -> (Div, Div) {
        let i = p.active;
        let mut tools = actions()
            .child(
                self.icon_button(
                    "blank-layer",
                    "plus",
                    "New transparent layer",
                    false,
                    false,
                    cx,
                )
                .size(ui_size(26.))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.project_edit(cx, |p| {
                        let (w, h) = p.layers[0].pixels.dimensions();
                        p.add_layer(format!("Layer {}", p.next_id()), RgbaImage::new(w, h))
                    })
                })),
            )
            .child(
                self.icon_button(
                    "import-layers",
                    "import",
                    "Import PNG layers",
                    false,
                    false,
                    cx,
                )
                .size(ui_size(26.))
                .on_click(cx.listener(|this, _, _, cx| this.choose_project_images(false, cx))),
            );
        let selection = &self.project_ui.layers;
        for (key, hint, command) in [
            ("clone", "Duplicate layer", LayerCommand::Duplicate),
            ("arrow-up", "Move layer up", LayerCommand::Up),
            ("arrow-down", "Move layer down", LayerCommand::Down),
            ("delete", "Delete layer", LayerCommand::Delete),
        ] {
            tools = tools.child(
                self.icon_button(key, key, hint, false, !command.enabled(p, selection), cx)
                    .size(ui_size(26.))
                    .on_click(
                        cx.listener(move |this, _, w, cx| this.layer_command(command, w, cx)),
                    ),
            );
        }
        let merge_hint = if selection.ids.len() < 2 {
            if cfg!(target_os = "macos") {
                "Cmd-click to select layers or Shift-click for a range"
            } else {
                "Ctrl-click to select layers or Shift-click for a range"
            }
        } else if !p.can_merge(&selection.ids) {
            "Show all selected layers to merge them"
        } else {
            "Merge selected layers"
        };
        tools = tools
            .child(
                chrome::text_button(
                    "merge-selected",
                    chrome::Look::Outline,
                    self.app.tr("Merge"),
                    !p.can_merge(&selection.ids),
                    cx,
                )
                .tooltip(chrome::tip(self.app.tr(merge_hint).into()))
                .on_click(
                    cx.listener(|this, _, w, cx| this.layer_command(LayerCommand::Merge, w, cx)),
                ),
            )
            .child(div().flex_1())
            .child(
                self.icon_button(
                    "export-project",
                    "download",
                    "Export visible layers as PNG",
                    false,
                    false,
                    cx,
                )
                .size(ui_size(26.))
                .on_click(cx.listener(|this, _, _, cx| this.save_as(cx))),
            );
        let mut list = items();
        let id = self.app.active.unwrap();
        for (index, l) in p.layers.iter().enumerate().rev() {
            let selected = selection.ids.contains(&l.id);
            let accent = cx.theme().primary;
            list = list.child(
                row(selected, cx)
                    .id(("project-layer", l.id))
                    .aria_selected(selected)
                    .aria_label(l.name.clone())
                    .child(
                        self.icon_button(
                            ("visibility", index),
                            eye(l.visible),
                            "Toggle layer",
                            false,
                            false,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.project_edit(cx, |p| p.toggle(index));
                        })),
                    )
                    .child(
                        img(self.project_ui.thumbnails[index].1.clone())
                            .size(ui_size(26.))
                            .rounded_sm()
                            .mr_2(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .when(!l.visible, |s| s.opacity(0.5))
                            .child(l.name.clone()),
                    )
                    .when(i == index, |s| {
                        s.child(
                            self.icon_button(
                                "rename-layer",
                                "rename",
                                "Rename layer",
                                false,
                                false,
                                cx,
                            )
                            .on_click(cx.listener(
                                move |this, _, w, cx| {
                                    cx.stop_propagation();
                                    this.project_prompt(ProjectAction::Layer(i), w, cx);
                                },
                            )),
                        )
                    })
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, _, _, cx| {
                            this.select_project_layer(index, None, cx);
                        }),
                    )
                    .on_click(cx.listener(move |this, e: &ClickEvent, w, cx| {
                        let modifiers = e.modifiers();
                        this.select_project_layer(index, Some(modifiers), cx);
                        this.focus.focus(w, cx);
                        if e.click_count() >= 2
                            && !modifiers.shift
                            && !modifiers.control
                            && !modifiers.platform
                        {
                            this.project_prompt(ProjectAction::Layer(index), w, cx);
                        }
                    }))
                    .on_drag(
                        DragLayer {
                            doc: id,
                            layer: l.id,
                            name: l.name.clone(),
                        },
                        |layer, _, _, cx| cx.new(|_| layer.clone()),
                    )
                    .drag_over::<DragLayer>(move |s, _, _, _| s.border_b_2().border_color(accent))
                    .on_drop(cx.listener(move |this, src: &DragLayer, _, cx| {
                        if src.doc == id
                            && this.app.active == Some(id)
                            && let Some(from) = this
                                .app
                                .project()
                                .and_then(|p| p.layers.iter().position(|l| l.id == src.layer))
                            && from != index
                        {
                            this.project_edit(cx, |p| p.move_layer(from, index));
                        }
                    }))
                    .context_menu(self.layer_menu(id, l.id, cx)),
            );
        }
        list = list.child(hint(self.app.tr(merge_hint), cx)).child(hint(
            self.app.tr(if p.layers[i].visible {
                "Drop a PNG here to add a layer"
            } else {
                "Show the selected layer to paint"
            }),
            cx,
        ));
        (tools, list)
    }

    fn preset_list(&self, p: &Project, cx: &Context<Self>) -> (Div, Div) {
        let tools = actions()
            .child(
                chrome::text_button(
                    "new-preset",
                    chrome::Look::Outline,
                    self.app.tr("Save as preset…"),
                    false,
                    cx,
                )
                .on_click(cx.listener(|this, _, w, cx| {
                    this.project_prompt(ProjectAction::Preset(None), w, cx)
                })),
            )
            .child(div().flex_1())
            .child(
                self.icon_button(
                    "export-preset",
                    "download",
                    "Export visible layers as PNG",
                    false,
                    false,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| this.save_as(cx))),
            );
        let mut list = items();
        for (i, preset) in p.presets.iter().enumerate() {
            let active = preset.matches(p);
            list = list.child(
                row(active, cx)
                    .id(("preset", i))
                    .pl_2()
                    .gap_1()
                    .aria_label(preset.name.clone())
                    .child(self.glyph(
                        if active { "check" } else { "project" },
                        cx.theme().muted_foreground,
                        14.,
                    ))
                    .child(div().flex_1().truncate().child(preset.name.clone()))
                    .child(
                        self.icon_button(
                            ("update-preset", i),
                            "save",
                            "Update layer order and visibility",
                            false,
                            active && preset.order.len() == p.layers.len(),
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            this.project_prompt(ProjectAction::UpdatePreset(i), w, cx);
                        })),
                    )
                    .child(
                        self.icon_button(
                            ("rename-preset", i),
                            "rename",
                            "Rename preset",
                            false,
                            false,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            this.project_prompt(ProjectAction::Preset(Some(i)), w, cx);
                        })),
                    )
                    .child(
                        self.icon_button(
                            ("remove-preset", i),
                            "delete",
                            "Delete preset",
                            false,
                            false,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            this.project_prompt(ProjectAction::DeletePreset(i), w, cx);
                        })),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !active {
                            this.project_edit(cx, |p| p.apply_preset(i));
                        }
                    })),
            );
        }
        let tip = self.app.tr(
            "Each preset remembers layer order and visibility. Editing a shared layer changes every preset that uses it.",
        );
        (tools, list.child(hint(tip, cx)))
    }

    fn overlay_label(&self, p: &Project, i: usize) -> String {
        match &p.overlays[i].content {
            Content::Text { text, .. } => text.clone(),
            Content::Reference { name, .. } => name.clone(),
            Content::Drawing { name, .. } if !name.is_empty() => name.clone(),
            _ => {
                let number = p.overlays[..i]
                    .iter()
                    .filter(|o| matches!(o.content, Content::Drawing { .. }))
                    .count()
                    + 1;
                format!("{} {number}", self.app.tr("Drawing"))
            }
        }
    }

    pub(super) fn drawing_target(&self, p: &Project) -> Option<usize> {
        self.project_ui
            .selected
            .filter(|&i| {
                p.overlays
                    .get(i)
                    .is_some_and(|o| matches!(o.content, Content::Drawing { .. }))
            })
            .or_else(|| {
                p.overlays
                    .iter()
                    .rposition(|o| o.visible && matches!(o.content, Content::Drawing { .. }))
            })
    }

    pub(super) fn drawing_name(&self, p: &Project) -> String {
        let base = self.app.tr("Drawing");
        let names = p
            .overlays
            .iter()
            .enumerate()
            .filter(|(_, o)| matches!(o.content, Content::Drawing { .. }))
            .map(|(i, _)| self.overlay_label(p, i))
            .collect::<std::collections::HashSet<_>>();
        (1..)
            .map(|n| format!("{base} {n}"))
            .find(|name| !names.contains(name))
            .unwrap()
    }

    fn note_list(&self, p: &Project, cx: &Context<Self>) -> (Div, Div) {
        let mut tools = actions();
        for tool in [
            NoteTool::Pen,
            NoteTool::Erase,
            NoteTool::Text,
            NoteTool::Move,
        ] {
            let (key, tip) = tool.label();
            tools = tools.child(
                self.icon_button(
                    format!("note-tool-{key}"),
                    key,
                    tip,
                    self.project_ui.tool == tool,
                    false,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.project_ui.tool = tool;
                    if matches!(tool, NoteTool::Pen | NoteTool::Erase) {
                        this.project_ui.selected =
                            this.app.project().and_then(|p| this.drawing_target(p));
                    }
                    this.changed(cx);
                })),
            );
        }
        let selected = match self.project_ui.tool {
            NoteTool::Pen | NoteTool::Erase => self.drawing_target(p),
            _ => self.project_ui.selected,
        };
        if let Some(i) = selected
            && let Some(item) = p.overlays.get(i)
        {
            let scale = self
                .project_ui
                .draft
                .as_ref()
                .filter(|draft| matches!(draft.content, Content::Reference { .. }))
                .map_or(item.scale, |draft| draft.scale);
            let scale_button = |key, factor: f32, tip, disabled| {
                self.icon_button(format!("scale-note-{key}"), key, tip, false, disabled, cx)
                    .size(ui_size(24.))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.project_edit(cx, |p| {
                            let item = &mut p.overlays[i];
                            item.scale = (item.scale * factor).clamp(0.1, 10.);
                        })
                    }))
            };
            tools = tools
                .child(div().flex_1())
                .child(chrome::divider(cx))
                .child(scale_button(
                    "minus",
                    0.8,
                    "Scale down selected item",
                    scale <= 0.1,
                ))
                .child(
                    div()
                        .w(ui_size(43.))
                        .text_center()
                        .text_size(ui_size(chrome::SMALL_TEXT))
                        .child(format!("{:.0}%", scale * 100.)),
                )
                .child(scale_button(
                    "plus",
                    1.25,
                    "Scale up selected item",
                    scale >= 10.,
                ))
                .child(chrome::divider(cx));
        }
        tools = tools.child(div().flex_1()).child(
            self.icon_button(
                "center-notes",
                "reset",
                "Reset sheet view",
                false,
                false,
                cx,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.viewport.reset_sheet();
                this.changed(cx);
            })),
        );
        let tip = match self.project_ui.tool {
            _ if !p.show_overlays => "Notes and references are hidden",
            NoteTool::Pen | NoteTool::Erase if selected.is_some_and(|i| !p.overlays[i].visible) => {
                "Show the selected drawing layer to edit it"
            }
            NoteTool::Pen => "Draw on the sheet. Each stroke can be undone separately.",
            NoteTool::Erase => "Click a stroke on the selected drawing layer to erase it.",
            NoteTool::Text => "Click the sheet to place text",
            NoteTool::Move => {
                "Drag to move. Drag the lower-right corner of a selected reference to resize it."
            }
        };
        let mut list = items().child(chrome::rule(cx));
        let heading = |title: &str| {
            div()
                .flex()
                .items_center()
                .pl_2()
                .pt_1()
                .min_h(ui_size(30.))
                .child(chrome::section_title(self.app.tr(title)))
                .child(div().flex_1())
        };
        list = list.child(
            heading("Annotations").child(
                self.icon_button("new-drawing", "plus", "New drawing layer", false, false, cx)
                    .on_click(cx.listener(|this, _, _, cx| {
                        let p = this.app.project().unwrap();
                        let name = this.drawing_name(p);
                        this.project_ui.selected = Some(p.overlays.len());
                        this.project_ui.tool = NoteTool::Pen;
                        this.project_edit(cx, |p| {
                            p.show_overlays = true;
                            p.overlays.push(Overlay::drawing(name));
                        });
                    })),
            ),
        );
        let mut references = Vec::new();
        let mut thumbs = self.project_ui.thumbnails[p.layers.len()..].iter().rev();
        for (i, item) in p.overlays.iter().enumerate().rev() {
            let active = selected == Some(i);
            let label = self.overlay_label(p, i);
            let is_drawing = matches!(item.content, Content::Drawing { .. });
            let icon = match &item.content {
                Content::Reference { .. } => img(thumbs.next().unwrap().1.clone())
                    .size(ui_size(26.))
                    .rounded_sm()
                    .into_any_element(),
                Content::Text { color, .. } => div()
                    .size(ui_size(14.))
                    .rounded_sm()
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(rgba(u32::from_be_bytes(*color)))
                    .into_any_element(),
                _ => self
                    .glyph("note-ink", cx.theme().muted_foreground, 15.)
                    .into_any_element(),
            };
            let edit = match &item.content {
                Content::Drawing { .. } => {
                    Some((ProjectAction::Drawing(i), "Rename drawing layer"))
                }
                Content::Text { .. } => Some((ProjectAction::EditText(i), "Edit text")),
                _ => None,
            };
            let mut entry = row(active, cx)
                .id(("overlay", i))
                .aria_label(label.clone())
                .gap_1()
                .child(
                    self.icon_button(
                        ("show-overlay", i),
                        eye(item.visible),
                        "Toggle visibility",
                        false,
                        false,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.project_edit(cx, |p| p.overlays[i].visible ^= true);
                    })),
                )
                .child(icon)
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .when(!item.visible, |s| s.opacity(0.5))
                        .child(label),
                );
            if let Some((field, title)) = edit.clone() {
                entry = entry.child(
                    self.icon_button(("edit-note", i), "rename", title, false, false, cx)
                        .on_click(cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            this.project_prompt(field.clone(), w, cx);
                        })),
                );
            }
            let entry = entry
                .child(
                    self.icon_button(
                        ("delete-overlay", i),
                        "delete",
                        "Remove item",
                        false,
                        false,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, w, cx| {
                        cx.stop_propagation();
                        this.project_prompt(ProjectAction::DeleteOverlay(i), w, cx);
                    })),
                )
                .on_click(cx.listener(move |this, e: &ClickEvent, w, cx| {
                    this.project_ui.selected = Some(i);
                    if !is_drawing {
                        this.project_ui.tool = NoteTool::Move;
                    } else if this.project_ui.tool == NoteTool::Text {
                        this.project_ui.tool = NoteTool::Pen;
                    }
                    if e.click_count() >= 2
                        && let Some((field, _)) = &edit
                    {
                        this.project_prompt(field.clone(), w, cx);
                    }
                    this.changed(cx);
                }));
            match item.content {
                Content::Reference { .. } => references.push(entry),
                _ => list = list.child(entry),
            }
        }
        list = list.child(chrome::rule(cx)).child(
            heading("References").child(
                self.icon_button("reference", "image", "Add references", false, false, cx)
                    .on_click(cx.listener(|this, _, _, cx| this.choose_project_images(true, cx))),
            ),
        );
        if references.is_empty() {
            list = list.child(hint(self.app.tr("Drop a reference image here"), cx));
        }
        (
            tools,
            list.children(references).child(hint(self.app.tr(tip), cx)),
        )
    }
}

fn eye(visible: bool) -> &'static str {
    if visible { "eye" } else { "eye-off" }
}
fn actions() -> Div {
    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .flex_wrap()
        .pb_1()
}
fn items() -> Div {
    div().flex().flex_col().gap(px(2.))
}
fn row(selected: bool, cx: &App) -> Div {
    let hover = chrome::hover_fill(cx.theme());
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .h(ui_size(34.))
        .pr_1()
        .rounded(ui_size(chrome::RADIUS))
        .cursor_pointer()
        .when(selected, |s| {
            s.bg(chrome::pressed_fill(cx.theme()))
                .font_weight(FontWeight::MEDIUM)
        })
        .when(!selected, |s| s.hover(move |s| s.bg(hover)))
}
fn hint(text: String, cx: &App) -> Div {
    div()
        .px_2()
        .py_1()
        .text_size(ui_size(chrome::SMALL_TEXT))
        .text_color(cx.theme().muted_foreground)
        .child(text)
}
