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
                include_bytes!("../../assets/splash.png").to_vec(),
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
                .child(div().text_xl().child("MCSkin3D could not start"))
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
            .relative()
            .size_full()
            .bg(rgb(0x252d33))
            .text_color(rgb(0xffffff))
            .text_size(px(12.))
            .child(
                img(self.artwork.clone())
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Fill),
            )
            .child(
                div()
                    .absolute()
                    .left(px(6.))
                    .right(px(6.))
                    .top(px(2.))
                    .flex()
                    .justify_between()
                    .child(format!("MCSkin3D v{}", env!("CARGO_PKG_VERSION")))
                    .child("Maintained by karilaa-dev"),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(46.))
                    .left(px(6.))
                    .right(px(6.))
                    .flex()
                    .justify_between()
                    .child("Program assets © Paril & whtdragon")
                    .child("Splash © DezoLord"),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(9.))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .text_size(px(13.))
                    .child(self.phase),
            )
            .into_any_element()
    }
}
