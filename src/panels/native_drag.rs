//! Promote a GPUI tree drag to a native file drag on backends without a
//! platform drag source. GPUI handles the Wayland and macOS handoff itself.
use super::{DraggedPath, EditorWindow};
use gpui::{Bounds, Context, DragMoveEvent, MouseButton, Point, Window};
#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod x11;

impl EditorWindow {
    pub(super) fn promote_drag(
        &mut self,
        drag: &DragMoveEvent<DraggedPath>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if drag.event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let inside =
            Bounds::new(Point::default(), window.viewport_size()).contains(&drag.event.position);
        let Some(item) = drag.dragged_item().downcast_ref::<DraggedPath>() else {
            return;
        };
        #[cfg(target_os = "linux")]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let Ok(handle) = HasWindowHandle::window_handle(window) else {
                return;
            };
            let xid = match handle.as_raw() {
                RawWindowHandle::Xcb(xcb) => xcb.window.get(),
                RawWindowHandle::Xlib(xlib) => xlib.window as u32,
                _ => return,
            };
            if inside && x11::pointer_over(xid) {
                return;
            }
            let path = item.path.clone();
            cx.stop_active_drag(window);
            // Xdnd polls at 12ms and blocks up to 5s on drop; keep it off GPUI's background pool.
            let (tx, rx) = async_channel::bounded(1);
            std::thread::spawn(move || {
                let _ = tx.send_blocking(x11::drag_file(&path));
            });
            cx.spawn(async move |this, cx| {
                if let Ok(Err(error)) = rx.recv().await {
                    let _ = this.update(cx, |this, cx| {
                        this.report(Err(error));
                        cx.notify();
                    });
                }
            })
            .detach();
        }
        #[cfg(windows)]
        {
            if inside && !windows::pointer_outside(window) {
                return;
            }
            cx.stop_active_drag(window);
            let result = windows::drag_file(window, &item.path, cx);
            self.report(result);
            cx.notify();
        }
    }
}
