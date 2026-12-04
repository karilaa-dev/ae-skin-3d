use super::*;
use anyhow::{Context as _, ensure};
use gpui_kit::component::{
    Sizable,
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
};
use mcskin_editor::{DocId, ResizeMode};

enum Form {
    New {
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

fn skin_name(id: &str) -> String {
    format!("New Skin {}", id.rsplit('/').next().unwrap_or(id))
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
        let mut model = self
            .app
            .skin()
            .map(|s| s.model.clone())
            .unwrap_or_else(|| "Players/Steve".into());
        if self.app.model(&model).is_err() {
            model = "Players/Steve".into();
        }
        let dimensions = self.app.model(&model)?.texture_size;
        let name = cx.new(|cx| InputState::new(w, cx).default_value(skin_name(&model)));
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
                if name.read(cx).value().as_ref() == skin_name(model) {
                    name.update(cx, |input, cx| input.set_value(skin_name(&id), w, cx));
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
        let detail = format!(
            "{filename} uses another texture shape. Scale resamples to {width} × {height}. Canvas crops or pads at the top left. Both save the PNG. You can undo the resize."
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
                folder,
                model,
                name,
                use_base,
                ..
            } => {
                let value = name.read(cx).value();
                self.app
                    .create_model_skin(folder, model, value.trim(), *use_base)
                    .map(|_| {
                        self.app.settings.use_texture_bases = *use_base;
                    })
            }
            Form::Resize {
                id,
                width,
                height,
                mode,
                ..
            } => (|| {
                let width = width
                    .read(cx)
                    .value()
                    .trim()
                    .parse()
                    .context("Enter a positive integer for width")?;
                let height = height
                    .read(cx)
                    .value()
                    .trim()
                    .parse()
                    .context("Enter a positive integer for height")?;
                self.app.apply_resize(*id, width, height, *mode, None)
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
        let (title, action) =
            match &dialog.form {
                Form::New {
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
                        .overflow_y_scroll()
                        .border_1()
                        .rounded_sm()
                        .border_color(cx.theme().border);
                    for (index, (label, target)) in
                        model_picker::entries(&self.app.model_ids(), model_folder, query.trim())
                            .into_iter()
                            .enumerate()
                    {
                        let selected = target.is_selected(Some(model));
                        rows = rows.child(
                            div()
                                .id(("new-model", index))
                                .role(Role::ListBoxOption)
                                .aria_label(label.clone())
                                .aria_selected(selected)
                                .focusable()
                                .tab_stop(true)
                                .focus_visible(|r| r.bg(cx.theme().muted))
                                .cursor_pointer()
                                .px_2()
                                .py_1()
                                .when(selected, |r| {
                                    r.bg(cx.theme().accent)
                                        .text_color(cx.theme().accent_foreground)
                                        .font_weight(FontWeight::SEMIBOLD)
                                })
                                .when(!selected, |r| r.hover(|r| r.bg(cx.theme().muted)))
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(crate::assets::icon(
                                    target.icon(),
                                    mcskin_storage::IconSet::Lucid,
                                    cx.theme().foreground,
                                    15.,
                                ))
                                .child(div().flex_1().min_w_0().truncate().child(label))
                                .when(selected, |row| {
                                    row.child(crate::assets::icon(
                                        "check",
                                        self.app.settings.icons,
                                        cx.theme().primary,
                                        12.,
                                    ))
                                })
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.browse_new_model(target.clone(), w, cx)
                                })),
                        );
                    }
                    body = body
                        .child(
                            div()
                                .truncate()
                                .text_color(cx.theme().muted_foreground)
                                .child(folder.display().to_string()),
                        )
                        .child("Skin name")
                        .child(Input::new(name).small().aria_label("Skin name"))
                        .child(format!(
                            "Model · {model} · {} × {}",
                            dimensions[0], dimensions[1]
                        ))
                        .child(
                            Input::new(filter)
                                .small()
                                .cleanable(true)
                                .aria_label("Filter models"),
                        )
                        .child(rows)
                        .child(
                            div()
                                .flex()
                                .gap_1()
                                .child(
                                    choice_button("template-base", *use_base)
                                        .small()
                                        .label("Model texture")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.set_texture_base(true, cx)
                                        })),
                                )
                                .child(
                                    choice_button("template-guide", !*use_base)
                                        .small()
                                        .label("UV face guide")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.set_texture_base(false, cx)
                                        })),
                                ),
                        );
                    ("New skin", "Create skin")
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
                                    div().flex_1().child("Width").child(
                                        Input::new(width).small().aria_label("Texture width"),
                                    ),
                                )
                                .child(div().flex_1().child("Height").child(
                                    Input::new(height).small().aria_label("Texture height"),
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .gap_1()
                                .child(
                                    choice_button("resize-scale", *mode == ResizeMode::Scale)
                                        .small()
                                        .label("Scale pixels")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.set_resize_mode(ResizeMode::Scale, cx)
                                        })),
                                )
                                .child(
                                    choice_button("resize-canvas", *mode == ResizeMode::Canvas)
                                        .small()
                                        .label("Crop or pad canvas")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.set_resize_mode(ResizeMode::Canvas, cx)
                                        })),
                                ),
                        )
                        .child("Resizing saves the texture. You can undo the resize.");
                    ("Resize texture", "Resize and save")
                }
            };
        if !dialog.error.is_empty() {
            body = body.child(
                div()
                    .text_color(cx.theme().danger)
                    .child(dialog.error.clone()),
            );
        }
        let panel = div()
            .id("model-dialog")
            .occlude()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .max_h(relative(0.96))
            .w(ui_size(400.))
            .max_w(relative(0.96))
            .rounded_md()
            .shadow_lg()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" {
                    this.model_dialog = None;
                    this.focus.focus(w, cx);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.app.tr(title)),
            )
            .child(body)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel-model")
                            .small()
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.model_dialog = None;
                                this.focus.focus(w, cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("accept-model")
                            .primary()
                            .small()
                            .label(action)
                            .on_click(
                                cx.listener(|this, _, w, cx| this.submit_model_dialog(w, cx)),
                            ),
                    ),
            );
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(rgba(0x00000066))
                .flex()
                .items_center()
                .justify_center()
                .child(panel)
                .into_any_element(),
        )
    }

    fn set_texture_base(&mut self, base: bool, cx: &mut Context<Self>) {
        if let Some(ModelDialog {
            form: Form::New { use_base, .. },
            ..
        }) = &mut self.model_dialog
        {
            *use_base = base;
            cx.notify();
        }
    }
    fn set_resize_mode(&mut self, new: ResizeMode, cx: &mut Context<Self>) {
        if let Some(ModelDialog {
            form: Form::Resize { mode, .. },
            ..
        }) = &mut self.model_dialog
        {
            *mode = new;
            cx.notify();
        }
    }
}
