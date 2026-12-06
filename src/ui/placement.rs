use super::*;
use gpui_kit::component::{
    Sizable as _,
    input::{Input, InputEvent, InputState},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PlacementTool {
    Surface,
    Move,
    Rotate,
}

pub(super) struct PlacementInspector {
    // One row per world axis. Each row edits position in blocks and rotation in degrees.
    fields: [[Entity<InputState>; 2]; 3],
}

impl EditorWindow {
    pub(super) fn placement_active(&self) -> bool {
        self.placement_tool.is_some()
    }

    pub(super) fn view_mode(&self) -> ViewMode {
        if self.placement_active() || self.scenes_open {
            ViewMode::Perspective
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
            self.anchor_placement_camera();
        } else if tool.is_none() {
            self.placement_anchor = None;
            self.placement_inspector = None;
            self.frame_scene_player();
        }
        self.changed(cx);
    }

    pub(super) fn transform_inspector(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (position, rotation) = self.placement_transform();
        let values = [position, rotation];
        if self.placement_inspector.is_none() {
            let source = self.app.settings.active_scene();
            let fields = std::array::from_fn(|axis| {
                std::array::from_fn(|column| {
                    let field = cx.new(|cx| {
                        InputState::new(window, cx)
                            .default_value(display_coordinate(values[column][axis]))
                    });
                    let source = source.clone();
                    cx.subscribe_in(
                        &field,
                        window,
                        move |this, field, event: &InputEvent, w, cx| {
                            if !this.placement_active()
                                || this.app.settings.active_scene() != source
                            {
                                return;
                            }
                            match event {
                                InputEvent::Change
                                    if field.read(cx).focus_handle(cx).is_focused(w) =>
                                {
                                    let text = field.read(cx).value();
                                    if let Ok(value) = text.trim().parse::<f32>()
                                        && (i32::MIN as f32..=i32::MAX as f32).contains(&value)
                                    {
                                        let (mut feet, mut angles) = this.placement_transform();
                                        if column == 0 {
                                            feet[axis] = value;
                                        } else {
                                            angles[axis] = value;
                                        }
                                        this.update_placement(feet, angles, cx);
                                    }
                                }
                                InputEvent::PressEnter { .. } => this.focus.focus(w, cx),
                                InputEvent::Blur => cx.notify(),
                                _ => {}
                            }
                        },
                    )
                    .detach();
                    field
                })
            });
            self.placement_inspector = Some(PlacementInspector { fields });
        }
        let fields = &self.placement_inspector.as_ref().unwrap().fields;
        let titles = [
            self.app.tr("Position (blocks)"),
            self.app.tr("Rotation (°)"),
        ];
        let mut panel = div()
            .id("placement-inspector")
            .when(self.app.settings.theme == Theme::Gray, |panel| {
                panel.bg(cx.theme().sidebar)
            })
            .size_full()
            .overflow_y_scroll()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.app.tr("Transform")),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(cx.theme().muted_foreground)
                            .child(self.scene_name(&self.app.settings.active_scene())),
                    ),
            );
        let mut headings = div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().w(ui_size(14.)));
        for title in &titles {
            headings = headings.child(
                div()
                    .min_w_0()
                    .flex_1()
                    .text_size(ui_size(chrome::SMALL_TEXT))
                    .text_color(cx.theme().muted_foreground)
                    .child(title.clone()),
            );
        }
        panel = panel.child(headings);
        for (axis, name) in ["X", "Y", "Z"].into_iter().enumerate() {
            let mut row = div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().w(ui_size(14.)).child(name));
            for column in 0..2 {
                let field = &fields[axis][column];
                let text = display_coordinate(values[column][axis]);
                if !field.read(cx).focus_handle(cx).is_focused(window)
                    && field.read(cx).value() != text
                {
                    field.update(cx, |s, cx| s.set_value(text, window, cx));
                }
                let input = Input::new(field)
                    .small()
                    .aria_label(format!("{} {name}", titles[column]));
                row = row.child(div().min_w_0().flex_1().child(input));
            }
            panel = panel.child(row);
        }
        panel.into_any_element()
    }
}

fn display_coordinate(value: f32) -> String {
    let text = format!("{value:.3}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" {
        "0".into()
    } else {
        trimmed.into()
    }
}
