use anyhow::{Context, Result, anyhow};
use block2::RcBlock;
use core_graphics::display::CGDisplay;
use objc2::{rc::Retained, runtime::AnyObject};
use objc2_app_kit::{NSEvent, NSEventMask};
use std::{cell::Cell, ptr::NonNull, rc::Rc};

pub(in crate::ui) struct Capture {
    monitor: Retained<AnyObject>,
    motion: Rc<Cell<[f32; 2]>>,
    display: CGDisplay,
}

impl Capture {
    pub(super) fn new() -> Result<Self> {
        let motion = Rc::new(Cell::new([0.; 2]));
        let accumulator = Rc::clone(&motion);
        let events = NSEventMask::MouseMoved
            | NSEventMask::LeftMouseDragged
            | NSEventMask::RightMouseDragged
            | NSEventMask::OtherMouseDragged;
        let handler = RcBlock::new(move |event: NonNull<NSEvent>| {
            // AppKit local monitors run on the main thread with a live event.
            let e = unsafe { event.as_ref() };
            let [x, y] = accumulator.get();
            accumulator.set([x + e.deltaX() as f32, y + e.deltaY() as f32]);
            event.as_ptr()
        });
        let monitor =
            unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(events, &handler) }
                .context("Could not monitor mouse motion")?;
        let display = CGDisplay::main();
        if let Err(e) = display.hide_cursor() {
            unsafe { NSEvent::removeMonitor(&monitor) };
            return Err(anyhow!("Could not hide the cursor ({e})"));
        }
        if let Err(e) = CGDisplay::associate_mouse_and_mouse_cursor_position(false) {
            let _ = display.show_cursor();
            unsafe { NSEvent::removeMonitor(&monitor) };
            return Err(anyhow!("Could not capture the cursor ({e})"));
        }
        Ok(Self {
            monitor,
            motion,
            display,
        })
    }

    pub(super) fn delta(&self) -> [f32; 2] {
        self.motion.replace([0.; 2])
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        unsafe { NSEvent::removeMonitor(&self.monitor) };
        let _ = CGDisplay::associate_mouse_and_mouse_cursor_position(true);
        let _ = self.display.show_cursor();
    }
}
