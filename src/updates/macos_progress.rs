use anyhow::{Context, Result, anyhow};
use objc2::{MainThreadMarker, MainThreadOnly, rc::autoreleasepool};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSEventMask,
    NSProgressIndicator, NSProgressIndicatorStyle, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSPoint, NSRect, NSSize, NSString};

/// The helper owns this window so closing the editor cannot interrupt the indicator.
pub(super) fn during_install(install: impl FnOnce() -> Result<()> + Send + 'static) -> Result<()> {
    let mtm = MainThreadMarker::new().context("The updater window requires the main thread")?;
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    app.finishLaunching();
    // AppKit can release a window on close. Keep ownership with the retained Rust handle.
    let window = unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            NSRect::new(NSPoint::ZERO, NSSize::new(320., 56.)),
            NSWindowStyleMask::Titled,
            NSBackingStoreType::Buffered,
            false,
        );
        window.setReleasedWhenClosed(false);
        window
    };
    window.setTitle(&NSString::from_str("Updating AE Skin 3D…"));
    let bar = NSProgressIndicator::initWithFrame(
        NSProgressIndicator::alloc(mtm),
        NSRect::new(NSPoint::new(20., 19.), NSSize::new(280., 18.)),
    );
    bar.setStyle(NSProgressIndicatorStyle::Bar);
    bar.setIndeterminate(true);
    window
        .contentView()
        .context("Missing updater window content")?
        .addSubview(&bar);
    window.center();
    window.orderFrontRegardless();
    // The action's sender is optional and the AppKit event loop drives the animation.
    unsafe { bar.startAnimation(None) };
    window.display();

    let task = std::thread::spawn(install);
    while !task.is_finished() {
        autoreleasepool(|_| {
            let until = NSDate::dateWithTimeIntervalSinceNow(0.1);
            // NSDefaultRunLoopMode is a process-lifetime constant provided by Foundation.
            if let Some(event) = app.nextEventMatchingMask_untilDate_inMode_dequeue(
                NSEventMask::Any,
                Some(&until),
                unsafe { NSDefaultRunLoopMode },
                true,
            ) {
                app.sendEvent(&event);
            }
            app.updateWindows();
        });
    }
    window.orderOut(None);
    task.join()
        .map_err(|_| anyhow!("The update helper stopped unexpectedly"))?
}
