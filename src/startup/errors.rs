use crate::ui::chrome::{self, Look};
use anyhow::{Result, anyhow};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{prelude::*, *};
use mcskin_storage::AppPaths;
use std::{
    fs,
    io::Write,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

static STARTUP_ACTIVE: AtomicBool = AtomicBool::new(false);

fn panic_message(payload: &(dyn std::any::Any + Send)) -> &str {
    payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or("Unexpected startup failure")
}

pub(super) fn install_panic_hook() {
    STARTUP_ACTIVE.store(true, Ordering::Release);
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if STARTUP_ACTIVE.load(Ordering::Acquire) {
            let detail = report(&anyhow!("{}", panic_message(info.payload())));
            if !mcskin_library::report_update_startup_failure(&detail) {
                native_alert(&detail);
            }
        }
        previous(info);
    }));
}

pub(super) fn mark_started() {
    STARTUP_ACTIVE.store(false, Ordering::Release);
}

pub(super) fn guard<T>(action: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(action))
        .map_err(|payload| anyhow!("{}", panic_message(&*payload)))?
}

fn write_log(directory: &Path, detail: &str) -> Result<PathBuf> {
    fs::create_dir_all(directory)?;
    let path = directory.join("last-error.log");
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    writeln!(
        temporary,
        "AE Skin 3D {}\n{detail}",
        crate::updates::installed_build_name()
    )?;
    temporary.as_file().sync_all()?;
    temporary.persist(&path)?;
    Ok(path)
}

pub(super) fn report(error: &anyhow::Error) -> String {
    let mut detail = format!("{error:#}");
    if let Ok(paths) = AppPaths::discover()
        && let Some(data) = paths.database.parent()
        && let Ok(log) = write_log(&data.join("Logs"), &format!("{error:?}"))
    {
        detail.push_str(&format!("\n\nLog: {}", log.display()));
    }
    eprintln!("AE Skin 3D could not start\n{detail}");
    detail
}

pub(super) fn present(error: &anyhow::Error, cx: &mut App) {
    let detail = report(error);
    if mcskin_library::report_update_startup_failure(&detail) {
        cx.quit();
        return;
    }
    match gpui_kit::open_window(super::dialog_options(cx), cx, |w, cx| {
        w.set_window_title("AE Skin 3D could not start");
        cx.new(|_| StartupError(detail.clone()))
    }) {
        Ok(_) => cx.activate(true),
        Err(_) => {
            native_alert(&detail);
            cx.quit();
        }
    }
}

struct StartupError(String);

impl Render for StartupError {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let copied = self.0.clone();
        div()
            .size_full()
            .p_5()
            .gap_3()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_size(crate::ui::ui_size(chrome::TEXT))
            .child(chrome::dialog_title("AE Skin 3D could not start").flex_none())
            .child(
                div()
                    .id("startup-error")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(self.0.clone()),
            )
            .child(
                chrome::dialog_footer()
                    .child(
                        chrome::text_button(
                            "copy-startup-error",
                            Look::Outline,
                            "Copy details",
                            false,
                            cx,
                        )
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))
                        }),
                    )
                    .child(
                        chrome::text_button(
                            "close-startup-error",
                            Look::Primary,
                            "Close",
                            false,
                            cx,
                        )
                        .on_click(|_, window, _| window.remove_window()),
                    ),
            )
    }
}

#[cfg(windows)]
pub(super) fn native_alert(detail: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    let wide = |text: &str| {
        text.encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<_>>()
    };
    let title = wide("AE Skin 3D could not start");
    let message = wide(detail);
    // Both NUL-terminated buffers remain alive for the duration of the modal call.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_ICONERROR | MB_OK,
        );
    }
}

#[cfg(target_os = "macos")]
pub(super) fn native_alert(detail: &str) {
    let script = "on run argv\ndisplay alert \"AE Skin 3D could not start\" message (item 1 of argv) as critical\nend run";
    let _ = std::process::Command::new("/usr/bin/osascript")
        .args(["-e", script, "--", detail])
        .status();
}

#[cfg(all(unix, not(target_os = "macos")))]
pub(super) fn native_alert(detail: &str) {
    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return;
    }
    if std::process::Command::new("zenity")
        .args([
            "--error",
            "--no-markup",
            "--title=AE Skin 3D could not start",
            "--width=520",
            "--text",
            detail,
        ])
        .status()
        .is_err()
    {
        let _ = std::process::Command::new("kdialog")
            .args(["--title", "AE Skin 3D could not start", "--error", detail])
            .status();
    }
}

#[cfg(test)]
mod tests {
    use super::write_log;
    use anyhow::Result;
    use std::fs;
    #[test]
    fn latest_failure_replaces_previous_log() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let logs = tmp.path().join("Logs");
        write_log(&logs, "first")?;
        let path = write_log(&logs, "second")?;
        let text = fs::read_to_string(path)?;
        assert!(text.contains("second") && !text.contains("first"));
        Ok(())
    }
}
