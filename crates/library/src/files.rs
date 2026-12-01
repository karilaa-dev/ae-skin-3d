mod transfers;
pub use transfers::{copy_entry_between, move_entry_between};

use std::{
    ffi::OsStr,
    fs,
    io::{self, Write},
    path::{Component, Path, PathBuf},
};

use tempfile::NamedTempFile;

use crate::STARTER_SKIN;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    /// The folder name or skin stem as displayed by the original explorer.
    pub name: String,
    pub is_dir: bool,
    pub depth: usize,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn hidden(_metadata: &fs::Metadata, name: &OsStr) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if _metadata.file_attributes() & 0x2 != 0 {
            return true;
        }
    }
    name.as_encoded_bytes().starts_with(b".")
}

fn linked(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    metadata.is_symlink()
}

fn is_png(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
}

/// Check one watcher event against the same visibility rules used by the tree.
pub fn visible_library_entry(root: &Path, path: &Path) -> bool {
    if dunce::simplified(root) == dunce::simplified(path) {
        return root.is_dir();
    }
    let Ok(relative) = path.strip_prefix(root) else {
        return false;
    };
    let mut current = root.to_owned();
    let mut components = relative.components().peekable();
    while let Some(component) = components.next() {
        let Component::Normal(name) = component else {
            return false;
        };
        current.push(name);
        let Ok(meta) = fs::symlink_metadata(&current) else {
            return false;
        };
        if hidden(&meta, name) || linked(&meta) {
            return false;
        }
        if components.peek().is_none() {
            return meta.is_dir() || (meta.is_file() && is_png(&current));
        }
        if !meta.is_dir() {
            return false;
        }
    }
    false
}

fn children(directory: &Path, depth: usize) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for item in fs::read_dir(directory)? {
        let item = item?;
        let path = item.path();
        let meta = fs::symlink_metadata(&path)?;
        if linked(&meta) || hidden(&meta, &item.file_name()) {
            continue;
        }
        let is_dir = meta.is_dir();
        if !is_dir && !(meta.is_file() && is_png(&path)) {
            continue;
        }
        let name = if is_dir {
            path.file_name()
        } else {
            path.file_stem()
        }
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
        entries.push(Entry {
            path,
            name,
            is_dir,
            depth,
        });
    }
    entries
        .sort_by_cached_key(|entry| (!entry.is_dir, entry.name.to_lowercase(), entry.path.clone()));
    Ok(entries)
}

fn walk(root: &Path, mut visit: impl FnMut(Entry) -> bool) -> io::Result<bool> {
    let mut stack: Vec<_> = children(root, 0)?.into_iter().rev().collect();
    while let Some(entry) = stack.pop() {
        if entry.is_dir {
            stack.extend(children(&entry.path, entry.depth + 1)?.into_iter().rev());
        }
        if visit(entry) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Folder-first, depth-first traversal. Symlinks and junctions are skipped.
pub fn scan(root: &Path) -> io::Result<Vec<Entry>> {
    let mut output = Vec::new();
    walk(root, |entry| {
        output.push(entry);
        false
    })?;
    Ok(output)
}

/// Visit candidate documents in explorer order and stop as soon as one opens.
pub fn visit_skins(root: &Path, mut visit: impl FnMut(&Path) -> bool) -> io::Result<bool> {
    walk(root, |entry| !entry.is_dir && visit(&entry.path))
}

fn checked_entry(root: &Path, path: &Path) -> io::Result<PathBuf> {
    let relative = dunce::simplified(path)
        .strip_prefix(dunce::simplified(root))
        .map_err(|_| invalid("Outside the selected library"))?;
    let mut checked = dunce::canonicalize(root)?;
    for part in relative.components() {
        let Component::Normal(part) = part else {
            return Err(invalid("Outside the selected library"));
        };
        checked.push(part);
        if linked(&fs::symlink_metadata(&checked)?) {
            return Err(invalid("Library operations cannot follow a symbolic link"));
        }
    }
    Ok(checked)
}

fn checked_folder(root: &Path, path: &Path) -> io::Result<PathBuf> {
    let path = checked_entry(root, path)?;
    if !path.is_dir() {
        return Err(invalid("Choose a library folder"));
    }
    Ok(path)
}

fn checked_source(root: &Path, path: &Path) -> io::Result<PathBuf> {
    if root == path {
        return Err(invalid("The library root cannot be moved or deleted"));
    }
    let source = checked_entry(root, path)?;
    let metadata = fs::metadata(&source)?;
    if !metadata.is_dir() && !(metadata.is_file() && is_png(&source)) {
        return Err(invalid("Choose a skin or folder"));
    }
    Ok(source)
}

fn validate_name(name: &str, extension: &str) -> io::Result<()> {
    let reserved = name.split('.').next().unwrap_or("").to_uppercase();
    let device = ["COM", "LPT"].iter().any(|p| {
        reserved.strip_prefix(p).is_some_and(|n| {
            matches!(
                n,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    });
    if name.trim().is_empty()
        || name != name.trim()
        || name.ends_with('.')
        || name.starts_with('.')
        || name.len() + extension.len() > 255
        || name
            .chars()
            .any(|c| c.is_control() || "/\\:*?\"<>|".contains(c))
        || matches!(reserved.as_str(), "CON" | "NUL" | "PRN" | "AUX")
        || device
    {
        return Err(invalid(
            "Enter a filename valid on Windows, macOS and Linux",
        ));
    }
    Ok(())
}

/// An existing empty library is a user choice. Seed only a newly created directory.
pub fn seed_library(root: &Path) -> io::Result<()> {
    if let Some(parent) = root.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    match fs::create_dir(root) {
        Ok(()) => {
            let tmp = staged(root, STARTER_SKIN)?;
            tmp.persist_noclobber(root.join("Steve.png"))
                .map_err(|e| e.error)?;
            Ok(())
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && root.is_dir() => Ok(()),
        Err(e) => Err(e),
    }
}

pub fn create_folder(root: &Path, parent: &Path, name: &str) -> io::Result<PathBuf> {
    validate_name(name, "")?;
    let folder = checked_folder(root, parent)?.join(name);
    fs::create_dir(&folder)?;
    Ok(parent.join(name))
}

fn staged(folder: &Path, bytes: &[u8]) -> io::Result<NamedTempFile> {
    let mut file = NamedTempFile::new_in(folder)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    Ok(file)
}

fn validate_png(bytes: &[u8]) -> io::Result<()> {
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
    reader.limits(image::Limits::default());
    reader.decode().map_err(io::Error::other)?;
    Ok(())
}

/// Import valid original bytes so the storage layer can read any legacy model tag.
pub fn import_bytes(root: &Path, parent: &Path, name: &str, png: &[u8]) -> io::Result<PathBuf> {
    validate_png(png)?;
    write_copy(root, parent, name, png, "New")
}

fn write_copy(
    root: &Path,
    parent: &Path,
    name: &str,
    png: &[u8],
    suffix: &str,
) -> io::Result<PathBuf> {
    validate_name(name, ".png")?;
    let folder = checked_folder(root, parent)?;
    let mut tmp = staged(&folder, png)?;
    let mut stem = name.to_owned();
    for n in 0u32.. {
        validate_name(&stem, ".png")?;
        let filename = format!("{stem}.png");
        match tmp.persist_noclobber(folder.join(&filename)) {
            Ok(_) => return Ok(parent.join(filename)),
            Err(err) if err.error.kind() == io::ErrorKind::AlreadyExists => {
                tmp = err.file;
                stem = if n == 0 {
                    format!("{name} - {suffix}")
                } else {
                    format!("{name} - {suffix} {}", n + 1)
                };
            }
            Err(err) => return Err(err.error),
        }
    }
    Err(io::Error::other("Too many files with the same name"))
}

pub fn import_skin(root: &Path, parent: &Path, source: &Path) -> io::Result<PathBuf> {
    let name = source
        .file_stem()
        .and_then(OsStr::to_str)
        .ok_or_else(|| invalid("Missing skin name"))?;
    import_bytes(root, parent, name, &fs::read(source)?)
}

pub fn duplicate_skin(root: &Path, source: &Path) -> io::Result<PathBuf> {
    let checked = checked_source(root, source)?;
    let name = source
        .file_stem()
        .and_then(OsStr::to_str)
        .ok_or_else(|| invalid("Missing skin name"))?;
    let parent = source
        .parent()
        .ok_or_else(|| invalid("Missing parent folder"))?;
    write_copy(
        root,
        parent,
        &format!("{name} - Copy"),
        &fs::read(checked)?,
        "Copy",
    )
}

/// Atomic same-filesystem move with no replacement, including on POSIX where
/// std::fs::rename would silently replace another user's file.
fn rename_exclusive(source: &Path, target: &Path) -> io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::{ffi::CString, os::unix::ffi::OsStrExt};
        let source = CString::new(source.as_os_str().as_bytes())?;
        let target = CString::new(target.as_os_str().as_bytes())?;
        // Both path buffers are NUL-terminated and remain alive for this call.
        #[cfg(target_os = "linux")]
        let result = unsafe {
            libc::renameat2(
                libc::AT_FDCWD,
                source.as_ptr(),
                libc::AT_FDCWD,
                target.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        #[cfg(target_os = "macos")]
        let result =
            unsafe { libc::renamex_np(source.as_ptr(), target.as_ptr(), libc::RENAME_EXCL) };
        if result == -1 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::MoveFileExW;
        let wide = |p: &Path| {
            p.as_os_str()
                .encode_wide()
                .chain(Some(0))
                .collect::<Vec<_>>()
        };
        let (from, to) = (wide(source), wide(target));
        // No REPLACE_EXISTING flag. Never overwrite an intervening file.
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}

pub fn move_entry(
    root: &Path,
    source: &Path,
    parent: &Path,
    new_name: &str,
) -> io::Result<PathBuf> {
    move_entry_between(root, source, root, parent, new_name)
}

/// Send the file or folder to the platform's recycling facility.
pub fn trash_entry(root: &Path, path: &Path) -> io::Result<()> {
    trash::delete(checked_source(root, path)?).map_err(io::Error::other)
}
