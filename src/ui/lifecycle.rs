use super::EditorWindow;
use crate::language_editor;
use anyhow::Result;
use gpui::{AnyWindowHandle, App, Entity, Global, PromptLevel};
use gpui_kit::base::Root;

#[cfg(target_os = "macos")]
gpui::actions!(app, [CloseWindow, QuitApplication, OpenSettings]);

#[cfg(target_os = "macos")]
#[derive(Clone, PartialEq, gpui::Action)]
#[action(no_json, no_register)]
pub(super) struct NativeSceneCommand(pub(super) Option<mcskin_storage::SceneId>);

#[cfg(target_os = "macos")]
fn dispatch_to_editor(action: super::controls::Action, cx: &mut App) {
    cx.defer(move |cx| {
        if let Some((handle, editor)) = editor(cx) {
            let _ = handle.update(cx, |_, window, cx| {
                window.activate_window();
                editor.update(cx, |this, cx| {
                    if !this.panels.modal_open()
                        && this.model_dialog.is_none()
                        && !this.shortcuts.open
                    {
                        this.act(action, window, cx);
                    }
                });
            });
        }
    });
}

#[cfg(target_os = "macos")]
pub(crate) fn startup_menu(cx: &mut App) {
    cx.on_action(|_: &CloseWindow, cx| close_active_window(cx));
    cx.on_action(|_: &QuitApplication, cx| request_quit(cx));
    cx.on_action(|_: &OpenSettings, cx| dispatch_to_editor(super::controls::Action::Settings, cx));
    // The application menu also works when the language window has focus.
    cx.on_action(|cmd: &NativeSceneCommand, cx| {
        use super::controls::Action;
        let action = cmd
            .0
            .clone()
            .map_or(Action::OpenScenes, Action::SelectScene);
        dispatch_to_editor(action, cx);
    });
    // The native items get key equivalents from these bindings. Scope them so
    // they cannot claim the user's customized shortcuts once the editor opens.
    cx.bind_keys([
        gpui::KeyBinding::new("cmd-w", CloseWindow, Some("Startup")),
        gpui::KeyBinding::new("cmd-q", QuitApplication, Some("Startup")),
    ]);
    set_basic_menu(cx);
    // The language editor can stay open after the skin editor closes.
    cx.on_window_closed(|cx, _| {
        if !cx.windows().is_empty() && editor(cx).is_none() {
            set_basic_menu(cx);
        }
    })
    .detach();
}

#[cfg(target_os = "macos")]
fn set_basic_menu(cx: &App) {
    cx.set_menus([
        gpui::Menu::new("AE Skin 3D")
            .items([gpui::MenuItem::action("Quit AE Skin 3D", QuitApplication)]),
        gpui::Menu::new("File").items([gpui::MenuItem::action("Close Window", CloseWindow)]),
    ]);
    super::navigation::decorate_startup_menu();
}

#[cfg(target_os = "macos")]
fn close_active_window(cx: &mut App) {
    let Some(active) = cx.active_window() else {
        return;
    };
    cx.defer(move |cx| {
        let _ = active.update(cx, |_, w, cx| {
            let content = Root::read(w, cx).view().clone();
            if let Ok(editor) = content.clone().downcast::<EditorWindow>() {
                editor.update(cx, |this, cx| {
                    if this.confirm_close(w, cx) {
                        w.remove_window();
                    }
                });
            } else if !language_editor::close_catalog(content, w, cx) {
                w.remove_window(); // Setup or startup error window.
            }
        });
    });
}

fn editor(cx: &App) -> Option<(AnyWindowHandle, Entity<EditorWindow>)> {
    cx.windows().into_iter().find_map(|w| {
        w.read::<Root, _, _>(cx, |root, cx| root.read(cx).view().clone().downcast().ok())
            .ok()?
            .map(|editor| (w, editor))
    })
}

fn front_window(cx: &App) -> Option<AnyWindowHandle> {
    cx.active_window().or_else(|| cx.windows().first().copied())
}

#[derive(Default)]
struct QuitPrompt {
    open: bool,
}
impl Global for QuitPrompt {}

pub(crate) fn request_quit(cx: &mut App) {
    // A menu callback can run during an editor update. Release that borrow
    // before looking for edited documents across all open windows.
    cx.defer(|cx| {
        if cx.default_global::<QuitPrompt>().open {
            return;
        }
        let dirty_skins = editor(cx).is_some_and(|(_, editor)| {
            editor.update(cx, |this, _| {
                this.app.editor.end();
                this.app.has_dirty()
            })
        });
        if !dirty_skins && !language_editor::has_unsaved(cx) {
            finish_quit(false, cx);
            return;
        }
        let Some(window) = front_window(cx) else {
            return;
        };
        let Ok(answer) = window.update(cx, |_, w, cx| {
            w.prompt(
                PromptLevel::Warning,
                "Save your edits before quitting?",
                None,
                &["Save all", "Discard changes", "Cancel"],
                cx,
            )
        }) else {
            return;
        };
        cx.default_global::<QuitPrompt>().open = true;
        cx.spawn(async move |cx| {
            let choice = answer.await.unwrap_or(2);
            let saved = if choice == 0 {
                cx.update(|cx| language_editor::save_all(cx)).await
            } else {
                Ok(false)
            };
            cx.update(|cx| {
                cx.default_global::<QuitPrompt>().open = false;
                match saved {
                    Ok(true) if language_editor::has_unsaved(cx) => request_quit(cx),
                    Ok(true) => finish_quit(true, cx),
                    Ok(false) if choice == 1 => finish_quit(false, cx),
                    Err(error) => show_error(error, cx),
                    _ => {}
                }
            });
        })
        .detach();
    });
}

fn finish_quit(save: bool, cx: &mut App) {
    if let Some((_, editor)) = editor(cx) {
        let result: Result<()> = editor.update(cx, |this, _| {
            if save {
                this.app.save_all()?;
            }
            this.app.persist_settings()
        });
        if let Err(error) = result {
            show_error(error, cx);
            return;
        }
    }
    cx.quit();
}

fn show_error(error: anyhow::Error, cx: &mut App) {
    if let Some(window) = front_window(cx) {
        let _ = window.update(cx, |_, w, cx| {
            w.prompt(
                PromptLevel::Critical,
                "Could not save changes",
                Some(&format!("{error:#}")),
                &["OK"],
                cx,
            )
        });
    }
}
