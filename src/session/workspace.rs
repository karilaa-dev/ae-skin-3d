use super::*;

pub(super) fn is_player(model: &str) -> bool {
    matches!(
        model,
        "Players/Steve" | "Players/Alex" | "Players/Steve (Minimal)" | "Players/Alex (Minimal)"
    )
}

pub(super) fn is_cape(model: &str) -> bool {
    matches!(model, "Players/Cape" | "Items/Elytra")
}

impl Session {
    pub fn set_combined(&mut self, on: bool) -> Result<()> {
        if !on {
            self.combined = false;
            return Ok(());
        }
        if let Some(id) = self.active {
            let file = &self.documents[&id];
            if is_player(&file.model) {
                self.skin_slot = Some(id);
            } else if is_cape(&file.model) {
                self.cape_slot = Some(id);
            }
        }
        if self.skin_slot.is_none() {
            let first = self
                .compatible_paths(false)
                .into_iter()
                .next()
                .context("Choose a Steve or Alex skin for the player slot")?;
            self.skin_slot = Some(self.open(&first)?);
        }
        self.combined = true;
        self.edit_slot(false)
    }

    pub fn edit_slot(&mut self, cape: bool) -> Result<()> {
        let id = if cape { self.cape_slot } else { self.skin_slot }
            .context("Select a texture for this slot")?;
        ensure!(
            !self.documents[&id].read_only,
            "Official capes are read-only"
        );
        self.activate(id)
    }

    pub fn select_slot(&mut self, path: &Path, cape: bool) -> Result<()> {
        let id = self.open(path)?;
        let model = &self.documents[&id].model;
        ensure!(
            if cape {
                is_cape(model)
            } else {
                is_player(model)
            },
            "Incompatible model for this slot"
        );
        if !self.combined {
            self.set_combined(true)?;
        }
        let slot = if cape {
            &mut self.cape_slot
        } else {
            &mut self.skin_slot
        };
        let editing = *slot == self.active;
        *slot = Some(id);
        if editing {
            self.activate(id)?;
        }
        Ok(())
    }

    pub fn clear_cape(&mut self) -> Result<()> {
        if self.active == self.cape_slot && self.skin_slot.is_some() {
            self.edit_slot(false)?;
        }
        self.cape_slot = None;
        Ok(())
    }

    pub fn use_official_cape(&mut self, index: usize) -> Result<()> {
        let cape = library::OFFICIAL_CAPES
            .get(index)
            .context("Unknown official cape")?;
        self.set_combined(true)?;
        let path = PathBuf::from("[Official capes]").join(format!("{}.png", cape.name));
        let id = if let Some((&id, _)) = self
            .documents
            .iter()
            .find(|(_, f)| f.read_only && f.path == path)
        {
            id
        } else {
            let pixels = decode_png(cape.png)?;
            let disk_dimensions = pixels.dimensions();
            let id = self.editor.insert(pixels, true);
            self.documents.insert(
                id,
                SkinFile {
                    path,
                    model: "Players/Cape".into(),
                    disk_model: "Players/Cape".into(),
                    disk_dimensions,
                    read_only: true,
                    pinned: false,
                    database_id: None,
                    disk_digest: [0; 32],
                    disk_assets: Default::default(),
                },
            );
            id
        };
        self.cape_slot = Some(id);
        self.edit_slot(false)?;
        self.status = cape.name.to_owned();
        Ok(())
    }
}
