#[path = "popup/image.rs"]
mod image;

use gpui_kit::component::{WindowExt as _, dialog::DialogFooter, text::TextView};
use gpui_kit::{prelude::*, *};
use mcskin_library::Release;

use crate::ui::{
    EditorWindow,
    chrome::{self, Look},
    ui_size,
};

pub(super) fn prompt(
    release: &Release,
    action: &'static str,
    message: Option<&'static str>,
    window: &mut Window,
    cx: &mut Context<EditorWindow>,
) -> impl Future<Output = Result<usize, async_channel::RecvError>> + use<> {
    let (answer, reply) = async_channel::bounded(1);
    let title = SharedString::from(release.name.clone());
    let notes = release.notes().map(SharedString::from);
    let release_url = url::Url::parse(&release.url).ok();
    let message = message.or_else(|| notes.is_none().then_some("A new version is available."));
    window.open_dialog(cx, move |dialog, window, cx| {
        let button = |id, look, label, choice| {
            let answer = answer.clone();
            chrome::text_button(id, look, label, false, cx).on_click(move |_, window, cx| {
                let _ = answer.try_send(choice);
                window.close_dialog(cx);
            })
        };
        let confirm = answer.clone();
        let dismiss = answer.clone();
        dialog
            .title(title.clone())
            .w(ui_size(620.).to_pixels(window.rem_size()))
            .when_some(message, |dialog, message| dialog.child(message))
            .when_some(notes.clone(), |dialog, notes| {
                let release_url = release_url.clone();
                let image_base = release_url.clone();
                dialog.child(
                    TextView::markdown("update-release-notes", notes)
                        .selectable(true)
                        .image_source(move |uri| image::source(image_base.as_ref(), uri))
                        .link(move |link, _| {
                            let target = release_url.as_ref()?.join(&link.url).ok()?;
                            matches!(target.scheme(), "http" | "https")
                                .then(|| link.clone().url(target.to_string()))
                        }),
                )
            })
            // Like every dialog footer, the primary action comes last.
            .footer(
                DialogFooter::new()
                    .flex_wrap()
                    .child(button("later", Look::Outline, "Later", 2))
                    .child(button("skip-update", Look::Outline, "Skip this version", 1))
                    .child(button("apply-update", Look::Primary, action, 0)),
            )
            .on_ok(move |_, _, _| {
                let _ = confirm.try_send(0);
                true
            })
            .on_close(move |_, _, _| {
                let _ = dismiss.try_send(2);
            })
    });
    async move { reply.recv().await }
}
