use anyhow::{Context, Result, anyhow};
use block2::RcBlock;
use core_graphics::display::CGDisplay;
use objc2::{rc::Retained, runtime::AnyObject};
use objc2_app_kit::{NSEvent, NSEventMask, NSEventType};
use std::{cell::Cell, ptr::NonNull, rc::Rc};

pub(in crate::ui) struct Capture {
    monitor: Retained<AnyObject>,
    input: Rc<Cell<super::PointerInput>>,
    display: CGDisplay,
}

impl Capture {
    pub(super) fn new() -> Result<Self> {
        let input = Rc::new(Cell::new(super::PointerInput::default()));
        let accumulator = Rc::clone(&input);
        let events = NSEventMask::MouseMoved
            | NSEventMask::LeftMouseDown
            | NSEventMask::LeftMouseDragged
            | NSEventMask::RightMouseDragged
            | NSEventMask::OtherMouseDragged;
        let handler = RcBlock::new(move |event: NonNull<NSEvent>| {
            // AppKit local monitors run on the main thread with a live event.
            let e = unsafe { event.as_ref() };
            let (mut delta, mut punched) = accumulator.get();
            if e.r#type() == NSEventType::LeftMouseDown {
                // Observe the physical press before GPUI translates Ctrl+click.
                punched = true;
            } else {
                delta[0] += e.deltaX() as f32;
                delta[1] += e.deltaY() as f32;
            }
            accumulator.set((delta, punched));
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
            input,
            display,
        })
    }

    pub(super) fn input(&self) -> super::PointerInput {
        self.input.take()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        unsafe { NSEvent::removeMonitor(&self.monitor) };
        let _ = CGDisplay::associate_mouse_and_mouse_cursor_position(true);
        let _ = self.display.show_cursor();
    }
}
