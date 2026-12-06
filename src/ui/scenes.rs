use super::*;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use mcskin_storage::SceneId;
use std::path::Path;

pub(super) struct SceneRename {
    source: SceneId,
    input: Entity<InputState>,
    error: Option<String>,
}

impl EditorWindow {
    pub(super) fn scenes_page(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let active = self.app.settings.active_scene();
        let title = self.scene_name(&active);
        let compact = window.viewport_size().width < ui_size(590.).to_pixels(window.rem_size());
        let t = cx.theme();
        let header = div()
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
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.app.tr("Scenes")),
            )
            .child(
                chrome::button("back-from-scenes", chrome::Look::Outline, false, false, cx)
                    .child(self.glyph("arrow-left", t.foreground, chrome::LABEL_ICON))
                    .child(self.app.tr("Back to editor"))
                    .accessibility_label(self.app.tr("Back to editor"))
                    .on_click(cx.listener(|this, _, w, cx| this.close_scenes(w, cx))),
            );

        let heading = |label| {
            div()
                .px_2()
                .py_1()
                .text_size(ui_size(chrome::SMALL_TEXT))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.muted_foreground)
                .child(self.app.tr(label))
        };
        let mut catalog = div()
            .id("scene-catalog")
            .flex()
            .flex_col()
            .gap_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_3()
            .bg(t.sidebar)
            .border_color(t.border)
            .when(compact, |s| s.w_full().h(ui_size(155.)).border_b_1())
            .when(!compact, |s| s.w(ui_size(254.)).h_full().border_r_1())
            .flex_shrink_0()
            .child(heading("Built-in scenes"));
        for (index, id) in [SceneId::Studio, SceneId::Superflat, SceneId::Plains]
            .into_iter()
            .enumerate()
        {
            let label = self.scene_name(&id);
            catalog = catalog.child(self.scene_catalog_row(index, id, label, &active, cx));
        }
        catalog = catalog.child(div().mt_3().child(heading("Custom scenes")));
        let custom = navigation::custom_scene_labels(&self.app.settings);
        for (index, (path, label)) in custom.into_iter().enumerate() {
            catalog = catalog.child(self.scene_catalog_row(
                index + 3,
                SceneId::Custom(path.clone()),
                label,
                &active,
                cx,
            ));
        }
        let import = self.app.tr("Load Litematica…");
        catalog = catalog.child(
            chrome::button(
                "scene-catalog-import",
                chrome::Look::Ghost,
                false,
                false,
                cx,
            )
            .w_full()
            .justify_start()
            .child(self.glyph("import", t.foreground, chrome::LABEL_ICON))
            .child(import.clone())
            .accessibility_label(import)
            .on_click(cx.listener(|this, _, _, cx| this.choose_litematic(cx))),
        );

        let mut identity = div().min_w_0().flex_1().flex().flex_col().gap_1().child(
            div()
                .text_xl()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        );
        if let SceneId::Custom(path) = &active {
            let path = path.display().to_string();
            identity = identity.child(
                div()
                    .id("scene-source")
                    .truncate()
                    .text_size(ui_size(chrome::SMALL_TEXT))
                    .text_color(t.muted_foreground)
                    .tooltip(chrome::tip(path.clone().into()))
                    .child(path),
            );
        }

        let narrow_details =
            window.viewport_size().width < ui_size(840.).to_pixels(window.rem_size());
        let placeable = active.supports_placement();
        let mut actions = div().flex().items_center().gap_2().flex_wrap();
        let settings_scene = active.clone();
        actions = actions.child(
            chrome::text_button(
                "scenes-edit-settings",
                chrome::Look::Outline,
                self.app.tr("Scene settings"),
                false,
                cx,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_scene_settings_for(settings_scene.clone(), cx)
            })),
        );
        if placeable {
            let place = active.clone();
            actions = actions.child(
                chrome::text_button(
                    "scenes-place-skin",
                    chrome::Look::Primary,
                    self.app.tr("Place skin…"),
                    !self.can_place_from_scenes(),
                    cx,
                )
                .on_click(
                    cx.listener(move |this, _, w, cx| this.place_from_scenes(place.clone(), w, cx)),
                ),
            );
        }
        let mut details = div()
            .w_full()
            .max_w(ui_size(1100.))
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .gap_3()
                    .when(narrow_details, |row| row.flex_col())
                    .when(!narrow_details, |row| row.items_center().justify_between())
                    .child(identity)
                    .child(actions),
            );
        if self.view_model_id().is_some() {
            let rem = window.rem_size();
            let horizontal_chrome = if compact { 32. } else { 254. + 32. };
            let preview_width =
                window.viewport_size().width - ui_size(horizontal_chrome).to_pixels(rem);
            let preview_height = (preview_width * (9. / 16.)).min(ui_size(480.).to_pixels(rem));
            details = details.child(
                div()
                    .relative()
                    .w_full()
                    .h(preview_height)
                    .overflow_hidden()
                    .rounded(ui_size(chrome::RADIUS))
                    .border_1()
                    .border_color(t.border)
                    .child(self.scenes_preview(cx)),
            );
        } else {
            details = details.child(
                div()
                    .py_3()
                    .text_color(t.muted_foreground)
                    .child(self.app.tr("Open a skin to preview")),
            );
        }

        let show_time = self.app.settings.scene_time_visible();
        let options = self.app.settings.scene_options(&active);
        let metric = |icon: &'static str, label: &str, value: String| {
            div()
                .min_w(ui_size(85.))
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_size(ui_size(chrome::SMALL_TEXT))
                        .text_color(t.muted_foreground)
                        .child(self.glyph(icon, t.muted_foreground, chrome::LABEL_ICON))
                        .child(self.app.tr(label)),
                )
                .child(div().font_weight(FontWeight::MEDIUM).child(value))
        };
        let mut values = div().flex().flex_wrap().gap_x_6().gap_y_2();
        if show_time {
            values = values.child(metric(
                "brightness",
                "Time of day",
                sliders::clock_time(options.time),
            ));
        }
        let xyz = |values: [f32; 3]| values.map(placement::display_coordinate).join(", ");
        if placeable {
            values = values.child(metric(
                "move-axis",
                "Position (blocks)",
                xyz(self.placement_transform().0),
            ));
        }
        if active.supports_rotation() {
            values = values.child(metric("rotate-axis", "Rotation (°)", xyz(options.rotation)));
        }
        if show_time || active.supports_rotation() {
            details = details.child(values);
        }
        let detail_pane = div()
            .id("scene-detail")
            .min_w_0()
            .when(!compact, |detail| {
                detail.flex_1().min_h_0().overflow_y_scroll()
            })
            .when(compact, |detail| detail.flex_shrink_0())
            .p_4()
            .child(details);
        div()
            .id("scenes-page")
            .flex()
            .flex_col()
            .size_full()
            .min_w_0()
            .min_h_0()
            .bg(t.background)
            .text_color(t.foreground)
            .text_size(ui_size(chrome::TEXT))
            .child(header)
            .child(
                div()
                    .id("scenes-body")
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .when(compact, |body| body.flex_col().overflow_y_scroll())
                    .child(catalog)
                    .child(detail_pane),
            )
            .into_any_element()
    }

    fn start_scene_rename(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let source = SceneId::Custom(path.to_owned());
        let name =
            navigation::custom_scene_title(path, self.app.settings.custom_scene_name(&source));
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
        cx.subscribe_in(&input, window, |this, input, event: &InputEvent, w, cx| {
            if this.scene_rename.as_ref().map(|form| &form.input) != Some(input) {
                return;
            }
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.commit_scene_rename(w, cx);
            }
        })
        .detach();
        input.read(cx).focus_handle(cx).focus(window, cx);
        input.update(cx, |input, cx| input.select_all(window, cx));
        self.scene_rename = Some(SceneRename {
            source,
            input,
            error: None,
        });
        cx.notify();
    }

    pub(super) fn cancel_scene_rename(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.scene_rename = None;
        self.focus.focus(w, cx);
        cx.notify();
    }

    fn commit_scene_rename(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &mut self.scene_rename else {
            return;
        };
        let mut settings = self.app.settings.clone();
        let name = form.input.read(cx).value();
        let saved = settings
            .rename_custom_scene(&form.source, &name)
            .and_then(|_| settings.save(&self.app.paths.settings));
        if let Err(e) = saved {
            form.error = Some(self.app.tr(&e.to_string()));
            form.input.read(cx).focus_handle(cx).focus(w, cx);
            cx.notify();
        } else {
            self.app.settings = settings;
            self.cancel_scene_rename(w, cx);
        }
    }

    fn scene_rename_row(&self, form: &SceneRename, cx: &Context<Self>) -> AnyElement {
        let confirm = self.app.tr("Save name");
        let cancel = self.app.tr("Cancel");
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div().min_w_0().flex_1().child(
                            chrome::field(Input::new(&form.input))
                                .aria_label(self.app.tr("Scene name")),
                        ),
                    )
                    .child(
                        chrome::button(
                            "confirm-scene-rename",
                            chrome::Look::Ghost,
                            false,
                            false,
                            cx,
                        )
                        .w(ui_size(chrome::CONTROL))
                        .px_0()
                        .accessibility_label(confirm.clone())
                        .tooltip(chrome::tip(confirm.into()))
                        .child(self.glyph("check", cx.theme().foreground, chrome::LABEL_ICON))
                        .on_click(cx.listener(|this, _, w, cx| this.commit_scene_rename(w, cx))),
                    )
                    .child(
                        chrome::button(
                            "cancel-scene-rename",
                            chrome::Look::Ghost,
                            false,
                            false,
                            cx,
                        )
                        .w(ui_size(chrome::CONTROL))
                        .px_0()
                        .accessibility_label(cancel.clone())
                        .tooltip(chrome::tip(cancel.into()))
                        .child(self.glyph("x", cx.theme().muted_foreground, chrome::LABEL_ICON))
                        .on_click(cx.listener(|this, _, w, cx| this.cancel_scene_rename(w, cx))),
                    ),
            )
            .when_some(form.error.clone(), |row, error| {
                row.child(div().text_color(cx.theme().danger).child(error))
            })
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" {
                    this.cancel_scene_rename(w, cx);
                    w.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .into_any_element()
    }

    fn scene_catalog_row(
        &self,
        index: usize,
        scene: SceneId,
        label: String,
        active: &SceneId,
        cx: &Context<Self>,
    ) -> AnyElement {
        if let Some(form) = &self.scene_rename
            && form.source == scene
        {
            return self.scene_rename_row(form, cx);
        }
        let selected = &scene == active;
        let icon = match &scene {
            SceneId::Studio => "view-3d",
            SceneId::Superflat => "grid",
            SceneId::Plains => "grass",
            SceneId::Custom(_) => "model",
        };
        let t = cx.theme();
        let select = scene.clone();
        let description = format!("{} · {label}", self.app.tr("Scene settings"));
        let button = chrome::button(
            ("scene-choice", index),
            chrome::Look::Ghost,
            selected,
            false,
            cx,
        )
        .flex_1()
        .min_w_0()
        .justify_start()
        .child(self.glyph(icon, t.foreground, chrome::LABEL_ICON))
        .child(div().flex_1().min_w_0().truncate().child(label.clone()))
        .when(selected, |b| {
            b.child(self.glyph("check", t.foreground, chrome::LABEL_ICON))
        })
        .accessibility_label(label.clone())
        .aria_toggled(chrome::toggled(selected))
        .tooltip(chrome::tip(label.clone().into()))
        .on_click(cx.listener(move |this, _, _, cx| this.select_scene(select.clone(), cx)));
        let rename = if let SceneId::Custom(path) = &scene {
            let path = path.clone();
            let description = format!("{} · {label}", self.app.tr("Rename scene"));
            Some(
                chrome::button(
                    ("rename-scene", index),
                    chrome::Look::Ghost,
                    false,
                    false,
                    cx,
                )
                .w(ui_size(chrome::CONTROL))
                .px_0()
                .child(self.glyph("pencil", t.muted_foreground, chrome::LABEL_ICON))
                .accessibility_label(description.clone())
                .tooltip(chrome::tip(description.into()))
                .on_click(cx.listener(move |this, _, w, cx| this.start_scene_rename(&path, w, cx))),
            )
        } else {
            None
        };
        let edit = chrome::button(
            ("scene-row-settings", index),
            chrome::Look::Ghost,
            false,
            false,
            cx,
        )
        .w(ui_size(chrome::CONTROL))
        .px_0()
        .child(self.glyph("settings", t.muted_foreground, chrome::LABEL_ICON))
        .accessibility_label(description.clone())
        .tooltip(chrome::tip(description.into()))
        .on_click(
            cx.listener(move |this, _, _, cx| this.open_scene_settings_for(scene.clone(), cx)),
        );
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .min_w_0()
            .child(button)
            .children(rename)
            .child(edit)
            .into_any_element()
    }
}
