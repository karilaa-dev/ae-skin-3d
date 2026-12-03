use super::*;
use std::path::Component;

fn checked_name(name: &str) -> Result<&str> {
    ensure!(
        !name.trim().is_empty()
            && name.trim() == name
            && Path::new(name).components().count() == 1
            && matches!(
                Path::new(name).components().next(),
                Some(Component::Normal(_))
            )
            && !name
                .chars()
                .any(|c| c.is_control() || "/\\:*?\"<>|".contains(c)),
        "Enter a filename without folder separators or control characters"
    );
    Ok(name)
}

impl Library {
    fn is_dir(&self, path: &Path) -> bool {
        path == Path::new(ROOT) || self.folders.contains(path)
    }

    fn exists(&self, path: &Path) -> bool {
        self.is_dir(path) || self.files.contains_key(path)
    }

    fn destination(
        &self,
        parent: &Path,
        name: &str,
        folder: bool,
        unique: bool,
    ) -> Result<PathBuf> {
        ensure!(self.is_dir(parent), "Choose a library folder");
        let name = checked_name(name)?;
        let extension = if folder { "" } else { ".png" };
        let stem = if !folder && name.to_lowercase().ends_with(extension) {
            checked_name(&name[..name.len() - 4])?
        } else {
            name
        };
        let mut candidate = parent.join(format!("{stem}{extension}"));
        if unique {
            let mut n = 2;
            while self.exists(&candidate) {
                candidate = parent.join(format!("{stem} ({n}){extension}"));
                n += 1;
            }
        }
        Ok(candidate)
    }
}

impl Session {
    pub(crate) fn primary_library(&self) -> &Path {
        Path::new(ROOT)
    }

    pub(crate) fn current_folder(&self) -> Result<PathBuf> {
        Ok(self
            .skin()
            .and_then(|f| f.path.parent())
            .filter(|p| self.is_dir(p))
            .unwrap_or(self.primary_library())
            .to_owned())
    }

    pub fn is_dir(&self, path: &Path) -> bool {
        self.saved.is_dir(path)
    }
    pub fn exists(&self, path: &Path) -> bool {
        self.saved.exists(path)
    }

    pub fn entries(&self, root: &Path) -> Vec<library::Entry> {
        let mut folders: BTreeMap<&Path, Vec<library::Entry>> = BTreeMap::new();
        for (path, is_dir) in self
            .saved
            .files
            .keys()
            .map(|p| (p, false))
            .chain(self.saved.folders.iter().map(|p| (p, true)))
        {
            let Some(parent) = path.parent() else {
                continue;
            };
            let Ok(relative) = path.strip_prefix(root) else {
                continue;
            };
            let name = if is_dir {
                path.file_name()
            } else {
                path.file_stem()
            };
            folders.entry(parent).or_default().push(library::Entry {
                path: path.clone(),
                is_dir,
                depth: relative.components().count().saturating_sub(1),
                name: name.unwrap_or_default().to_string_lossy().into_owned(),
            });
        }
        for children in folders.values_mut() {
            children.sort_by_cached_key(|e| (!e.is_dir, e.name.to_lowercase(), e.path.clone()));
            children.reverse();
        }
        let mut stack = folders.remove(root).unwrap_or_default();
        let mut rows = Vec::new();
        while let Some(row) = stack.pop() {
            if row.is_dir
                && let Some(children) = folders.remove(row.path.as_path())
            {
                stack.extend(children);
            }
            rows.push(row);
        }
        rows
    }

    pub fn png_bytes(&self, path: &Path) -> Option<Vec<u8>> {
        self.saved.files.get(path)?.bytes().ok()
    }

    pub fn export_path(&self, path: &Path) -> Result<(String, Vec<u8>)> {
        let name = path
            .file_name()
            .context("Select a skin")?
            .to_string_lossy()
            .into_owned();
        let png = if let Some((&id, _)) = self.documents.iter().find(|(_, f)| f.path == path) {
            encode_png(self.editor.document(id).context("Document closed")?.image())?
        } else {
            self.saved
                .files
                .get(path)
                .context("Select a skin")?
                .bytes()?
        };
        Ok((name, png))
    }

    pub fn export_png(&self) -> Result<(String, Vec<u8>)> {
        self.export_path(&self.skin().context("Select a skin")?.path)
    }

    fn add_skin(&mut self, parent: &Path, name: &str, png: &[u8], model: &str) -> Result<()> {
        let path = self.saved.destination(parent, name, false, true)?;
        self.commit(|lib| {
            lib.files.insert(path.clone(), StoredSkin::new(png, model));
            Ok(())
        })?;
        self.load_path(&path)
    }

    pub fn import_download(&mut self, name: &str, skin: library::DownloadedSkin) -> Result<()> {
        self.add_skin(&self.current_folder()?, name, &skin.png, &skin.model_path)
    }

    pub fn import_png(&mut self, parent: &Path, name: &str, bytes: &[u8]) -> Result<()> {
        let image = decode_png(bytes)?;
        let id = mcskin_storage::model_from_png(bytes, &image).0;
        let model = if self.model(&id).is_ok() { &id } else { STEVE };
        self.add_skin(parent, name, bytes, model)
    }

    pub fn create_model_skin(
        &mut self,
        parent: &Path,
        model: &str,
        name: &str,
        use_base: bool,
    ) -> Result<()> {
        let png = encode_png(&self.model(model)?.base_image(use_base)?)?;
        self.add_skin(parent, name, &png, model)
    }

    pub fn save_as(&mut self, name: &str) -> Result<()> {
        ensure!(
            self.storage_error.is_none(),
            "Browser storage is unavailable. Download your skin to keep the edits."
        );
        self.editor.end();
        let id = self.active.context("Select a skin first")?;
        let old = self.documents[&id].clone();
        ensure!(!old.read_only, "Official capes are read-only");
        let folder = self.current_folder()?;
        let dest = self.saved.destination(&folder, name, false, false)?;
        if dest == old.path {
            return self.save();
        }
        ensure!(!self.exists(&dest), "A skin with that name already exists");
        let image = self.editor.document(id).context("Missing texture")?.image();
        let dimensions = image.dimensions();
        let png = encode_png(image)?;
        self.commit(|lib| {
            lib.files
                .insert(dest.clone(), StoredSkin::new(&png, &old.model));
            Ok(())
        })?;
        let doc = self.documents.get_mut(&id).unwrap();
        doc.path = dest;
        doc.disk_dimensions = dimensions;
        doc.disk_digest = Sha256::digest(&png).into();
        doc.disk_model = old.model;
        self.editor.mark_saved(id);
        self.activate(id)
    }

    pub fn duplicate(&mut self, path: &Path) -> Result<()> {
        let parent = path.parent().context("Select a skin")?;
        self.copy_to(path, parent)?;
        Ok(())
    }

    pub fn create_folder(&mut self, parent: &Path, name: &str) -> Result<()> {
        let dest = self.saved.destination(parent, name, true, false)?;
        ensure!(!self.exists(&dest), "That name is already in use");
        self.commit(|lib| {
            lib.folders.insert(dest);
            Ok(())
        })
    }

    pub(crate) fn copy_to(&mut self, source: &Path, parent: &Path) -> Result<PathBuf> {
        let name = source
            .file_name()
            .and_then(|s| s.to_str())
            .context("Missing name")?;
        self.transfer(source, parent, name, true)
    }

    pub fn move_named(&mut self, source: &Path, parent: &Path, name: &str) -> Result<()> {
        self.transfer(source, parent, name, false)?;
        Ok(())
    }

    pub fn rename(&mut self, source: &Path, name: &str) -> Result<()> {
        self.move_named(
            source,
            source.parent().context("Cannot rename the root")?,
            name,
        )
    }

    pub fn move_to(&mut self, source: &Path, parent: &Path) -> Result<()> {
        let name = source
            .file_name()
            .and_then(|s| s.to_str())
            .context("Missing name")?;
        self.move_named(source, parent, name)
    }

    fn transfer(
        &mut self,
        source: &Path,
        parent: &Path,
        name: &str,
        copy: bool,
    ) -> Result<PathBuf> {
        ensure!(
            source != self.primary_library() && self.exists(source),
            "Select a skin or folder"
        );
        ensure!(
            !parent.starts_with(source),
            "Cannot place a folder inside itself"
        );
        let folder = self.is_dir(source);
        let dest = self.saved.destination(parent, name, folder, copy)?;
        if !copy && dest == source {
            return Ok(dest);
        }
        ensure!(!self.exists(&dest), "That name is already in use");
        let transferred = |path: &Path| -> PathBuf {
            let rest = path
                .strip_prefix(source)
                .expect("Path belongs to transferred subtree");
            if rest.as_os_str().is_empty() {
                dest.clone()
            } else {
                dest.join(rest)
            }
        };
        self.commit(|lib| {
            let folders: Vec<_> = lib
                .folders
                .iter()
                .filter(|p| p.starts_with(source))
                .cloned()
                .collect();
            let files: Vec<_> = lib
                .files
                .keys()
                .filter(|p| p.starts_with(source))
                .cloned()
                .collect();
            for old in folders {
                lib.folders.insert(transferred(&old));
                if !copy {
                    lib.folders.remove(&old);
                }
            }
            for old in files {
                let record = if copy {
                    lib.files[&old].clone()
                } else {
                    lib.files.remove(&old).unwrap()
                };
                lib.files.insert(transferred(&old), record);
            }
            Ok(())
        })?;
        if !copy {
            for file in self
                .documents
                .values_mut()
                .filter(|f| f.path.starts_with(source))
            {
                file.path = transferred(&file.path);
            }
            self.settings.last_skin = self.skin().filter(|s| !s.read_only).map(|s| s.path.clone());
            self.persist_settings()?;
        } else if !folder {
            self.load_path(&dest)?;
        }
        Ok(dest)
    }

    pub fn delete(&mut self, path: &Path) -> Result<()> {
        ensure!(
            self.exists(path) && path != self.primary_library(),
            "Select a skin or folder"
        );
        self.commit(|lib| {
            lib.files.retain(|p, _| !p.starts_with(path));
            lib.folders.retain(|p| !p.starts_with(path));
            Ok(())
        })?;
        let closed: Vec<_> = self
            .documents
            .iter()
            .filter(|(_, f)| f.path.starts_with(path))
            .map(|(&id, _)| id)
            .collect();
        for id in closed {
            self.close_document(id)?;
        }
        self.persist_settings()
    }

    // Portable installation presets have no browser directory. Bundled overlays
    // and brushes are supplied by the shared editor.
    pub fn asset_files(&self, _group: &str) -> Vec<(String, PathBuf)> {
        Vec::new()
    }
}
