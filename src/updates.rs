mod popup;

use std::{path::PathBuf, process::ChildStdin};

use anyhow::{Context as _, Result, ensure};
use gpui::{Context, PromptLevel, Window};
use mcskin_library::{CurrentBuild, PreparedUpdate, Release, UpdateAsset};

use crate::{network, ui::EditorWindow};

#[derive(Default)]
pub(crate) struct Updates {
    busy: bool,
    pub(crate) download_percent: Option<u8>,
    shutdown_pipe: Option<ChildStdin>,
}

fn installed_build() -> CurrentBuild<'static> {
    CurrentBuild {
        version: env!("CARGO_PKG_VERSION"),
        tag: option_env!("AE_SKIN_BUILD_TAG").filter(|tag| !tag.is_empty()),
        run: option_env!("AE_SKIN_BUILD_RUN").and_then(|run| run.parse().ok()),
        utc: option_env!("AE_SKIN_BUILD_UTC").filter(|utc| !utc.is_empty()),
    }
}

pub(crate) fn installed_build_name() -> String {
    match (
        installed_build().run,
        option_env!("AE_SKIN_NIGHTLY_DATE").filter(|date| !date.is_empty()),
    ) {
        (Some(run), Some(date)) => format!("Nightly {run} · {date}"),
        _ => format!("v{}", env!("CARGO_PKG_VERSION")),
    }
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
    let asset_name = args.next().context("Missing update filename")?;
    ensure!(args.next().is_none(), "Unexpected update helper arguments");
    let install = move || mcskin_library::apply_staged_update(&name, &digest, &asset_name);
    #[cfg(target_os = "macos")]
    macos_progress::during_install(install)?;
    #[cfg(not(target_os = "macos"))]
    install()?;
    Ok(true)
}

#[cfg(target_os = "macos")]
mod macos_progress;

pub(crate) fn startup_ready() {
    mcskin_library::acknowledge_update_startup();
}

pub(crate) fn check(manual: bool, window: &mut Window, cx: &mut Context<EditorWindow>) {
    // Defer the startup check until EditorWindow has completed construction.
    cx.spawn_in(window, async move |weak, cx| {
        let channel = weak
            .update_in(cx, |this, _, cx| {
                if this.updates.busy || (!manual && !this.app.settings.auto_update) {
                    return None;
                }
                this.updates.busy = true;
                if manual {
                    this.app.status = "Checking for updates…".into();
                    cx.notify();
                }
                Some(this.app.settings.update_channel())
            })
            .ok()
            .flatten();
        let Some(channel) = channel else {
            return;
        };
        let installed = installed_build();
        let result = network::latest_release(channel, installed).await;
        let _ = weak.update_in(cx, |this, window, cx| {
            this.updates.busy = false;
            if channel != this.app.settings.update_channel() {
                // A check can finish after the user has chosen another channel.
                check(manual, window, cx);
                return;
            }
            match result {
                Ok(Some(release))
                    if release.is_newer_than(installed)
                        && (manual
                            || !release.was_skipped(
                                this.app.settings.skipped_update_version.as_deref(),
                            )) =>
                {
                    offer(release, this, window, cx);
                }
                Ok(_) if manual => {
                    this.app.status = format!("No newer build on the {} channel.", channel.label())
                }
                Err(error) if manual => this.report(Err(error)),
                _ => {}
            }
            cx.notify();
        });
    })
    .detach();
}

fn offer(
    mut release: Release,
    this: &mut EditorWindow,
    window: &mut Window,
    cx: &mut Context<EditorWindow>,
) {
    this.updates.busy = true;
    this.app.status = format!("AE Skin 3D {} is available", release.version);
    let auto_update = cfg!(any(windows, target_os = "macos"));
    let asset = release.asset.take().filter(|_| auto_update);
    let manual_bundle = asset
        .as_ref()
        .is_some_and(|a| a.is_bundle() && !a.can_install_bundle());
    let (action, message) = if !auto_update {
        (
            "Open release page",
            Some("Download the new version from the release page."),
        )
    } else if manual_bundle {
        (
            "Download disk image…",
            Some("Open the downloaded disk image and drag the app to Applications."),
        )
    } else if asset.is_some() {
        ("Update and restart", None)
    } else {
        ("Open release page", None)
    };
    let reply = popup::prompt(&release, action, message, window, cx);
    cx.spawn_in(window, async move |weak, cx| {
        let answer = reply.await.unwrap_or(2);
        let _ = weak.update_in(cx, |this, window, cx| {
            this.updates.busy = false;
            match answer {
                0 => match asset {
                    Some(asset) if manual_bundle => choose_bundle_path(asset, this, window, cx),
                    Some(asset) => download(asset, None, this, window, cx),
                    None => cx.open_url(&release.url),
                },
                1 => {
                    this.app.settings.skipped_update_version = Some(release.skip_id());
                    this.persist_ui(cx);
                }
                _ => {}
            }
            cx.notify();
        });
    })
    .detach();
}

fn choose_bundle_path(
    asset: UpdateAsset,
    this: &mut EditorWindow,
    window: &mut Window,
    cx: &mut Context<EditorWindow>,
) {
    this.updates.busy = true;
    let directory = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| this.app.primary_library().to_owned());
    let picker = cx.prompt_for_new_path(&directory, Some(&asset.name));
    cx.spawn_in(window, async move |weak, cx| {
        let result = picker.await.context("File picker closed").flatten();
        let _ = weak.update_in(cx, |this, window, cx| {
            this.updates.busy = false;
            match result {
                Ok(Some(path)) => download(asset, Some(path), this, window, cx),
                Ok(None) => {}
                Err(error) => this.report(Err(error)),
            }
            cx.notify();
        });
    })
    .detach();
}

enum Downloaded {
    Bundle(PathBuf),
    Update(PreparedUpdate),
}

fn download(
    asset: UpdateAsset,
    save_to: Option<PathBuf>,
    this: &mut EditorWindow,
    window: &mut Window,
    cx: &mut Context<EditorWindow>,
) {
    let rt = match network::runtime() {
        Ok(rt) => rt,
        Err(error) => {
            this.report(Err(error));
            return;
        }
    };
    this.updates.busy = true;
    this.updates.download_percent = Some(0);
    let (tx, rx) = async_channel::unbounded();
    let task = rt.spawn(async move {
        let progress = move |percent| {
            let _ = tx.try_send(percent);
        };
        match save_to {
            Some(path) => {
                asset.save_bundle(&path, progress).await?;
                Ok(Downloaded::Bundle(path))
            }
            None => asset.stage(progress).await.map(Downloaded::Update),
        }
    });
    cx.spawn_in(window, async move |weak, cx| {
        while let Ok(percent) = rx.recv().await {
            let _ = weak.update_in(cx, |this, _, cx| {
                this.updates.download_percent = Some(percent);
                cx.notify();
            });
        }
        let result = task.await.context("Update download task stopped").flatten();
        let _ = weak.update_in(cx, |this, window, cx| {
            match result {
                Ok(Downloaded::Update(stage)) => restart(stage, this, window, cx),
                Ok(Downloaded::Bundle(path)) => {
                    this.updates.busy = false;
                    this.updates.download_percent = None;
                    this.app.status = format!(
                        "Disk image saved to {}. Quit AE Skin 3D, open the disk image, and drag the app to Applications.",
                        path.display()
                    );
                    cx.reveal_path(&path);
                }
                Err(error) => {
                    this.updates.busy = false;
                    this.updates.download_percent = None;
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
            let Ok(save) = weak.update_in(cx, |_, _, cx| crate::language_editor::save_all(cx))
            else {
                return;
            };
            save.await
        } else {
            Ok(false)
        };
        let _ = weak.update_in(cx, |this, window, cx| {
            let err = match catalogs {
                Ok(true) if crate::language_editor::has_unsaved(cx) => {
                    restart(stage, this, window, cx);
                    return;
                }
                Ok(true) => match this.app.save_all() {
                    Ok(()) => {
                        handoff(stage, this, cx);
                        cx.notify();
                        return;
                    }
                    Err(error) => Some(error),
                },
                Ok(false) => {
                    this.app.status = "Update canceled.".into();
                    None
                }
                Err(error) => Some(error),
            };
            this.updates.busy = false;
            this.updates.download_percent = None;
            if let Some(error) = err {
                this.report(Err(error));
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
            this.updates.download_percent = None;
            this.report(Err(error));
        }
    }
}
