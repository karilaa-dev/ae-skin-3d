//! An open document keeps the same editing history when its library path changes.
mod asset_files;
mod drag_drop;
mod legacy_install;
mod library_watch;
mod models;
mod new_skin;
pub(crate) mod projects;
mod setup;
mod tabs;
pub(crate) use tabs::CloseTabs;
mod workspace;
pub(crate) use setup::SessionSetup;

use crate::language::Languages;
use anyhow::{Context, Result, ensure};
use mcskin_editor::{DocId, Editor, ResizeMode, RgbaImage, decode_png, encode_png};
use mcskin_library as library;
use mcskin_storage::{AppPaths, MetadataDb, Settings};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone)]
pub struct SkinFile {
    pub path: PathBuf,
    pub model: String,
    pub read_only: bool,
    pub pinned: bool,
    database_id: Option<i64>,
    // Detect another editor's save before replacing its work.
    disk_digest: [u8; 32],
    disk_assets: projects::SavedAssets,
    disk_dimensions: (u32, u32),
    disk_model: String,
}

pub struct Session {
    pub paths: AppPaths,
    pub settings: Settings,
    pub editor: Editor,
    pub documents: BTreeMap<DocId, SkinFile>,
    pub active: Option<DocId>,
    preview: Option<DocId>,
    pub library: Vec<PathBuf>,
    pub library_version: u64,
    pub status: String,
    pub model_notice: Option<(i64, String)>,
    pub combined: bool,
    pub skin_slot: Option<DocId>,
    pub cape_slot: Option<DocId>,
    pub languages: Languages,
    db: MetadataDb,
    indexed: BTreeMap<PathBuf, String>,
    indexed_version: Option<u64>,
    custom_models: BTreeMap<String, PathBuf>,
}

impl Session {
    pub fn load() -> Result<Self> {
        Self::from_setup(SessionSetup::read(AppPaths::discover()?)?)
    }

    #[cfg(test)]
    fn at(paths: AppPaths) -> Result<Self> {
        if !paths.skins.exists() {
            fs::create_dir_all(&paths.skins)?;
            fs::write(paths.skins.join("Steve.png"), library::STARTER_SKIN)?;
        }
        Self::from_setup(SessionSetup::read(paths)?)
    }

    pub(crate) fn from_setup(setup: SessionSetup) -> Result<Self> {
        ensure!(!setup.needs_library(), "Choose a skin folder first");
        let SessionSetup { paths, settings } = setup;
        let library = settings
            .skin_directories
            .iter()
            .map(|path| dunce::simplified(path).to_owned())
            .collect();
        let db = MetadataDb::open(&paths.database)?;
        let data = paths.database.parent().context("Missing data directory")?;
        let languages = Languages::load(&data.join("Languages"))?;
        let custom_models = models::discover(&data.join("Models"))?;
        let mut session = Self {
            settings,
            paths,
            db,
            languages,
            editor: Editor::default(),
            documents: BTreeMap::new(),
            active: None,
            preview: None,
            library,
            library_version: 0,
            status: String::new(),
            model_notice: None,
            combined: false,
            skin_slot: None,
            cape_slot: None,
            indexed: BTreeMap::new(),
            indexed_version: None,
            custom_models,
        };
        let try_skin = |session: &mut Self, path: &Path| match session.preview_path(path) {
            Ok(()) => true,
            Err(error) => {
                session.status = format!("{}: {error:#}", path.display());
                false
            }
        };
        let last = session.settings.last_skin.clone();
        if !last.is_some_and(|path| try_skin(&mut session, &path)) {
            for root in session.library.clone() {
                match library::visit_skins(&root, |path| try_skin(&mut session, path)) {
                    Ok(true) => break,
                    Ok(false) => (),
                    Err(error) => session.status = format!("{}: {error}", root.display()),
                }
            }
        }
        Ok(session)
    }

    pub fn image(&self) -> Option<&RgbaImage> {
        Some(self.editor.document(self.active?)?.image())
    }
    pub fn skin(&self) -> Option<&SkinFile> {
        self.documents.get(&self.active?)
    }
    pub fn has_dirty(&self) -> bool {
        self.documents.keys().any(|&id| self.dirty(id))
    }
    pub(crate) fn dirty(&self, id: DocId) -> bool {
        self.editor.document(id).is_some_and(|d| d.is_dirty())
            || self
                .documents
                .get(&id)
                .is_some_and(|file| file.model != file.disk_model)
    }
    pub fn persist_settings(&self) -> Result<()> {
        self.settings.save(&self.paths.settings)
    }
    pub fn tr(&self, label: &str) -> String {
        self.languages.translate(&self.settings.language, label)
    }
    pub fn language(&mut self, name: &str) -> Result<()> {
        ensure!(
            self.languages.names().iter().any(|n| n == name),
            "Unknown language"
        );
        self.settings.language = name.to_owned();
        self.persist_settings()
    }

    /// Returns the document and whether this call opened it.
    fn find_or_open(&mut self, path: &Path) -> Result<(DocId, bool)> {
        let path =
            dunce::canonicalize(path).with_context(|| format!("Opening {}", path.display()))?;
        if library::is_project(&path) {
            return self.open_project(path);
        }
        if path.file_name().is_some_and(|n| n == library::PROJECT_FILE)
            && let Some(folder) = path.parent()
            && library::is_project(folder)
        {
            return self.open_project(folder.to_owned());
        }
        let (database_id, model) = self.db.identify(&path)?;
        if let Some((&id, file)) = self
            .documents
            .iter_mut()
            .find(|(_, f)| f.database_id == Some(database_id))
        {
            file.path = path;
            return Ok((id, false));
        }
        let bytes = fs::read(&path)?;
        let pixels = decode_png(&bytes)?;
        let disk_dimensions = pixels.dimensions();
        let id = self.editor.insert(pixels, false);
        self.documents.insert(
            id,
            SkinFile {
                path,
                disk_dimensions,
                disk_model: model.clone(),
                model,
                read_only: false,
                pinned: false,
                database_id: Some(database_id),
                disk_digest: Sha256::digest(&bytes).into(),
                disk_assets: Default::default(),
            },
        );
        if let Some(detected) = self.db.take_detection_notice(database_id)? {
            let skin = self.documents[&id]
                .path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy();
            let label = detected.rsplit('/').next().unwrap_or(&detected);
            let message = self
                .tr("Switched {0} to the {1} model.")
                .replace("{1}", label)
                .replace("{0}", &skin);
            self.model_notice = Some((database_id, message));
        }
        Ok((id, true))
    }

    fn open(&mut self, path: &Path) -> Result<DocId> {
        let (id, _) = self.find_or_open(path)?;
        self.keep_tab(id);
        Ok(id)
    }

    pub fn activate(&mut self, id: DocId) -> Result<()> {
        let file = self.documents.get(&id).context("Document closed")?;
        self.editor.end();
        if self.combined {
            if workspace::is_cape(&file.model) {
                self.cape_slot = Some(id);
            } else if workspace::is_player(&file.model) {
                self.skin_slot = Some(id);
            } else {
                self.combined = false;
            }
        }
        self.active = Some(id);
        if !file.read_only {
            self.settings.last_skin = Some(file.path.clone());
        }
        self.status = file
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        Ok(())
    }

    pub fn load_path(&mut self, path: &Path) -> Result<()> {
        let id = self.open(path)?;
        self.activate(id)
    }

    fn locate_open_file(&mut self, id: DocId) -> Result<()> {
        let file = self.documents.get(&id).context("Document closed")?;
        let expected = file.database_id.context("Official capes are read-only")?;
        if self
            .db
            .identify_cached(&file.path)
            .is_ok_and(|row| row.0 == expected)
        {
            return Ok(());
        }
        self.refresh()?;
        let file = &self.documents[&id];
        ensure!(
            self.db
                .identify_cached(&file.path)
                .is_ok_and(|row| row.0 == expected),
            "The original file moved or was replaced. Use Save As to keep your edits"
        );
        Ok(())
    }

    pub fn set_model(&mut self, name: &str) -> Result<()> {
        self.model(name)?;
        let id = self.active.context("Select a skin first")?;
        if self.project().is_none() {
            self.save_png_model(id, name)?;
        }
        self.editor
            .record_model_change(id, &self.documents[&id].model, name)?;
        self.restore_model(id, name.to_owned());
        self.activate(id)
    }

    fn save_png_model(&mut self, id: DocId, name: &str) -> Result<()> {
        self.locate_open_file(id)?;
        let file = self.documents.get_mut(&id).context("Document closed")?;
        // An undone resize can leave a different texture on disk. In that case publish
        // the new model together with its matching PNG on the next save.
        if self
            .editor
            .document(id)
            .context("Missing texture")?
            .image()
            .dimensions()
            == file.disk_dimensions
        {
            self.db.save_model(
                file.database_id.context("Missing document identity")?,
                &file.path,
                &file.disk_digest,
                &file.disk_model,
                name,
            )?;
            file.disk_model = name.to_owned();
        }
        Ok(())
    }

    /// Change the selected gallery item without activating it or opening a
    /// new tab. A resized document must save its model with its new dimensions.
    pub(crate) fn set_gallery_model(&mut self, path: &Path, from: &str, name: &str) -> Result<()> {
        self.model(name)?;
        if from == name {
            return Ok(());
        }
        let saved_model = if let Some((id, doc, current)) = self.open_skin_document(path) {
            ensure!(current == from, "The model selection has changed");
            if doc.project().is_some() {
                if doc.image().dimensions() == self.documents[&id].disk_dimensions {
                    let file = self.documents.get_mut(&id).unwrap();
                    projects::change_model(
                        path,
                        &file.disk_model,
                        name,
                        Some(&mut file.disk_digest),
                    )?;
                    file.disk_model = name.to_owned();
                }
            } else {
                self.save_png_model(id, name)?;
            }
            self.editor.record_model_change(id, from, name)?;
            self.restore_model(id, name.to_owned());
            // Open tabs override the index. If the user discards a pending
            // resize, the card should fall back to the saved model.
            self.documents[&id].disk_model.clone()
        } else if library::is_project(path) {
            projects::change_model(path, from, name, None)?;
            name.to_owned()
        } else {
            let (id, _) = self.db.identify_cached(path)?;
            let digest = Sha256::digest(fs::read(path)?).into();
            self.db.save_model(id, path, &digest, from, name)?;
            name.to_owned()
        };
        self.indexed.insert(path.to_owned(), saved_model);
        Ok(())
    }

    fn restore_model(&mut self, id: DocId, name: String) {
        if self.skin_slot == Some(id) && !workspace::is_player(&name) {
            self.skin_slot = None;
            self.combined = false;
        }
        if self.cape_slot == Some(id) && !workspace::is_cape(&name) {
            self.cape_slot = None;
        }
        self.documents.get_mut(&id).unwrap().model = name;
        self.model_notice = None;
        self.library_version += 1;
    }

    pub fn resize(&mut self, w: u32, h: u32, mode: ResizeMode) -> Result<()> {
        let id = self.active.context("Select a skin first")?;
        self.apply_resize(id, w, h, mode, None)
    }
    pub fn undo(&mut self) -> Result<()> {
        self.replay(false)
    }
    pub fn redo(&mut self) -> Result<()> {
        self.replay(true)
    }

    fn replay(&mut self, redo: bool) -> Result<()> {
        if let Some((id, model)) = self.editor.replay(redo) {
            if let Some(model) = model {
                self.restore_model(id, model);
            }
            self.activate(id)?;
        }
        Ok(())
    }

    pub fn save_document(&mut self, id: DocId) -> Result<()> {
        self.save_id(id)
    }
    fn detach_document(&mut self, id: DocId) -> Option<SkinFile> {
        self.keep_tab(id);
        self.editor.remove(id);
        let removed = self.documents.remove(&id);
        if self.cape_slot == Some(id) {
            self.cape_slot = None;
        }
        if self.skin_slot == Some(id) {
            self.skin_slot = None;
            self.combined = false;
        }
        if self.active == Some(id) {
            self.active = None;
        }
        removed
    }

    pub fn close_document(&mut self, id: DocId) -> Result<()> {
        ensure!(self.documents.contains_key(&id), "Document already closed");
        if self
            .detach_document(id)
            .is_some_and(|file| file.model != file.disk_model)
        {
            self.library_version += 1;
        }
        if self.active.is_none() {
            let next = self.skin_slot.or_else(|| {
                self.documents
                    .iter()
                    .rev()
                    .find_map(|(&id, f)| (!f.read_only).then_some(id))
            });
            if let Some(next) = next {
                self.activate(next)?;
            } else {
                self.settings.last_skin = None;
            }
        }
        Ok(())
    }

    pub fn save(&mut self) -> Result<()> {
        let id = self.active.context("Select a skin first")?;
        self.save_id(id)
    }

    fn save_id(&mut self, id: DocId) -> Result<()> {
        self.editor.end();
        if self
            .editor
            .document(id)
            .is_some_and(|d| d.project().is_some())
        {
            return self.save_project(id);
        }
        self.locate_open_file(id)?;
        let file = self.documents.get_mut(&id).unwrap();
        let doc = self.editor.document(id).context("Document closed")?;
        let database_id = file.database_id.context("Missing document identity")?;
        if !doc.is_dirty() && file.model != file.disk_model {
            self.db.save_model(
                database_id,
                &file.path,
                &file.disk_digest,
                &file.disk_model,
                &file.model,
            )?;
            file.disk_model.clone_from(&file.model);
            self.status = format!("Saved {}", file.path.display());
            return Ok(());
        }
        let image = doc.image();
        let dimensions = image.dimensions();
        let bytes = encode_png(image)?;
        let path = file.path.clone();
        let staged = stage_png(&path, &bytes)?;
        let digest = self.db.publish_save(
            database_id,
            &path,
            staged,
            &file.disk_digest,
            &file.disk_model,
            &file.model,
        )?;
        file.disk_digest = digest;
        file.disk_dimensions = dimensions;
        file.disk_model.clone_from(&file.model);
        self.editor.mark_saved(id);
        self.status = format!("Saved {}", path.display());
        Ok(())
    }

    pub fn save_as(&mut self, path: &Path) -> Result<()> {
        self.editor.end();
        let id = self.active.context("Select a skin first")?;
        let file = &self.documents[&id];
        ensure!(!file.read_only, "Official capes are read-only");
        if dunce::canonicalize(path).ok().as_ref() == Some(&file.path) {
            return self.save();
        }
        ensure!(
            !self
                .documents
                .values()
                .any(|other| dunce::canonicalize(path).ok().as_ref() == Some(&other.path)),
            "Destination is already open"
        );
        let model = file.model.clone();
        let image = self.image().context("Missing texture")?;
        let dimensions = image.dimensions();
        let bytes = encode_png(image)?;
        let export = self.project().is_some();
        let internal = export && projects::internal_export(&file.path, path)?;
        write_png(path, &bytes)?;
        if !internal {
            self.db.remember(path, &model)?;
            self.library_version += 1;
        }
        if export {
            self.status = format!("Exported {}", path.display());
            return Ok(());
        }
        let (db_id, _) = self.db.identify(path)?;
        let file = self.documents.get_mut(&id).unwrap();
        file.path = dunce::canonicalize(path)?;
        file.disk_digest = Sha256::digest(&bytes).into();
        file.database_id = Some(db_id);
        file.disk_dimensions = dimensions;
        file.disk_model = model;
        self.editor.mark_saved(id);
        self.keep_tab(id);
        self.activate(id)
    }

    pub fn save_all(&mut self) -> Result<()> {
        self.editor.end();
        let ids: Vec<_> = self
            .documents
            .keys()
            .copied()
            .filter(|&id| self.dirty(id))
            .collect();
        for id in ids {
            self.save_id(id)?;
        }
        Ok(())
    }

    fn root_for(&self, path: &Path) -> Result<&Path> {
        self.library
            .iter()
            .filter(|root| dunce::simplified(path).starts_with(dunce::simplified(root)))
            .max_by_key(|root| root.components().count())
            .map(PathBuf::as_path)
            .context("Select a folder inside a skin library")
    }
    pub(crate) fn primary_library(&self) -> &Path {
        self.library
            .first()
            .map(PathBuf::as_path)
            .unwrap_or(&self.paths.skins)
    }
    pub(crate) fn current_folder(&self) -> Result<PathBuf> {
        if let Some(parent) = self
            .skin()
            .and_then(|f| f.path.parent())
            .filter(|parent| self.root_for(parent).is_ok())
        {
            return Ok(parent.to_owned());
        }
        self.library
            .first()
            .cloned()
            .context("Add a skin library in Settings")
    }

    pub(crate) fn open_created(&mut self, path: &Path, model: &str) -> Result<()> {
        self.db.remember(path, model)?;
        self.library_version += 1;
        self.load_path(path)
    }
    pub fn import(&mut self, source: &Path) -> Result<()> {
        self.import_into(source, &self.current_folder()?)
    }
    pub fn import_into(&mut self, source: &Path, parent: &Path) -> Result<()> {
        let model = self.db.resolve(source)?;
        let path = library::import_skin(self.root_for(parent)?, parent, source)?;
        self.open_created(&path, &model)
    }
    pub fn import_download(&mut self, name: &str, download: library::DownloadedSkin) -> Result<()> {
        let parent = self.current_folder()?;
        self.import_download_into(name, &parent, download)
    }
    pub fn import_download_into(
        &mut self,
        name: &str,
        parent: &Path,
        download: library::DownloadedSkin,
    ) -> Result<()> {
        let path = library::import_bytes(self.root_for(parent)?, parent, name, &download.png)?;
        self.open_created(&path, &download.model_path)
    }

    pub fn duplicate(&mut self, path: &Path) -> Result<()> {
        if library::is_project(path) {
            let copy = self.copy_to(path, path.parent().context("Missing parent")?)?;
            return self.load_path(&copy);
        }
        let model = self.db.resolve(path)?;
        let copy = library::duplicate_skin(self.root_for(path)?, path)?;
        self.open_created(&copy, &model)
    }
    pub fn rename(&mut self, path: &Path, name: &str) -> Result<()> {
        self.move_named(path, path.parent().context("Cannot rename the root")?, name)
    }
    pub fn move_to(&mut self, path: &Path, to: &Path) -> Result<()> {
        let name = if path.is_dir() {
            path.file_name()
        } else {
            path.file_stem()
        };
        self.move_named(
            path,
            to,
            name.and_then(|s| s.to_str()).context("Missing name")?,
        )
    }
    pub fn create_folder(&mut self, parent: &Path, name: &str) -> Result<()> {
        library::create_folder(self.root_for(parent)?, parent, name)?;
        self.library_version += 1;
        Ok(())
    }
    pub fn delete(&mut self, path: &Path) -> Result<()> {
        // The explorer confirms the operation before calling this method.
        library::trash_entry(self.root_for(path)?, path)?;
        let ids: Vec<_> = self
            .documents
            .iter()
            .filter(|(_, f)| !f.read_only && f.path.starts_with(path))
            .map(|(&id, _)| id)
            .collect();
        for id in ids {
            self.detach_document(id);
        }
        if self.active.is_none() {
            if let Some(id) = self
                .documents
                .iter()
                .find_map(|(&id, file)| (!file.read_only).then_some(id))
            {
                self.activate(id)?;
            } else {
                self.combined = false;
                self.settings.last_skin = None;
            }
        }
        self.library_version += 1;
        Ok(())
    }
    pub fn add_root(&mut self, path: &Path) -> Result<()> {
        let path = dunce::canonicalize(path)?;
        ensure!(path.is_dir(), "Select a folder");
        if !self.library.contains(&path) {
            self.library.push(path);
        }
        self.store_roots()
    }
    pub fn remove_root(&mut self, path: &Path) -> Result<()> {
        ensure!(self.library.len() > 1, "Keep at least one skin library");
        self.library.retain(|root| root != path);
        self.store_roots()
    }
    fn store_roots(&mut self) -> Result<()> {
        self.settings.skin_directories = self.library.clone();
        self.library_version += 1;
        self.persist_settings()
    }

    fn rebuild_index(&mut self) -> Result<()> {
        let mut paths = BTreeSet::new();
        for root in &self.library {
            if root.is_dir() {
                paths.extend(
                    library::scan(root)?
                        .into_iter()
                        .filter(|e| !e.is_dir)
                        .map(|e| e.path),
                );
            }
        }
        paths.extend(
            self.documents
                .values()
                .filter(|f| !f.read_only && f.path.is_file())
                .map(|f| f.path.clone()),
        );
        self.indexed.clear();
        for path in paths {
            if library::is_project(&path) {
                if let Ok(model) = self.resolve_skin_model(&path) {
                    self.indexed.insert(path, model);
                }
                continue;
            }
            match self.db.identify_cached(&path) {
                Ok((identity, mut model)) => {
                    // Retain unsaved pixels and undo history across filesystem renames.
                    if let Some(doc) = self
                        .documents
                        .values_mut()
                        .find(|doc| doc.database_id == Some(identity))
                    {
                        doc.path = path.clone();
                        model.clone_from(&doc.model);
                    }
                    self.indexed.insert(path, model);
                }
                Err(error) => self.status = format!("{}: {error:#}", path.display()),
            }
        }
        self.indexed_version = Some(self.library_version);
        Ok(())
    }
    pub fn refresh(&mut self) -> Result<()> {
        self.library_version += 1;
        self.rebuild_index()
    }
    /// Non-blocking model lookup from open documents, memory index, or SQLite cache.
    pub fn cached_model(&self, path: &Path) -> Option<String> {
        if let Some(doc) = self
            .documents
            .values()
            .find(|f| !f.read_only && f.path == path)
        {
            return Some(doc.model.clone());
        }
        if let Some(model) = self.indexed.get(path) {
            return Some(model.clone());
        }
        self.db.cached(path).ok().flatten().map(|(_, model)| model)
    }
    /// Resolve a skin's model (identifying and caching it if needed).
    pub fn resolve_skin_model(&mut self, path: &Path) -> Result<String> {
        if let Some(doc) = self
            .documents
            .values()
            .find(|f| !f.read_only && f.path == path)
        {
            return Ok(doc.model.clone());
        }
        if library::is_project(path) {
            return projects::model(path);
        }
        let (_, model) = self.db.identify_cached(path)?;
        self.indexed.insert(path.to_owned(), model.clone());
        Ok(model)
    }
    /// Live texture and model for a path that is currently open in an editor tab.
    pub fn open_skin_document(
        &self,
        path: &Path,
    ) -> Option<(DocId, &mcskin_editor::Document, &str)> {
        let (&id, file) = self
            .documents
            .iter()
            .find(|(_, f)| !f.read_only && f.path == path)?;
        Some((id, self.editor.document(id)?, &file.model))
    }
    pub fn compatible_paths(&mut self, cape: bool) -> Vec<PathBuf> {
        if self.indexed_version != Some(self.library_version)
            && let Err(error) = self.rebuild_index()
        {
            self.status = format!("{error:#}");
        }
        self.indexed
            .iter()
            .filter(|(_, m)| {
                if cape {
                    workspace::is_cape(m)
                } else {
                    workspace::is_player(m)
                }
            })
            .map(|(p, _)| p.clone())
            .collect()
    }
}

fn write_png(path: &Path, bytes: &[u8]) -> Result<()> {
    stage_png(path, bytes)?
        .persist(path)
        .with_context(|| format!("Saving {}", path.display()))?;
    Ok(())
}

fn stage_png(path: &Path, bytes: &[u8]) -> Result<tempfile::NamedTempFile> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    if let Ok(meta) = fs::metadata(path) {
        ensure!(!meta.permissions().readonly(), "File is read-only");
        temporary.as_file().set_permissions(meta.permissions())?;
    }
    temporary.write_all(bytes)?;
    temporary.as_file().sync_all()?;
    Ok(temporary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcskin_editor::PaintOptions;

    fn editor_in(dir: &Path) -> Result<Session> {
        Session::at(AppPaths {
            settings: dir.join("config/settings.json"),
            database: dir.join("data/library.sqlite3"),
            skins: dir.join("library"),
        })
    }
    fn paint(session: &mut Session, color: [u8; 4]) {
        let id = session.active.unwrap();
        session.editor.begin(id);
        session.editor.paint(
            0,
            0,
            &PaintOptions {
                color,
                ..Default::default()
            },
        );
        session.editor.end();
    }

    #[test]
    fn external_rename_retains_pending_edit_model_and_history() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = editor_in(dir.path())?;
        app.set_model("Players/Alex")?;
        paint(&mut app, [77, 121, 159, 255]);
        let old = app.skin().unwrap().path.clone();
        let new = old.with_file_name("moved skin.png");
        fs::rename(&old, &new)?;
        app.save()?;
        ensure!(!old.exists());
        assert_eq!(
            decode_png(&fs::read(&new)?)?.get_pixel(0, 0).0,
            [77, 121, 159, 255]
        );
        app.undo()?;
        assert!(app.has_dirty());
        app.persist_settings()?;
        drop(app);
        let reopened = editor_in(dir.path())?;
        assert_eq!(reopened.skin().unwrap().model, "Players/Alex");
        assert_eq!(reopened.skin().unwrap().path, new);
        Ok(())
    }

    #[test]
    fn selecting_model_leaves_png_alone_and_external_edit_can_be_saved_as() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = editor_in(dir.path())?;
        let path = app.skin().unwrap().path.clone();
        let original = fs::read(&path)?;
        app.set_model("Players/Alex")?;
        assert_eq!(fs::read(&path)?, original);
        paint(&mut app, [123, 42, 80, 255]);
        let external = encode_png(&RgbaImage::new(64, 64))?;
        fs::write(&path, &external)?;
        assert!(app.save().is_err());
        assert_eq!(fs::read(&path)?, external);
        let copy = dir.path().join("kept.png");
        app.save_as(&copy)?;
        assert_eq!(app.db.resolve(&copy)?, "Players/Alex");
        assert_eq!(
            decode_png(&fs::read(&copy)?)?.get_pixel(0, 0).0,
            [123, 42, 80, 255]
        );
        Ok(())
    }

    #[test]
    fn saving_model_undo_preserves_png_bytes_and_rejects_external_replacement() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = editor_in(dir.path())?;
        let path = app.skin().unwrap().path.clone();
        let first = app.skin().unwrap().model.clone();
        let second = if first == "Players/Alex" {
            "Players/Steve"
        } else {
            "Players/Alex"
        };
        let bytes = fs::read(&path)?;
        app.set_model(second)?;
        app.undo()?;
        let permissions = fs::metadata(&path)?.permissions();
        let mut read_only = permissions.clone();
        read_only.set_readonly(true);
        fs::set_permissions(&path, read_only)?;
        app.save_all()?;
        assert_eq!(fs::read(&path)?, bytes);
        assert_eq!(app.db.resolve(&path)?, first);
        assert!(!app.has_dirty());
        fs::set_permissions(&path, permissions)?;

        app.redo()?;
        let mut another_editor = MetadataDb::open(&app.paths.database)?;
        another_editor.remember(&path, "Players/Cape")?;
        assert!(app.save().is_err());
        assert!(app.resize(128, 128, ResizeMode::Scale).is_err());
        assert!(app.has_dirty());
        assert_eq!(another_editor.resolve(&path)?, "Players/Cape");
        assert_eq!(fs::read(&path)?, bytes);
        another_editor.remember(&path, &first)?;
        let other = encode_png(&RgbaImage::new(32, 32))?;
        fs::write(&path, &other)?;
        assert!(app.save().is_err());
        assert!(app.has_dirty());
        assert_eq!(app.db.resolve(&path)?, first);
        assert_eq!(fs::read(&path)?, other);
        Ok(())
    }

    #[test]
    fn chronological_skin_and_cape_history_follows_swaps() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = editor_in(dir.path())?;
        let player = app.active.unwrap();
        let cape_source = dir.path().join("cape.png");
        fs::write(&cape_source, library::OFFICIAL_CAPES[0].png)?;
        app.load_path(&cape_source)?;
        app.set_model("Players/Cape")?;
        let cape = app.active.unwrap();
        app.activate(player)?;
        app.set_combined(true)?;
        app.select_slot(&cape_source, true)?;
        paint(&mut app, [100, 200, 90, 255]);
        app.edit_slot(true)?;
        paint(&mut app, [120, 100, 40, 255]);
        app.use_official_cape(0)?;
        let reference = app.cape_slot.unwrap();
        assert!(app.edit_slot(true).is_err());
        assert!(app.documents[&reference].read_only);
        app.undo()?;
        assert_eq!((app.active, app.cape_slot), (Some(cape), Some(cape)));
        app.undo()?;
        assert_eq!(app.active, Some(player));
        app.redo()?;
        app.redo()?;
        app.save_all()?;
        assert_eq!(
            decode_png(&fs::read(&cape_source)?)?.get_pixel(0, 0).0,
            [120, 100, 40, 255]
        );
        assert!(!app.has_dirty());
        Ok(())
    }
}
