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
        w.set_window_title("Choose skin folders");
        splash.update(cx, |s, cx| {
            let focus = cx.focus_handle();
            focus.focus(w, cx);
            s.folder = Some(FolderPrompt {
                chosen,
                focus,
                folders: Vec::new(),
                busy: false,
                error: None,
            });
            cx.notify();
        });
    })?;
    loop {
        let folders = selections.recv().await?;
        let paths = setup.paths.clone();
        match cx
            .background_spawn(
                async move { errors::guard(|| SessionSetup::choose(paths, &folders)) },
            )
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
    chosen: async_channel::Sender<Vec<PathBuf>>,
    focus: FocusHandle,
    folders: Vec<PathBuf>,
    busy: bool,
    error: Option<String>,
}

impl Splash {
    fn pick_folders(&mut self, cx: &mut Context<Self>) {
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
            multiple: true,
            prompt: Some("Add folders".into()),
        });
        cx.spawn(async move |this, cx| {
            let result: Result<Option<Vec<PathBuf>>> = async { Ok(picked.await??) }.await;
            let _ = this.update(cx, |s, cx| {
                let Some(form) = &mut s.folder else { return };
                match result {
                    Ok(paths) => {
                        for path in paths.into_iter().flatten() {
                            if !form.folders.contains(&path) {
                                form.folders.push(path);
                            }
                        }
                    }
                    Err(error) => {
                        form.error = Some(format!("Could not open the folder picker: {error:#}"));
                    }
                }
                form.busy = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn open_library(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &mut self.folder else { return };
        if !form.busy && !form.folders.is_empty() {
            form.busy = true;
            form.error = None;
            let _ = form.chosen.try_send(form.folders.clone());
            cx.notify();
        }
    }
}

impl FolderPrompt {
    pub(super) fn render(&self, cx: &Context<Splash>) -> AnyElement {
        let rows = div()
            .id("selected-library-folders")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .children(self.folders.iter().enumerate().map(|(index, path)| {
                let folder = path.clone();
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(path.display().to_string()))
                    .child(
                        Button::new(("remove-library-folder", index))
                            .ghost()
                            .label("Remove")
                            .disabled(self.busy)
                            .on_click(cx.listener(move |s, _, _, cx| {
                                if let Some(form) = &mut s.folder {
                                    form.folders.retain(|path| path != &folder);
                                    form.error = None;
                                    cx.notify();
                                }
                            })),
                    )
            }));
        let buttons = div()
            .flex()
            .gap_2()
            .child(
                Button::new("choose-skin-folders")
                    .when(self.folders.is_empty(), |button| button.primary())
                    .label("Add folders…")
                    .track_focus(&self.focus)
                    .disabled(self.busy)
                    .on_click(cx.listener(|s, _, _, cx| s.pick_folders(cx))),
            )
            .child(div().flex_1())
            .child(
                Button::new("quit-library-setup")
                    .label("Quit")
                    .on_click(|_, w, _| w.remove_window()),
            )
            .child(
                Button::new("open-library")
                    .when(!self.folders.is_empty(), |button| button.primary())
                    .label("Open editor")
                    .disabled(self.busy || self.folders.is_empty())
                    .on_click(cx.listener(|s, _, _, cx| s.open_library(cx))),
            );
        div()
            .size_full()
            .p_6()
            .flex()
            .flex_col()
            .gap_3()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .key_context("Startup")
            .child(div().text_xl().child("Choose skin folders"))
            .child("Add the folders where you keep your Minecraft skins. Empty folders work too.")
            .child(rows)
            .when_some(self.error.clone(), |view, error| {
                view.child(div().text_color(cx.theme().danger).child(error))
            })
            .child(buttons)
            .into_any_element()
    }
}
