//! Native relative motion and cursor ownership for a single walkthrough session.
//! The guard is dropped by the editor on Escape, focus loss, or window teardown.
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod x11;

use anyhow::Result;
use gpui::Window;

type PointerInput = ([f32; 2], bool);

#[derive(Default)]
pub(super) struct WalkPointerCache {
    #[cfg(target_os = "linux")]
    wayland: Option<std::rc::Rc<wayland::Resources>>,
}

pub(super) enum WalkPointer {
    #[cfg(target_os = "linux")]
    X11(Box<x11::Capture>),
    #[cfg(target_os = "linux")]
    Wayland(Box<wayland::Capture>),
    #[cfg(target_os = "macos")]
    Mac(macos::Capture),
    #[cfg(windows)]
    Win(windows::Capture),
}

impl WalkPointer {
    pub(super) fn capture(window: &Window, _cache: &mut WalkPointerCache) -> Result<Self> {
        anyhow::ensure!(
            window.is_window_active(),
            "Activate the editor before starting walkthrough"
        );
        #[cfg(target_os = "linux")]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            match HasWindowHandle::window_handle(window)?.as_raw() {
                RawWindowHandle::Xcb(h) => {
                    Ok(Self::X11(Box::new(x11::Capture::new(h.window.get())?)))
                }
                RawWindowHandle::Xlib(h) => {
                    Ok(Self::X11(Box::new(x11::Capture::new(h.window as u32)?)))
                }
                RawWindowHandle::Wayland(h) => Ok(Self::Wayland(Box::new(wayland::Capture::new(
                    window,
                    h.surface,
                    &mut _cache.wayland,
                )?))),
                _ => anyhow::bail!("This display does not provide relative mouse input"),
            }
        }
        #[cfg(target_os = "macos")]
        {
            Ok(Self::Mac(macos::Capture::new()?))
        }
        #[cfg(windows)]
        {
            Ok(Self::Win(windows::Capture::new(window)?))
        }
    }

    /// GPUI installs its new cursor after the first capture overlay is painted.
    /// Let the Wayland backend reassert the hidden cursor after that transition.
    pub(super) fn overlay_paint_signal(&self) -> Option<std::rc::Rc<std::cell::Cell<bool>>> {
        #[cfg(target_os = "linux")]
        if let Self::Wayland(c) = self {
            return Some(std::rc::Rc::clone(&c.overlay_painted));
        }
        None
    }

    /// Physical movement (right/down positive) and a left press during the grab.
    pub(super) fn input(&mut self) -> Result<PointerInput> {
        match self {
            #[cfg(target_os = "linux")]
            Self::X11(c) => c.input(),
            #[cfg(target_os = "linux")]
            Self::Wayland(c) => c.input(),
            #[cfg(target_os = "macos")]
            Self::Mac(c) => Ok(c.input()),
            #[cfg(windows)]
            Self::Win(c) => c.input(),
        }
    }
}
