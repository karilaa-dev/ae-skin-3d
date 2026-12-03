//! Document state and editing operations shared by desktop and browser sessions.
use super::*;

#[derive(Clone)]
pub struct SkinFile {
    pub path: PathBuf,
    pub model: String,
    pub read_only: bool,
    #[cfg(not(target_family = "wasm"))]
    pub(super) database_id: Option<i64>,
    // Detect another editor's save before replacing its work.
    pub(super) disk_digest: [u8; 32],
    pub(super) disk_dimensions: (u32, u32),
    pub(super) disk_model: String,
}

impl Session {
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
        #[cfg(target_family = "wasm")]
        if let Some(error) = &self.storage_error {
            self.status.clone_from(error);
        } else if let Err(error) = self.persist_settings() {
            self.status = format!("Could not remember the selected skin: {error:#}");
        }
        Ok(())
    }

    pub fn load_path(&mut self, path: &Path) -> Result<()> {
        let id = self.open(path)?;
        self.activate(id)
    }

    pub(super) fn restore_model(&mut self, id: DocId, name: String) {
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
    pub fn close_document(&mut self, id: DocId) -> Result<()> {
        ensure!(self.documents.contains_key(&id), "Document already closed");
        self.editor.remove(id);
        if self
            .documents
            .remove(&id)
            .is_some_and(|file| file.model != file.disk_model)
        {
            self.library_version += 1;
        }
        if self.cape_slot == Some(id) {
            self.cape_slot = None;
        }
        if self.skin_slot == Some(id) {
            self.skin_slot = None;
            self.combined = false;
        }
        if self.active == Some(id) {
            self.active = None;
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

    pub fn new_skin(&mut self) -> Result<()> {
        self.new_in(&self.current_folder()?)
    }

    pub fn new_in(&mut self, parent: &Path) -> Result<()> {
        let model = self
            .skin()
            .map(|s| s.model.clone())
            .unwrap_or_else(|| "Players/Steve".into());
        let name = format!("New Skin {}", model.rsplit('/').next().unwrap_or(&model));
        self.create_model_skin(parent, &model, &name, self.settings.use_texture_bases)
    }

    /// The original mismatch dialog compares aspect ratios. HD textures that
    /// already fit the model retain every texel when switching models.
    pub fn mismatch(&self, id: &str) -> Result<Option<[u32; 2]>> {
        ensure!(
            !self.skin().context("Select a skin first")?.read_only,
            "Official capes are read-only"
        );
        let [w, h] = self.model(id)?.texture_size;
        let size = self.image().context("Missing skin texture")?.dimensions();
        let aspect = size.0 as f64 / size.1 as f64;
        Ok(((aspect - w as f64 / h as f64).abs() > 0.01).then_some([w, h]))
    }
}
