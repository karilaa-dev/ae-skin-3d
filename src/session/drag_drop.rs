use super::*;

struct FileModel {
    relative: PathBuf,
    id: i64,
    model: String,
}

impl Session {
    /// Capture the identities while the originals still exist. A move between
    /// volumes can change every native filesystem ID, even for identical PNGs.
    fn transfer_models(&mut self, source: &Path) -> Result<Vec<FileModel>> {
        let files = if source.is_dir() {
            library::scan(source)?
                .into_iter()
                .filter(|entry| !entry.is_dir && !entry.is_project)
                .map(|entry| entry.path)
                .collect()
        } else {
            vec![source.to_owned()]
        };
        files
            .into_iter()
            .map(|file| {
                let relative = file.strip_prefix(source)?.to_owned();
                let (id, model) = self.db.identify(&file)?;
                Ok(FileModel {
                    relative,
                    id,
                    model,
                })
            })
            .collect()
    }

    pub(crate) fn copy_to(&mut self, source: &Path, parent: &Path) -> Result<PathBuf> {
        let directory = source.is_dir();
        let models = self.transfer_models(source)?;
        let dest = library::copy_entry_between(
            self.root_for(source)?,
            source,
            self.root_for(parent)?,
            parent,
        )?;
        self.library_version += 1;
        for file in models {
            self.db
                .remember(&transferred_path(&dest, &file.relative), &file.model)?;
        }
        if !directory {
            self.load_path(&dest)?;
        }
        Ok(dest)
    }

    pub fn move_named(&mut self, source: &Path, parent: &Path, name: &str) -> Result<()> {
        let models = self.transfer_models(source)?;
        let dest = library::move_entry_between(
            self.root_for(source)?,
            source,
            self.root_for(parent)?,
            parent,
            name,
        )?;
        for file in self.documents.values_mut().filter(|f| !f.read_only) {
            if let Ok(relative) =
                dunce::simplified(&file.path).strip_prefix(dunce::simplified(source))
            {
                file.path = transferred_path(&dest, relative);
            }
        }
        self.settings.last_skin = self.skin().filter(|s| !s.read_only).map(|s| s.path.clone());
        self.library_version += 1;
        for file in models {
            self.db.record_save(
                file.id,
                &transferred_path(&dest, &file.relative),
                &file.model,
            )?;
        }
        Ok(())
    }
}

fn transferred_path(dest: &Path, relative: &Path) -> PathBuf {
    if relative.as_os_str().is_empty() {
        dest.to_owned()
    } else {
        dest.join(relative)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copying_or_moving_a_tree_keeps_models_and_separate_document_ids() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = Session::at(AppPaths {
            settings: dir.path().join("settings.json"),
            database: dir.path().join("library.sqlite3"),
            skins: dir.path().join("library"),
        })?;
        let root = app.library[0].clone();
        let other = dir.path().join("second library");
        fs::create_dir(&other)?;
        app.add_root(&other)?;
        // The explorer supplies the registered path (e.g. /private/var on macOS).
        let other = app.library[1].clone();
        app.create_folder(&root, "Models")?;
        let models = root.join("Models");
        let template = app.skin().unwrap().path.clone();
        let first = models.join("one.png");
        let second = models.join("two.png");
        fs::copy(&template, &first)?;
        fs::copy(&template, &second)?;
        app.db.remember(&first, "Players/Steve")?;
        app.db.remember(&second, "Players/Alex")?;
        let first_id = app.db.identify(&first)?.0;
        let second_id = app.db.identify(&second)?.0;
        let copied = app.copy_to(&models, &other)?;
        let (copy_first_id, copy_first_model) = app.db.identify(&copied.join("one.png"))?;
        let (copy_second_id, copy_second_model) = app.db.identify(&copied.join("two.png"))?;
        assert_ne!(first_id, copy_first_id);
        assert_ne!(second_id, copy_second_id);
        assert_eq!(copy_first_model, "Players/Steve");
        assert_eq!(copy_second_model, "Players/Alex");
        assert!(app.copy_to(&models, &other)? != copied);
        app.load_path(&second)?;
        let document_id = app.active;
        app.move_named(&models, &other, "Relocated")?;
        let moved = other.join("Relocated/two.png");
        assert_eq!(app.active, document_id);
        assert_eq!(app.skin().unwrap().path, moved);
        assert_eq!(app.db.identify(&moved)?, (second_id, "Players/Alex".into()));
        assert_eq!(
            app.db.identify(&other.join("Relocated/one.png"))?.0,
            first_id
        );
        assert!(!models.exists());
        Ok(())
    }
}
