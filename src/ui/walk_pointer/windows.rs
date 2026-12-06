//! WM_INPUT supplies physical motion while the system pointer is confined.
use anyhow::{Context, Result, ensure};
use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{cell::Cell, io, ptr};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::ClientToScreen,
    UI::{
        Input::{
            self, GetRawInputData, GetRegisteredRawInputDevices, RAWINPUT, RAWINPUTDEVICE,
            RAWINPUTHEADER, RID_INPUT, RIDEV_REMOVE, RIM_TYPEMOUSE, RegisterRawInputDevices,
        },
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            ClipCursor, GetClientRect, GetClipCursor, GetCursorPos, GetForegroundWindow,
            RI_MOUSE_LEFT_BUTTON_DOWN, SetCursorPos, ShowCursor, WM_INPUT,
        },
    },
};

const DEVICE_SIZE: u32 = size_of::<RAWINPUTDEVICE>() as u32;
const HEADER_SIZE: u32 = size_of::<RAWINPUTHEADER>() as u32;
const POINTER_PAGE: u16 = 1;
const MOUSE_USAGE: u16 = 2;

pub(in crate::ui) struct Capture {
    hwnd: HWND,
    /// Stable address provided to our UI-thread subclass for its entire lifetime.
    input: Box<Cell<super::PointerInput>>,
    previous: RAWINPUTDEVICE,
    origin: POINT,
    clip: RECT,
    hidden: u32,
}

fn check(ok: i32) -> io::Result<()> {
    if ok != 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn previous_registration() -> Result<RAWINPUTDEVICE> {
    let mut count = 0;
    let size = unsafe { GetRegisteredRawInputDevices(ptr::null_mut(), &mut count, DEVICE_SIZE) };
    ensure!(size != u32::MAX, "Could not read mouse registration");
    if count != 0 {
        let mut devices = vec![RAWINPUTDEVICE::default(); count as usize];
        let found =
            unsafe { GetRegisteredRawInputDevices(devices.as_mut_ptr(), &mut count, DEVICE_SIZE) };
        ensure!(found != u32::MAX, "Could not read mouse registration");
        if let Some(previous) = devices
            .into_iter()
            .take(found as usize)
            .find(|d| d.usUsagePage == POINTER_PAGE && d.usUsage == MOUSE_USAGE)
        {
            return Ok(previous);
        }
    }
    Ok(RAWINPUTDEVICE {
        usUsagePage: POINTER_PAGE,
        usUsage: MOUSE_USAGE,
        dwFlags: RIDEV_REMOVE,
        hwndTarget: ptr::null_mut(),
    })
}

impl Capture {
    pub(super) fn new(window: &Window) -> Result<Self> {
        let RawWindowHandle::Win32(h) = HasWindowHandle::window_handle(window)?.as_raw() else {
            anyhow::bail!("No native window for mouse capture");
        };
        let hwnd = h.hwnd.get() as HWND;
        let mut origin = POINT::default();
        let mut clip = RECT::default();
        let mut bounds = RECT::default();
        unsafe {
            ensure!(
                GetForegroundWindow() == hwnd,
                "Activate the editor before starting walkthrough"
            );
            check(GetCursorPos(&mut origin))?;
            check(GetClipCursor(&mut clip))?;
            check(GetClientRect(hwnd, &mut bounds))?;
        }
        let mut center = POINT {
            x: (bounds.left + bounds.right) / 2,
            y: (bounds.top + bounds.bottom) / 2,
        };
        unsafe {
            check(ClientToScreen(hwnd, &mut center))?;
        }
        let previous = previous_registration()?;
        let input = Box::new(Cell::new(super::PointerInput::default()));
        let id = ptr::from_ref(&*input) as usize;
        let device = RAWINPUTDEVICE {
            usUsagePage: POINTER_PAGE,
            usUsage: MOUSE_USAGE,
            dwFlags: 0,
            hwndTarget: hwnd,
        };
        unsafe {
            check(SetWindowSubclass(hwnd, Some(on_message), id, id))?;
            if let Err(e) = check(RegisterRawInputDevices(&device, 1, DEVICE_SIZE)) {
                RemoveWindowSubclass(hwnd, Some(on_message), id);
                return Err(e).context("Could not capture raw mouse input");
            }
        }
        let mut capture = Self {
            hwnd,
            input,
            previous,
            origin,
            clip,
            hidden: 0,
        };
        let point = RECT {
            left: center.x,
            top: center.y,
            right: center.x + 1,
            bottom: center.y + 1,
        };
        unsafe {
            check(ClipCursor(&point)).context("Could not confine the cursor")?;
            // Match every decrement on exit so preexisting visibility is preserved.
            loop {
                capture.hidden += 1;
                if ShowCursor(0) < 0 {
                    break;
                }
            }
        }
        Ok(capture)
    }

    pub(super) fn input(&mut self) -> Result<super::PointerInput> {
        ensure!(
            unsafe { GetForegroundWindow() } == self.hwnd,
            "Mouse capture lost focus"
        );
        Ok(self.input.take())
    }
}

unsafe extern "system" fn on_message(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    if msg == WM_INPUT {
        let mut raw = RAWINPUT::default();
        let mut bytes = size_of::<RAWINPUT>() as u32;
        // The LPARAM is only valid during this WM_INPUT callback.
        let read = unsafe {
            GetRawInputData(
                lp as _,
                RID_INPUT,
                ptr::from_mut(&mut raw).cast(),
                &mut bytes,
                HEADER_SIZE,
            )
        };
        if read != u32::MAX && read >= HEADER_SIZE && raw.header.dwType == RIM_TYPEMOUSE {
            let mouse = unsafe { raw.data.mouse };
            let input = unsafe { &*(data as *const Cell<super::PointerInput>) };
            let (mut delta, punched) = input.get();
            let flags = u32::from(unsafe { mouse.Anonymous.Anonymous.usButtonFlags });
            if mouse.usFlags & Input::MOUSE_MOVE_ABSOLUTE == 0 {
                delta[0] += mouse.lLastX as f32;
                delta[1] += mouse.lLastY as f32;
            }
            input.set((delta, punched || flags & RI_MOUSE_LEFT_BUTTON_DOWN != 0));
        }
    }
    // Always let GPUI and DefWindowProc complete WM_INPUT cleanup.
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let id = ptr::from_ref(&*self.input) as usize;
        unsafe {
            RemoveWindowSubclass(self.hwnd, Some(on_message), id);
            RegisterRawInputDevices(&self.previous, 1, DEVICE_SIZE);
            ClipCursor(&self.clip);
            SetCursorPos(self.origin.x, self.origin.y);
            for _ in 0..self.hidden {
                ShowCursor(1);
            }
        }
    }
}
