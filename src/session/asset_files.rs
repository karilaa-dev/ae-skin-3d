use anyhow::{Context, Result, ensure};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Files in a portable installation retain their model/brush/overlay subfolders.
pub(super) fn asset_paths(base: &Path, extensions: &[&str]) -> io::Result<Vec<PathBuf>> {
    if !base.is_dir() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    let mut stack = vec![base.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if linked(&fs::symlink_metadata(&dir)?) {
            continue;
        }
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            let metadata = fs::symlink_metadata(&path)?;
            if linked(&metadata) {
                continue;
            }
            if metadata.is_dir() {
                stack.push(path);
            } else if metadata.is_file()
                && path.extension().is_some_and(|ext| {
                    extensions
                        .iter()
                        .any(|candidate| ext.eq_ignore_ascii_case(candidate))
                })
            {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

pub(super) fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    meta.is_symlink()
}

pub(super) fn copy_asset(source: &Path, dest: &Path, data: &Path) -> Result<bool> {
    let parent = dest.parent().context("Missing asset folder")?;
    let mut directory = data.to_path_buf();
    for part in parent.strip_prefix(data)?.components() {
        directory.push(part);
        match fs::create_dir(&directory) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                let metadata = fs::symlink_metadata(&directory)?;
                ensure!(
                    metadata.is_dir() && !linked(&metadata),
                    "Cannot import into {}",
                    directory.display()
                );
            }
            result => result?,
        }
    }
    if fs::symlink_metadata(dest).is_ok() {
        return Ok(false);
    }
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    io::copy(&mut fs::File::open(source)?, &mut staged)?;
    staged.as_file().sync_all()?;
    match staged.persist_noclobber(dest) {
        Ok(_) => Ok(true),
        Err(err) if err.error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(err) => Err(err.error.into()),
    }
}
