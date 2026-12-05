use super::*;
use mcskin_renderer::Model;
use std::io::ErrorKind;

pub(super) fn discover(base: &Path) -> Result<BTreeMap<String, PathBuf>> {
    let mut models = BTreeMap::new();
    let mut aliases = BTreeMap::new();
    let mut stack = vec![base.to_owned()];
    while let Some(folder) = stack.pop() {
        let entries = match fs::read_dir(folder) {
            Ok(dir) => dir,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                stack.push(path);
                continue;
            }
            if entry.file_type()?.is_file() && valid_extension(&path) {
                let relative = path.strip_prefix(base)?.with_extension("");
                let key = relative
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/");
                // The fork uses the Techne project name, independent of the filename.
                // Keep the filename ID as an alias for already-saved Rust documents.
                if let Ok(model) = Model::load(&path, &key) {
                    let name = key.rsplit_once('/').map_or_else(
                        || model.name.clone(),
                        |(dir, _)| format!("{dir}/{}", model.name),
                    );
                    models.entry(name).or_insert_with(|| path.clone());
                    aliases.entry(key).or_insert(path);
                }
            }
        }
    }
    for (key, path) in aliases {
        models.entry(key).or_insert(path);
    }
    Ok(models)
}

fn valid_extension(path: &Path) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("xml") || s.eq_ignore_ascii_case("tcn"))
}

impl Session {
    #[cfg(target_os = "macos")]
    pub fn custom_model_ids(&self) -> impl Iterator<Item = &String> {
        self.custom_models.keys()
    }

    pub fn model_ids(&self) -> Vec<String> {
        let mut ids: BTreeSet<_> = Model::ids().into_iter().map(str::to_owned).collect();
        ids.extend(self.custom_models.keys().cloned());
        ids.into_iter().collect()
    }
    pub fn model(&self, id: &str) -> Result<Model> {
        if let Some(path) = self.custom_models.get(id) {
            return Model::load(path, id);
        }
        Model::builtin(id).with_context(|| {
            format!("Model {id} is unavailable. Import its Techne file to restore the preview")
        })
    }
    pub fn import_model(&mut self, path: &Path) -> Result<String> {
        ensure!(valid_extension(path), "Choose a Techne XML or TCN");
        let id = format!(
            "Custom/{}",
            path.file_stem()
                .context("Missing model name")?
                .to_string_lossy()
        );
        Model::load(path, &id)?;
        let base = self
            .paths
            .database
            .parent()
            .context("Missing data folder")?
            .join("Models/Custom");
        fs::create_dir_all(&base)?;
        let dest = base.join(path.file_name().context("Missing model name")?);
        if dest != path && dest.canonicalize().ok() != path.canonicalize().ok() {
            let mut temp = tempfile::NamedTempFile::new_in(&base)?;
            std::io::copy(&mut fs::File::open(path)?, &mut temp)?;
            temp.as_file().sync_all()?;
            temp.persist_noclobber(&dest)
                .context("A custom model with this filename is already installed")?;
        }
        self.custom_models.insert(id.clone(), dest);
        Ok(id)
    }
}
