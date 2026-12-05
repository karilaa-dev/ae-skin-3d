//! Install the portable Windows executable beside the running editor and archive its predecessor.
use super::{PAYLOAD, checksum, launch_checked, spawn_editor};
use crate::files::rename_exclusive;
use anyhow::{Context, Result, bail, ensure};
use std::{
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};

fn move_executable(source: &Path, target: &Path) -> io::Result<()> {
    // EOF can arrive before Windows releases its handle to the exiting editor.
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match rename_exclusive(source, target) {
            Err(err)
                if cfg!(windows)
                    && matches!(err.raw_os_error(), Some(5 | 32 | 33))
                    && Instant::now() < deadline =>
            {
                thread::sleep(Duration::from_millis(150))
            }
            result => return result,
        }
    }
}

fn archive(installed: &Path) -> Result<PathBuf> {
    let directory = installed.with_file_name("old");
    fs::create_dir_all(&directory)?;
    ensure!(
        directory.canonicalize()? == directory,
        "The old folder points outside the installation"
    );
    move_to_available(
        installed,
        &directory.join(installed.file_name().context("Missing executable name")?),
    )
}

fn move_to_available(source: &Path, preferred: &Path) -> Result<PathBuf> {
    let stem = preferred.file_stem().context("Missing executable name")?;
    let mut target = preferred.to_owned();
    for number in 2u32.. {
        match move_executable(source, &target) {
            Ok(()) => return Ok(target),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                let mut name = stem.to_os_string();
                name.push(format!(" ({number}).exe"));
                target.set_file_name(name);
            }
            Err(error) => return Err(error.into()),
        }
    }
    bail!("Too many executables with the same name")
}

pub(super) fn install(
    job: &Path,
    installed: &Path,
    helper: &Path,
    digest: &str,
    asset_name: &OsStr,
) -> Result<()> {
    let payload = job.join(PAYLOAD);
    let preferred = installed.with_file_name(asset_name);
    ensure!(
        preferred.extension() == Some(OsStr::new("exe"))
            && installed.canonicalize()? == installed
            && checksum(installed)? == checksum(helper)?,
        "The installed executable changed during the download"
    );
    let prepare = || -> Result<(PathBuf, PathBuf)> {
        ensure!(
            payload.canonicalize()? == payload && checksum(&payload)? == digest,
            "Update verification failed"
        );
        let backup = archive(installed)?;
        match move_to_available(&payload, &preferred) {
            Ok(updated) => Ok((updated, backup)),
            Err(error) => {
                move_executable(&backup, installed).with_context(|| {
                    format!(
                        "Could not restore the previous executable from {}",
                        backup.display()
                    )
                })?;
                Err(error).with_context(|| format!("Could not install {}", preferred.display()))
            }
        }
    };
    let (updated, backup) = match prepare() {
        Ok(paths) => paths,
        Err(error) => {
            if installed.is_file() && checksum(installed)? == checksum(helper)? {
                spawn_editor(&mut Command::new(installed))
                    .context("Could not restart the editor")?;
            }
            return Err(error);
        }
    };

    launch_checked(job, &updated, installed, &backup, || {
        // Put the failed download back in its job before restoring the original name.
        move_executable(&updated, &payload)?;
        move_executable(&backup, installed)?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "linux")]
    use crate::update::{Builder, CLEANUP, HELPER, PREFIX};

    #[test]
    fn repeated_updates_keep_each_archived_executable() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let parent = temp.path().canonicalize()?;
        let original = parent.join("My Editor.exe");
        fs::write(&original, b"first")?;
        let first = archive(&original)?;
        assert_eq!(first, parent.join("old/My Editor.exe"));
        fs::write(&original, b"second")?;
        let second = archive(&original)?;
        assert_eq!(fs::read(first)?, b"first");
        assert_eq!(fs::read(second)?, b"second");
        assert!(!original.exists());
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn launches_published_name_and_restores_original_on_failure() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir()?;
        let parent = temp.path().canonicalize()?;
        let original = parent.join("My Editor.exe");
        let published = OsStr::new("ae-skin-3d-windows-x86_64-nightly-83.2-2026-01-22.exe");
        let updated = parent.join(published);
        let write_script = |path: &Path, body: &[u8]| -> Result<()> {
            fs::write(path, body)?;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
            Ok(())
        };
        let first = b"#!/bin/sh\nprintf x >> \"${0%/*}/original-started\"\n";
        write_script(&original, first)?;
        let bad = Builder::new().prefix(PREFIX).tempdir_in(&parent)?;
        let helper = bad.path().join(HELPER);
        fs::copy(&original, &helper)?;
        let payload = bad.path().join(PAYLOAD);
        write_script(&payload, b"#!/bin/sh\nexit 1\n")?;
        assert!(
            install(
                bad.path(),
                &original,
                &helper,
                &checksum(&payload)?,
                published
            )
            .is_err()
        );
        assert_eq!(fs::read(&original)?, first);
        assert!(!updated.exists());
        let deadline = Instant::now() + Duration::from_secs(5);
        while !parent.join("original-started").is_file() {
            ensure!(
                Instant::now() < deadline,
                "Original executable did not restart"
            );
            thread::sleep(Duration::from_millis(10));
        }

        fs::write(&updated, b"unrelated")?;
        let good = Builder::new().prefix(PREFIX).tempdir_in(&parent)?;
        let helper = good.path().join(HELPER);
        fs::copy(&original, &helper)?;
        let payload = good.path().join(PAYLOAD);
        let healthy = b"#!/bin/sh\ntouch \"$MCSKIN3D_UPDATE_JOB/started\"\n";
        write_script(&payload, healthy)?;
        install(
            good.path(),
            &original,
            &helper,
            &checksum(&payload)?,
            published,
        )?;
        assert!(good.path().join(CLEANUP).is_file());
        assert!(!original.exists());
        assert_eq!(fs::read(&updated)?, b"unrelated");
        let alternate = parent.join("ae-skin-3d-windows-x86_64-nightly-83.2-2026-01-22 (2).exe");
        assert_eq!(fs::read(alternate)?, healthy);
        assert_eq!(fs::read(parent.join("old/My Editor.exe"))?, first);
        Ok(())
    }
}
