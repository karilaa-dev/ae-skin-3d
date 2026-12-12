use super::{chrome::Look, *};
use anyhow::{Context as _, ensure};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use mcskin_editor::{DocId, ResizeMode};

enum Form {
    New {
        project: bool,
        folder: PathBuf,
        model: String,
        model_folder: String,
        dimensions: [u32; 2],
        use_base: bool,
        name: Entity<InputState>,
        filter: Entity<InputState>,
    },
    Resize {
        id: DocId,
        original: (u32, u32),
        width: Entity<InputState>,
        height: Entity<InputState>,
        mode: ResizeMode,
    },
}

pub(super) struct ModelDialog {
    form: Form,
    error: String,
    _subscriptions: Vec<Subscription>,
}

fn default_name(id: &str, project: bool) -> String {
    let kind = if project { "Project" } else { "Skin" };
    format!("New {kind} {}", id.rsplit('/').next().unwrap_or(id))
}

impl EditorWindow {
    pub(crate) fn new_skin_dialog(
        &mut self,
        folder: Option<PathBuf>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let folder = match folder {
            Some(p) => p,
            None => self.app.current_folder()?,
        };
        self.new_document_dialog(folder, false, w, cx)
    }

    pub(crate) fn new_document_dialog(
        &mut self,
        folder: PathBuf,
        project: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let mut model = self
            .app
            .skin()
            .map(|s| s.model.clone())
            .unwrap_or_else(|| "Players/Steve".into());
        if self.app.model(&model).is_err() {
            model = "Players/Steve".into();
        }
        let dimensions = self.app.model(&model)?.texture_size;
        let name = cx.new(|cx| InputState::new(w, cx).default_value(default_name(&model, project)));
        let filter = cx.new(|cx| InputState::new(w, cx).placeholder("Find a model…"));
        let watch = cx.subscribe(&filter, |_, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                cx.notify();
            }
        });
        let submit = cx.subscribe_in(&name, w, |this, _, e: &InputEvent, w, cx| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                this.submit_model_dialog(w, cx);
            }
        });
        name.read(cx).focus_handle(cx).focus(w, cx);
        self.model_dialog = Some(ModelDialog {
            form: Form::New {
                project,
                folder,
                model,
                model_folder: String::new(),
                dimensions,
                use_base: self.app.settings.use_texture_bases,
                name,
                filter,
            },
            error: String::new(),
            _subscriptions: vec![watch, submit],
        });
        cx.notify();
        Ok(())
    }

    pub(super) fn size_dialog(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let id = self.app.active.context("Select a skin first")?;
        ensure!(
            !self.app.documents[&id].read_only,
            "Official capes are read-only"
        );
        let original = self
            .app
            .image()
            .context("Missing skin texture")?
            .dimensions();
        let width = cx.new(|cx| InputState::new(w, cx).default_value(original.0.to_string()));
        let height = cx.new(|cx| InputState::new(w, cx).default_value(original.1.to_string()));
        width.read(cx).focus_handle(cx).focus(w, cx);
        let mut subscriptions = Vec::new();
        for input in [&width, &height] {
            subscriptions.push(cx.subscribe_in(input, w, |this, _, e: &InputEvent, w, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.submit_model_dialog(w, cx);
                }
            }));
        }
        self.model_dialog = Some(ModelDialog {
            form: Form::Resize {
                id,
                original,
                width,
                height,
                mode: ResizeMode::Scale,
            },
            error: String::new(),
            _subscriptions: subscriptions,
        });
        cx.notify();
        Ok(())
    }

    fn browse_new_model(
        &mut self,
        target: model_picker::Target,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = &mut self.model_dialog else {
            return;
        };
        let Form::New {
            project,
            model,
            dimensions,
            model_folder,
            name,
            ..
        } = &mut dialog.form
        else {
            return;
        };
        let Some(id) = target.open(model_folder) else {
            cx.notify();
            return;
        };
        match self.app.model(&id) {
            Ok(new) => {
                if name.read(cx).value().as_ref() == default_name(model, *project) {
                    name.update(cx, |input, cx| {
                        input.set_value(default_name(&id, *project), w, cx)
                    });
                }
                *model = id;
                *dimensions = new.texture_size;
                dialog.error.clear();
            }
            Err(error) => dialog.error = format!("{error:#}"),
        }
        cx.notify();
    }

    pub(super) fn choose_model(
        &mut self,
        model: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let id = self.app.active.context("Select a skin first")?;
        if self.app.documents[&id].model == model {
            return Ok(());
        }
        let Some([width, height]) = self.app.mismatch(model)? else {
            self.app.set_model(model)?;
            self.hidden.clear();
            self.changed(cx);
            return Ok(());
        };
        let (model, filename) = (model.to_owned(), self.title());
        let effect = if self.app.project().is_some() {
            "Both resize every layer in this project."
        } else {
            "Both save the PNG."
        };
        let detail = format!(
            "{filename} uses another texture shape. Scale resamples to {width} × {height}. Canvas crops or pads at the top left. {effect} You can undo the resize."
        );
        let reply = w.prompt(
            PromptLevel::Warning,
            "Fit texture to the selected model?",
            Some(&detail),
            &["Scale", "Canvas", "Cancel"],
            cx,
        );
        cx.spawn(async move |this, cx| {
            let mode = match reply.await {
                Ok(0) => ResizeMode::Scale,
                Ok(1) => ResizeMode::Canvas,
                _ => return,
            };
            let _ = this.update(cx, |this, cx| {
                let result = this.app.apply_resize(id, width, height, mode, Some(&model));
                if result.is_ok() {
                    this.hidden.clear();
                }
                this.report(result);
                this.changed(cx);
            });
        })
        .detach();
        Ok(())
    }

    fn submit_model_dialog(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.model_dialog else {
            return;
        };
        let result: Result<()> = match &dialog.form {
            Form::New {
                project,
                folder,
                model,
                name,
                use_base,
                ..
            } => {
                let value = name.read(cx).value();
                let result = if *project {
                    self.app
                        .new_project_in(folder, model, value.trim(), *use_base)
                } else {
                    self.app
                        .create_model_skin(folder, model, value.trim(), *use_base)
                };
                result.map(|_| {
                    self.app.settings.use_texture_bases = *use_base;
                    if self.gallery_open
                        && let Some(file) = self.app.skin()
                    {
                        self.gallery.show_created(&file.path, w, cx);
                    }
                })
            }
            Form::Resize {
                id,
                width,
                height,
                mode,
                ..
            } => (|| {
                let dim = |field: &Entity<InputState>, axis| {
                    field
                        .read(cx)
                        .value()
                        .trim()
                        .parse()
                        .with_context(|| format!("Enter a positive integer for {axis}"))
                };
                self.app.apply_resize(
                    *id,
                    dim(width, "width")?,
                    dim(height, "height")?,
                    *mode,
                    None,
                )
            })(),
        };
        match result {
            Ok(()) => {
                self.model_dialog = None;
                self.hidden.clear();
                self.focus.focus(w, cx);
                let settings = self.app.persist_settings();
                self.report(settings);
                self.changed(cx);
            }
            Err(error) => {
                dialog.error = format!("{error:#}");
                cx.notify();
            }
        }
    }

    pub(super) fn model_overlay(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let dialog = self.model_dialog.as_ref()?;
        let mut body = div().flex().flex_col().gap_2().w_full().min_h_0();
        let (title, action) = match &dialog.form {
            Form::New {
                project,
                model,
                model_folder,
                folder,
                name,
                filter,
                dimensions,
                use_base,
            } => {
                let query = filter.read(cx).value();
                let mut rows = div()
                    .id("new-skin-models")
                    .role(Role::ListBox)
                    .aria_label("Models")
                    .flex()
                    .flex_col()
                    .h(ui_size(154.))
                    .p(ui_size(4.))
                    .overflow_y_scroll()
                    .border_1()
                    .rounded(ui_size(chrome::RADIUS))
                    .border_color(cx.theme().border);
                for (index, (label, target)) in
                    model_picker::entries(&self.app.model_ids(), model_folder, query.trim())
                        .into_iter()
                        .enumerate()
                {
                    let selected = target.is_selected(Some(model));
                    rows = rows.child(
                        chrome::list_row(("new-model", index), selected, cx)
                            .role(Role::ListBoxOption)
                            .aria_label(label.clone())
                            .focusable()
                            .tab_stop(true)
                            .child(crate::assets::icon(
                                target.icon(),
                                mcskin_storage::IconSet::Lucid,
                                cx.theme().foreground,
                                chrome::LABEL_ICON,
                            ))
                            .child(div().flex_1().min_w_0().truncate().child(label))
                            .when(selected, |row| row.child(chrome::check_mark(cx)))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.browse_new_model(target.clone(), w, cx)
                            })),
                    );
                }
                let name_label = self.app.tr(if *project {
                    "Project name"
                } else {
                    "Skin name"
                });
                body = body
                    .child(
                        div()
                            .truncate()
                            .text_color(cx.theme().muted_foreground)
                            .child(folder.display().to_string()),
                    )
                    .child(name_label.clone())
                    .child(chrome::field(Input::new(name)).aria_label(name_label))
                    .child(format!(
                        "Model · {model} · {} × {}",
                        dimensions[0], dimensions[1]
                    ))
                    .child(chrome::search_field(Input::new(filter), cx).aria_label("Filter models"))
                    .child(rows)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .flex_wrap()
                            .gap_2()
                            .child(self.app.tr("Template"))
                            .child(self.dialog_choice(
                                "skin-template",
                                [("Model texture", true), ("UV face guide", false)],
                                *use_base,
                                |form, base| {
                                    if let Form::New { use_base, .. } = form {
                                        *use_base = base;
                                    }
                                },
                                cx,
                            )),
                    );
                if *project {
                    ("New project", "Create project")
                } else {
                    ("New skin", "Create skin")
                }
            }
            Form::Resize {
                original,
                width,
                height,
                mode,
                ..
            } => {
                body = body
                    .child(format!(
                        "Current texture · {} × {} pixels",
                        original.0, original.1
                    ))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child("Width")
                                    .child(
                                        chrome::field(Input::new(width))
                                            .aria_label("Texture width"),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child("Height")
                                    .child(
                                        chrome::field(Input::new(height))
                                            .aria_label("Texture height"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .flex_wrap()
                            .gap_2()
                            .child(self.app.tr("Method"))
                            .child(self.dialog_choice(
                                "resize-mode",
                                [
                                    ("Scale pixels", ResizeMode::Scale),
                                    ("Crop or pad canvas", ResizeMode::Canvas),
                                ],
                                *mode,
                                |form, target| {
                                    if let Form::Resize { mode, .. } = form {
                                        *mode = target;
                                    }
                                },
                                cx,
                            )),
                    )
                    .child(chrome::hint(
                        self.app.tr(if self.app.project().is_some() {
                            "Resizing affects every layer. You can undo the resize."
                        } else {
                            "Resizing saves the texture. You can undo the resize."
                        }),
                        cx,
                    ));
                if self.app.project().is_some() {
                    ("Resize texture", "Resize layers")
                } else {
                    ("Resize texture", "Resize and save")
                }
            }
        };
        if !dialog.error.is_empty() {
            body = body.child(
                div()
                    .text_color(cx.theme().danger)
                    .child(dialog.error.clone()),
            );
        }
        let panel = chrome::modal_card("model-dialog", cx)
            .role(Role::Dialog)
            .aria_label(self.app.tr(title))
            .gap_3()
            .max_h(relative(0.96))
            .w(ui_size(400.))
            .max_w(relative(0.96))
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" {
                    this.close_model_dialog(w, cx);
                    cx.stop_propagation();
                }
            }))
            .child(self.dialog_header(title, |this, w, cx| this.close_model_dialog(w, cx), cx))
            .child(body)
            .child(
                chrome::dialog_footer()
                    .child(
                        chrome::text_button(
                            "cancel-model",
                            Look::Outline,
                            self.app.tr("Cancel"),
                            false,
                            cx,
                        )
                        .on_click(cx.listener(|this, _, w, cx| this.close_model_dialog(w, cx))),
                    )
                    .child(
                        chrome::text_button(
                            "accept-model",
                            Look::Primary,
                            self.app.tr(action),
                            false,
                            cx,
                        )
                        .on_click(cx.listener(|this, _, w, cx| this.submit_model_dialog(w, cx))),
                    ),
            );
        Some(
            chrome::modal_scrim("model-scrim")
                .child(panel)
                .into_any_element(),
        )
    }

    /// A choice in the dialog, as the same segmented control the editor uses.
    fn dialog_choice<T: Copy + PartialEq + 'static, const N: usize>(
        &self,
        id: &'static str,
        choices: [(&'static str, T); N],
        current: T,
        apply: fn(&mut Form, T),
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let mut group = chrome::segmented(true, cx).id(id).role(Role::RadioGroup);
        for (i, (label, value)) in choices.into_iter().enumerate() {
            let label = self.app.tr(label);
            group = group.child(
                chrome::segment((id, i), value == current, false, true, cx)
                    .role(Role::RadioButton)
                    .accessibility_label(label.clone())
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(dialog) = &mut this.model_dialog {
                            apply(&mut dialog.form, value);
                            cx.notify();
                        }
                    })),
            );
        }
        group
    }

    fn close_model_dialog(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.model_dialog = None;
        self.focus.focus(w, cx);
        cx.notify();
    }
}
