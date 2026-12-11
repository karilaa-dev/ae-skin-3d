use super::*;
use std::ptr::null_mut;
use windows_sys::Win32::{
    Foundation::POINT,
    Graphics::Gdi::{GetDC, GetPixel, ReleaseDC},
    UI::WindowsAndMessaging::GetCursorPos,
};

fn cursor_color() -> Option<[u8; 4]> {
    let mut point = POINT::default();
    // The cursor and desktop DC use the same screen coordinates, including
    // negative coordinates on displays left of the primary monitor.
    let pixel = unsafe {
        if GetCursorPos(&mut point) == 0 {
            return None;
        }
        let dc = GetDC(null_mut());
        if dc.is_null() {
            return None;
        }
        let pixel = GetPixel(dc, point.x, point.y);
        ReleaseDC(null_mut(), dc);
        pixel
    };
    let [r, g, b, _] = pixel.to_le_bytes();
    (pixel != u32::MAX).then_some([r, g, b, 255])
}

impl EditorWindow {
    pub(in crate::ui) fn screen_pick_button(&self, cx: &Context<Self>) -> AnyElement {
        let label = self.app.tr("Drag to pick");
        let hint = self
            .app
            .tr("Drag onto a screen pixel and release. Shift for secondary, Esc to cancel.");
        // GPUI captures the mouse for the window on WM_LBUTTONDOWN and
        // delivers the release even outside it. Keep the button in place
        // throughout the drag so releasing back on it cancels the pick.
        chrome::button(
            "screen-picker",
            chrome::Look::Outline,
            self.screen_drag.is_some(),
            false,
            cx,
        )
        .accessibility_label(hint.clone())
        .tooltip(chrome::tip(hint.into()))
        .cursor(CursorStyle::Crosshair)
        .child(label)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, w, cx| {
                this.focus.focus(w, cx);
                this.screen_drag = Some(event.modifiers.shift);
                cx.stop_propagation();
                cx.notify();
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.screen_drag = None;
                cx.notify();
            }),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|this, event: &MouseUpEvent, _, cx| {
                let Some(secondary) = this.screen_drag.take() else {
                    return;
                };
                if let Some(color) = cursor_color() {
                    this.picked(color, secondary || event.modifiers.shift);
                } else {
                    this.input_error("Could not read this screen color");
                }
                cx.stop_propagation();
                cx.notify();
            }),
        )
        .into_any_element()
    }
}
