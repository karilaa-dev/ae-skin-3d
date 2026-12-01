use super::{HELPER, MAX_SIZE, PAYLOAD, checksum, launch_checked, spawn_editor};
use anyhow::{Context, Result, ensure};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read},
    path::Path,
    process::Command,
};
use zip::ZipArchive;

const ARCHIVED_APP: &str = "MCSkin3D.app";
const EXECUTABLE: &str = "Contents/MacOS/ae-skin-3d";
const INFO: &str = "Contents/Info.plist";
const ICON: &str = "Contents/Resources/MCSkin3D.icns";
pub(super) const BACKUP_APP: &str = "previous.app";
const DOCUMENTS: [&str; 5] = [
    "LICENSE",
    "README.md",
    "CREDITS.txt",
    "LICENSE-LUCIDE",
    "Cape credits.md",
];

fn valid_info(bytes: &[u8]) -> Result<()> {
    let plist = plist::Value::from_reader(io::Cursor::new(bytes))?;
    let info = plist.as_dictionary().context("Invalid bundle Info.plist")?;
    for (key, value) in [
        ("CFBundleExecutable", "ae-skin-3d"),
        ("CFBundleIdentifier", "org.mcskin3d.editor"),
        ("CFBundlePackageType", "APPL"),
    ] {
        ensure!(
            info.get(key).and_then(plist::Value::as_string) == Some(value),
            "Unexpected {key} in the app bundle"
        );
    }
    Ok(())
}

/// Validate before shutdown, then repeat against the checksum-verified archive in the
/// helper. When a destination is supplied it is a new directory inside the private stage.
pub(super) fn inspect(archive: &Path, destination: Option<&Path>) -> Result<()> {
    let mut zip = ZipArchive::new(File::open(archive)?)?;
    ensure!(zip.len() <= 4096, "Unexpected number of bundle entries");
    if let Some(dest) = destination {
        fs::create_dir(dest)?;
    }
    let mut seen = HashSet::new();
    let mut folders = HashSet::new();
    let mut files = HashSet::new();
    let mut required = [false; 3];
    let mut total = 0u64;
    for i in 0..zip.len() {
        let mut file = zip.by_index(i)?;
        let name = file.name().trim_end_matches('/').to_owned();
        ensure!(
            file.enclosed_name().is_some()
                && !name.contains(['\\', '\0', ':'])
                && name.split('/').all(|part| !matches!(part, "" | "." | "..")),
            "Invalid bundle entry path"
        );
        ensure!(
            seen.insert(name.to_lowercase()),
            "Duplicate bundle entry: {name}"
        );
        // Check path conflicts during the preflight too, including APFS's common
        // case-insensitive configuration. Creation on disk additionally uses create_new.
        let lower = name.to_lowercase();
        for parent in Path::new(&lower).ancestors().skip(1) {
            let key = parent.to_string_lossy().into_owned();
            ensure!(
                !files.contains(&key),
                "File conflicts with a bundle directory"
            );
            folders.insert(key);
        }
        if file.is_dir() {
            folders.insert(lower);
        } else {
            ensure!(
                !folders.contains(&lower),
                "Directory conflicts with a bundle file"
            );
            files.insert(lower);
        }
        let mode = file.unix_mode().unwrap_or(0) & 0o170000;
        ensure!(
            !file.is_symlink() && matches!(mode, 0 | 0o100000 | 0o040000),
            "Unsupported file type: {name}"
        );
        let size = file.size();
        total = total.checked_add(size).context("Archive size overflow")?;
        ensure!(total <= MAX_SIZE * 2, "Uncompressed bundle is too large");
        let is_doc = DOCUMENTS.contains(&name.as_str());
        let relative = Path::new(&name).strip_prefix(ARCHIVED_APP).ok();
        ensure!(
            is_doc
                || relative.is_some_and(|p| p.as_os_str().is_empty() || p.starts_with("Contents")),
            "Unexpected entry outside the Minimal app bundle: {name}"
        );
        if file.is_dir() {
            ensure!(
                !is_doc && size == 0 && mode != 0o100000,
                "Unexpected bundle directory"
            );
            if let (Some(parent), Some(path)) = (destination, relative) {
                fs::create_dir_all(parent.join(path))?;
            }
            continue;
        }
        ensure!(
            mode != 0o040000 && relative.is_none_or(|p| p.components().count() > 1),
            "Invalid app bundle file"
        );
        let mut output = None;
        if let (Some(parent), Some(path)) = (destination, relative) {
            let out = parent.join(path);
            fs::create_dir_all(out.parent().context("Missing file parent")?)?;
            output = Some(File::create_new(&out)?);
        }
        let roles = [INFO, EXECUTABLE, ICON];
        for (present, path) in required.iter_mut().zip(roles) {
            if relative == Some(Path::new(path)) {
                ensure!(size > 0, "Empty bundle file: {name}");
                *present = true;
            }
        }
        let mut input = file.by_ref().take(size.saturating_add(1));
        let count = if relative == Some(Path::new(INFO)) {
            ensure!(
                size <= 1024 * 1024,
                "Bundle Info.plist exceeds its maximum size"
            );
            let mut bytes = Vec::new();
            input.read_to_end(&mut bytes)?;
            valid_info(&bytes)?;
            if let Some(out) = &mut output {
                use std::io::Write;
                out.write_all(&bytes)?;
            }
            bytes.len() as u64
        } else if let Some(out) = &mut output {
            io::copy(&mut input, out)?
        } else {
            io::copy(&mut input, &mut io::sink())?
        };
        ensure!(count == size, "Invalid expanded size for {name}");
        if let Some(out) = output {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let perms = if relative == Some(Path::new(EXECUTABLE))
                    || (file.unix_mode().unwrap_or(0) & 0o111) != 0
                {
                    0o755
                } else {
                    0o644
                };
                out.set_permissions(fs::Permissions::from_mode(perms))?;
            }
            out.sync_all()?;
        }
    }
    ensure!(
        required.into_iter().all(|p| p),
        "The app bundle lacks its executable, Info.plist or icon"
    );
    Ok(())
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

pub(super) fn install(job: &Path, installed: &Path, helper: &Path, digest: &str) -> Result<()> {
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
        inspect(&archive, Some(&backup))?;
        exchange(installed, &backup)
    })();
    if let Err(error) = prepare {
        // The installed bundle is still intact. Restore the user's session when the helper
        // discovers a staging failure, such as running out of disk space after download.
        spawn_editor(&mut Command::new(&binary))
            .context("The installed editor could not restart")?;
        return Err(error);
    }
    launch_checked(job, &binary, &backup, || exchange(installed, &backup))
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use super::*;
    use crate::update::{Builder, CLEANUP, PREFIX, READY};
    use std::{io::Write, os::unix::fs::PermissionsExt};
    use zip::{ZipWriter, write::SimpleFileOptions};

    const PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>org.mcskin3d.editor</string><key>CFBundleExecutable</key><string>ae-skin-3d</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>"#;
    const HEALTHY: &[u8] = b"#!/bin/sh\ntouch \"$MCSKIN3D_UPDATE_JOB/started\"\n";

    fn archive(path: &Path, script: &[u8], plist: &str, extra: Option<&str>) -> Result<()> {
        let mut out = ZipWriter::new(File::create(path)?);
        let contents = [
            ("MCSkin3D.app/Contents/Info.plist", plist.as_bytes()),
            (
                "MCSkin3D.app/Contents/Resources/MCSkin3D.icns",
                b"icon".as_slice(),
            ),
            ("MCSkin3D.app/Contents/MacOS/ae-skin-3d", script),
            ("LICENSE", b"license".as_slice()),
        ];
        for (name, bytes) in contents {
            out.start_file(name, SimpleFileOptions::default())?;
            out.write_all(bytes)?;
        }
        if let Some(name) = extra {
            out.start_file(name, SimpleFileOptions::default())?;
            out.write_all(b"fixture")?;
        }
        out.finish()?;
        Ok(())
    }

    #[test]
    fn preflight_rejects_incomplete_or_unrelated_archives_and_path_conflicts() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("update.zip");
        archive(&path, HEALTHY, PLIST, None)?;
        inspect(&path, None)?;
        for extra in [
            "extras/Full-only.png",
            "Other.app/Contents/Info.plist",
            "MCSkin3D.app/Contents/Resources",
            "MCSkin3D.app/Contents/info.plist",
        ] {
            archive(&path, HEALTHY, PLIST, Some(extra))?;
            assert!(inspect(&path, None).is_err(), "{extra}");
        }
        archive(
            &path,
            HEALTHY,
            &PLIST.replace("org.mcskin3d.editor", "org.example.other"),
            None,
        )?;
        assert!(inspect(&path, None).is_err());
        archive(&path, b"", PLIST, None)?;
        assert!(inspect(&path, None).is_err());
        Ok(())
    }

    /// Run against a real release-candidate archive immediately after packaging.
    #[test]
    #[ignore = "set MCSKIN3D_TEST_MAC_BUNDLE to a packaged Minimal ZIP"]
    fn packaged_minimal_update_extracts_complete_app() -> Result<()> {
        let archive = std::env::var_os("MCSKIN3D_TEST_MAC_BUNDLE")
            .context("Set MCSKIN3D_TEST_MAC_BUNDLE to a Minimal ZIP")?;
        let root = tempfile::tempdir()?;
        let app = root.path().join("editor.app");
        inspect(Path::new(&archive), Some(&app))?;
        assert!(app.join(EXECUTABLE).is_file());
        #[cfg(target_os = "macos")]
        {
            assert!(app.join("Contents/_CodeSignature/CodeResources").is_file());
            let status = Command::new("/usr/bin/codesign")
                .args(["--verify", "--strict", "--verbose=2"])
                .arg(&app)
                .status()?;
            ensure!(
                status.success(),
                "The extracted app failed signature verification"
            );
        }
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
        archive(&payload,b"#!/bin/sh\necho 'bad configuration' > \"$MCSKIN3D_UPDATE_JOB/startup-error\"\nexit 19\n",PLIST,None)?;
        let failed = install(job, &installed, &helper, &checksum(&payload)?).unwrap_err();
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
        archive(&payload, HEALTHY, PLIST, None)?;
        assert!(install(job, &installed, &helper, "wrong").is_err());
        wait_for_old(2)?;
        assert_eq!(fs::read(&bin)?, old);
        install(job, &installed, &helper, &checksum(&payload)?)?;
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
