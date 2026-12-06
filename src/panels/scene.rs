use super::*;
use crate::ui::TransformProperty;
use gpui_kit::component::switch::Switch;
use mcskin_storage::SceneId;

impl EditorWindow {
    pub(crate) fn open_scene_settings_for(&mut self, id: SceneId, cx: &mut Context<Self>) {
        if self.panels.scene_settings_target.as_ref() != Some(&id) {
            self.finish_scene_placement();
            self.panels.scene_settings_target = Some(id);
        }
        self.panels.dialog_error.clear();
        cx.notify();
    }

    pub(super) fn finish_scene_placement(&mut self) {
        if let Some(inputs) = self.panels.scene_transform_inputs.take()
            && inputs.source == self.app.settings.active_scene()
        {
            let options = self.app.settings.scene_options(&inputs.source);
            if inputs.initial.position != options.position
                || inputs.initial.rotation != options.rotation
            {
                self.frame_scene_player();
            }
        }
    }

    pub(super) fn scene_settings(
        &mut self,
        id: &SceneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut body = div()
            .id("scene-settings")
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            .min_h_0();
        if id == &SceneId::Studio {
            body = body.child(self.app.tr("This scene uses your viewport settings."));
        } else if !self.app.settings.minecraft_lighting {
            body = body.child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child(self.app.tr("Minecraft lighting is off.")),
            );
        } else {
            let label = self.app.tr("Lock lighting to scene");
            let target = id.clone();
            let lock = Switch::new("scene-settings-lock")
                .small()
                .checked(self.app.settings.scene_options(id).light_locked)
                .accessibility_label(label.clone())
                .on_change(cx.listener(move |this, locked, _, cx| {
                    let mut options = this.app.settings.scene_options(&target);
                    options.light_locked = *locked;
                    this.app.settings.set_scene_options(&target, options);
                    this.save_preferences_debounced(this.app.settings.active_scene() == target, cx);
                }));
            body = body.child(self.scene_time_control(window, cx)).child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(label)
                    .child(lock),
            );
        }
        if id.supports_rotation() {
            let inputs = self
                .panels
                .scene_transform_inputs
                .take()
                .unwrap_or_else(|| self.make_transform_inputs(id, true, window, cx));
            let mut transform = div()
                .pt_3()
                .border_t_1()
                .border_color(cx.theme().border)
                .flex()
                .flex_col()
                .gap_3();
            for (property, title) in [
                (TransformProperty::Position, "Position (blocks)"),
                (TransformProperty::Rotation, "Rotation (°)"),
            ] {
                if property == TransformProperty::Position && inputs.position.is_none() {
                    continue;
                }
                let mut row = div().flex().flex_wrap().gap_2();
                for (axis, name) in ["X", "Y", "Z"].into_iter().enumerate() {
                    row = row.child(
                        div()
                            .min_w(ui_size(94.))
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_color(cx.theme().muted_foreground)
                                    .text_size(ui_size(chrome::SMALL_TEXT))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(name),
                            )
                            .child(self.transform_field(&inputs, property, axis, true, window, cx)),
                    );
                }
                transform = transform.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(self.app.tr(title)),
                        )
                        .child(row),
                );
            }
            self.panels.scene_transform_inputs = Some(inputs);
            body = body.child(transform);
        }
        let footer = div()
            .flex()
            .items_center()
            .justify_end()
            .gap_3()
            .when(id.supports_rotation(), |row| {
                row.child(
                    div()
                        .flex_1()
                        .text_size(ui_size(chrome::SMALL_TEXT))
                        .text_color(cx.theme().muted_foreground)
                        .child(self.app.tr("Double-click a value to reset its axis.")),
                )
            })
            .child(
                Button::new("finish-placement")
                    .primary()
                    .label(self.app.tr("Done"))
                    .on_click(cx.listener(|this, _, w, cx| this.close_panels(w, cx))),
            );
        body.child(footer).into_any_element()
    }
}
