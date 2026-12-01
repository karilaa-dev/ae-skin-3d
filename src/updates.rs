use std::process::ChildStdin;

use anyhow::{Context as _, Result, ensure};
use gpui::{Context, PromptLevel, Window};
use mcskin_library::{PreparedUpdate, Release};

use crate::{network, ui::EditorWindow};

#[derive(Default)]
pub(crate) struct Updates {
    busy: bool,
    shutdown_pipe: Option<ChildStdin>,
}

pub(crate) fn handle_helper_mode() -> Result<bool> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new("--mcskin-apply-update")) {
        return Ok(false);
    }
    let name = args.next().context("Missing installed executable")?;
    let digest = args
        .next()
        .and_then(|s| s.into_string().ok())
        .context("Missing update digest")?;
    ensure!(args.next().is_none(), "Unexpected update helper arguments");
    mcskin_library::apply_staged_update(&name, &digest)?;
    Ok(true)
}

pub(crate) fn startup_ready() {
    mcskin_library::acknowledge_update_startup();
}

pub(crate) fn check(manual: bool, window: &mut Window, cx: &mut Context<EditorWindow>) {
    // Defer the startup check until EditorWindow has completed construction.
    cx.spawn_in(window, async move |weak, cx| {
        let start = weak
            .update_in(cx, |this, _, cx| {
                if this.updates.busy || (!manual && !this.app.settings.auto_update) {
                    return false;
                }
                this.updates.busy = true;
                if manual {
                    this.app.status = "Checking for updates…".into();
                    cx.notify();
                }
                true
            })
            .unwrap_or(false);
        if !start {
            return;
        }
        let result = network::latest_release().await;
        let _ = weak.update_in(cx, |this, window, cx| {
            this.updates.busy = false;
            match result {
                Ok(release)
                    if release.newer_than(env!("CARGO_PKG_VERSION"))
                        && (manual
                            || this.app.settings.skipped_update_version.as_deref()
                                != Some(&release.version)) =>
                {
                    offer(release, this, window, cx);
                }
                Ok(_) if manual => this.app.status = "You have the latest version.".into(),
                Err(error) if manual => this.report(Err(error)),
                _ => {}
            }
            cx.notify();
        });
    })
    .detach();
}

fn offer(
    release: Release,
    this: &mut EditorWindow,
    window: &mut Window,
    cx: &mut Context<EditorWindow>,
) {
    this.updates.busy = true;
    this.app.status = format!("MCSkin3D {} is available", release.version);
    let has_asset = release.asset.is_some();
    let manual_bundle = release
        .asset
        .as_ref()
        .is_some_and(|a| a.is_bundle() && !a.can_install_bundle());
    let action = if manual_bundle {
        "Download disk image…"
    } else if has_asset {
        "Update and restart"
    } else {
        "Open release page"
    };
    let note = if release.body.is_empty() {
        "A new version is available."
    } else {
        release.body.as_str()
    };
    let reply = window.prompt(
        PromptLevel::Info,
        &release.name,
        Some(note),
        &[action, "Skip this version", "Later"],
        cx,
    );
    cx.spawn_in(window, async move |weak, cx| {
        let answer = reply.await.unwrap_or(2);
        let _ = weak.update_in(cx, |this, window, cx| {
            this.updates.busy = false;
            match answer {
                0 if manual_bundle => save_bundle(release, this, window, cx),
                0 if has_asset => download(release, this, window, cx),
                0 => cx.open_url(&release.url),
                1 => {
                    this.app.settings.skipped_update_version = Some(release.version);
                    let result = this.app.persist_settings();
                    this.report(result);
                }
                _ => {}
            }
            cx.notify();
        });
    })
    .detach();
}

fn save_bundle(
    release: Release,
    this: &mut EditorWindow,
    window: &mut Window,
    cx: &mut Context<EditorWindow>,
) {
    let Some(asset) = release.asset else { return };
    this.updates.busy = true;
    let directory = std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| this.app.primary_library().to_owned());
    let picker = cx.prompt_for_new_path(&directory, Some(&asset.name));
    cx.spawn_in(window, async move |weak, cx| {
        let result = async {
            let Some(path) = picker.await.context("File picker closed")?? else {
                return Ok(None);
            };
            let dest = path.clone();
            network::runtime()?
                .spawn(async move { asset.save_bundle(&dest).await })
                .await
                .context("Update download task stopped")??;
            Ok(Some(path))
        }
        .await;
        let _ = weak.update_in(cx, |this, _, cx| {
            this.updates.busy = false;
            match result {
                Ok(Some(path)) => {
                    this.app.status = format!(
                        "Disk image saved to {}. Quit MCSkin3D, open the disk image, and drag the app to Applications.",
                        path.display()
                    );
                    cx.reveal_path(&path);
                }
                Ok(None) => {}
                Err(error) => this.report(Err(error)),
            }
            cx.notify();
        });
    })
    .detach();
}

fn download(
    release: Release,
    this: &mut EditorWindow,
    window: &mut Window,
    cx: &mut Context<EditorWindow>,
) {
    let Some(asset) = release.asset else { return };
    this.updates.busy = true;
    this.app.status = format!("Downloading and verifying MCSkin3D {}…", release.version);
    cx.spawn_in(window, async move |weak, cx| {
        let result = async {
            network::runtime()?
                .spawn(async move { asset.stage().await })
                .await
                .context("Update download task stopped")?
        }
        .await;
        let _ = weak.update_in(cx, |this, window, cx| {
            match result {
                Ok(stage) => restart(stage, this, window, cx),
                Err(error) => {
                    this.updates.busy = false;
                    this.report(Err(error));
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn restart(
    stage: PreparedUpdate,
    this: &mut EditorWindow,
    window: &mut Window,
    cx: &mut Context<EditorWindow>,
) {
    this.app.editor.end();
    if !this.app.has_dirty() && !crate::language_editor::has_unsaved(cx) {
        handoff(stage, this, cx);
        return;
    }
    let reply = window.prompt(
        PromptLevel::Warning,
        "Save your edits before restarting?",
        Some("The verified update is ready to install."),
        &["Save all and restart", "Cancel"],
        cx,
    );
    cx.spawn_in(window, async move |weak, cx| {
        let answer = reply.await.unwrap_or(1);
        let catalogs = if answer == 0 {
            let Ok(save) = weak.update_in(cx, |_, _, cx| {
                crate::language_editor::save_before_restart(cx)
            }) else {
                return;
            };
            save.await
        } else {
            Ok(false)
        };
        let _ = weak.update_in(cx, |this, window, cx| {
            match catalogs {
                Ok(true) if crate::language_editor::has_unsaved(cx) => {
                    restart(stage, this, window, cx)
                }
                Ok(true) => match this.app.save_all() {
                    Ok(()) => handoff(stage, this, cx),
                    Err(error) => {
                        this.updates.busy = false;
                        this.report(Err(error));
                    }
                },
                Ok(false) => {
                    this.updates.busy = false;
                    this.app.status = "Update canceled.".into();
                }
                Err(error) => {
                    this.updates.busy = false;
                    this.report(Err(error));
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn handoff(stage: PreparedUpdate, this: &mut EditorWindow, cx: &mut Context<EditorWindow>) {
    match this.app.persist_settings().and_then(|_| stage.handoff()) {
        Ok(pipe) => {
            this.updates.shutdown_pipe = Some(pipe);
            cx.quit();
        }
        Err(error) => {
            this.updates.busy = false;
            this.report(Err(error));
        }
    }
}
