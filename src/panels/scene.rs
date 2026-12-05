use super::*;
use gpui_kit::component::switch::Switch;
use mcskin_storage::SceneId;

pub(super) struct PositionInputs {
    source: SceneId,
    initial: [f32; 3],
    axes: [Entity<InputState>; 3],
}

fn block_coordinate(text: &str) -> Option<f32> {
    let value: f64 = text.trim().parse().ok()?;
    (f64::from(i32::MIN)..=f64::from(i32::MAX))
        .contains(&value)
        .then_some(value as f32)
}

impl EditorWindow {
    pub(crate) fn open_scene_settings_for(&mut self, id: SceneId, cx: &mut Context<Self>) {
        if self.panels.scene_settings_target.as_ref() != Some(&id) {
            self.finish_scene_placement();
            self.panels.scene_settings_target = Some(id);
        }
        self.panels.dialog_error.clear();
        cx.notify();
    }

    fn prepare_scene_position(
        &mut self,
        id: &SceneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(id, SceneId::Custom(_)) || self.panels.scene_position_inputs.is_some() {
            return;
        }
        let initial = self.app.settings.scene_options(id).position;
        let axes = std::array::from_fn(|axis| {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(initial[axis].to_string())
                    .step(1.)
                    .min(f64::from(i32::MIN))
                    .max(f64::from(i32::MAX))
            });
            let source = id.clone();
            cx.subscribe_in(
                &input,
                window,
                move |this, input, event: &InputEvent, w, cx| {
                    if this.panels.scene_settings_target.as_ref() != Some(&source) {
                        return;
                    }
                    let text = input.read(cx).value();
                    let mut options = this.app.settings.scene_options(&source);
                    match event {
                        InputEvent::Change => {
                            if let Some(value) = block_coordinate(&text)
                                && options.position[axis] != value
                            {
                                options.position[axis] = value;
                                this.app.settings.set_scene_options(&source, options);
                                this.panels.dialog_error.clear();
                                this.save_preferences_debounced(
                                    this.app.settings.active_scene() == source,
                                    cx,
                                );
                            }
                        }
                        InputEvent::PressEnter { .. } | InputEvent::Blur => {
                            if block_coordinate(&text).is_none() {
                                this.panels.dialog_error =
                                    this.app.tr("Enter a valid block coordinate.");
                                let value = options.position[axis].to_string();
                                input.update(cx, |s, cx| s.set_value(value, w, cx));
                            }
                            if matches!(event, InputEvent::PressEnter { .. }) {
                                this.panels.focus_modal(w, cx);
                            }
                            cx.notify();
                        }
                        _ => {}
                    }
                },
            )
            .detach();
            input
        });
        self.panels.scene_position_inputs = Some(PositionInputs {
            source: id.clone(),
            initial,
            axes,
        });
    }

    pub(super) fn finish_scene_placement(&mut self) {
        if let Some(inputs) = self.panels.scene_position_inputs.take()
            && inputs.source == self.app.settings.active_scene()
            && inputs.initial != self.app.settings.scene_options(&inputs.source).position
        {
            self.frame_scene_player();
        }
    }

    pub(super) fn scene_settings(
        &mut self,
        id: &SceneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.prepare_scene_position(id, window, cx);
        let mut body = div()
            .id("scene-settings")
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            .min_h_0();
        if id == &SceneId::Studio {
            body = body.child(self.app.tr("This scene uses your viewport settings."));
        } else {
            let label = self.app.tr("Lock lighting to scene");
            let target = id.clone();
            let disabled =
                self.app.settings.active_scene() == *id && !self.app.settings.minecraft_lighting;
            let lock = Switch::new("scene-settings-lock")
                .small()
                .checked(self.app.settings.scene_options(id).light_locked)
                .disabled(disabled)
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
        if let Some(inputs) = &self.panels.scene_position_inputs {
            let title = self.app.tr("Skin position (blocks)");
            let position = self.app.settings.scene_options(id).position;
            let mut row = div().flex().flex_wrap().gap_2();
            for (index, (axis, input)) in ["X", "Y", "Z"].into_iter().zip(&inputs.axes).enumerate()
            {
                let value = position[index];
                row = row.child(div().flex().flex_col().gap_1().child(axis).child(
                    chrome::number_input(
                        input,
                        (format!("{title} {axis}").into(), ""),
                        80.,
                        (value <= i32::MIN as f32, value >= i32::MAX as f32),
                        false,
                        window,
                        cx,
                    ),
                ));
            }
            body = body.child(div().flex().flex_col().gap_2().child(title).child(row));
        }
        body.child(
            div().flex().justify_end().child(
                Button::new("finish-placement")
                    .primary()
                    .label(self.app.tr("Done"))
                    .on_click(cx.listener(|this, _, w, cx| this.close_panels(w, cx))),
            ),
        )
        .into_any_element()
    }
}
