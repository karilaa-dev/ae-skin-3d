//! Portable executable and macOS app bundle updates. Only artifacts published by the Rust
//! repository for this platform can enter the replacement workflow.

#[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
mod bundle;

use std::{
    ffi::OsStr,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use reqwest::{Client, redirect::Policy};
use sha2::{Digest, Sha256};
use tempfile::{Builder, TempDir};

const PREFIX: &str = ".mcskin3d-update-";
const READY_VARIABLE: &str = "MCSKIN3D_UPDATE_JOB";
const UPDATES_BASE: &str = "https://github.com/karilaa-dev/ae-skin-3d/releases/download/";
const MAX_SIZE: u64 = 512 * 1024 * 1024;
const READY: &str = "started";
const CLEANUP: &str = "cleanup";
const EARLY_ERROR: &str = "startup-error";
const PAYLOAD: &str = "download";
const BACKUP: &str = "previous";
const HELPER: &str = if cfg!(windows) {
    "helper.exe"
} else {
    "helper"
};

pub fn native_asset_name() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some("ae-skin-3d-windows-x86_64.exe"),
        ("linux", "x86_64") => Some("ae-skin-3d-linux-x86_64.AppImage"),
        ("macos", "aarch64") => Some("ae-skin-3d-macos-aarch64.dmg"),
        _ => None,
    }
}

fn running_executable() -> io::Result<PathBuf> {
    let executable = std::env::current_exe()?.canonicalize()?;
    #[cfg(target_os = "linux")]
    if let (Some(dir), Some(image)) = (std::env::var_os("APPDIR"), std::env::var_os("APPIMAGE")) {
        return appimage_executable(executable, Path::new(&dir), Path::new(&image));
    }
    Ok(executable)
}

#[cfg(target_os = "linux")]
fn appimage_executable(executable: PathBuf, appdir: &Path, image: &Path) -> io::Result<PathBuf> {
    // An AppImage can also launch external programs that inherit its environment.
    // Only its own bundled editor should replace (or relaunch) the outer image.
    if appdir
        .join("usr/bin/ae-skin-3d")
        .canonicalize()
        .is_ok_and(|inner| inner == executable)
    {
        image.canonicalize()
    } else {
        Ok(executable)
    }
}

fn bundle_root(exe: &Path) -> Option<&Path> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let bundle = contents.parent()?;
    (macos.file_name() == Some(OsStr::new("MacOS"))
        && contents.file_name() == Some(OsStr::new("Contents"))
        && bundle.extension() == Some(OsStr::new("app")))
    .then_some(bundle)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UpdateAsset {
    pub name: String,
    url: String,
    size: u64,
    digest: String,
}

impl UpdateAsset {
    pub(crate) fn from_github(
        tag: &str,
        expected_native_name: &str,
        name: &str,
        url: String,
        size: u64,
        digest: Option<&str>,
    ) -> Option<Self> {
        let digest = digest?.strip_prefix("sha256:")?;
        if name != expected_native_name
            || !crate::network::releases::safe_tag(tag)
            // GitHub may escape SemVer's build-metadata separator in the tag path segment.
            || url.replace("%2B", "+").replace("%2b", "+") != format!("{UPDATES_BASE}{tag}/{name}")
            || !(1..=MAX_SIZE).contains(&size)
            || digest.len() != 64
            || !digest.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return None;
        }
        Some(Self {
            name: name.to_owned(),
            url,
            size,
            digest: digest.to_ascii_lowercase(),
        })
    }

    pub fn is_bundle(&self) -> bool {
        self.name.ends_with(".dmg")
    }

    /// Probing the install directory also handles read-only volumes and app translocation.
    pub fn can_install_bundle(&self) -> bool {
        self.is_bundle()
            && std::env::current_exe()
                .and_then(|p| p.canonicalize())
                .ok()
                .and_then(|exe| bundle_root(&exe).and_then(Path::parent).map(Path::to_owned))
                .is_some_and(|parent| Builder::new().prefix(PREFIX).tempdir_in(parent).is_ok())
    }

    /// Save the verified macOS disk image for manual installation in Finder.
    pub async fn save_bundle(&self, dest: &Path) -> Result<()> {
        ensure!(self.is_bundle(), "Expected a macOS disk image");
        let parent = dest.parent().context("Missing destination directory")?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        self.download_verified(file.as_file_mut()).await?;
        #[cfg(target_os = "macos")]
        bundle::inspect(file.path(), None)?;
        file.persist_noclobber(dest)
            .context("Choose a new filename for the downloaded disk image")?;
        Ok(())
    }

    async fn download_verified(&self, out: &mut File) -> Result<()> {
        let client = Client::builder()
            .https_only(true)
            .user_agent(concat!("ae-skin-3d/", env!("CARGO_PKG_VERSION")))
            .redirect(Policy::custom(|attempt| {
                let u = attempt.url();
                let allowed = u.scheme() == "https"
                    && u.port().is_none()
                    && matches!(
                        u.host_str(),
                        Some(
                            "github.com"
                                | "release-assets.githubusercontent.com"
                                | "objects.githubusercontent.com"
                        )
                    );
                if allowed && attempt.previous().len() < 5 {
                    attempt.follow()
                } else {
                    attempt.error("Unsupported GitHub release redirect")
                }
            }))
            .timeout(Duration::from_secs(900))
            .build()?;
        let mut response = client.get(&self.url).send().await?.error_for_status()?;
        if let Some(size) = response.content_length() {
            ensure!(size == self.size, "Download size differs from the release");
        }
        let mut digest = Sha256::new();
        let mut count = 0u64;
        while let Some(bytes) = response.chunk().await? {
            count += bytes.len() as u64;
            ensure!(count <= self.size, "Download exceeds its expected size");
            out.write_all(&bytes)?;
            digest.update(bytes);
        }
        ensure!(
            self.size == count && format!("{:x}", digest.finalize()) == self.digest,
            "The update did not match GitHub's SHA-256 checksum and size"
        );
        out.sync_all()?;
        Ok(())
    }

    /// A failed download removes its staging directory. Existing installations
    /// are touched only after the UI hands off a prepared update.
    pub async fn stage(&self) -> Result<PreparedUpdate> {
        let executable = running_executable()?;
        let installed = if self.is_bundle() {
            bundle_root(&executable)
                .context("The running executable is not inside an app bundle")?
                .to_owned()
        } else {
            executable.clone()
        };
        let parent = installed
            .parent()
            .context("Cannot resolve application directory")?;
        let job = Builder::new()
            .prefix(PREFIX)
            .tempdir_in(parent)
            .context("The application directory is not writable")?;
        let payload = job.path().join(PAYLOAD);
        self.download_verified(&mut File::create_new(&payload)?)
            .await?;
        if self.is_bundle() {
            #[cfg(target_os = "macos")]
            bundle::inspect(&payload, None)?;
            #[cfg(not(target_os = "macos"))]
            bail!("App bundle updates require macOS");
        } else {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = executable.metadata()?.permissions().mode() & 0o777;
                fs::set_permissions(&payload, fs::Permissions::from_mode(mode))?;
            }
        }
        fs::copy(&executable, job.path().join(HELPER))?;
        Ok(PreparedUpdate {
            job,
            installed,
            sha256: self.digest.clone(),
        })
    }
}

pub struct PreparedUpdate {
    job: TempDir,
    installed: PathBuf,
    sha256: String,
}

impl PreparedUpdate {
    /// The caller keeps this pipe alive until it exits. EOF signals that the
    /// helper can replace the old editor. Windows may briefly retain the image.
    pub fn handoff(self) -> Result<ChildStdin> {
        let mut child = spawn_editor(
            Command::new(self.job.path().join(HELPER))
                .env_remove(READY_VARIABLE)
                .arg("--mcskin-apply-update")
                .arg(
                    self.installed
                        .file_name()
                        .context("Missing executable name")?,
                )
                .arg(&self.sha256)
                .stdin(Stdio::piped()),
        )
        .context("Could not start the update helper")?;
        let pipe = child
            .stdin
            .take()
            .context("Update helper pipe unavailable")?;
        let _ = self.job.keep();
        Ok(pipe)
    }
}

fn checksum(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut sha = Sha256::new();
    io::copy(&mut file, &mut sha)?;
    Ok(format!("{:x}", sha.finalize()))
}

fn is_job(path: &Path, parent: &Path) -> bool {
    path.parent() == Some(parent)
        && path
            .file_name()
            .and_then(OsStr::to_str)
            .is_some_and(|s| s.starts_with(PREFIX))
        && path.canonicalize().is_ok_and(|resolved| resolved == path)
}

fn replace_with_retry(source: &Path, target: &Path) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match fs::rename(source, target) {
            Ok(()) => return Ok(()),
            Err(err)
                if cfg!(windows)
                    && matches!(err.raw_os_error(), Some(5 | 32 | 33))
                    && Instant::now() < deadline =>
            {
                thread::sleep(Duration::from_millis(150))
            }
            Err(err) => return Err(err.into()),
        }
    }
}

/// Called before GUI startup, exclusively in the copied helper.
pub fn apply_staged_update(name: &OsStr, digest: &str) -> Result<()> {
    let name = Path::new(name);
    ensure!(
        matches!(
            name.components().collect::<Vec<_>>().as_slice(),
            [Component::Normal(_)]
        ),
        "Expected a single executable name"
    );
    let helper = running_executable()?;
    let job = helper.parent().context("Missing update stage")?;
    let parent = job.parent().context("Missing application directory")?;
    ensure!(
        is_job(job, parent) && helper.file_name() == Some(OsStr::new(HELPER)),
        "Invalid update helper directory"
    );
    let installed = parent.join(name);
    // Wait for parent EOF. Acquiring the shared install lock protects concurrent instances.
    io::copy(&mut io::stdin().lock().take(1), &mut io::sink())?;
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(parent.join(".mcskin3d-update.lock"))?;
    lock.try_lock().context("Another update is in progress")?;
    #[cfg(target_os = "macos")]
    if installed.is_dir() && installed.extension() == Some(OsStr::new("app")) {
        return bundle::install(job, &installed, &helper, digest);
    }
    install_and_restart(job, &installed, &helper, digest)
}

fn install_and_restart(job: &Path, installed: &Path, helper: &Path, digest: &str) -> Result<()> {
    let payload = job.join(PAYLOAD);
    let backup = job.join(BACKUP);
    ensure!(
        payload.canonicalize()? == payload && installed.canonicalize()? == installed,
        "Installation path changed"
    );
    ensure!(
        checksum(helper)? == checksum(installed)?,
        "Installed editor changed during the download"
    );
    ensure!(checksum(&payload)? == digest, "Update verification failed");
    fs::copy(&installed, &backup)?;
    File::options().write(true).open(&backup)?.sync_all()?;
    replace_with_retry(&payload, &installed)?;

    launch_checked(job, installed, &backup, || {
        replace_with_retry(&backup, installed)
    })
}

/// On Unix, another thread can fork while a replacement is being written. Its child
/// temporarily retains the close-on-exec writer. Windows can likewise briefly retain
/// a sharing lock. Retry those OS conditions before treating a healthy build as broken.
fn spawn_editor(command: &mut Command) -> io::Result<Child> {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let error = match command.spawn() {
            Ok(child) => return Ok(child),
            Err(error) => error,
        };
        let busy = error.kind() == io::ErrorKind::ExecutableFileBusy
            || (cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33)));
        if !busy || Instant::now() >= deadline {
            return Err(error);
        }
        thread::sleep(Duration::from_millis(25));
    }
}

fn launch_checked(
    job: &Path,
    installed: &Path,
    backup: &Path,
    restore: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let restored = || -> Result<()> {
        restore().context("Restore the previous application from the update directory")?;
        spawn_editor(&mut Command::new(installed))
            .context("The previous editor was restored but could not restart")?;
        Ok(())
    };
    let mut child = match spawn_editor(Command::new(installed).env(READY_VARIABLE, job)) {
        Ok(child) => child,
        Err(error) => {
            restored()?;
            bail!("Update rolled back after restart failed: {error}");
        }
    };
    // Acknowledgement comes from the running application's first real window.
    // Keep the backup when desktop startup is slow. Never terminate a running editor.
    let deadline = Instant::now() + Duration::from_secs(120);
    while !job.join(READY).is_file() {
        if child.try_wait()?.is_some() && !job.join(READY).is_file() {
            restored()?;
            let detail = fs::read_to_string(job.join(EARLY_ERROR))
                .unwrap_or_else(|_| "The editor exited during startup".to_owned());
            bail!("Update rolled back: {detail}");
        }
        if Instant::now() >= deadline {
            bail!(
                "The updated editor is still running. Its previous installation is in {}",
                backup.display()
            );
        }
        thread::sleep(Duration::from_millis(200));
    }
    File::create_new(job.join(CLEANUP))?;
    Ok(())
}

fn startup_job() -> Option<(PathBuf, bool)> {
    let job = PathBuf::from(std::env::var_os(READY_VARIABLE)?);
    let executable = running_executable().ok()?;
    let bundle = bundle_root(&executable);
    let parent = bundle.unwrap_or(&executable).parent()?;
    is_job(&job, parent).then_some((job, bundle.is_some()))
}

/// A managed replacement that cannot open its editor must exit so its waiting helper
/// can restore the previous version. The helper reports this reason once after rollback.
pub fn report_update_startup_failure(error: &str) -> bool {
    let Some((job, _)) = startup_job() else {
        return false;
    };
    if job.join(READY).exists() {
        return false;
    }
    if let Ok(mut file) = File::create_new(job.join(EARLY_ERROR)) {
        let _ = file.write_all(error.as_bytes());
    }
    true
}

/// Called after opening the first editor window. Windows releases the old helper's
/// executable after it exits, so remove its directory from the new process.
pub fn acknowledge_update_startup() {
    let Some((job, is_bundle)) = startup_job() else {
        return;
    };
    if File::create_new(job.join(READY)).is_err() {
        return;
    }
    thread::spawn(move || {
        for _ in 0..100 {
            if job.join(CLEANUP).is_file() {
                // Remove only files in the install protocol. A folder containing
                // anything unexpected is left intact for the user.
                #[cfg(target_os = "macos")]
                if is_bundle && bundle::clean_backup(&job).is_err() {
                    return;
                }
                #[cfg(not(target_os = "macos"))]
                let _ = is_bundle;
                for name in [BACKUP, HELPER] {
                    let _ = fs::remove_file(job.join(name));
                }
                if !job.join(HELPER).exists() {
                    let _ = fs::remove_file(job.join(CLEANUP));
                    let _ = fs::remove_file(job.join(READY));
                    let _ = fs::remove_dir(&job);
                    break;
                }
            }
            thread::sleep(Duration::from_millis(150));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_os = "linux")]
    fn appimage_updates_target_the_installed_image_and_its_staged_copy() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let appdir = root.join("mounted");
        let inner = appdir.join("usr/bin/ae-skin-3d");
        fs::create_dir_all(inner.parent().unwrap())?;
        File::create(&inner)?;
        let image = root.join("Renamed editor.AppImage");
        File::create(&image)?;
        let job = Builder::new().prefix(PREFIX).tempdir_in(&root)?;
        let helper = job.path().join(HELPER);
        File::create(&helper)?;
        for outer in [&image, &helper] {
            assert_eq!(appimage_executable(inner.clone(), &appdir, outer)?, *outer);
        }
        let raw = root.join("ae-skin-3d");
        assert_eq!(appimage_executable(raw.clone(), &appdir, &image)?, raw);
        assert!(appimage_executable(inner, &appdir, &root.join("missing")).is_err());
        Ok(())
    }

    #[test]
    fn distinguishes_bundle_binary_from_portable_binary() {
        assert_eq!(
            bundle_root(Path::new(
                "/Applications/MCSkin3D.app/Contents/MacOS/ae-skin-3d"
            )),
            Some(Path::new("/Applications/MCSkin3D.app"))
        );
        assert!(bundle_root(Path::new("/Applications/ae-skin-3d")).is_none());
        assert!(bundle_root(Path::new("/home/Contents/MacOS/ae-skin-3d")).is_none());
    }

    #[test]
    fn only_verified_native_release_assets_are_eligible() {
        let Some(name) = native_asset_name() else {
            return;
        };
        let url = format!("{UPDATES_BASE}v1.2.0/{name}");
        let digest = format!("sha256:{}", "a".repeat(64));
        assert!(
            UpdateAsset::from_github(
                "v1.2.0-rc.1+5",
                name,
                name,
                format!("{UPDATES_BASE}v1.2.0-rc.1%2B5/{name}"),
                45,
                Some(&digest)
            )
            .is_some()
        );
        assert!(
            UpdateAsset::from_github("v1.2.0", name, name, url.clone(), 45, Some(&digest))
                .is_some()
        );
        assert!(UpdateAsset::from_github("v1.2.0", name, name, url.clone(), 45, None).is_none());
        assert!(
            UpdateAsset::from_github(
                "v1.2.0",
                name,
                "MCSkin3D-Minimal.zip",
                url.clone(),
                45,
                Some(&digest)
            )
            .is_none()
        );
        assert!(
            UpdateAsset::from_github(
                "v1.2.0",
                name,
                name,
                url.clone(),
                MAX_SIZE + 1,
                Some(&digest)
            )
            .is_none()
        );
        assert!(
            UpdateAsset::from_github(
                "v1.2.0",
                name,
                name,
                url.replace("ae-skin-3d", "mcskin3d"),
                45,
                Some(&digest)
            )
            .is_none()
        );
    }
}

#[cfg(all(test, unix))]
mod restart_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn executable(path: &Path, script: &str) {
        fs::write(path, script).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn transient_open_writer_does_not_cause_rollback() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("editor");
        executable(&path, "#!/bin/sh\nexit 0\n");
        let writer = File::options().write(true).open(&path).unwrap();
        assert_eq!(
            Command::new(&path).spawn().unwrap_err().kind(),
            io::ErrorKind::ExecutableFileBusy
        );
        thread::scope(|scope| {
            scope.spawn(move || {
                thread::sleep(Duration::from_millis(100));
                drop(writer);
            });
            assert!(
                spawn_editor(&mut Command::new(path))
                    .unwrap()
                    .wait()
                    .unwrap()
                    .success()
            );
        });
    }

    #[test]
    fn install_verification_and_rollback_use_real_child_processes() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let installed = root.join("editor");
        let original = "#!/bin/sh\ntouch \"${0%/*}/original-started\"\n";
        executable(&installed, original);
        let job = Builder::new().prefix(PREFIX).tempdir_in(&root).unwrap();
        let helper = job.path().join(HELPER);
        fs::copy(&installed, &helper).unwrap();
        let payload = job.path().join(PAYLOAD);
        executable(&payload, "#!/bin/sh\nexit 44\n");
        let digest = checksum(&payload).unwrap();
        assert!(install_and_restart(job.path(), &installed, &helper, "wrong").is_err());
        assert_eq!(fs::read_to_string(&installed).unwrap(), original);
        let error = install_and_restart(job.path(), &installed, &helper, &digest).unwrap_err();
        assert!(error.to_string().contains("rolled back"), "{error:#}");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !root.join("original-started").is_file() {
            assert!(
                Instant::now() < deadline,
                "The restored editor did not start"
            );
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(fs::read_to_string(&installed).unwrap(), original);
        let healthy = "#!/bin/sh\ntouch \"$MCSKIN3D_UPDATE_JOB/started\"\n";
        executable(&payload, healthy);
        let digest = checksum(&payload).unwrap();
        install_and_restart(job.path(), &installed, &helper, &digest).unwrap();
        assert_eq!(fs::read_to_string(&installed).unwrap(), healthy);
        assert_eq!(
            fs::read_to_string(job.path().join(BACKUP)).unwrap(),
            original
        );
        assert!(job.path().join(CLEANUP).is_file());
    }
}
