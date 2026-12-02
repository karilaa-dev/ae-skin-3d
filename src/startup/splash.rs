use gpui_kit::component::{
    ActiveTheme,
    button::{Button, ButtonVariants},
};
use gpui_kit::{prelude::*, *};
use std::sync::Arc;

pub(super) struct Splash {
    artwork: Arc<Image>,
    pub phase: &'static str,
    pub error: Option<String>,
    pub(super) folder: Option<super::folder::FolderPrompt>,
}

impl Splash {
    pub fn new() -> Self {
        Self {
            artwork: Arc::new(Image::from_bytes(
                ImageFormat::Png,
                crate::assets::APP_ICON.to_vec(),
            )),
            phase: "Starting…",
            error: None,
            folder: None,
        }
    }
}

impl Render for Splash {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(prompt) = &self.folder {
            return prompt.render(cx);
        }
        if let Some(detail) = &self.error {
            let copied = detail.clone();
            return div()
                .size_full()
                .p_5()
                .gap_3()
                .flex()
                .flex_col()
                .bg(cx.theme().background)
                .text_color(cx.theme().foreground)
                .child(div().text_xl().child("AE Skin 3D could not start"))
                .child(
                    div()
                        .id("startup-error")
                        .flex_1()
                        .overflow_y_scroll()
                        .child(detail.clone()),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .justify_end()
                        .child(
                            Button::new("copy-startup-error")
                                .label("Copy details")
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))
                                }),
                        )
                        .child(
                            Button::new("close-startup-error")
                                .primary()
                                .label("Close")
                                .on_click(|_, window, _| window.remove_window()),
                        ),
                )
                .into_any_element();
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(img(self.artwork.clone()).size(px(96.)))
            .child(div().text_xl().child("AE Skin 3D"))
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("v{} · {}", env!("CARGO_PKG_VERSION"), self.phase)),
            )
            .into_any_element()
    }
}
