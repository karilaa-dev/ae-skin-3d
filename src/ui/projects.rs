use super::*;
use crate::panels::{DraggedPath, FileDialog};
use anyhow::{Context as _, ensure};
use mcskin_editor::{
    DocId, RgbaImage,
    project::{Content, Overlay, Preset, Project},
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
    Text,
    Move,
}

#[derive(Default)]
pub(super) struct ProjectUi {
    id: Option<DocId>,
    pub page: Page,
    pub keep_sheet: bool,
    pub tool: NoteTool,
    pub selected: Option<usize>,
    pub draft: Option<Overlay>,
    thumbnails: Vec<(std::sync::Weak<RgbaImage>, Arc<RenderImage>)>,
}

#[derive(Clone)]
enum Field {
    Layer(usize),
    Preset(Option<usize>),
    Text([f32; 2]),
    EditText(usize),
}

#[derive(Clone)]
pub(crate) struct ProjectPrompt {
    pub title: &'static str,
    pub value: String,
    id: DocId,
    revision: u64,
    field: Field,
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
    }

    pub(super) fn update_layer_thumbnails(&mut self, window: &mut Window) {
        let cache = &mut self.project_ui.thumbnails;
        let layers = self.app.project().map_or(&[][..], |p| p.layers.as_slice());
        for (_, thumb) in cache.drain(layers.len().min(cache.len())..) {
            let _ = window.drop_image(thumb);
        }
        for (index, layer) in layers.iter().enumerate() {
            // A weak reference does not pin pixels in memory and is invalidated
            // automatically on the first Arc::make_mut in a paint stroke.
            let key = Arc::downgrade(&layer.pixels);
            if cache.get(index).is_some_and(|cached| cached.0.ptr_eq(&key)) {
                continue;
            }
            let mut bitmap = sheet::background(
                [32, 32],
                [0; 4],
                Some([[133, 130, 125, 255], [162, 160, 156, 255]]),
            );
            let (w, h) = layer.pixels.dimensions();
            let fit = 32. / w.max(h) as f32;
            let [w, h] = [w as f32 * fit, h as f32 * fit];
            sheet::composite_bgra(
                &mut bitmap,
                [(32. - w) / 2., (32. - h) / 2., w, h],
                &layer.pixels,
                None,
            );
            let thumb = Arc::new(RenderImage::new(vec![image::Frame::new(bitmap)]));
            if let Some(old) = cache.get_mut(index) {
                let _ = window.drop_image(std::mem::replace(old, (key, thumb)).1);
            } else {
                cache.push((key, thumb));
            }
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
        self.project_prompt(Field::Text(at), w, cx);
    }

    fn project_prompt(&mut self, field: Field, w: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.app.project() else { return };
        let (title, value) = match field {
            Field::Layer(i) => ("Rename layer", p.layers[i].name.clone()),
            Field::Preset(None) => ("Save visible layers as preset", String::new()),
            Field::Preset(Some(i)) => ("Rename preset", p.presets[i].name.clone()),
            Field::Text(_) => ("Text note", String::new()),
            Field::EditText(i) => {
                let Content::Text { text, .. } = &p.overlays[i].content else {
                    return;
                };
                ("Edit text", text.clone())
            }
        };
        let id = self.app.active.unwrap();
        let revision = self.app.editor.document(id).unwrap().revision();
        self.begin_dialog(
            FileDialog::Project(ProjectPrompt {
                id,
                revision,
                field,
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
        ensure!(!value.is_empty(), "Enter a value");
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
        if let Field::Preset(index) = prompt.field {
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
            .edit_project(prompt.id, |p| match prompt.field {
                Field::Layer(i) => p.layers[i].name = value,
                Field::Preset(Some(i)) => p.presets[i].name = value,
                Field::Preset(None) => p.presets.push(Preset {
                    name: value,
                    visible: p.visible_ids(),
                }),
                Field::Text(position) => {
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
                Field::EditText(i) => {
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
            .when(page == Page::Layers || page == Page::Presets, |header| {
                let p = self.app.project().unwrap();
                header.when(!p.overlays.is_empty(), |header| {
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
                .on_click(cx.listener(|this, _, _, cx| this.choose_project_images(false, cx))),
            );
        for (key, hint, to) in [
            ("arrow-up", "Move layer up", i + 1),
            ("arrow-down", "Move layer down", i.wrapping_sub(1)),
        ] {
            tools = tools.child(
                self.icon_button(key, key, hint, false, to >= p.layers.len(), cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.project_edit(cx, |p| p.move_layer(i, to))
                    })),
            );
        }
        tools = tools
            .child(
                self.icon_button("rename-layer", "rename", "Rename layer", false, false, cx)
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.project_prompt(Field::Layer(i), w, cx)
                    })),
            )
            .child(
                self.icon_button(
                    "delete-layer",
                    "delete",
                    "Delete layer",
                    false,
                    p.layers.len() == 1,
                    cx,
                )
                .on_click(
                    cx.listener(move |this, _, _, cx| this.project_edit(cx, |p| p.remove_layer(i))),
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
                .on_click(cx.listener(|this, _, _, cx| this.save_as(cx))),
            );
        let mut list = items();
        let id = self.app.active.unwrap();
        for (index, l) in p.layers.iter().enumerate().rev() {
            let selected = i == index;
            let accent = cx.theme().primary;
            list = list.child(
                row(selected, cx)
                    .id(("project-layer", index))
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
                    .when(selected, |s| s.child(self.glyph("pencil", accent, 13.)))
                    .on_click(cx.listener(move |this, e: &ClickEvent, w, cx| {
                        this.app.editor.select_layer(id, index);
                        this.focus.focus(w, cx);
                        if e.click_count() >= 2 {
                            this.project_prompt(Field::Layer(index), w, cx);
                        }
                        this.changed(cx);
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
                    })),
            );
        }
        list = list.child(hint(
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
                .on_click(
                    cx.listener(|this, _, w, cx| this.project_prompt(Field::Preset(None), w, cx)),
                ),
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
        let visible = p.visible_ids();
        for (i, preset) in p.presets.iter().enumerate() {
            let active = visible.len() == preset.visible.len()
                && visible.iter().all(|id| preset.visible.contains(id));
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
                            "Update with visible layers",
                            false,
                            active,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.project_edit(cx, |p| p.presets[i].visible = p.visible_ids());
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
                            this.project_prompt(Field::Preset(Some(i)), w, cx);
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
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.project_edit(cx, |p| {
                                p.presets.remove(i);
                            });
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
            "Presets share layers. Saving the project writes a PNG for each preset in presets/.",
        );
        (tools, list.child(hint(tip, cx)))
    }

    fn note_list(&self, p: &Project, cx: &Context<Self>) -> (Div, Div) {
        let mut tools = actions();
        for (tool, key, tip) in [
            (NoteTool::Pen, "pencil", "Draw a note"),
            (NoteTool::Text, "rename", "Text note"),
            (NoteTool::Move, "move-axis", "Move note or reference"),
        ] {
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
                    this.changed(cx);
                })),
            );
        }
        tools = tools
            .child(
                self.icon_button("reference", "image", "Add references", false, false, cx)
                    .on_click(cx.listener(|this, _, _, cx| this.choose_project_images(true, cx))),
            )
            .child(div().flex_1())
            .child(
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
            )
            .child(
                self.icon_button(
                    "show-notes",
                    eye(p.show_overlays),
                    "Show notes and references",
                    p.show_overlays,
                    false,
                    cx,
                )
                .on_click(
                    cx.listener(|this, _, _, cx| {
                        this.project_edit(cx, |p| p.show_overlays ^= true)
                    }),
                ),
            );
        let mut list = items();
        let tip = match self.project_ui.tool {
            _ if !p.show_overlays => "Notes and references are hidden",
            NoteTool::Pen => "Draw on the sheet. Drop an image here for reference.",
            NoteTool::Text => "Click the sheet to place text",
            NoteTool::Move => "Select an item and drag on the sheet to move it",
        };
        list = list.child(hint(self.app.tr(tip), cx));
        for (i, item) in p.overlays.iter().enumerate().rev() {
            let selected = self.project_ui.selected == Some(i);
            let (icon, label) = match &item.content {
                Content::Ink { .. } => ("pencil", format!("{} {}", self.app.tr("Drawing"), i + 1)),
                Content::Text { text, .. } => ("rename", text.clone()),
                Content::Reference { name, .. } => ("image", name.clone()),
            };
            list = list.child(
                row(selected, cx)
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
                    .child(self.glyph(icon, cx.theme().muted_foreground, 14.))
                    .child(div().flex_1().truncate().child(label))
                    .when(matches!(item.content, Content::Text { .. }), |r| {
                        r.child(
                            self.icon_button(
                                ("edit-note", i),
                                "rename",
                                "Edit text",
                                false,
                                false,
                                cx,
                            )
                            .on_click(cx.listener(
                                move |this, _, w, cx| {
                                    cx.stop_propagation();
                                    this.project_prompt(Field::EditText(i), w, cx);
                                },
                            )),
                        )
                    })
                    .child(
                        self.icon_button(
                            ("delete-overlay", i),
                            "delete",
                            "Remove item",
                            false,
                            false,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.project_ui.selected = None;
                            this.project_edit(cx, |p| {
                                p.overlays.remove(i);
                            });
                        })),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.project_ui.selected = Some(i);
                        this.project_ui.tool = NoteTool::Move;
                        this.changed(cx);
                    })),
            );
            if selected {
                let mut size = actions()
                    .justify_center()
                    .child(format!("{:.0}%", item.scale * 100.));
                for (key, factor, tip) in [("minus", 0.8, "Smaller"), ("plus", 1.25, "Larger")] {
                    size = size.child(
                        self.icon_button(format!("scale-note-{key}"), key, tip, false, false, cx)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.project_edit(cx, |p| {
                                    let item = &mut p.overlays[i];
                                    item.scale = (item.scale * factor).clamp(0.1, 10.);
                                })
                            })),
                    );
                }
                list = list.child(size);
            }
        }
        (tools, list)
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
