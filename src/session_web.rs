//! Browser backing for the shared editor. Paths identify entries in the site's
//! library and are never passed to the operating system.
#[path = "session/common.rs"]
mod common;
#[path = "session_web/files.rs"]
mod files;
#[path = "session_web/store.rs"]
mod store;
#[path = "session/workspace.rs"]
mod workspace;
pub use common::SkinFile;

use crate::language::Languages;
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use mcskin_editor::{DocId, Editor, ResizeMode, RgbaImage, decode_png, encode_png};
use mcskin_library as library;
use mcskin_renderer::Model;
use mcskin_storage::Settings;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Cursor,
    path::{Path, PathBuf},
};
use store::{Library, StoredSkin};

const ROOT: &str = "Skins";
const STEVE: &str = "Players/Steve";

pub struct Session {
    pub settings: Settings,
    pub editor: Editor,
    pub documents: BTreeMap<DocId, SkinFile>,
    pub active: Option<DocId>,
    pub library: Vec<PathBuf>,
    pub library_version: u64,
    pub status: String,
    pub model_notice: Option<(i64, String)>,
    pub combined: bool,
    pub skin_slot: Option<DocId>,
    pub cape_slot: Option<DocId>,
    pub languages: Languages,
    saved: Library,
    snapshot: Option<String>,
    storage_error: Option<String>,
}

impl Session {
    pub async fn load_browser() -> Result<Self> {
        let store::Loaded {
            library: saved,
            snapshot,
            storage_error,
        } = store::load().await;
        let mut settings = if storage_error.is_some() {
            Settings::default()
        } else {
            store::read_settings()?
        };
        let root = PathBuf::from(ROOT);
        settings.skin_directories = vec![root.clone()];
        let preferred = settings
            .last_skin
            .iter()
            .chain(&saved.selected)
            .find(|path| saved.files.contains_key(*path));
        let paths: Vec<_> = preferred
            .into_iter()
            .chain(saved.files.keys().filter(|path| Some(*path) != preferred))
            .cloned()
            .collect();
        let mut session = Self {
            saved,
            snapshot,
            storage_error,
            settings,
            editor: Editor::default(),
            documents: BTreeMap::new(),
            library: vec![root],
            library_version: 0,
            status: String::new(),
            model_notice: None,
            combined: false,
            active: None,
            skin_slot: None,
            cape_slot: None,
            languages: Languages::bundled()?,
        };
        for path in paths {
            match session.load_path(&path) {
                Ok(()) => break,
                Err(error) => {
                    session.status = format!("Could not open {}: {error:#}", path.display())
                }
            }
        }
        if let Some(error) = &session.storage_error {
            session.status.clone_from(error);
        }
        Ok(session)
    }

    pub fn persist_settings(&self) -> Result<()> {
        if self.storage_error.is_some() {
            return Ok(());
        }
        store::write_settings(&self.settings)
    }

    fn commit(&mut self, edit: impl FnOnce(&mut Library) -> Result<()>) -> Result<()> {
        let mut next = self.saved.clone();
        edit(&mut next)?;
        if self.storage_error.is_none() {
            self.snapshot = Some(store::persist(self.snapshot.as_deref(), &next)?);
        }
        self.saved = next;
        self.library_version += 1;
        Ok(())
    }

    pub fn refresh(&mut self) -> Result<()> {
        let snapshot = store::read()?.context("Browser storage has been cleared")?;
        if self.snapshot.as_deref() == Some(&snapshot) {
            return Ok(());
        }
        let next: Library = serde_json::from_str(&snapshot)?;
        let mut replacements = Vec::new();
        for (&id, file) in &self.documents {
            if file.read_only || self.dirty(id) {
                continue;
            }
            let record = next.files.get(&file.path);
            if record != self.saved.files.get(&file.path) {
                let new = record
                    .map(|r| Self::decode_file(&file.path, r))
                    .transpose()?;
                replacements.push((id, new));
            }
        }
        self.saved = next;
        self.snapshot = Some(snapshot);
        for (id, new) in replacements {
            if let Some((image, file)) = new {
                let model = file.model.clone();
                self.editor.reload_saved(id, image)?;
                self.documents.insert(id, file);
                self.restore_model(id, model);
            } else {
                self.close_document(id)?;
            }
        }
        self.library_version += 1;
        Ok(())
    }

    fn decode_file(path: &Path, record: &StoredSkin) -> Result<(RgbaImage, SkinFile)> {
        let bytes = record.bytes()?;
        let image = decode_png(&bytes)?;
        let file = SkinFile {
            path: path.into(),
            model: record.model.clone(),
            read_only: false,
            disk_digest: Sha256::digest(&bytes).into(),
            disk_dimensions: image.dimensions(),
            disk_model: record.model.clone(),
        };
        Ok((image, file))
    }

    fn open(&mut self, path: &Path) -> Result<DocId> {
        if let Some((&id, _)) = self.documents.iter().find(|(_, file)| file.path == path) {
            return Ok(id);
        }
        let record = self
            .saved
            .files
            .get(path)
            .context("Skin is no longer in the library")?;
        let (image, file) = Self::decode_file(path, record)?;
        let id = self.editor.insert(image, false);
        self.documents.insert(id, file);
        Ok(id)
    }

    fn update_skin(&mut self, id: DocId, png: Option<&[u8]>, model: &str) -> Result<()> {
        let file = self.documents.get(&id).context("Document closed")?;
        ensure!(!file.read_only, "Official capes are read-only");
        let path = file.path.clone();
        let record = self
            .saved
            .files
            .get(&path)
            .context("Skin was removed. Download your edits to keep a copy")?;
        let digest: [u8; 32] = Sha256::digest(record.bytes()?).into();
        ensure!(
            digest == file.disk_digest && record.model == file.disk_model,
            "Skin changed in another tab. Download your edits to keep a copy"
        );
        self.commit(|library| {
            let record = library.files.get_mut(&path).context("Skin was removed")?;
            if let Some(bytes) = png {
                record.png = STANDARD.encode(bytes);
            }
            record.model = model.into();
            Ok(())
        })?;
        let file = self.documents.get_mut(&id).unwrap();
        if let Some(bytes) = png {
            file.disk_digest = Sha256::digest(bytes).into();
        }
        file.disk_model = model.into();
        Ok(())
    }

    fn save_id(&mut self, id: DocId) -> Result<()> {
        ensure!(
            self.storage_error.is_none(),
            "Browser storage is unavailable. Download your skin to keep the edits."
        );
        self.editor.end();
        let image = self.editor.document(id).context("Document closed")?.image();
        let size = image.dimensions();
        let bytes = encode_png(image)?;
        let model = self.documents[&id].model.clone();
        self.update_skin(id, Some(&bytes), &model)?;
        self.documents.get_mut(&id).unwrap().disk_dimensions = size;
        self.editor.mark_saved(id);
        self.status = format!("Saved {}", self.documents[&id].path.display());
        Ok(())
    }

    pub fn set_model(&mut self, name: &str) -> Result<()> {
        self.model(name)?;
        let id = self.active.context("Select a skin first")?;
        let file = &self.documents[&id];
        ensure!(!file.read_only, "Official capes are read-only");
        let old = file.model.clone();
        if self.storage_error.is_none()
            && self.image().context("Missing texture")?.dimensions() == file.disk_dimensions
        {
            self.update_skin(id, None, name)?;
        }
        self.editor.record_model_change(id, &old, name)?;
        self.restore_model(id, name.to_owned());
        self.activate(id)
    }

    pub fn apply_resize(
        &mut self,
        id: DocId,
        w: u32,
        h: u32,
        mode: ResizeMode,
        model: Option<&str>,
    ) -> Result<()> {
        ensure!(self.active == Some(id), "The selected skin has changed");
        self.editor.end();
        let Some(image) = self.editor.prepare_resize(id, w, h, mode)? else {
            return model.map_or(Ok(()), |name| self.set_model(name));
        };
        let old = self.documents[&id].model.clone();
        let name = model.unwrap_or(&old);
        if self.storage_error.is_none() {
            self.update_skin(id, Some(&encode_png(&image)?), name)?;
        }
        self.editor
            .commit_resize_with_model(id, image, Some((&old, name)))?;
        if self.storage_error.is_none() {
            self.editor.mark_saved(id);
            self.documents.get_mut(&id).unwrap().disk_dimensions = (w, h);
        }
        self.restore_model(id, name.to_owned());
        self.activate(id)
    }

    pub fn model(&self, id: &str) -> Result<Model> {
        if let Some((filename, encoded)) = self.saved.models.get(id) {
            return Model::from_reader(
                Cursor::new(STANDARD.decode(encoded)?),
                Path::new(filename),
                id,
            );
        }
        Model::builtin(id).with_context(|| format!("Model {id} is unavailable"))
    }

    pub fn model_ids(&self) -> Vec<String> {
        let mut ids: BTreeSet<String> = Model::ids().into_iter().map(str::to_owned).collect();
        ids.extend(self.saved.models.keys().cloned());
        ids.into_iter().collect()
    }

    pub fn import_model_bytes(&mut self, name: &str, bytes: &[u8]) -> Result<String> {
        let path = Path::new(name);
        ensure!(
            path.extension().is_some_and(
                |ext| ext.eq_ignore_ascii_case("xml") || ext.eq_ignore_ascii_case("tcn")
            ),
            "Choose a Techne XML or TCN"
        );
        let name = path
            .file_name()
            .context("Missing filename")?
            .to_string_lossy()
            .into_owned();
        let id = format!(
            "Custom/{}",
            path.file_stem()
                .context("Missing model name")?
                .to_string_lossy()
        );
        Model::from_reader(Cursor::new(bytes), path, &id)?;
        self.commit(|library| {
            ensure!(
                !library.models.contains_key(&id),
                "A model with this name already exists"
            );
            library
                .models
                .insert(id.clone(), (name, STANDARD.encode(bytes)));
            Ok(())
        })?;
        Ok(id)
    }

    pub fn compatible_paths(&mut self, cape: bool) -> Vec<PathBuf> {
        self.saved
            .files
            .iter()
            .filter(|(path, record)| {
                let model = self
                    .documents
                    .values()
                    .find(|f| f.path.as_path() == path.as_path())
                    .map(|f| &f.model)
                    .unwrap_or(&record.model);
                if cape {
                    workspace::is_cape(model)
                } else {
                    workspace::is_player(model)
                }
            })
            .map(|(path, _)| path.clone())
            .collect()
    }
}
