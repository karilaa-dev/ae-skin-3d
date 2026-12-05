use super::{HELPER, MAX_SIZE, PAYLOAD, checksum, launch_checked, spawn_editor};
use anyhow::{Context, Result, ensure};
use std::{fs, io, path::Path, process::Command};

#[cfg(target_os = "macos")]
const DISK_APP: &str = "MCSkin3D.app";
const EXECUTABLE: &str = "Contents/MacOS/ae-skin-3d";
const INFO: &str = "Contents/Info.plist";
const ICON: &str = "Contents/Resources/MCSkin3D.icns";
pub(super) const BACKUP_APP: &str = "previous.app";
const SEAL: &str = "Contents/_CodeSignature/CodeResources";

fn validate_app(app: &Path) -> Result<()> {
    ensure!(
        fs::symlink_metadata(app)?.is_dir(),
        "Expected an app directory"
    );
    // Only the app is copied from the image. The Applications symlink is a Finder shortcut.
    let mut folders = vec![app.to_owned()];
    let mut count = 0;
    let mut size = 0u64;
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            count += 1;
            ensure!(count <= 4096, "Too many files in the app bundle");
            let kind = entry.file_type()?;
            if kind.is_dir() {
                folders.push(entry.path());
            } else {
                ensure!(kind.is_file(), "Unexpected file type in the app bundle");
                size = size.saturating_add(entry.metadata()?.len());
                ensure!(size <= MAX_SIZE * 2, "The app bundle is too large");
            }
        }
    }
    for file in [INFO, EXECUTABLE, ICON, SEAL] {
        let metadata = fs::metadata(app.join(file))?;
        ensure!(
            metadata.is_file() && metadata.len() > 0,
            "Missing bundle file: {file}"
        );
    }
    let info_path = app.join(INFO);
    ensure!(
        fs::metadata(&info_path)?.len() <= 1024 * 1024,
        "Oversized Info.plist"
    );
    let plist = plist::Value::from_file(info_path)?;
    let info = plist.as_dictionary().context("Invalid bundle Info.plist")?;
    for (key, value) in [
        ("CFBundleExecutable", "ae-skin-3d"),
        ("CFBundleIdentifier", "org.furryllc.aeskin3d"),
        ("CFBundlePackageType", "APPL"),
    ] {
        ensure!(
            info.get(key).and_then(plist::Value::as_string) == Some(value),
            "Unexpected {key} in the app bundle"
        );
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn run(command: &mut Command, operation: &str) -> Result<()> {
    let result = command.output().with_context(|| operation.to_owned())?;
    ensure!(
        result.status.success(),
        "{operation}: {} ({})",
        String::from_utf8_lossy(&result.stderr).trim(),
        result.status
    );
    Ok(())
}

#[cfg(target_os = "macos")]
fn verify_signature(app: &Path) -> Result<()> {
    run(
        Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict", "--verbose=2"])
            .arg(app),
        "Verifying the app signature",
    )
}

/// Mount just long enough to inspect or stage the app. Never use the image's Applications link.
#[cfg(target_os = "macos")]
pub(super) fn inspect(image: &Path, destination: Option<&Path>) -> Result<()> {
    let mount = tempfile::tempdir()?;
    let mountpoint = mount.path().canonicalize()?;
    run(
        Command::new("/usr/bin/hdiutil")
            .args([
                "attach",
                "-readonly",
                "-nobrowse",
                "-noautoopen",
                "-mountpoint",
            ])
            .arg(&mountpoint)
            .arg(image.canonicalize()?),
        "Mounting the update disk image",
    )?;
    let result = (|| -> Result<()> {
        let source = mountpoint.join(DISK_APP);
        validate_app(&source)?;
        verify_signature(&source)?;
        if let Some(dest) = destination {
            fs::create_dir(dest)?;
            run(
                Command::new("/usr/bin/ditto").arg(source).arg(dest),
                "Copying the app from the update disk image",
            )?;
            verify_signature(dest)?;
        }
        Ok(())
    })();
    let unmount = run(
        Command::new("/usr/bin/hdiutil")
            .arg("detach")
            .arg(&mountpoint),
        "Ejecting the update disk image",
    );
    if unmount.is_err() {
        // Leave the mount point alone while its read-only volume is still attached.
        let _ = mount.keep();
    }
    result.and(unmount)
}

// Exchange two directories on one volume. Neither an interruption nor a failed swap
// can leave Finder pointing at a missing or partially copied application.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn exchange(a: &Path, b: &Path) -> Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let a = CString::new(a.as_os_str().as_bytes())?;
    let b = CString::new(b.as_os_str().as_bytes())?;
    #[cfg(target_os = "macos")]
    // Both C strings remain valid for this synchronous system call.
    let result = unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) };
    #[cfg(target_os = "linux")]
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            a.as_ptr(),
            libc::AT_FDCWD,
            b.as_ptr(),
            libc::RENAME_EXCHANGE,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error()).context("Exchanging the macOS app bundle");
    }
    Ok(())
}
// Acknowledge cleanup only for the exact backed-up app that supplied the helper.
// Keep the stage if its identity changed, including links or unexpected directories.
pub(super) fn clean_backup(job: &Path) -> Result<()> {
    let previous = job.join(BACKUP_APP);
    let executable = previous.join(EXECUTABLE);
    ensure!(
        previous.canonicalize()? == previous
            && executable.canonicalize()? == executable
            && checksum(&executable)? == checksum(&job.join(HELPER))?,
        "Unrecognized backup app"
    );
    fs::remove_dir_all(previous)?;
    fs::remove_file(job.join(PAYLOAD))?;
    Ok(())
}

#[cfg(target_os = "macos")]
pub(super) fn install(job: &Path, installed: &Path, helper: &Path, digest: &str) -> Result<()> {
    install_with(job, installed, helper, digest, |image, dest| {
        inspect(image, Some(dest))
    })
}

fn install_with(
    job: &Path,
    installed: &Path,
    helper: &Path,
    digest: &str,
    stage_app: impl FnOnce(&Path, &Path) -> Result<()>,
) -> Result<()> {
    let binary = installed.join(EXECUTABLE);
    let archive = job.join(PAYLOAD);
    let backup = job.join(BACKUP_APP);
    ensure!(
        installed.canonicalize()? == installed
            && binary.canonicalize()? == binary
            && archive.canonicalize()? == archive,
        "Installation path changed"
    );
    ensure!(
        checksum(&binary)? == checksum(helper)? && helper.file_name() == Some(HELPER.as_ref()),
        "Installed editor changed during download"
    );
    let prepare = (|| {
        ensure!(
            checksum(&archive)? == digest,
            "Bundle checksum does not match the release"
        );
        stage_app(&archive, &backup)?;
        exchange(installed, &backup)
    })();
    if let Err(error) = prepare {
        // The installed bundle is still intact. Restore the user's session when the helper
        // discovers a staging failure, such as running out of disk space after download.
        spawn_editor(&mut Command::new(&binary))
            .context("The installed editor could not restart")?;
        return Err(error);
    }
    launch_checked(job, &binary, &binary, &backup, || {
        exchange(installed, &backup)
    })
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use super::*;
    use crate::update::{Builder, CLEANUP, PREFIX, READY};
    use std::os::unix::fs::{PermissionsExt, symlink};

    const PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>org.furryllc.aeskin3d</string><key>CFBundleExecutable</key><string>ae-skin-3d</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>"#;
    const HEALTHY: &[u8] = b"#!/bin/sh\ntouch \"$MCSKIN3D_UPDATE_JOB/started\"\n";

    fn stage_fixture(payload: &Path, dest: &Path) -> Result<()> {
        fs::create_dir(dest)?;
        for (name, bytes) in [
            (INFO, PLIST.as_bytes()),
            (ICON, b"icon".as_slice()),
            (SEAL, b"fixture seal".as_slice()),
        ] {
            let path = dest.join(name);
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, bytes)?;
        }
        let bin = dest.join(EXECUTABLE);
        fs::create_dir_all(bin.parent().unwrap())?;
        fs::copy(payload, &bin)?;
        fs::set_permissions(bin, fs::Permissions::from_mode(0o755))?;
        Ok(())
    }

    #[test]
    fn validates_app_identity_required_files_and_links() -> Result<()> {
        let root = tempfile::tempdir()?;
        let payload = root.path().join(PAYLOAD);
        fs::write(&payload, HEALTHY)?;
        let app = root.path().join("MCSkin3D.app");
        stage_fixture(&payload, &app)?;
        validate_app(&app)?;
        let link = app.join("unexpected");
        symlink(root.path(), &link)?;
        assert!(validate_app(&app).is_err());
        fs::remove_file(link)?;
        fs::write(
            app.join(INFO),
            PLIST.replace("org.furryllc.aeskin3d", "org.example.other"),
        )?;
        assert!(validate_app(&app).is_err());
        fs::write(app.join(INFO), PLIST)?;
        fs::remove_file(app.join(SEAL))?;
        assert!(validate_app(&app).is_err());
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "set MCSKIN3D_TEST_MAC_DMG to a packaged disk image"]
    fn packaged_dmg_stages_verified_app() -> Result<()> {
        let image = std::env::var_os("MCSKIN3D_TEST_MAC_DMG")
            .context("Set MCSKIN3D_TEST_MAC_DMG to the release disk image")?;
        let root = tempfile::tempdir()?;
        // The downloaded payload has no extension in a real update job.
        let payload = root.path().join(PAYLOAD);
        fs::copy(image, &payload)?;
        let app = root.path().join("editor.app");
        inspect(&payload, Some(&app))?;
        assert!(app.join(EXECUTABLE).is_file());
        assert!(!root.path().join("Applications").exists());
        Ok(())
    }

    #[test]
    fn complete_bundle_swaps_acknowledges_and_rolls_back_on_real_child_failure() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let parent = temp.path().canonicalize()?;
        let installed = parent.join("My Skin Editor.app");
        let bin = installed.join(EXECUTABLE);
        let resources = installed.join("Contents/Resources");
        fs::create_dir_all(bin.parent().unwrap())?;
        fs::create_dir_all(&resources)?;
        // A shebang process reopens its executable by path in /bin/sh after spawn.
        // Wait for each restored process before the fixture exchanges that path again.
        let old = b"#!/bin/sh\nprintf x >> \"${0%/*}/old-started\"\n";
        let wait_for_old = |runs| -> Result<()> {
            let stamp = bin.with_file_name("old-started");
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while fs::metadata(&stamp).map_or(0, |m| m.len()) < runs {
                ensure!(
                    std::time::Instant::now() < deadline,
                    "The restored editor did not start"
                );
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Ok(())
        };
        fs::write(&bin, old)?;
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755))?;
        fs::write(installed.join(INFO), PLIST)?;
        fs::write(resources.join("old-resource"), b"old version")?;
        let sibling = parent.join("user skin.png");
        fs::write(&sibling, b"keep")?;
        // The failed startup writes the same diagnostic the editor uses. The helper waits
        // for its exit, restores the entire previous bundle and launches its executable.
        let bad = Builder::new().prefix(PREFIX).tempdir_in(&parent)?;
        let job = bad.path();
        let helper = job.join(HELPER);
        fs::copy(&bin, &helper)?;
        let payload = job.join(PAYLOAD);
        fs::write(&payload,b"#!/bin/sh\necho 'bad configuration' > \"$MCSKIN3D_UPDATE_JOB/startup-error\"\nexit 19\n")?;
        let failed = install_with(
            job,
            &installed,
            &helper,
            &checksum(&payload)?,
            stage_fixture,
        )
        .unwrap_err();
        assert!(
            failed.to_string().contains("bad configuration"),
            "{failed:#}"
        );
        wait_for_old(1)?;
        assert_eq!(fs::read(&bin)?, old);
        assert_eq!(fs::read(resources.join("old-resource"))?, b"old version");
        let good = Builder::new().prefix(PREFIX).tempdir_in(&parent)?;
        let job = good.path();
        let helper = job.join(HELPER);
        fs::copy(&bin, &helper)?;
        let payload = job.join(PAYLOAD);
        fs::write(&payload, HEALTHY)?;
        assert!(install_with(job, &installed, &helper, "wrong", stage_fixture).is_err());
        wait_for_old(2)?;
        assert_eq!(fs::read(&bin)?, old);
        install_with(
            job,
            &installed,
            &helper,
            &checksum(&payload)?,
            stage_fixture,
        )?;
        assert!(job.join(READY).is_file() && job.join(CLEANUP).is_file());
        assert_eq!(fs::read(&bin)?, HEALTHY);
        assert_eq!(fs::read(installed.join(ICON))?, b"icon");
        assert!(!resources.join("old-resource").exists());
        assert_eq!(
            fs::read(job.join(BACKUP_APP).join("Contents/Resources/old-resource"))?,
            b"old version"
        );
        assert_eq!(fs::read(&sibling)?, b"keep");
        clean_backup(job)?;
        assert!(!job.join(PAYLOAD).exists() && !job.join(BACKUP_APP).exists());
        assert_eq!(fs::read(installed.join(ICON))?, b"icon");
        Ok(())
    }
}
