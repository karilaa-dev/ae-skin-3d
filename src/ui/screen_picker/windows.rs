use super::*;
use std::{cell::RefCell, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{LPARAM, LRESULT, POINT, WPARAM},
    Graphics::Gdi::{GetDC, GetPixel, ReleaseDC},
    System::LibraryLoader::GetModuleHandleW,
    UI::WindowsAndMessaging::{
        CallNextHookEx, HC_ACTION, HHOOK, MSLLHOOKSTRUCT, SetWindowsHookExW, UnhookWindowsHookEx,
        WH_MOUSE_LL, WM_LBUTTONDOWN, WM_LBUTTONUP,
    },
};

fn screen_color(point: POINT) -> Option<[u8; 4]> {
    // Both the low-level click and the desktop DC use screen coordinates,
    // including negative origins on displays left of the primary monitor.
    let pixel = unsafe {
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

enum Click {
    Press(POINT),
    Release,
}

struct Pending {
    sender: async_channel::Sender<Click>,
    pressed: bool,
}

// Windows calls a low-level mouse hook on the installing UI thread. Only
// listen while the user has explicitly armed the one-click sampler.
thread_local! {
    static PENDING: RefCell<Option<Pending>> = const { RefCell::new(None) };
}

pub(in crate::ui) struct ScreenPick {
    hook: HHOOK,
    _task: Task<()>,
}

impl Drop for ScreenPick {
    fn drop(&mut self) {
        unsafe { UnhookWindowsHookEx(self.hook) };
        PENDING.set(None);
    }
}

unsafe extern "system" fn on_click(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let message = wp as u32;
    if code == HC_ACTION as i32 && matches!(message, WM_LBUTTONDOWN | WM_LBUTTONUP) {
        let consumed = PENDING.with_borrow_mut(|pending| {
            let Some(pick) = pending else { return false };
            if message == WM_LBUTTONDOWN {
                // Copy only the click position. Do GDI work outside the hook.
                let point = unsafe { (*(lp as *const MSLLHOOKSTRUCT)).pt };
                pick.pressed = pick.sender.try_send(Click::Press(point)).is_ok();
                pick.pressed
            } else if pick.pressed {
                let _ = pick.sender.try_send(Click::Release);
                *pending = None;
                true
            } else {
                false
            }
        });
        if consumed {
            // Neither the editor nor an application beneath the cursor
            // should act on either half of the selection click.
            return 1;
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, wp, lp) }
}

impl EditorWindow {
    pub(super) fn start_screen_pick(&mut self, secondary: bool, cx: &mut Context<Self>) {
        if self.screen_pick.take().is_some() {
            cx.notify();
            return;
        }
        let hook = unsafe {
            SetWindowsHookExW(WH_MOUSE_LL, Some(on_click), GetModuleHandleW(null_mut()), 0)
        };
        if hook.is_null() {
            self.input_error("Could not start the screen color picker");
            cx.notify();
            return;
        }
        let (sender, receiver) = async_channel::bounded(2);
        PENDING.set(Some(Pending {
            sender,
            pressed: false,
        }));
        let task = cx.spawn(async move |this, cx| {
            let Ok(Click::Press(point)) = receiver.recv().await else {
                return;
            };
            let color = screen_color(point);
            let _ = receiver.recv().await;
            let _ = this.update(cx, |this, cx| {
                this.screen_pick = None;
                if let Some(color) = color {
                    this.picked(color, secondary);
                } else {
                    this.input_error("Could not read this screen color");
                }
                cx.notify();
            });
        });
        self.screen_pick = Some(ScreenPick { hook, _task: task });
        cx.notify();
    }
}
