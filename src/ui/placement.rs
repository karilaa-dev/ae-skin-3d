use super::*;
use gpui_kit::component::input::{InputEvent, InputState};
use mcskin_storage::{SceneId, SceneOptions};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PlacementTool {
    Surface,
    Move,
    Rotate,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum TransformProperty {
    Position,
    Rotation,
}

impl TransformProperty {
    fn title(self) -> &'static str {
        match self {
            Self::Position => "Position (blocks)",
            Self::Rotation => "Rotation (°)",
        }
    }

    fn values(self, options: &SceneOptions) -> [f32; 3] {
        match self {
            Self::Position => options.position,
            Self::Rotation => options.rotation,
        }
    }
}

pub(crate) struct TransformInputs {
    pub(crate) source: SceneId,
    pub(crate) initial: SceneOptions,
    pub(crate) position: Option<[Entity<InputState>; 3]>,
    pub(crate) rotation: [Entity<InputState>; 3],
    rotation_before_edit: Option<[f32; 3]>,
}
impl TransformInputs {
    fn field(&self, property: TransformProperty, axis: usize) -> Option<&Entity<InputState>> {
        match property {
            TransformProperty::Position => self.position.as_ref().map(|fields| &fields[axis]),
            TransformProperty::Rotation => Some(&self.rotation[axis]),
        }
    }
}

impl EditorWindow {
    pub(super) fn placement_active(&self) -> bool {
        self.placement_tool.is_some()
    }

    pub(super) fn view_mode(&self) -> ViewMode {
        if self.placement_active() || self.scenes_open {
            ViewMode::Perspective
        } else if self.detached.is_some()
            || (self.project_ui.keep_sheet && self.app.project().is_some())
        {
            ViewMode::Texture
        } else {
            self.app.settings.view_mode
        }
    }

    pub(super) fn anchor_placement_camera(&mut self) {
        self.placement_anchor = None;
        let anchor = self
            .placement_camera_anchor()
            .unwrap_or_else(|| self.placement_transform().0);
        self.placement_anchor = Some(anchor);
    }

    pub(super) fn set_placement_tool(
        &mut self,
        tool: Option<PlacementTool>,
        cx: &mut Context<Self>,
    ) {
        if self.placement_tool == tool
            || (tool.is_some()
                && !self
                    .scene_assets
                    .can_place_skin(&self.app.settings.active_scene()))
        {
            return;
        }
        let entering = !self.placement_active();
        self.app.editor.end();
        self.viewport.end_placement_gesture();
        self.placement_tool = tool;
        if entering {
            self.layers_open = false;
            self.lighting_open = false;
            self.frame_scene_player();
        } else if tool.is_none() {
            self.placement_anchor = None;
            self.placement_inspector = None;
            self.frame_scene_player();
        }
        self.changed(cx);
    }

    pub(crate) fn make_transform_inputs(
        &self,
        source: &SceneId,
        dialog: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TransformInputs {
        let initial = self.app.settings.scene_options(source);
        let mut inputs = |property: TransformProperty| {
            std::array::from_fn(|axis| {
                let value = property.values(&initial)[axis];
                let field = cx.new(|cx| {
                    InputState::new(window, cx)
                        .default_value(display_coordinate(value))
                        .step(1.)
                        .min(f64::from(i32::MIN))
                        .max(f64::from(i32::MAX))
                });
                let source = source.clone();
                cx.subscribe_in(
                    &field,
                    window,
                    move |this, field, event: &InputEvent, w, cx| {
                        if !this.transform_editing(&source, dialog) {
                            return;
                        }
                        let text = field.read(cx).value();
                        let current =
                            property.values(&this.app.settings.scene_options(&source))[axis];
                        match event {
                            InputEvent::Change => {
                                // Formatting an unfocused field must preserve its full precision.
                                if (field.read(cx).focus_handle(cx).is_focused(w)
                                    || text != display_coordinate(current))
                                    && let Some(value) = parse_coordinate(&text)
                                {
                                    if dialog {
                                        this.panels.dialog_error.clear();
                                    }
                                    this.set_transform_axis(
                                        &source, property, axis, value, dialog, cx,
                                    );
                                }
                            }
                            InputEvent::PressEnter { .. } => {
                                if !dialog && property == TransformProperty::Rotation {
                                    this.finish_inspector_rotation();
                                }
                                if dialog {
                                    this.panels.focus_modal(w, cx);
                                } else {
                                    this.focus.focus(w, cx);
                                }
                            }
                            InputEvent::Blur => {
                                if !dialog && property == TransformProperty::Rotation {
                                    this.finish_inspector_rotation();
                                }
                                if dialog && parse_coordinate(&text).is_none() {
                                    this.panels.dialog_error = this.app.tr(match property {
                                        TransformProperty::Position => {
                                            "Enter a valid block coordinate."
                                        }
                                        TransformProperty::Rotation => "Enter a valid angle.",
                                    });
                                }
                                let formatted = display_coordinate(current);
                                if text != formatted {
                                    field.update(cx, |s, cx| s.set_value(formatted, w, cx));
                                }
                                cx.notify();
                            }
                            _ => {}
                        }
                    },
                )
                .detach();
                field
            })
        };
        TransformInputs {
            source: source.clone(),
            initial,
            position: source
                .supports_placement()
                .then(|| inputs(TransformProperty::Position)),
            rotation: inputs(TransformProperty::Rotation),
            rotation_before_edit: None,
        }
    }

    fn transform_editing(&self, source: &SceneId, dialog: bool) -> bool {
        if dialog {
            self.panels.scene_settings_target.as_ref() == Some(source)
        } else {
            self.placement_active() && self.app.settings.active_scene() == *source
        }
    }

    fn set_transform_axis(
        &mut self,
        source: &SceneId,
        property: TransformProperty,
        axis: usize,
        value: f32,
        dialog: bool,
        cx: &mut Context<Self>,
    ) {
        let mut options = self.app.settings.scene_options(source);
        if property.values(&options)[axis] == value {
            return;
        }
        match property {
            TransformProperty::Position => {
                let mut position = options.position;
                position[axis] = value;
                options.set_position(position);
            }
            TransformProperty::Rotation => {
                if !dialog && let Some(inputs) = &mut self.placement_inspector {
                    inputs.rotation_before_edit.get_or_insert(options.rotation);
                }
                options.rotation[axis] = value;
            }
        }
        if dialog {
            self.forget_walk_placement(source);
            self.app.settings.set_scene_options(source, options);
            self.save_preferences_debounced(self.app.settings.active_scene() == *source, cx);
        } else {
            self.update_placement(options.position, options.rotation, cx);
        }
    }

    pub(super) fn finish_inspector_rotation(&mut self) {
        if let Some(start) = self
            .placement_inspector
            .as_mut()
            .and_then(|inputs| inputs.rotation_before_edit.take())
            && start != self.placement_transform().1
        {
            self.frame_scene_player();
        }
    }

    pub(crate) fn transform_field(
        &self,
        inputs: &TransformInputs,
        property: TransformProperty,
        axis: usize,
        dialog: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let field = inputs
            .field(property, axis)
            .expect("visible transform field");
        let current = property.values(&self.app.settings.scene_options(&inputs.source))[axis];
        let text = display_coordinate(current);
        if !field.read(cx).focus_handle(cx).is_focused(window) && field.read(cx).value() != text {
            field.update(cx, |s, cx| s.set_value(text, window, cx));
        }
        let label = format!(
            "{} {}",
            self.app.tr(property.title()),
            ["X", "Y", "Z"][axis]
        );
        let editor = cx.weak_entity();
        let source = inputs.source.clone();
        let reset_field = field.clone();
        let reset = move |w: &mut Window, cx: &mut App| {
            let _ = editor.update(cx, |this, cx| {
                this.reset_transform_axis(&source, property, axis, dialog, &reset_field, w, cx)
            });
        };
        let input = chrome::number_input(
            field,
            chrome::NumberField {
                label: label.into(),
                unit: "",
                text_width: None,
                limits: (current <= i32::MIN as f32, current >= i32::MAX as f32),
                disabled: false,
                // The inspector fits six fields in a narrow panel, so like the color
                // channels they leave out − and +.
                dense: !dialog,
                reset_hint: self.app.tr(chrome::RESET_HINT).into(),
            },
            reset,
            None,
            window,
            cx,
        );
        if dialog {
            input.into_any_element()
        } else {
            div().min_w_0().flex_1().child(input).into_any_element()
        }
    }

    /// A double-click resets rotation to zero and position to the scene's spawn.
    #[allow(clippy::too_many_arguments)]
    fn reset_transform_axis(
        &mut self,
        source: &SceneId,
        property: TransformProperty,
        axis: usize,
        dialog: bool,
        field: &Entity<InputState>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.transform_editing(source, dialog) {
            return;
        }
        let original_text = field.read(cx).value();
        let field = field.clone();
        let target = source.clone();
        let source = source.clone();
        let reset = move |this: &mut Self, value, w: &mut Window, cx: &mut Context<Self>| {
            let fields = if dialog {
                &this.panels.scene_transform_inputs
            } else {
                &this.placement_inspector
            };
            if this.transform_editing(&source, dialog)
                && fields.as_ref().and_then(|f| f.field(property, axis)) == Some(&field)
                && field.read(cx).value() == original_text
            {
                this.set_transform_axis(&source, property, axis, value, dialog, cx);
                if !dialog && property == TransformProperty::Rotation {
                    this.finish_inspector_rotation();
                }
                let text = if field.read(cx).focus_handle(cx).is_focused(w) {
                    value.to_string()
                } else {
                    display_coordinate(value)
                };
                field.update(cx, |s, cx| s.set_value(text, w, cx));
            }
        };
        if property == TransformProperty::Rotation {
            reset(self, 0., w, cx);
        } else {
            self.with_scene_spawn_axis(&target, axis, w, cx, reset);
        }
    }

    pub(super) fn transform_inspector(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let source = self.app.settings.active_scene();
        let inputs = self
            .placement_inspector
            .take()
            .unwrap_or_else(|| self.make_transform_inputs(&source, false, window, cx));
        let t = cx.theme();
        let mut panel = div()
            .id("placement-inspector")
            .size_full()
            .overflow_y_scroll()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .when(self.app.settings.theme == Theme::Gray, |s| s.bg(t.sidebar))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_lg()
                    .child(self.app.tr("Transform")),
            )
            .child(
                div()
                    .text_color(t.muted_foreground)
                    .truncate()
                    .child(self.scene_name(&source)),
            );
        let mut headings = div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().w(ui_size(14.)));
        let columns = [TransformProperty::Position, TransformProperty::Rotation];
        for property in columns {
            headings = headings.child(
                div()
                    .min_w_0()
                    .flex_1()
                    .text_size(ui_size(chrome::SMALL_TEXT))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.app.tr(property.title())),
            );
        }
        panel = panel.child(headings.mt_1());
        for (axis, name) in ["X", "Y", "Z"].into_iter().enumerate() {
            let mut row = div().flex().items_center().gap_2().child(
                div()
                    .w(ui_size(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name),
            );
            for property in columns {
                row = row.child(self.transform_field(&inputs, property, axis, false, window, cx));
            }
            panel = panel.child(row);
        }
        self.placement_inspector = Some(inputs);
        panel
            .child(
                div()
                    .mt_1()
                    .text_size(ui_size(chrome::SMALL_TEXT))
                    .text_color(cx.theme().muted_foreground)
                    .child(self.app.tr("Double-click a value to reset its axis.")),
            )
            .child(self.placement_reset_controls(&source, cx))
            .into_any_element()
    }

    fn placement_reset_controls(&self, scene: &SceneId, cx: &Context<Self>) -> Div {
        let mut controls = div().flex().flex_col().gap_1().mt_2();
        for (property, icon, label) in [
            (
                TransformProperty::Rotation,
                "rotate-axis",
                "Reset orientation",
            ),
            (
                TransformProperty::Position,
                "move-axis",
                "Reset coordinates",
            ),
        ] {
            let position = property == TransformProperty::Position;
            if position && !scene.supports_placement() || !scene.supports_rotation() {
                continue;
            }
            let disabled = position && !self.scene_assets.can_place_skin(scene);
            let id = scene.clone();
            controls = controls.child(
                chrome::button(label, chrome::Look::Outline, false, disabled, cx)
                    .justify_start()
                    .child(self.glyph(icon, cx.theme().foreground, chrome::LABEL_ICON))
                    .child(self.app.tr(label))
                    .accessibility_label(self.app.tr(label))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if id != this.app.settings.active_scene() {
                            return;
                        }
                        let mut options = this.app.settings.scene_options(&id);
                        if position {
                            let Some(mesh) = this.scene_assets.loaded_custom_mesh(&id) else {
                                return;
                            };
                            options.set_position(mesh.spawn());
                        } else {
                            options.rotation = [0.; 3];
                        }
                        this.forget_walk_placement(&id);
                        this.app.settings.set_scene_options(&id, options);
                        this.frame_scene_player();
                        this.persist(cx);
                    })),
            );
        }
        controls
    }
}

fn parse_coordinate(text: &str) -> Option<f32> {
    let value: f64 = text.trim().parse().ok()?;
    (f64::from(i32::MIN)..=f64::from(i32::MAX))
        .contains(&value)
        .then_some(value as f32)
}

pub(crate) fn display_coordinate(value: f32) -> String {
    let text = format!("{value:.3}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" {
        "0".into()
    } else {
        trimmed.into()
    }
}

#[cfg(test)]
mod tests {
    use super::{display_coordinate, parse_coordinate};

    #[test]
    fn precise_transform_values_have_compact_idle_labels() {
        let value = parse_coordinate("37.49126").unwrap();
        assert_eq!(value, 37.49126);
        assert_eq!(display_coordinate(value), "37.491");
        assert_eq!(display_coordinate(-0.0001), "0");
        assert_eq!(display_coordinate(-12.5), "-12.5");
        assert!(parse_coordinate("nan").is_none());
        assert!(parse_coordinate("2147483648").is_none());
    }
}
