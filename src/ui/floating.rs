//! Controls over the edge-to-edge canvas in the floating layout.
use super::{
    chrome::{self, ICON_BUTTON, Look},
    controls::Action,
    *,
};

/// Space the orientation cube needs in the top-right corner of the 3D view, in window pixels.
const CUBE_CLEARANCE: f32 = 128.;
/// Distance of every pill from the canvas edge.
pub(super) const INSET: f32 = 10.;
/// Room on either side of a divider inside a pill, besides the pill's own gap.
const PILL_DIVIDER_MARGIN: f32 = 6.;
/// The display column: a pill one icon button wide.
const COLUMN: f32 = ICON_BUTTON + 2. * 3. + 2.;
/// One row of the bottom stack: a pill around an icon button.
pub(super) const PILL: f32 = ICON_BUTTON + 2. * 3. + 2.;
/// The corner radius of every pill and floating chip.
pub(super) const PILL_RADIUS: f32 = 10.;
/// The bottom stack, tool settings above the tool dock, which the display column stays clear of.
const BOTTOM_STACK: f32 = PILL + 6. + PILL;

impl EditorWindow {
    pub(super) fn floating_controls(
        &self,
        room: f32,
        w: &Window,
        modal_open: bool,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        if let Some(tool) = self.placement_tool {
            return vec![
                div()
                    .absolute()
                    .bottom(ui_size(INSET))
                    .left(ui_size(INSET))
                    .right(ui_size(INSET))
                    .flex()
                    .justify_center()
                    .child(
                        chrome::pill("floating-placement", cx).max_w_full().child(
                            self.placement_controls(tool, room - 2. * INSET - 8., false, cx),
                        ),
                    )
                    .into_any_element(),
            ];
        }
        let rem = w.rem_size();
        let unit = |value: f32| rem * (value / 16.);
        let mode = self.view_mode();
        let first_person = mode == ViewMode::FirstPerson;
        let texture = mode == ViewMode::Texture;
        let mut controls = Vec::new();

        // The top row: the model pill on the left and the view modes centered on the
        // canvas, clear of the model pill and of the orientation cube on the right.
        // Widths in unzoomed pixels.
        let canvas = room - 2. * INSET;
        let model_pill = 8. + self.model_button_width(true) + 2. + ICON_BUTTON;
        let corner = match mode {
            ViewMode::Perspective | ViewMode::Hybrid => CUBE_CLEARANCE - INSET,
            ViewMode::Texture => COLUMN,
            ViewMode::FirstPerson => 0.,
        };
        // The divider and its margins, the hand choice, then the field of view.
        let hand = if first_person {
            2. * (2. + PILL_DIVIDER_MARGIN) + 1. + 166. + 4. + 96.
        } else {
            0.
        };
        // Include the active Hybrid arrow when deciding whether labels fit.
        let view_pill = |labels: bool| 8. + if labels { 324. } else { 142. } + hand;
        let side = model_pill.max(corner);
        let centered = canvas - 2. * (side + 6.) >= view_pill(false);
        let labels = canvas - 2. * (side + 6.) >= view_pill(true);
        // Where even the off-center spot is too narrow, the view modes move below the model pill.
        let stacked = !centered && canvas - (model_pill + 6.) - (corner + 6.) < view_pill(false);
        let (left, right) = if centered {
            (side, side)
        } else {
            (model_pill, corner)
        };
        let view = chrome::pill("floating-view", cx)
            .flex_shrink_0()
            // At high zoom even a row of its own can be too narrow, so the pill scrolls.
            .max_w_full()
            .overflow_x_scroll()
            .child(self.view_mode_group(labels, false, cx))
            .when(first_person, |pill| {
                pill.child(chrome::divider(cx).mx(ui_size(PILL_DIVIDER_MARGIN)))
                    .child(self.first_person_controls(false, w, cx))
            });
        let top = div()
            .absolute()
            .top(ui_size(INSET))
            .left(ui_size(INSET))
            .right(ui_size(INSET))
            .flex()
            .items_start()
            .child(
                div().flex_shrink_0().min_w(ui_size(left)).child(
                    chrome::pill("floating-model", cx)
                        .flex_shrink_0()
                        .relative()
                        // Measure the whole pill for the centered popup. The model
                        // button above its trigger keeps its own pointer and focus.
                        .child(self.parts_picker(modal_open, true, rem, cx))
                        .child(
                            self.model_button(Look::Ghost, true, cx)
                                .occlude()
                                .h(ui_size(ICON_BUTTON)),
                        )
                        .child(div().size(ui_size(ICON_BUTTON))),
                ),
            );
        if stacked {
            controls.push(top.into_any_element());
            controls.push(
                div()
                    .absolute()
                    .top(ui_size(INSET + ICON_BUTTON + 8. + 6.))
                    .left(ui_size(INSET))
                    .right(ui_size(INSET))
                    .flex()
                    .child(view)
                    .into_any_element(),
            );
        } else {
            controls.push(
                top.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .px(ui_size(6.))
                        .flex()
                        .justify_center()
                        .child(view),
                )
                .child(div().flex_shrink_0().w(ui_size(right)))
                .into_any_element(),
            );
        }

        let compact = self.tool_settings_width(false) + 40. > room;
        let settings = chrome::pill("floating-tool-settings", cx)
            .max_w_full()
            .overflow_x_scroll()
            .gap_2()
            .py(ui_size(4.))
            .px(ui_size(10.))
            .min_h(ui_size(PILL))
            .children(self.tool_settings(compact, w, cx));
        let dock = chrome::pill("floating-tools", cx)
            .max_w_full()
            .overflow_x_scroll()
            .child(self.tool_buttons(cx))
            .child(chrome::divider(cx).mx(ui_size(PILL_DIVIDER_MARGIN)))
            .child(self.color_pair(cx))
            .child(div().flex_shrink_0().w(ui_size(2.)));
        controls.push(
            div()
                .absolute()
                .left(ui_size(INSET))
                .right(ui_size(INSET))
                .bottom(ui_size(INSET))
                .flex()
                .flex_col()
                .items_center()
                .gap(ui_size(6.))
                .child(settings)
                .child(dock)
                .into_any_element(),
        );

        // The display column sits below the orientation cube, which the sheet does not have.
        // It comes after the bottom stack, so on a canvas too short for both it stays on top.
        let column_top = if texture {
            unit(INSET)
        } else {
            px(CUBE_CLEARANCE)
        };
        let mut display = chrome::pill("floating-display", cx)
            .flex_col()
            // Scrolls when a short canvas cannot fit the whole column.
            .max_h_full()
            .overflow_y_scroll()
            .children(
                self.display_toggles()
                    .filter(|(_, _, a)| !texture || !matches!(a, Action::Layers | Action::Lighting))
                    .map(|(k, l, a)| self.display_toggle(k, l, a, cx)),
            );
        if !texture {
            display = display
                .child(
                    chrome::rule(cx)
                        .w(ui_size(20.))
                        .my(ui_size(PILL_DIVIDER_MARGIN)),
                )
                .when(self.can_walkthrough(), |bar| {
                    bar.child(self.walk_button(cx))
                })
                .child(self.bar_control("reset", "Reset camera", None, Action::Reset, cx))
                .child(self.bar_control(
                    "screenshot",
                    "Copy screenshot",
                    None,
                    Action::Capture(false),
                    cx,
                ));
        }
        controls.push(
            div()
                .absolute()
                .top(column_top)
                .bottom(ui_size(INSET + BOTTOM_STACK + 6.))
                // A canvas too short for the reserve still shows one scrolling button.
                .min_h(ui_size(PILL))
                .right(ui_size(INSET))
                .flex()
                .flex_col()
                .items_end()
                .child(display)
                .into_any_element(),
        );

        // Brightness floats beside the lighting toggle, the second button in the column.
        if self.lighting_visible() {
            controls.push(
                div()
                    .occlude()
                    .absolute()
                    .right(ui_size(INSET + COLUMN + 6.))
                    // Centered on the lighting toggle, the second button in the column.
                    .top(column_top + unit(1. + 3. + ICON_BUTTON + 2. + (ICON_BUTTON - PILL) / 2.))
                    .child(self.lighting_popover(
                        "floating-lighting",
                        Anchor::TopRight,
                        true,
                        w,
                        cx,
                    ))
                    .into_any_element(),
            );
        }

        controls
    }
}
