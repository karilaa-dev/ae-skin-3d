//! The saved fraction belongs to the model, regardless of which pane comes first.
use super::{viewport::Pane, *};

const DIVIDER: f32 = 7.;

pub(super) struct SplitDrag {
    start: Point<Pixels>,
    fraction: f32,
}

fn dragged_fraction(side: PreviewSide, initial: f32, delta: f32, span: f32) -> f32 {
    let movement = delta / (span - DIVIDER).max(1.);
    (initial
        + if side.model_first() {
            movement
        } else {
            -movement
        })
    .clamp(0.15, 0.85)
}

impl EditorWindow {
    pub(super) fn hybrid_view(&self, cx: &Context<Self>) -> AnyElement {
        let side = self.app.settings.preview_side;
        let share = self.app.settings.preview_fraction;
        let horizontal = side.horizontal();
        let panel = |pane| {
            let fraction = if pane == Pane::Model {
                share
            } else {
                1. - share
            };
            div()
                .flex()
                .flex_col()
                .min_h_0()
                .min_w_0()
                .flex_basis(relative(fraction))
                .overflow_hidden()
                .child(self.pane(pane, cx))
        };
        let (first, last) = if side.model_first() {
            (Pane::Model, Pane::Sheet)
        } else {
            (Pane::Sheet, Pane::Model)
        };
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .when(!horizontal, |d| d.flex_col())
            .child(panel(first))
            .child(self.split_handle(horizontal, cx))
            .child(panel(last))
            .into_any_element()
    }

    fn split_handle(&self, horizontal: bool, cx: &Context<Self>) -> AnyElement {
        let accent = cx.theme().primary;
        let resizing = self.split_drag.is_some();
        let grip = div()
            .rounded_full()
            .bg(cx.theme().muted_foreground)
            .map(|g| {
                if horizontal {
                    g.w(px(3.)).h(px(30.))
                } else {
                    g.h(px(3.)).w(px(30.))
                }
            });
        div()
            .id("hybrid-divider")
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .map(|d| {
                if horizontal {
                    d.w(px(DIVIDER)).cursor(CursorStyle::ResizeLeftRight)
                } else {
                    d.h(px(DIVIDER)).cursor(CursorStyle::ResizeUpDown)
                }
            })
            .bg(cx.theme().border)
            .hover(move |s| s.bg(accent))
            .when(resizing, |d| d.bg(accent))
            .child(grip)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    this.focus.focus(w, cx);
                    if e.click_count == 2 {
                        this.app.settings.preview_fraction = 0.5;
                        this.persist_ui(cx);
                        return;
                    }
                    this.split_drag = Some(SplitDrag {
                        start: e.position,
                        fraction: this.app.settings.preview_fraction,
                    });
                    cx.notify();
                }),
            )
            .child(self.split_events(cx))
            .into_any_element()
    }

    // Register capture with the divider, before a press. A quick drag can
    // finish over the other pane before the next frame has been painted.
    fn split_events(&self, cx: &Context<Self>) -> AnyElement {
        let motion = cx.listener(|this, e: &MouseMoveEvent, _, cx| {
            if this.split_drag.is_none() {
                return;
            }
            if e.pressed_button != Some(MouseButton::Left) {
                this.cancel_split(cx);
                return;
            }
            cx.stop_propagation();
            this.update_split(e.position, cx);
        });
        let release = cx.listener(|this, e: &MouseUpEvent, _, cx| {
            if e.button != MouseButton::Left || this.split_drag.is_none() {
                return;
            }
            cx.stop_propagation();
            this.update_split(e.position, cx);
            this.split_drag = None;
            this.persist_ui(cx);
        });
        canvas(
            |_, _, _| (),
            move |_, _, w, _| {
                w.on_mouse_event(move |e, phase, w, cx| {
                    if phase == DispatchPhase::Capture {
                        motion(e, w, cx);
                    }
                });
                w.on_mouse_event(move |e, phase, w, cx| {
                    if phase == DispatchPhase::Capture {
                        release(e, w, cx);
                    }
                });
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }

    fn update_split(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(drag) = &self.split_drag else { return };
        let bounds = self.viewport.canvas_bounds(ViewMode::Hybrid);
        let side = self.app.settings.preview_side;
        let delta = pos - drag.start;
        let (offset, span) = if side.horizontal() {
            (delta.x, bounds.size.width)
        } else {
            (delta.y, bounds.size.height)
        };
        self.app.settings.preview_fraction =
            dragged_fraction(side, drag.fraction, offset.into(), span.into());
        cx.notify();
    }

    pub(super) fn cancel_split(&mut self, cx: &mut Context<Self>) {
        if let Some(SplitDrag { fraction, .. }) = self.split_drag.take() {
            self.app.settings.preview_fraction = fraction;
        }
        cx.notify();
    }
}

pub(super) fn combine(
    side: PreviewSide,
    model: &image::RgbaImage,
    sheet: &image::RgbaImage,
) -> image::RgbaImage {
    let (a, b) = if side.model_first() {
        (model, sheet)
    } else {
        (sheet, model)
    };
    let (w, h, x, y) = if side.horizontal() {
        (
            a.width() + b.width(),
            a.height().max(b.height()),
            a.width(),
            0,
        )
    } else {
        (
            a.width().max(b.width()),
            a.height() + b.height(),
            0,
            a.height(),
        )
    };
    let mut result = image::RgbaImage::new(w, h);
    image::imageops::replace(&mut result, a, 0, 0);
    image::imageops::replace(&mut result, b, x.into(), y.into());
    result
}

#[cfg(test)]
mod tests {
    use super::{PreviewSide, combine, dragged_fraction};
    use PreviewSide::*;
    use image::{Rgba, RgbaImage};

    #[test]
    fn dragging_respects_which_edge_the_model_is_on_and_limits_both_panes() {
        for side in [Top, Left, Bottom, Right] {
            let direction = if matches!(side, Top | Left) { 1. } else { -1. };
            assert_eq!(dragged_fraction(side, 0.5, direction * 50., 207.), 0.75);
            assert_eq!(dragged_fraction(side, 0.5, direction * 800., 207.), 0.85);
            assert_eq!(dragged_fraction(side, 0.5, direction * -800., 207.), 0.15);
        }
    }

    #[test]
    fn captures_follow_the_split_and_use_the_actual_pane_sizes() {
        let a = Rgba([255, 64, 0, 255]);
        let b = Rgba([0, 32, 255, 255]);
        for (side, dims, first, last) in [
            (Left, (7, 2), a, b),
            (Right, (7, 2), b, a),
            (Top, (2, 7), a, b),
            (Bottom, (2, 7), b, a),
        ] {
            let model = RgbaImage::from_pixel(2, 2, a);
            let (w, h) = if side.horizontal() { (5, 2) } else { (2, 5) };
            let sheet = RgbaImage::from_pixel(w, h, b);
            let shot = combine(side, &model, &sheet);
            assert_eq!(shot.dimensions(), dims);
            assert_eq!(shot.get_pixel(0, 0), &first);
            assert_eq!(shot.get_pixel(dims.0 - 1, dims.1 - 1), &last);
            assert_eq!(shot.pixels().filter(|p| **p == a).count(), 4);
        }
    }
}
