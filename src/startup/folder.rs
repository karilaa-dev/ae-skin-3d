use super::{errors, splash::Splash};
use crate::session::SessionSetup;
use anyhow::Result;
use gpui_kit::component::{
    ActiveTheme, Disableable,
    button::{Button, ButtonVariants},
};
use gpui_kit::{prelude::*, *};
use mcskin_storage::AppPaths;
use std::path::PathBuf;

pub(super) async fn configure(
    splash: &Entity<Splash>,
    window: AnyWindowHandle,
    cx: &mut AsyncApp,
) -> Result<SessionSetup> {
    let setup = cx
        .background_spawn(async { errors::guard(|| SessionSetup::read(AppPaths::discover()?)) })
        .await?;
    if !setup.needs_library() {
        return Ok(setup);
    }

    let (chosen, selections) = async_channel::bounded(1);
    cx.update_window(window, |_, w, cx| {
        w.set_window_title("Choose a skin folder");
        splash.update(cx, |s, cx| {
            let focus = cx.focus_handle();
            focus.focus(w, cx);
            s.folder = Some(FolderPrompt {
                chosen,
                focus,
                busy: false,
                error: None,
            });
            s.pick_folder(cx);
        });
    })?;
    loop {
        let folder = selections.recv().await?;
        let paths = setup.paths.clone();
        match cx
            .background_spawn(async move { errors::guard(|| SessionSetup::choose(paths, &folder)) })
            .await
        {
            Ok(ready) => {
                splash.update(cx, |s, cx| {
                    s.folder = None;
                    cx.notify();
                });
                return Ok(ready);
            }
            Err(error) => splash.update(cx, |s, cx| {
                if let Some(prompt) = &mut s.folder {
                    prompt.error = Some(format!("{error:#}"));
                    prompt.busy = false;
                    cx.notify();
                }
            }),
        }
    }
}

pub(super) struct FolderPrompt {
    chosen: async_channel::Sender<PathBuf>,
    focus: FocusHandle,
    busy: bool,
    error: Option<String>,
}

impl Splash {
    fn pick_folder(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &mut self.folder else { return };
        if form.busy {
            return;
        }
        form.busy = true;
        form.error = None;
        cx.notify();
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose skin folder".into()),
        });
        cx.spawn(async move |this, cx| {
            let result: Result<Option<Vec<PathBuf>>> = async { Ok(picked.await??) }.await;
            let _ = this.update(cx, |s, cx| {
                let Some(form) = &mut s.folder else { return };
                match result {
                    Ok(Some(mut paths)) if !paths.is_empty() => {
                        let _ = form.chosen.try_send(paths.remove(0));
                    }
                    Ok(_) => form.busy = false,
                    Err(error) => {
                        form.error = Some(format!("Could not open the folder picker: {error:#}"));
                        form.busy = false;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl FolderPrompt {
    pub(super) fn render(&self, cx: &Context<Splash>) -> AnyElement {
        let buttons = div()
            .flex()
            .gap_2()
            .justify_end()
            .child(
                Button::new("quit-library-setup")
                    .label("Quit")
                    .on_click(|_, w, _| w.remove_window()),
            )
            .child(
                Button::new("choose-skin-folder")
                    .primary()
                    .label("Choose folder…")
                    .disabled(self.busy)
                    .on_click(cx.listener(|s, _, _, cx| s.pick_folder(cx))),
            );
        div()
            .size_full()
            .p_6()
            .flex()
            .flex_col()
            .justify_center()
            .gap_3()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|s, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "enter" {
                    s.pick_folder(cx);
                    cx.stop_propagation();
                }
            }))
            .child(div().text_xl().child("Choose a skin folder"))
            .child("Choose the folder where you keep your Minecraft skins. You can start with an empty folder.")
            .when_some(self.error.clone(), |view, error| {
                view.child(div().text_color(cx.theme().danger).child(error))
            })
            .child(buttons)
            .into_any_element()
    }
}
