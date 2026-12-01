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
        self.library_version += 1;
        self.db.remember(&path, id)?;
        self.load_path(&path)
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
            &choice,
        )?;
        let file = self.documents.get_mut(&id).unwrap();
        file.disk_digest = digest;
        file.model = choice.clone();
        self.editor.commit_resize(id, image)?;
        self.editor.mark_saved(id);
        if self.skin_slot == Some(id) && !workspace::is_player(&choice) {
            self.skin_slot = None;
        }
        if self.cape_slot == Some(id) && !workspace::is_cape(&choice) {
            self.cape_slot = None;
        }
        self.library_version += 1;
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
        assert!(app.editor.can_undo());
        app.apply_resize(id, 64, 32, ResizeMode::Canvas, Some("Players/Cape"))?;
        let saved = decode_png(&fs::read(&path)?)?;
        assert_eq!(saved.dimensions(), (64, 32));
        assert_eq!(saved.get_pixel(4, 4).0, [15, 41, 201, 255]);
        assert_eq!(saved.get_pixel(23, 11), original.get_pixel(23, 11));
        assert_eq!(app.db.resolve(&path)?, "Players/Cape");
        assert!(!app.editor.can_undo());
        assert!(!app.editor.document(id).unwrap().is_dirty());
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
