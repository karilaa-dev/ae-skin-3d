use super::*;

impl Session {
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

    pub fn create_model_skin(
        &mut self,
        parent: &Path,
        id: &str,
        name: &str,
        use_base: bool,
    ) -> Result<()> {
        let model = self.model(id)?;
        let image = model.base_image(use_base)?;
        let path =
            library::import_bytes(self.root_for(parent)?, parent, name, &encode_png(&image)?)?;
        self.open_created(&path, id)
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
        if self.project().is_some() {
            if self
                .image()
                .is_some_and(|image| image.dimensions() == (w, h))
            {
                return model.map_or(Ok(()), |name| self.set_model(name));
            }
            let change = model.map(|name| (self.documents[&id].model.clone(), name.into()));
            self.editor.resize_project(id, w, h, mode, change)?;
            if let Some(name) = model {
                self.restore_model(id, name.to_owned());
            }
            return self.activate(id);
        }
        let Some(image) = self.editor.prepare_resize(id, w, h, mode)? else {
            if let Some(model) = model {
                self.set_model(model)?;
            }
            return Ok(());
        };
        self.locate_open_file(id)?;
        let file = &self.documents[&id];
        let path = file.path.clone();
        let choice = model.unwrap_or(&file.model).to_owned();
        let bytes = encode_png(&image)?;
        let staged = stage_png(&path, &bytes)?;
        let digest = self.db.publish_save(
            file.database_id.context("Missing document identity")?,
            &path,
            staged,
            &file.disk_digest,
            &file.disk_model,
            &choice,
        )?;
        let file = self.documents.get_mut(&id).unwrap();
        self.editor
            .commit_resize_with_model(id, image, Some((&file.model, &choice)))?;
        self.editor.mark_saved(id);
        file.disk_digest = digest;
        file.disk_dimensions = (w, h);
        file.disk_model.clone_from(&choice);
        self.restore_model(id, choice);
        self.activate(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcskin_editor::PaintOptions;

    fn session(dir: &Path) -> Result<Session> {
        Session::at(AppPaths {
            settings: dir.join("config/settings.json"),
            database: dir.join("data/metadata.sqlite"),
            skins: dir.join("skins"),
        })
    }

    #[test]
    fn new_model_templates_and_hd_assignment_preserve_pixels() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = session(dir.path())?;
        let folder = app.current_folder()?;
        app.create_model_skin(&folder, "Players/Alex", "Alex guide", false)?;
        let template = app.image().unwrap().clone();
        assert_eq!(app.skin().unwrap().model, "Players/Alex");
        assert_eq!(&template, &app.model("Players/Alex")?.base_image(false)?);
        let file = app.skin().unwrap().path.clone();
        assert_eq!(app.db.resolve(&file)?, "Players/Alex");
        app.new_in(&folder)?;
        assert_eq!(app.skin().unwrap().model, "Players/Alex");
        assert_ne!(app.image().unwrap(), &template);
        app.resize(128, 128, ResizeMode::Scale)?;
        assert_eq!(app.mismatch("Players/Steve")?, None);
        assert_eq!(app.mismatch("Players/Cape")?, Some([64, 32]));
        let hd = fs::read(&app.skin().unwrap().path)?;
        app.set_model("Players/Steve")?;
        assert_eq!(fs::read(&app.skin().unwrap().path)?, hd);
        Ok(())
    }

    #[test]
    fn applying_mismatch_crop_commits_exact_pixels_and_identity() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = session(dir.path())?;
        let id = app.active.unwrap();
        let path = app.skin().unwrap().path.clone();
        let original = app.image().unwrap().clone();
        app.editor.begin(id);
        app.editor.paint(
            4,
            4,
            &PaintOptions {
                color: [15, 41, 201, 255],
                ..Default::default()
            },
        );
        app.editor.end();
        let painted = app.image().unwrap().clone();
        let original_model = app.skin().unwrap().model.clone();
        assert!(app.editor.can_undo());
        app.apply_resize(id, 64, 32, ResizeMode::Canvas, Some("Players/Cape"))?;
        let saved = decode_png(&fs::read(&path)?)?;
        assert_eq!(saved.dimensions(), (64, 32));
        assert_eq!(saved.get_pixel(4, 4).0, [15, 41, 201, 255]);
        assert_eq!(saved.get_pixel(23, 11), original.get_pixel(23, 11));
        assert_eq!(app.db.resolve(&path)?, "Players/Cape");
        assert!(!app.has_dirty());
        app.undo()?;
        assert_eq!(app.image(), Some(&painted));
        assert_eq!(app.skin().unwrap().model, original_model);
        assert!(app.has_dirty());
        assert_eq!(app.db.resolve(&path)?, "Players/Cape");
        assert_eq!(decode_png(&fs::read(&path)?)?, saved);
        app.undo()?;
        assert_eq!(app.image(), Some(&original));
        app.redo()?;
        app.redo()?;
        assert_eq!(app.image(), Some(&saved));
        assert_eq!(app.skin().unwrap().model, "Players/Cape");
        assert!(!app.has_dirty());

        app.undo()?;
        app.save_all()?;
        assert_eq!(decode_png(&fs::read(&path)?)?, painted);
        assert_eq!(app.db.resolve(&path)?, original_model);
        app.redo()?;
        assert!(app.has_dirty());
        assert_eq!(app.image(), Some(&saved));
        assert_eq!(app.skin().unwrap().model, "Players/Cape");
        app.save()?;
        assert!(!app.has_dirty());
        assert_eq!(app.db.resolve(&path)?, "Players/Cape");
        Ok(())
    }

    #[test]
    fn indexed_external_rename_survives_paint_and_resize_undo_saves() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = session(dir.path())?;
        let id = app.active.unwrap();
        let original = app.image().unwrap().clone();
        let mut indexer = MetadataDb::open(&app.paths.database)?;
        let path = app.skin().unwrap().path.clone();
        let database_id = indexer.identify_cached(&path)?.0;
        app.editor.begin(id);
        app.editor.paint(
            0,
            0,
            &PaintOptions {
                color: [101, 202, 33, 255],
                ..Default::default()
            },
        );
        app.editor.end();
        let moved = path.with_file_name("Renamed.png");
        fs::rename(path, &moved)?;
        let (identity, model) = indexer.identify_cached(&moved)?;
        assert_eq!(identity, database_id);
        let mut changes = crate::watch::Changes::default();
        changes.records.push((moved.clone(), identity, model));
        app.apply_index(changes);
        app.save()?;
        // Alternate which connection first sees an atomic replacement.
        assert_eq!(indexer.identify_cached(&moved)?.0, database_id);
        app.undo()?;
        app.save()?;
        for size in [128, 32] {
            app.resize(size, size, ResizeMode::Scale)?;
            if size == 128 {
                assert_eq!(indexer.identify_cached(&moved)?.0, database_id);
            }
            app.undo()?;
            app.save()?;
            assert_eq!(indexer.identify_cached(&moved)?.0, database_id);
            assert_eq!(decode_png(&fs::read(&moved)?)?, original);
        }
        Ok(())
    }

    #[test]
    fn model_history_is_chronological_with_resize_and_uses_the_matching_png() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = session(dir.path())?;
        let id = app.active.unwrap();
        let path = app.skin().unwrap().path.clone();
        let first = app.skin().unwrap().model.clone();
        let other_player = if first == "Players/Alex" {
            "Players/Steve"
        } else {
            "Players/Alex"
        };
        app.set_model(other_player)?;
        assert_eq!(app.db.resolve(&path)?, other_player);
        assert!(!app.has_dirty());
        app.apply_resize(id, 64, 32, ResizeMode::Canvas, Some("Players/Cape"))?;
        app.undo()?;
        assert_eq!(app.skin().unwrap().model, other_player);
        app.undo()?;
        assert_eq!(app.skin().unwrap().model, first);
        assert_eq!(app.db.resolve(&path)?, "Players/Cape");
        app.set_model(other_player)?;
        assert!(!app.editor.can_redo());
        assert_eq!(app.db.resolve(&path)?, "Players/Cape");
        app.save_all()?;
        assert_eq!(app.db.resolve(&path)?, other_player);
        assert_eq!(decode_png(&fs::read(&path)?)?.dimensions(), (64, 64));

        app.undo()?;
        assert_eq!(app.skin().unwrap().model, first);
        assert!(app.dirty(id)); // Only the model assignment differs from disk.
        assert!(!app.editor.document(id).unwrap().is_dirty());
        app.redo()?;
        assert!(!app.dirty(id));
        Ok(())
    }

    #[test]
    fn external_edit_aborts_resize_before_history_or_model_changes() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = session(dir.path())?;
        let id = app.active.unwrap();
        let path = app.skin().unwrap().path.clone();
        let original_model = app.skin().unwrap().model.clone();
        app.editor.begin(id);
        app.editor.paint(
            4,
            4,
            &PaintOptions {
                color: [11, 234, 51, 255],
                ..Default::default()
            },
        );
        app.editor.end();
        let outside = encode_png(&RgbaImage::new(64, 64))?;
        fs::write(&path, &outside)?;
        assert!(
            app.apply_resize(id, 64, 32, ResizeMode::Canvas, Some("Players/Cape"))
                .is_err()
        );
        assert_eq!(fs::read(&path)?, outside);
        assert_eq!(app.skin().unwrap().model, original_model);
        assert!(app.editor.can_undo());
        assert_eq!(app.image().unwrap().dimensions(), (64, 64));
        Ok(())
    }
}
