use anyhow::{Result, anyhow};
use mcskin_storage::AppPaths;
use std::{
    fs,
    io::Write,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
};

pub(super) fn guard<T>(action: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(action)).map_err(|payload| {
        let message = payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&str>().copied())
            .unwrap_or("Unexpected startup failure");
        anyhow!("{message}")
    })?
}

fn write_log(directory: &Path, detail: &str) -> Result<PathBuf> {
    fs::create_dir_all(directory)?;
    let path = directory.join("last-error.log");
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    writeln!(
        temporary,
        "AE Skin 3D {}\n{detail}",
        env!("CARGO_PKG_VERSION")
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

// Only needed if opening a GPUI window itself fails. Normal startup failures appear in
// the splash window and retain selectable/copyable diagnostic details until dismissed.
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
    use super::*;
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
