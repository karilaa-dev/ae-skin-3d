//! Open a small responsive splash while the first editable document loads.
mod errors;
mod files;
mod folder;
mod splash;

use crate::{assets::Assets, session::Session, ui, updates};
use anyhow::Result;
use gpui_kit::{prelude::*, *};
use splash::Splash;
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    process::ExitCode,
    rc::Rc,
};

pub(crate) fn launch() -> ExitCode {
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

fn run(paths: Vec<PathBuf>) -> Result<ExitCode> {
    let failed = Rc::new(Cell::new(false));
    let presented = failed.clone();
    let startup_error = Rc::new(RefCell::new(None));
    let unavailable = startup_error.clone();
    let app = gpui_kit::application().with_assets(Assets);
    let pending = files::subscribe(&app);
    app.run(move |cx| {
        gpui_kit::init(cx);
        #[cfg(target_os = "macos")]
        ui::startup_menu(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(512.), px(420.)),
                cx,
            ))),
            is_resizable: false,
            is_minimizable: false,
            titlebar: None,
            ..crate::assets::window_options()
        };
        let (window, splash) = match gpui_kit::open_window(options, cx, |w, cx| {
            w.set_window_title("AE Skin 3D");
            cx.new(|_| Splash::new())
        }) {
            Ok(open) => open,
            Err(error) => {
                *unavailable.borrow_mut() = Some(error);
                cx.quit();
                return;
            }
        };
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        cx.activate(true);

        let (progress, updates) = async_channel::unbounded();
        let view = splash.downgrade();
        cx.spawn(async move |cx| {
            while let Ok(phase) = updates.recv().await {
                if view
                    .update(cx, |s, cx| {
                        s.phase = phase;
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |cx| {
            let session = match folder::configure(&splash, window, cx).await {
                Ok(setup) => {
                    cx.background_spawn(async move {
                        errors::guard(|| {
                            let mut session = Session::from_setup(setup, |phase| {
                                let _ = progress.try_send(phase);
                            })?;
                            for path in paths {
                                session.load_path(&path)?;
                            }
                            Ok(session)
                        })
                    })
                    .await
                }
                Err(error) => Err(error),
            };
            cx.update(|cx| {
                if !cx.windows().contains(&window) {
                    return;
                }
                match session.and_then(|session| ui::open_editor(session, cx)) {
                    Ok(editor) => {
                        let _ = cx.update_window(window, |_, w, _| w.remove_window());
                        files::listen(editor, pending, cx);
                    }
                    Err(error) => {
                        presented.set(true);
                        let detail = errors::report(&error);
                        if mcskin_library::report_update_startup_failure(&detail) {
                            cx.quit();
                            return;
                        }
                        splash.update(cx, |s, cx| {
                            s.error = Some(detail);
                            cx.notify();
                        });
                    }
                }
            });
        })
        .detach();
    });
    if let Some(error) = startup_error.take() {
        return Err(error);
    }
    Ok(if failed.get() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}
