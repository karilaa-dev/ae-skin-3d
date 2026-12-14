//! One explicit color selection. Neither platform needs a desktop image.
use super::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(super) use windows::ScreenPick;

impl EditorWindow {
    pub(super) fn screen_pick_button(&self, cx: &Context<Self>) -> AnyElement {
        #[cfg(windows)]
        let active = self.screen_pick.is_some();
        #[cfg(target_os = "macos")]
        let active = false;
        let label = self.app.tr(if active {
            "Click a pixel · Esc to cancel"
        } else {
            "Pick from screen"
        });
        let hint = self
            .app
            .tr("Pick a screen color. Shift-click this button for secondary.");
        chrome::button("screen-picker", chrome::Look::Outline, active, false, cx)
            .accessibility_label(label.clone())
            .tooltip(chrome::tip(hint.into()))
            .child(label)
            .on_click(cx.listener(|this, event: &ClickEvent, w, cx| {
                this.focus.focus(w, cx);
                this.start_screen_pick(event.modifiers().shift, cx);
            }))
            .into_any_element()
    }

    #[cfg(target_os = "macos")]
    fn start_screen_pick(&self, secondary: bool, cx: &mut Context<Self>) {
        use block2::RcBlock;
        use objc2_app_kit::{NSColor, NSColorSampler, NSColorSpace};

        // AppKit retains the sampler and calls the block on the main thread.
        // Pass only the converted color across the callback boundary.
        let (tx, rx) = async_channel::bounded(1);
        let handler = RcBlock::new(move |color: *mut NSColor| {
            // A null color means the user cancelled. The object is valid
            // for the duration of the AppKit callback.
            let Some(color) = (unsafe { color.as_ref() }) else {
                return;
            };
            let rgb = color
                .colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())
                .map(|c| {
                    let [r, g, b] = [c.redComponent(), c.greenComponent(), c.blueComponent()]
                        .map(|v| (v.clamp(0., 1.) * 255.).round() as u8);
                    [r, g, b, 255]
                });
            let _ = tx.try_send(rgb);
        });
        unsafe { NSColorSampler::new().showSamplerWithSelectionHandler(&handler) };
        cx.spawn(async move |this, cx| {
            if let Ok(color) = rx.recv().await {
                let _ = this.update(cx, |this, cx| {
                    if let Some(color) = color {
                        this.picked(color, secondary);
                    } else {
                        this.input_error("Could not read this screen color");
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }
}
