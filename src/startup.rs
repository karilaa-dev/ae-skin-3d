//! Load the session before opening the editor or asking for a first-run library.
mod errors;
mod files;
mod folder;

use crate::{assets::Assets, session::Session, ui, updates};
use anyhow::Result;
use gpui_kit::{prelude::*, *};
use std::{cell::Cell, path::PathBuf, process::ExitCode, rc::Rc};

pub(crate) fn launch() -> ExitCode {
    errors::install_panic_hook();
    let result = errors::guard(|| {
        if updates::handle_helper_mode()? {
            return Ok(ExitCode::SUCCESS);
        }
        run(std::env::args_os().skip(1).map(PathBuf::from).collect())
    });
    match result {
        Ok(code) => code,
        Err(error) => {
            let detail = errors::report(&error);
            if !mcskin_library::report_update_startup_failure(&detail) {
                errors::native_alert(&detail);
            }
            ExitCode::FAILURE
        }
    }
}

fn dialog_options(cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(512.), px(420.)),
            cx,
        ))),
        is_resizable: false,
        is_minimizable: false,
        titlebar: None,
        ..crate::assets::window_options()
    }
}

fn run(paths: Vec<PathBuf>) -> Result<ExitCode> {
    let status = Rc::new(Cell::new(ExitCode::SUCCESS));
    let exit_status = status.clone();
    let app = gpui_kit::application().with_assets(Assets);
    let pending = files::subscribe(&app);
    app.run(move |cx| {
        gpui_kit::init(cx);
        // In debug builds GPUI's global inspector claims the editor's Double resolution shortcut.
        #[cfg(all(debug_assertions, not(target_os = "macos")))]
        cx.bind_keys([KeyBinding::new(
            "ctrl-shift-i",
            gpui::NoAction,
            Some("SkinEditor"),
        )]);
        #[cfg(target_os = "macos")]
        ui::startup_menu(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();

        cx.spawn(async move |cx| {
            let mut folder_window = None;
            let session = async {
                let (setup, window) = folder::configure(cx).await?;
                folder_window = window;
                cx.background_spawn(async move {
                    errors::guard(|| {
                        let mut session = Session::from_setup(setup)?;
                        for path in paths {
                            session.load_path(&path)?;
                        }
                        Ok(session)
                    })
                })
                .await
            }
            .await;
            cx.update(|cx| {
                if folder_window.is_some_and(|window| !cx.windows().contains(&window)) {
                    return;
                }
                match session.and_then(|session| ui::open_editor(session, cx)) {
                    Ok(editor) => {
                        errors::mark_started();
                        files::listen(editor, pending, cx);
                    }
                    Err(error) => {
                        exit_status.set(ExitCode::FAILURE);
                        errors::present(&error, cx);
                    }
                }
                if let Some(window) = folder_window {
                    let _ = cx.update_window(window, |_, w, _| w.remove_window());
                }
            });
        })
        .detach();
    });
    Ok(status.get())
}
