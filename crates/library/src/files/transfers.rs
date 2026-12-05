use super::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use tempfile::{Builder, TempDir};

/// Copy files in streams and optionally inventory the exact source tree. For
/// cross-volume moves the inventory is checked again before relinquishing the original.
type Inventory = BTreeMap<PathBuf, Option<[u8; 32]>>;

fn tree(source: &Path, staged: Option<&Path>, verify: bool) -> io::Result<Inventory> {
    let mut entries = vec![PathBuf::new()];
    let mut result = Inventory::new();
    let mut directories = Vec::new();
    let mut buffer = verify.then(|| vec![0u8; 64 * 1024]);
    while let Some(relative) = entries.pop() {
        let path = if relative.as_os_str().is_empty() {
            source.to_owned()
        } else {
            source.join(&relative)
        };
        let target = staged.map(|root| {
            if relative.as_os_str().is_empty() {
                root.to_owned()
            } else {
                root.join(&relative)
            }
        });
        let meta = fs::symlink_metadata(&path)?;
        if linked(&meta) {
            return Err(invalid(
                "This folder contains a symbolic link and cannot be copied",
            ));
        }
        if meta.is_dir() {
            if let Some(target) = target {
                fs::create_dir(&target)?;
                directories.push((target, meta.permissions()));
            }
            for child in fs::read_dir(&path)? {
                entries.push(relative.join(child?.file_name()));
            }
            if verify {
                result.insert(relative, None);
            }
        } else if meta.is_file() {
            let mut input = fs::File::open(&path)?;
            let mut hash = verify.then(Sha256::new);
            if let Some(target) = target {
                let mut output = fs::File::create_new(&target)?;
                if let Some((buf, hash)) = buffer.as_mut().zip(hash.as_mut()) {
                    loop {
                        let count = io::Read::read(&mut input, buf)?;
                        if count == 0 {
                            break;
                        }
                        output.write_all(&buf[..count])?;
                        hash.update(&buf[..count]);
                    }
                    output.sync_all()?;
                } else {
                    io::copy(&mut input, &mut output)?;
                }
                if let Ok(time) = meta.modified() {
                    let _ = output.set_modified(time);
                }
                output.set_permissions(meta.permissions())?;
            } else if let Some(hash) = hash.as_mut() {
                io::copy(&mut input, hash)?;
            }
            if let Some(hash) = hash {
                result.insert(relative, Some(hash.finalize().into()));
            }
        } else {
            return Err(invalid("Folders containing special files cannot be copied"));
        }
    }
    // Apply restrictive directory permissions after populating their children.
    for (path, permissions) in directories.into_iter().rev() {
        fs::set_permissions(path, permissions)?;
    }
    Ok(result)
}

fn transfer_paths(
    source_root: &Path,
    source: &Path,
    target_root: &Path,
    parent: &Path,
) -> io::Result<(PathBuf, PathBuf)> {
    let source = checked_source(source_root, source)?;
    let parent = checked_folder(target_root, parent)?;
    if source.is_dir() && parent.starts_with(&source) {
        return Err(invalid("A folder cannot be placed inside itself"));
    }
    Ok((source, parent))
}

fn stage(parent: &Path) -> io::Result<TempDir> {
    Builder::new()
        .prefix(".mcskin3d-transfer-")
        .tempdir_in(parent)
}

pub fn copy_entry_between(
    source_root: &Path,
    source: &Path,
    target_root: &Path,
    parent: &Path,
) -> io::Result<PathBuf> {
    let (from, folder) = transfer_paths(source_root, source, target_root, parent)?;
    let original = from
        .file_name()
        .ok_or_else(|| invalid("Missing filename"))?;
    let (stem, ext) = if from.is_dir() {
        (original, String::new())
    } else {
        (
            from.file_stem().unwrap_or(original),
            format!(
                ".{}",
                from.extension().unwrap_or_default().to_string_lossy()
            ),
        )
    };
    let stage = stage(&folder)?;
    let copy = stage.path().join("copy");
    tree(&from, Some(&copy), false)?;
    for n in 0u32.. {
        let name: std::ffi::OsString = match n {
            0 => original.to_owned(),
            1 => format!("{} - Copy{ext}", stem.to_string_lossy()).into(),
            n => format!("{} - Copy {n}{ext}", stem.to_string_lossy()).into(),
        };
        let target = folder.join(&name);
        match rename_exclusive(&copy, &target) {
            Ok(()) => return Ok(parent.join(name)),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::other("Too many copies with the same name"))
}

pub fn move_entry_between(
    source_root: &Path,
    source: &Path,
    target_root: &Path,
    parent: &Path,
    new_name: &str,
) -> io::Result<PathBuf> {
    let (from, folder) = transfer_paths(source_root, source, target_root, parent)?;
    let ext = if from.is_dir() { "" } else { ".png" };
    validate_name(new_name, ext)?;
    let name = format!("{new_name}{ext}");
    let target = folder.join(&name);
    if from != target {
        match rename_exclusive(&from, &target) {
            Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {
                cross_volume_move(&from, &target)?
            }
            result => result?,
        }
    }
    Ok(parent.join(name))
}

fn cross_volume_move(source: &Path, target: &Path) -> io::Result<()> {
    let staging = stage(
        target
            .parent()
            .ok_or_else(|| invalid("Missing destination"))?,
    )?;
    let copy = staging.path().join("copy");
    let snapshot = tree(source, Some(&copy), true)?;

    // Quarantine the original on its own volume. A failed publication restores
    // it with a no-replace rename. A crash leaves the original recoverable.
    let recovery = stage(
        source
            .parent()
            .ok_or_else(|| invalid("Missing source folder"))?,
    )?;
    let backup = recovery.path().join(
        source
            .file_name()
            .ok_or_else(|| invalid("Missing filename"))?,
    );
    rename_exclusive(source, &backup)?;
    let recovery_path = recovery.keep();
    let publish = || -> io::Result<()> {
        if tree(&backup, None, true)? != snapshot {
            return Err(io::Error::other(
                "The source changed while it was being copied",
            ));
        }
        rename_exclusive(&copy, target)
    };
    if let Err(error) = publish() {
        if let Err(restore) = rename_exclusive(&backup, source) {
            return Err(io::Error::other(format!(
                "{error}. Recover the original at {} ({restore})",
                backup.display()
            )));
        }
        let _ = fs::remove_dir(recovery_path);
        return Err(error);
    }
    // The destination now contains the complete verified data. If the OS
    // still has a source file open, leave its redundant backup recoverable.
    let _ = fs::remove_dir_all(recovery_path);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_between_filesystems_publishes_then_removes_source_and_recovers_conflicts() {
        // Exercise the EXDEV path independent of the number of disks in CI.
        let data = tempfile::tempdir().unwrap();
        let source = data.path().join("A");
        let destination = data.path().join("B");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("skin.PNG"), b"original").unwrap();
        fs::create_dir(&destination).unwrap();
        fs::write(destination.join("other.png"), b"existing").unwrap();
        assert!(cross_volume_move(&source, &destination).is_err());
        assert_eq!(fs::read(source.join("skin.PNG")).unwrap(), b"original");
        assert_eq!(
            fs::read(destination.join("other.png")).unwrap(),
            b"existing"
        );
        let target = data.path().join("new");
        cross_volume_move(&source, &target).unwrap();
        assert!(!source.exists());
        assert_eq!(fs::read(target.join("skin.PNG")).unwrap(), b"original");
    }
}
