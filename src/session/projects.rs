//! The manifest is the commit point. Publish changed source PNGs under new
//! names first. Preset PNGs are derived from these sources and can be rebuilt.
use super::*;
use library::PROJECT_FILE;
use mcskin_editor::project::{Content, Overlay, Project};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Weak};

mod presets;

const FORMAT_VERSION: u32 = 3;
const REFERENCES: &str = "references";
const EXPORT: &str = "export";

/// Reuse identical layer and reference files on metadata-only edits. Weak
/// pointers expire when the editor writes to a layer or discards its pixels.
#[derive(Clone)]
struct SavedAsset {
    pixels: Weak<RgbaImage>,
    name: String,
    hash: [u8; 32],
}
#[derive(Default, Clone)]
pub(super) struct SavedAssets {
    images: BTreeMap<u64, SavedAsset>,
    preset_files: BTreeMap<String, String>,
}

#[derive(PartialEq)]
enum ReadMode {
    Open,
    Verify,
    Thumbnail,
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    version: u32,
    model: String,
    files: BTreeMap<u64, String>,
    // Derived images are never inputs to the editor or the conflict digest.
    // Their last written hashes distinguish our output from the user's files.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    preset_files: BTreeMap<String, String>,
    #[serde(flatten)]
    project: Project,
}

pub(crate) fn model(folder: &Path) -> Result<String> {
    #[derive(Deserialize)]
    struct Header {
        model: String,
    }
    Ok(serde_json::from_slice::<Header>(&read_asset(folder, PROJECT_FILE)?)?.model)
}

enum Asset<'a> {
    Layer,
    Reference(&'a str),
}

fn safe_stem(label: &str, fallback: &str) -> String {
    let stem: String = label
        .chars()
        .take(48)
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let stem = stem.trim();
    if stem.is_empty() { fallback } else { stem }.to_owned()
}

impl Asset<'_> {
    // The manifest uses forward slashes on every platform. Only the fixed
    // references directory may be nested, never a path supplied by a label.
    fn prefix(&self, version: u32, id: u64) -> String {
        match self {
            Self::Layer => format!("layer-{id:03}-"),
            Self::Reference(_) if version == 1 => format!("reference-{id:03}-"),
            Self::Reference(label) => {
                let stem = safe_stem(label, "reference");
                format!("{REFERENCES}/{stem}-{id:03}-")
            }
        }
    }
}

fn png_suffix(hash: &[u8; 32]) -> String {
    let prefix = u64::from_be_bytes(*hash.first_chunk().unwrap());
    format!("{prefix:016x}.png")
}

fn valid_asset_name(name: &str, prefix: &str) -> bool {
    name.strip_prefix(prefix)
        .and_then(|s| s.strip_suffix(".png"))
        .is_some_and(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn project_dir(folder: &Path, name: &str, create: bool) -> Result<PathBuf> {
    let dir = folder.join(name);
    if create
        && let Err(err) = fs::create_dir(&dir)
        && err.kind() != std::io::ErrorKind::AlreadyExists
    {
        return Err(err.into());
    }
    let meta = fs::symlink_metadata(&dir)?;
    ensure!(
        meta.is_dir() && !asset_files::linked(&meta),
        "Invalid project {name} directory"
    );
    Ok(dir)
}

/// An explicit export can go outside projects or into this project's export
/// directory. Only the former is a new, indexable library document.
pub(super) fn internal_export(folder: &Path, destination: &Path) -> Result<bool> {
    ensure!(
        destination
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("png")),
        "Export to a .png file"
    );
    let parent = dunce::canonicalize(destination.parent().context("Missing destination folder")?)?;
    let owner = parent.ancestors().find(|p| library::is_project(p));
    if owner.is_none() && !destination.starts_with(folder) {
        return Ok(false);
    }
    ensure!(
        owner == Some(folder) && parent.starts_with(project_dir(folder, EXPORT, false)?),
        "Choose this project's export folder or a location outside projects"
    );
    Ok(true)
}

fn read_asset(folder: &Path, name: &str) -> Result<Vec<u8>> {
    if name.contains('/') {
        project_dir(folder, REFERENCES, false)?;
    }
    let path = folder.join(name);
    let meta = fs::symlink_metadata(&path)?;
    ensure!(
        meta.is_file() && !asset_files::linked(&meta),
        "Invalid project file {name}"
    );
    Ok(fs::read(path)?)
}

fn read(folder: &Path, mode: ReadMode) -> Result<(Manifest, [u8; 32], SavedAssets)> {
    let bytes = read_asset(folder, PROJECT_FILE)?;
    let mut manifest = parse_manifest(&bytes)?;
    let (assets, hashes) = read_sources(folder, &mut manifest, mode)?;
    Ok((manifest, project_digest(&bytes, &hashes), assets))
}

fn parse_manifest(bytes: &[u8]) -> Result<Manifest> {
    let manifest: Manifest = serde_json::from_slice(bytes)?;
    ensure!(
        (1..=FORMAT_VERSION).contains(&manifest.version),
        "Unsupported project version {}",
        manifest.version
    );
    Ok(manifest)
}

fn project_digest(bytes: &[u8], hashes: &[[u8; 32]]) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(Sha256::digest(bytes));
    for hash in hashes {
        digest.update(hash);
    }
    digest.finalize().into()
}

fn read_sources(
    folder: &Path,
    manifest: &mut Manifest,
    mode: ReadMode,
) -> Result<(SavedAssets, Vec<[u8; 32]>)> {
    let mut hashes = Vec::new();
    let mut assets = SavedAssets::default();
    let mut ids = BTreeSet::new();
    let mut load = |kind: Asset<'_>, id: u64, image: &mut Arc<RgbaImage>| -> Result<()> {
        ensure!(ids.insert(id), "Duplicate project file ID");
        let name = manifest
            .files
            .get(&id)
            .context("Missing project file name")?;
        ensure!(
            valid_asset_name(name, &kind.prefix(manifest.version, id)),
            "Invalid project file name"
        );
        if mode == ReadMode::Thumbnail && matches!(kind, Asset::Reference(_)) {
            return Ok(());
        }
        let bytes = read_asset(folder, name).with_context(|| format!("Opening {name}"))?;
        let hash: [u8; 32] = Sha256::digest(&bytes).into();
        hashes.push(hash);
        if mode != ReadMode::Verify {
            *image = Arc::new(decode_png(&bytes).with_context(|| format!("Decoding {name}"))?);
        }
        if mode == ReadMode::Open {
            assets.images.insert(
                id,
                SavedAsset {
                    pixels: Arc::downgrade(image),
                    name: name.clone(),
                    hash,
                },
            );
        }
        Ok(())
    };
    for layer in &mut manifest.project.layers {
        load(Asset::Layer, layer.id, &mut layer.pixels)?;
    }
    for item in &mut manifest.project.overlays {
        if let Content::Reference { id, name, image } = &mut item.content {
            load(Asset::Reference(name), *id, image)?;
        }
    }
    ensure!(
        ids.len() == manifest.files.len(),
        "Inconsistent project file list"
    );
    if mode == ReadMode::Thumbnail {
        manifest.project.overlays.clear();
    }
    if mode != ReadMode::Verify {
        manifest.project.validate()?;
    }
    if mode == ReadMode::Open {
        if manifest.version < 3 {
            manifest.project.upgrade_legacy();
            manifest.project.validate()?;
        }
        assets.preset_files.clone_from(&manifest.preset_files);
    }
    Ok((assets, hashes))
}

/// Gallery previews need the original stack, but never reference images or
/// the generated files in presets/ (which can be missing or hand-edited).
pub(crate) fn preview(folder: &Path) -> Result<(Project, String)> {
    let (data, _, _) = read(folder, ReadMode::Thumbnail)?;
    Ok((data.project, data.model))
}

pub(crate) fn thumbnail(folder: &Path) -> Result<RgbaImage> {
    Ok(preview(folder)?.0.composite(None))
}

/// Head icons follow the bottom layer even when a preset hides it. Avoid
/// loading the rest of the project for every row of the library.
pub(crate) fn icon_layer(folder: &Path) -> Result<RgbaImage> {
    let manifest = parse_manifest(&read_asset(folder, PROJECT_FILE)?)?;
    let layer = manifest
        .project
        .layers
        .first()
        .context("Missing base layer")?;
    let name = manifest
        .files
        .get(&layer.id)
        .context("Missing project file name")?;
    ensure!(
        valid_asset_name(name, &Asset::Layer.prefix(manifest.version, layer.id)),
        "Invalid project file name"
    );
    Ok(decode_png(&read_asset(folder, name)?)?)
}

/// Update only the saved model. In particular, never save a tab's unsaved
/// layers or upgrade a legacy project just because it was viewed in the gallery.
pub(super) fn change_model(
    folder: &Path,
    from: &str,
    to: &str,
    disk_digest: Option<&mut [u8; 32]>,
) -> Result<()> {
    let original = read_asset(folder, PROJECT_FILE)?;
    let mut manifest = parse_manifest(&original)?;
    let conflict = "Project changed on disk. Reopen it before saving";
    ensure!(manifest.model == from, conflict);
    // Retain fields from the original format, including unknown metadata.
    let mut json: serde_json::Value = serde_json::from_slice(&original)?;
    json["model"] = to.into();
    let bytes = serde_json::to_vec_pretty(&json)?;
    let path = folder.join(PROJECT_FILE);
    let staged = stage_png(&path, &bytes)?;
    // Keep conflict detection intact for an open editor tab. A closed
    // project needs no layer or reference reads to change its model.
    let mut hashes = Vec::new();
    if let Some(expected) = disk_digest.as_deref() {
        (_, hashes) = read_sources(folder, &mut manifest, ReadMode::Verify)?;
        ensure!(*expected == project_digest(&original, &hashes), conflict);
    }
    ensure!(read_asset(folder, PROJECT_FILE)? == original, conflict);
    staged.persist(path)?;
    if let Some(digest) = disk_digest {
        *digest = project_digest(&bytes, &hashes);
    }
    Ok(())
}

fn publish(
    folder: &Path,
    model: &str,
    project: &Project,
    previous: Option<([u8; 32], &SavedAssets)>,
) -> Result<([u8; 32], SavedAssets)> {
    let mut assets = SavedAssets::default();
    let mut hashes = Vec::new();
    let mut pending = Vec::new();
    let mut store = |kind: Asset<'_>, id: u64, pixels: &Arc<RgbaImage>| -> Result<()> {
        let key = Arc::downgrade(pixels);
        let prefix = kind.prefix(FORMAT_VERSION, id);
        let unchanged = previous
            .and_then(|(_, files)| files.images.get(&id))
            .filter(|saved| saved.pixels.ptr_eq(&key));
        let asset = if let Some(saved) = unchanged
            && valid_asset_name(&saved.name, &prefix)
        {
            saved.clone()
        } else {
            // Copy v1 references byte-for-byte. Keep the originals in place
            // until all new files and the replacement manifest are committed.
            let bytes = match unchanged {
                Some(saved) => read_asset(folder, &saved.name)?,
                None => encode_png(pixels)?,
            };
            let hash = Sha256::digest(&bytes).into();
            let name = format!("{prefix}{}", png_suffix(&hash));
            if matches!(kind, Asset::Reference(_)) {
                project_dir(folder, REFERENCES, true)?;
            }
            let path = folder.join(&name);
            if path.try_exists()? {
                ensure!(
                    read_asset(folder, &name)? == bytes,
                    "File changed on disk: {name}"
                );
            } else {
                pending.push((stage_png(&path, &bytes)?, path));
            }
            SavedAsset {
                pixels: key,
                name,
                hash,
            }
        };
        hashes.push(asset.hash);
        assets.images.insert(id, asset);
        Ok(())
    };
    for layer in &project.layers {
        store(Asset::Layer, layer.id, &layer.pixels)?;
    }
    for item in &project.overlays {
        if let Content::Reference { id, name, image } = &item.content {
            store(Asset::Reference(name), *id, image)?;
        }
    }
    let previous_presets = previous.map(|(_, old)| &old.preset_files);
    let mut presets = presets::Plan::prepare(folder, project, previous_presets)?;
    let data = Manifest {
        version: FORMAT_VERSION,
        model: model.into(),
        files: assets
            .images
            .iter()
            .map(|(&id, a)| (id, a.name.clone()))
            .collect(),
        preset_files: std::mem::take(&mut presets.files),
        project: project.clone(),
    };
    let bytes = serde_json::to_vec_pretty(&data)?;
    let path = folder.join(PROJECT_FILE);
    let staged = stage_png(&path, &bytes)?;
    // Check for another writer after rendering and staging all the outputs.
    if let Some((expected, _)) = previous {
        let (_, actual, _) = read(folder, ReadMode::Verify)?;
        ensure!(
            actual == expected,
            "Project changed on disk. Reopen it before saving"
        );
    }
    for (file, path) in pending {
        file.persist_noclobber(path)?;
    }
    presets.publish()?;
    if let Some((_, old)) = previous {
        staged.persist(path)?;
        // Remove only old, generated assets, never unrelated or externally edited files.
        for (id, old_asset) in &old.images {
            let name = &old_asset.name;
            if data.files.get(id) != Some(name)
                && let Ok(bytes) = read_asset(folder, name)
                && name.ends_with(&png_suffix(&Sha256::digest(&bytes).into()))
            {
                let _ = fs::remove_file(folder.join(name));
            }
        }
    } else {
        staged.persist_noclobber(path)?;
    }
    presets.clean_up();
    assets.preset_files = data.preset_files;
    // Export is user-owned. Its contents and availability never affect saving.
    let _ = fs::create_dir(folder.join(EXPORT));
    Ok((project_digest(&bytes, &hashes), assets))
}

impl Session {
    pub(crate) fn save_as_directory(&self) -> PathBuf {
        if let Some(file) = self.skin() {
            // Allow export to another destination even for read-only projects.
            if self.project().is_some()
                && library::is_project(&file.path)
                && let Ok(dir) = project_dir(&file.path, EXPORT, true)
            {
                return dir;
            }
            if let Some(parent) = file.path.parent() {
                return parent.to_owned();
            }
        }
        self.primary_library().to_owned()
    }

    pub(crate) fn project(&self) -> Option<&Project> {
        self.editor.document(self.active?)?.project()
    }

    pub(super) fn open_project(&mut self, path: PathBuf) -> Result<(DocId, bool)> {
        if let Some((id, _, _)) = self.open_skin_document(&path) {
            return Ok((id, false));
        }
        let (data, disk_digest, disk_assets) = read(&path, ReadMode::Open)?;
        let disk_dimensions = data.project.layers[0].pixels.dimensions();
        let id = self.editor.insert_project(data.project)?;
        self.documents.insert(
            id,
            SkinFile {
                path,
                model: data.model.clone(),
                disk_model: data.model,
                disk_digest,
                disk_assets,
                disk_dimensions,
                read_only: false,
                pinned: false,
                database_id: None,
            },
        );
        Ok((id, true))
    }

    pub(super) fn save_project(&mut self, id: DocId) -> Result<()> {
        let file = self.documents.get_mut(&id).context("Project closed")?;
        let project = self
            .editor
            .document(id)
            .and_then(|d| d.project())
            .context("Project closed")?;
        ensure!(library::is_project(&file.path), "Project moved or missing");
        (file.disk_digest, file.disk_assets) = publish(
            &file.path,
            &file.model,
            project,
            Some((file.disk_digest, &file.disk_assets)),
        )?;
        file.disk_dimensions = project.layers[0].pixels.dimensions();
        file.disk_model.clone_from(&file.model);
        self.editor.mark_saved(id);
        self.status = format!("Saved {}", file.path.display());
        self.library_version += 1;
        Ok(())
    }

    pub(crate) fn create_project(&mut self, source: &Path) -> Result<()> {
        self.editor.end();
        let source = dunce::canonicalize(source)?;
        ensure!(source.is_file(), "Choose a PNG skin");
        let name = source
            .file_stem()
            .context("Missing skin name")?
            .to_string_lossy();
        let (model, image) = if let Some((_, doc, model)) = self.open_skin_document(&source) {
            (model.to_owned(), doc.image().clone())
        } else {
            (self.db.resolve(&source)?, decode_png(&fs::read(&source)?)?)
        };
        let project = Project::new(name.to_string(), image);
        let parent = source
            .parent()
            .filter(|folder| {
                self.root_for(folder).is_ok() && !folder.ancestors().any(library::is_project)
            })
            .unwrap_or_else(|| self.primary_library());
        let parent = parent.to_owned();
        self.create_project_in(&parent, &format!("{name} Project"), &model, project)
    }

    pub(crate) fn new_project_in(
        &mut self,
        parent: &Path,
        model: &str,
        name: &str,
        use_base: bool,
    ) -> Result<()> {
        let image = self.model(model)?.base_image(use_base)?;
        self.create_project_in(parent, name, model, Project::new("Base".into(), image))
    }

    fn create_project_in(
        &mut self,
        parent: &Path,
        name: &str,
        model: &str,
        project: Project,
    ) -> Result<()> {
        let root = self.root_for(parent)?;
        let stage = tempfile::Builder::new()
            .prefix(".skin-project-")
            .tempdir_in(parent)?;
        publish(stage.path(), model, &project, None)?;
        let folder = library::publish_project(root, parent, name, stage)?;
        self.library_version += 1;
        self.load_path(&folder)
    }

    /// Multi-file drops are a single undoable edit. Decode and validate the
    /// whole batch before committing anything to the open document.
    pub(crate) fn add_project_images(
        &mut self,
        folder: &Path,
        paths: &[PathBuf],
        references: bool,
    ) -> Result<()> {
        ensure!(
            !paths.is_empty() && library::is_project(folder),
            "Choose a project"
        );
        let mut images = Vec::new();
        for path in paths {
            let name = path
                .file_stem()
                .context("Missing image name")?
                .to_string_lossy()
                .into_owned();
            let bytes = fs::read(path).with_context(|| format!("Reading {}", path.display()))?;
            let image = if references {
                image::load_from_memory(&bytes)?.into_rgba8()
            } else {
                decode_png(&bytes)?
            };
            images.push((name, image));
        }
        self.load_path(folder)?;
        let id = self.active.context("Project closed")?;
        let n = images.len();
        self.editor.edit_project(id, |p| {
            for (name, image) in images {
                if references {
                    let count = p
                        .overlays
                        .iter()
                        .filter(|item| matches!(item.content, Content::Reference { .. }))
                        .count();
                    let offset = (count % 6) as f32 * 0.06;
                    p.show_overlays = true;
                    p.overlays.push(Overlay {
                        visible: true,
                        position: [1.06 + offset, offset],
                        scale: 1.,
                        content: Content::Reference {
                            id: p.next_id(),
                            name,
                            image: Arc::new(image),
                        },
                    });
                } else {
                    p.add_layer(name, image);
                }
            }
        })?;
        self.status = if references {
            format!("Added {n} reference(s)")
        } else {
            format!("Added {n} layer(s)")
        };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcskin_editor::PaintOptions;

    fn session(dir: &Path) -> Result<Session> {
        Session::at(AppPaths {
            settings: dir.join("settings.json"),
            database: dir.join("metadata.sqlite"),
            skins: dir.join("skins"),
        })
    }

    #[test]
    fn gallery_creates_projects_directly_and_changes_models_without_opening_tabs() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = session(dir.path())?;
        let initial = app.active.unwrap();
        let root = app.primary_library().to_owned();
        app.create_folder(&root, "Wardrobe")?;
        let parent = root.join("Wardrobe");
        app.new_project_in(&parent, "Players/Steve", "Winter", true)?;
        let folder = parent.join("Winter");
        assert_eq!(app.skin().unwrap().path, folder);
        assert_eq!(fs::read_dir(&parent)?.count(), 1);
        assert!(folder.join("export").is_dir() && folder.join("presets").is_dir());
        let (stack, model_id) = preview(&folder)?;
        assert_eq!(model_id, "Players/Steve");
        assert_eq!(stack.layers.len(), 1);
        assert_eq!(
            stack.composite(None),
            app.model(&model_id)?.base_image(true)?
        );
        app.close_document(app.active.unwrap())?;
        let mut json: serde_json::Value =
            serde_json::from_slice(&fs::read(folder.join(PROJECT_FILE))?)?;
        json["custom_metadata"] = "retain".into();
        fs::write(folder.join(PROJECT_FILE), serde_json::to_vec(&json)?)?;
        app.set_gallery_model(&folder, &model_id, "Players/Alex")?;
        assert_eq!(app.active, Some(initial));
        assert_eq!(app.documents.len(), 1);
        assert_eq!(app.cached_model(&folder).as_deref(), Some("Players/Alex"));
        json["model"] = "Players/Alex".into();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&fs::read(folder.join(PROJECT_FILE))?)?,
            json
        );
        app.load_path(&folder)?;
        assert_eq!(app.skin().unwrap().model, "Players/Alex");
        assert_eq!(app.image(), Some(&stack.composite(None)));
        Ok(())
    }

    #[test]
    fn gallery_model_edits_keep_unsaved_layers_and_detect_external_changes() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = session(dir.path())?;
        let initial = app.active.unwrap();
        let root = app.primary_library().to_owned();
        app.new_project_in(&root, "Players/Steve", "Outfit", true)?;
        let id = app.active.unwrap();
        let folder = app.skin().unwrap().path.clone();
        app.editor.edit_project(id, |p| {
            p.add_layer("Unsaved".into(), RgbaImage::new(64, 64));
        })?;
        app.activate(initial)?;
        app.set_gallery_model(&folder, "Players/Steve", "Players/Alex")?;
        assert_eq!(app.active, Some(initial));
        assert_eq!(app.documents[&id].model, "Players/Alex");
        assert!(app.dirty(id));
        let (saved, model) = preview(&folder)?;
        assert_eq!(saved.layers.len(), 1);
        assert_eq!(model, "Players/Alex");
        app.undo()?;
        assert_eq!(app.documents[&id].model, "Players/Steve");
        app.redo()?;
        app.save_document(id)?;
        assert_eq!(preview(&folder)?.0.layers.len(), 2);
        assert!(!app.dirty(id));
        let manifest = folder.join(PROJECT_FILE);
        let mut changed = fs::read(&manifest)?;
        changed.push(b' ');
        fs::write(&manifest, &changed)?;
        assert!(
            app.set_gallery_model(&folder, &model, "Players/Steve")
                .is_err()
        );
        assert_eq!(app.documents[&id].model, model);
        assert_eq!(fs::read(manifest)?, changed);
        Ok(())
    }

    #[test]
    fn gallery_does_not_publish_a_model_for_an_unsaved_project_resize() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = session(dir.path())?;
        let root = app.primary_library().to_owned();
        app.new_project_in(&root, "Players/Steve", "Outfit", true)?;
        let id = app.active.unwrap();
        let folder = app.skin().unwrap().path.clone();
        app.resize(128, 128, ResizeMode::Scale)?;
        app.set_gallery_model(&folder, "Players/Steve", "Players/Alex")?;
        assert_eq!(app.cached_model(&folder).as_deref(), Some("Players/Alex"));
        assert_eq!(model(&folder)?, "Players/Steve");
        app.close_document(id)?;
        assert_eq!(app.cached_model(&folder).as_deref(), Some("Players/Steve"));
        Ok(())
    }

    #[test]
    fn gallery_changes_png_models_without_rewriting_pixels_or_switching_tabs() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = session(dir.path())?;
        let initial = app.active;
        let root = app.primary_library().to_owned();
        app.create_model_skin(&root, "Players/Steve", "Outfit", true)?;
        let id = app.active.unwrap();
        let path = app.skin().unwrap().path.clone();
        let bytes = fs::read(&path)?;
        app.activate(initial.unwrap())?;
        app.set_gallery_model(&path, "Players/Steve", "Players/Alex")?;
        assert_eq!(app.active, initial);
        assert_eq!(app.documents[&id].model, "Players/Alex");
        assert!(!app.dirty(id));
        app.close_document(id)?;
        assert_eq!(app.db.resolve(&path)?, "Players/Alex");
        app.set_gallery_model(&path, "Players/Alex", "Players/Steve")?;
        assert_eq!(app.active, initial);
        assert_eq!(app.documents.len(), 1);
        assert_eq!(app.db.resolve(&path)?, "Players/Steve");
        assert_eq!(fs::read(&path)?, bytes);
        Ok(())
    }

    #[test]
    fn portable_project_survives_fresh_database_export_and_move() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = session(dir.path())?;
        let source = app.skin().unwrap().path.clone();
        let original = fs::read(&source)?;
        app.set_model("Players/Alex")?;
        app.create_project(&source)?;
        let folder = app.skin().unwrap().path.clone();
        let id = app.active.unwrap();
        let (w, h) = app.image().unwrap().dimensions();
        let mut jacket = RgbaImage::new(w, h);
        jacket.put_pixel(3, 4, image::Rgba([100, 60, 250, 255]));
        let png = dir.path().join("Jacket.png");
        fs::write(&png, encode_png(&jacket)?)?;
        app.add_project_images(&folder, std::slice::from_ref(&png), false)?;
        app.editor.edit_project(id, |p| {
            p.presets.push(p.preset("Jacket".into()));
            p.overlays.push(Overlay {
                position: [-0.8, 0.4],
                scale: 1.,
                visible: true,
                content: Content::Text {
                    text: "Рукав".into(),
                    color: [255; 4],
                },
            });
        })?;
        app.add_project_images(&folder, &[png], true)?;
        let exported = dir.path().join("out.png");
        app.save_as(&exported)?;
        assert!(app.dirty(id));
        assert_eq!(app.skin().unwrap().path, folder);
        assert_eq!(&decode_png(&fs::read(&exported)?)?, app.image().unwrap());
        let mut expected = decode_png(&original)?;
        expected.put_pixel(3, 4, image::Rgba([100, 60, 250, 255]));
        assert_eq!(decode_png(&fs::read(&exported)?)?, expected);
        app.save_all()?;
        assert_eq!(fs::read(&source)?, original);
        assert!(!app.has_dirty());
        app.rename(&folder, "Outfits")?;
        let moved = app.skin().unwrap().path.clone();
        assert_eq!(moved.file_name().unwrap(), "Outfits");
        app.editor.edit_project(id, |p| p.toggle(1))?;
        app.save()?;
        let entries = library::scan(app.primary_library())?;
        assert_eq!(entries.len(), 2);
        assert!(
            entries
                .iter()
                .any(|e| e.path == moved && e.is_project && !e.is_dir)
        );
        let (data, _, _) = read(&moved, ReadMode::Open)?;
        assert_eq!(data.version, FORMAT_VERSION);
        let preset = moved.join("presets/Jacket.png");
        assert_eq!(decode_png(&fs::read(&preset)?)?, expected);
        assert_eq!(app.image(), Some(&decode_png(&original)?));
        assert!(!library::visible_library_entry(
            app.primary_library(),
            &preset
        ));
        assert!(app.save_as(&preset).is_err());
        assert!(data.files[&3].starts_with("references/Jacket-003-"));
        let reference = moved.join(&data.files[&3]);
        assert!(!library::visible_library_entry(
            app.primary_library(),
            &reference
        ));
        assert!(app.save_as(&reference).is_err());
        assert_eq!(decode_png(&fs::read(reference)?)?, jacket);
        let layer = moved.join(&data.files[&2]);
        assert_eq!(layer.parent(), Some(moved.as_path()));
        assert_eq!(decode_png(&fs::read(&layer)?)?, jacket);
        assert!(!library::visible_library_entry(
            app.primary_library(),
            &layer
        ));
        drop(app);
        let other = tempfile::tempdir()?;
        let mut fresh = session(other.path())?;
        let destination = fresh.primary_library().join("Transferred");
        fs::rename(moved, &destination)?;
        fresh.load_path(&destination.join(PROJECT_FILE))?;
        assert_eq!(fresh.skin().unwrap().model, "Players/Alex");
        let p = fresh.project().unwrap();
        assert_eq!(p.visible_ids(), vec![1]);
        assert!(matches!(&p.overlays[0].content,Content::Text{text,..} if text=="Рукав"));
        assert!(matches!(&p.overlays[1].content,Content::Reference{image,..} if **image == jacket));
        assert_eq!(fresh.image(), Some(&decode_png(&original)?));
        fresh
            .editor
            .edit_project(fresh.active.unwrap(), |p| p.apply_preset(0))?;
        assert_eq!(fresh.image(), Some(&expected));
        fresh.save()?;
        assert_eq!(thumbnail(&destination)?, expected);
        Ok(())
    }

    #[test]
    fn saving_renders_all_presets_and_keeps_the_editing_selection() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = session(dir.path())?;
        let source = app.skin().unwrap().path.clone();
        app.create_project(&source)?;
        let folder = app.skin().unwrap().path.clone();
        let id = app.active.unwrap();
        let (w, h) = app.image().unwrap().dimensions();
        let solid = |color| RgbaImage::from_pixel(w, h, image::Rgba(color));
        let base = solid([255, 0, 0, 255]);
        let blue = solid([0, 0, 255, 128]);
        app.editor.edit_project(id, |p| {
            p.layers[0].pixels = Arc::new(base.clone());
            p.add_layer("Coat".into(), blue.clone());
            p.toggle(1);
            p.presets.push(p.preset("Base".into()));
            p.toggle(1);
            p.presets.push(p.preset("С пальто".into()));
            p.toggle(0);
        })?;
        app.save_all()?;
        let plain = folder.join("presets/Base.png");
        let coat = folder.join("presets/С пальто.png");
        assert_eq!(decode_png(&fs::read(&plain)?)?, base);
        assert_eq!(decode_png(&fs::read(&coat)?)?, solid([127, 0, 128, 255]));
        assert_eq!(app.image(), Some(&blue));
        assert_eq!(app.project().unwrap().active, 1);
        assert_eq!(app.project().unwrap().visible_ids(), vec![2]);

        // Removing a generated file cannot break the project or its thumbnail.
        app.close_document(id)?;
        fs::remove_file(&plain)?;
        assert_eq!(thumbnail(&folder)?, blue);
        assert_eq!(icon_layer(&folder)?, base);
        app.load_path(&folder)?;
        let id = app.active.unwrap();
        let green = solid([0, 255, 0, 255]);
        app.editor.edit_project(id, |p| {
            p.layers[0].pixels = Arc::new(green.clone());
        })?;
        app.save()?;
        assert_eq!(decode_png(&fs::read(&plain)?)?, green);
        assert_eq!(decode_png(&fs::read(&coat)?)?, solid([0, 127, 128, 255]));
        app.editor.edit_project(id, |p| {
            p.presets.remove(0);
            p.presets[0].name = "New".into();
            p.move_layer(1, 0);
        })?;
        app.save()?;
        assert!(!plain.exists() && !coat.exists());
        assert_eq!(icon_layer(&folder)?, blue);
        let expected = solid([0, 127, 128, 255]);
        assert_eq!(
            decode_png(&fs::read(folder.join("presets/New.png"))?)?,
            expected
        );
        app.close_document(id)?;
        app.load_path(&folder)?;
        app.editor
            .edit_project(app.active.unwrap(), |p| p.apply_preset(0))?;
        assert_eq!(app.image(), Some(&expected));
        assert_eq!(app.project().unwrap().visible_ids(), [1, 2]);
        Ok(())
    }

    #[test]
    fn old_projects_recover_preset_order_and_group_ink_on_save() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = session(dir.path())?;
        let source = app.skin().unwrap().path.clone();
        app.create_project(&source)?;
        let folder = app.skin().unwrap().path.clone();
        let id = app.active.unwrap();
        let (w, h) = app.image().unwrap().dimensions();
        app.editor.edit_project(id, |p| {
            p.add_layer("Hidden".into(), RgbaImage::new(w, h));
            p.toggle(1);
            p.add_layer("Coat".into(), RgbaImage::new(w, h));
            p.presets.push(p.preset("Outfit".into()));
            p.move_layer(2, 0);
        })?;
        app.save()?;
        app.close_document(id)?;

        let file = folder.join(PROJECT_FILE);
        let mut old: serde_json::Value = serde_json::from_slice(&fs::read(&file)?)?;
        old["version"] = 2.into();
        old["presets"][0].as_object_mut().unwrap().remove("order");
        let ink = |visible: bool, x: f32, scale: f32| {
            serde_json::json!({
                "position": [x, 0], "visible": visible, "scale": scale,
                "content": { "ink": { "points": [[0, 0], [0.5, 1]], "color": [1, 2, 3, 255] } }
            })
        };
        old["overlays"] =
            serde_json::json!([ink(true, -1., 1.), ink(false, 1., 1.), ink(true, 0., 2.)]);
        let bytes = serde_json::to_vec(&old)?;
        fs::write(&file, &bytes)?;
        app.load_path(&folder)?;
        assert_eq!(fs::read(&file)?, bytes);
        let p = app.project().unwrap();
        assert_eq!(p.presets[0].order, [1, 3, 2]);
        assert_eq!(p.overlays.len(), 2);
        assert!(!p.overlays[1].visible);
        let Content::Drawing { strokes, .. } = &p.overlays[0].content else {
            panic!()
        };
        assert_eq!(strokes.len(), 2);
        assert_eq!(strokes[1].width, 2.);
        assert_eq!(strokes[1].points.as_slice(), [[1., 0.], [2., 2.]]);
        app.save()?;
        app.close_document(app.active.unwrap())?;
        app.load_path(&folder)?;
        let p = app.project().unwrap();
        assert_eq!(p.overlays.len(), 2);
        assert_eq!(p.presets[0].order, [1, 3, 2]);
        let Content::Drawing { strokes, .. } = &p.overlays[0].content else {
            panic!()
        };
        assert_eq!(strokes.len(), 2);
        assert_eq!(strokes[1].color, [1, 2, 3, 255]);
        Ok(())
    }

    #[test]
    fn preset_names_are_portable_and_user_files_survive_regeneration() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = session(dir.path())?;
        let source = app.skin().unwrap().path.clone();
        app.create_project(&source)?;
        let folder = app.skin().unwrap().path.clone();
        let presets = folder.join("presets");
        let user_file = presets.join("Winter.png");
        fs::write(&user_file, b"unrelated")?;
        let id = app.active.unwrap();
        app.editor.edit_project(id, |p| {
            for name in ["Winter", "winter", "A/B", "A:B", "CON", "../escape"] {
                p.presets.push(p.preset(name.into()));
            }
        })?;
        app.save()?;
        let generated = presets.join("Winter (2).png");
        assert!(generated.is_file());
        assert!(!folder.join("escape.png").exists());
        let (data, _, _) = read(&folder, ReadMode::Open)?;
        assert_eq!(data.preset_files.len(), 6);
        for path in data.preset_files.keys() {
            assert!(path.starts_with("presets/") && folder.join(path).is_file());
        }
        fs::write(&generated, b"hand edited")?;
        app.save()?;
        assert_eq!(fs::read_dir(&presets)?.count(), 8);
        app.editor.edit_project(id, |p| p.presets.clear())?;
        app.save()?;
        assert_eq!(fs::read_dir(&presets)?.count(), 2);
        assert_eq!(fs::read(user_file)?, b"unrelated");
        assert_eq!(fs::read(generated)?, b"hand edited");
        Ok(())
    }

    #[test]
    fn internal_exports_stay_out_of_the_project_and_library() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = session(dir.path())?;
        let source = app.skin().unwrap().path.clone();
        assert_eq!(app.save_as_directory(), source.parent().unwrap());
        app.create_project(&source)?;
        let folder = app.skin().unwrap().path.clone();
        let id = app.active.unwrap();
        let exports = folder.join("export");
        assert!(exports.is_dir());
        assert_eq!(app.save_as_directory(), exports);
        let png = exports.join("final.png");
        let metadata = fs::read(folder.join(PROJECT_FILE))?;
        app.editor.edit_project(id, |p| p.toggle(0))?;
        let version = app.library_version;
        app.save_as(&png)?;
        assert_eq!(app.library_version, version);
        assert_eq!(app.active, Some(id));
        assert!(app.dirty(id));
        assert_eq!(&decode_png(&fs::read(&png)?)?, app.image().unwrap());
        assert_eq!(fs::read(folder.join(PROJECT_FILE))?, metadata);
        assert!(!library::visible_library_entry(app.primary_library(), &png));
        assert!(app.save_as(&folder.join("final.png")).is_err());
        assert!(app.save_as(&exports.join("bad.jpg")).is_err());
        fs::write(&png, b"edited outside the app")?;
        fs::write(exports.join("notes.txt"), b"keep me")?;
        app.save()?;
        app.close_document(id)?;
        app.load_path(&folder)?;
        app.refresh()?;
        assert!(app.cached_model(&png).is_none());
        assert_eq!(library::scan(app.primary_library())?.len(), 2);
        assert_eq!(fs::read(&png)?, b"edited outside the app");
        assert_eq!(fs::read(exports.join("notes.txt"))?, b"keep me");

        // A regular library folder called export is still a normal destination.
        let other = app.primary_library().join("export");
        fs::create_dir(&other)?;
        let external = other.join("external.png");
        app.save_as(&external)?;
        assert!(app.cached_model(&external).is_some());
        assert!(library::visible_library_entry(
            app.primary_library(),
            &external
        ));
        Ok(())
    }

    #[test]
    fn legacy_references_migrate_only_on_successful_save() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = session(dir.path())?;
        let folder = app.primary_library().join("Legacy");
        fs::create_dir(&folder)?;
        let png = library::STARTER_SKIN;
        let hash = format!("{:x}", Sha256::digest(png));
        let layer = format!("layer-001-{}.png", &hash[..16]);
        let reference = format!("reference-002-{}.png", &hash[..16]);
        fs::write(folder.join(&layer), png)?;
        let original = folder.join(&reference);
        fs::write(&original, png)?;
        let mut project = Project::new("Base".into(), decode_png(png)?);
        project.overlays.push(Overlay {
            visible: true,
            position: [1.2, 0.],
            scale: 1.,
            content: Content::Reference {
                id: 2,
                name: "Палитра".into(),
                image: Arc::new(decode_png(png)?),
            },
        });
        let manifest = folder.join(PROJECT_FILE);
        let legacy = serde_json::to_vec_pretty(&Manifest {
            version: 1,
            model: "Players/Steve".into(),
            files: BTreeMap::from([(1, layer.clone()), (2, reference)]),
            preset_files: BTreeMap::new(),
            project,
        })?;
        fs::write(&manifest, &legacy)?;
        app.load_path(&folder)?;
        let refs = folder.join(REFERENCES);
        assert!(!refs.exists());
        assert_eq!(fs::read(&manifest)?, legacy);

        fs::write(&refs, b"occupied")?;
        assert!(app.save().is_err());
        assert_eq!(fs::read(&refs)?, b"occupied");
        assert_eq!(fs::read(&manifest)?, legacy);
        assert_eq!(fs::read(&original)?, png);
        fs::rename(&refs, folder.join("unrelated"))?;

        app.save()?;
        assert!(!original.exists());
        let (data, _, _) = read(&folder, ReadMode::Open)?;
        assert_eq!(data.version, FORMAT_VERSION);
        assert_eq!(data.files[&1], layer);
        assert!(data.files[&2].starts_with("references/Палитра-002-"));
        assert_eq!(fs::read(folder.join(&data.files[&2]))?, png);
        let migrated = fs::read(&manifest)?;
        app.save()?;
        assert_eq!(fs::read(&manifest)?, migrated);
        Ok(())
    }

    #[test]
    fn same_name_references_are_independent_and_cleanup_preserves_other_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = session(dir.path())?;
        let source = app.skin().unwrap().path.clone();
        app.create_project(&source)?;
        let folder = app.skin().unwrap().path.clone();
        assert!(!folder.join(REFERENCES).exists());
        app.add_project_images(&folder, &[source.clone(), source], true)?;
        app.save()?;
        let (data, _, _) = read(&folder, ReadMode::Open)?;
        let first = folder.join(&data.files[&2]);
        let second = folder.join(&data.files[&3]);
        assert_ne!(first, second);
        let other = folder.join(REFERENCES).join("personal.png");
        fs::copy(&first, &other)?;
        app.editor.edit_project(app.active.unwrap(), |p| {
            p.overlays.remove(0);
        })?;
        app.save()?;
        assert!(!first.exists());
        assert_eq!(fs::read(&other)?, fs::read(&second)?);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn linked_output_directories_cannot_redirect_project_writes() -> Result<()> {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir()?;
        let outside = tempfile::tempdir()?;
        let mut app = session(dir.path())?;
        let source = app.skin().unwrap().path.clone();
        app.create_project(&source)?;
        let folder = app.skin().unwrap().path.clone();
        let exports = folder.join("export");
        fs::remove_dir(&exports)?;
        symlink(outside.path(), &exports)?;
        assert_ne!(app.save_as_directory(), exports);
        assert!(app.save_as(&exports.join("final.png")).is_err());
        app.save()?;

        let presets = folder.join("presets");
        fs::remove_dir(&presets)?;
        symlink(outside.path(), &presets)?;
        let manifest = fs::read(folder.join(PROJECT_FILE))?;
        app.editor.edit_project(app.active.unwrap(), |p| {
            p.presets.push(p.preset("Example".into()));
        })?;
        assert!(app.save().is_err());
        assert_eq!(fs::read(folder.join(PROJECT_FILE))?, manifest);
        assert_eq!(fs::read_dir(outside.path())?.count(), 0);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn references_cannot_follow_a_link_out_of_the_project() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let outside = tempfile::tempdir()?;
        let mut app = session(dir.path())?;
        let source = app.skin().unwrap().path.clone();
        app.create_project(&source)?;
        let folder = app.skin().unwrap().path.clone();
        app.add_project_images(&folder, &[source], true)?;
        std::os::unix::fs::symlink(outside.path(), folder.join(REFERENCES))?;
        assert!(app.save().is_err());
        assert_eq!(fs::read_dir(outside.path())?.count(), 0);
        assert!(read(&folder, ReadMode::Open)?.0.project.overlays.is_empty());
        Ok(())
    }

    #[test]
    fn project_keeps_unsaved_source_and_replays_model_and_layer_resizes() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = session(dir.path())?;
        let source = app.skin().unwrap().path.clone();
        let original = fs::read(&source)?;
        let source_id = app.active.unwrap();
        let brush = PaintOptions {
            color: [14, 150, 83, 255],
            ..Default::default()
        };
        app.editor.begin(source_id);
        app.editor.paint(1, 1, &brush);
        app.create_project(&source)?;
        let folder = app.skin().unwrap().path.clone();
        let id = app.active.unwrap();
        assert_ne!(source_id, id);
        assert!(app.dirty(source_id));
        assert_eq!(app.image().unwrap().get_pixel(1, 1).0, brush.color);
        let initial = app.image().unwrap().dimensions();
        let model = app.skin().unwrap().model.clone();
        app.add_project_images(&folder, std::slice::from_ref(&source), false)?;
        app.apply_resize(id, 128, 64, ResizeMode::Canvas, Some("Players/Cape"))?;
        assert_eq!(app.skin().unwrap().model, "Players/Cape");
        app.save()?;
        app.undo()?;
        assert_eq!(app.skin().unwrap().model, model);
        assert_eq!(app.image().unwrap().dimensions(), initial);
        app.redo()?;
        assert!(!app.dirty(id));
        app.close_document(id)?;
        app.load_path(&folder)?;
        assert_eq!(app.skin().unwrap().model, "Players/Cape");
        assert!(
            app.project()
                .unwrap()
                .layers
                .iter()
                .all(|l| l.pixels.dimensions() == (128, 64))
        );
        assert_eq!(fs::read(&source)?, original);
        Ok(())
    }

    #[test]
    fn failed_drop_and_conflicting_saves_do_not_replace_work() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = session(dir.path())?;
        let source = app.skin().unwrap().path.clone();
        app.create_project(&source)?;
        let folder = app.skin().unwrap().path.clone();
        let id = app.active.unwrap();
        let bad = dir.path().join("wrong.png");
        fs::write(&bad, encode_png(&RgbaImage::new(24, 32))?)?;
        let dims = app.image().unwrap().dimensions();
        let error = app
            .add_project_images(&folder, &[source.clone(), bad], false)
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains(&format!("{} × {}", dims.0, dims.1))
        );
        assert_eq!(app.project().unwrap().layers.len(), 1);
        assert!(!app.dirty(id));
        app.editor.begin(id);
        app.editor.paint(0, 0, &PaintOptions::default());
        app.editor.end();
        let (data, _, _) = read(&folder, ReadMode::Open)?;
        let file = folder.join(&data.files[&1]);
        fs::write(&file, b"external edit")?;
        let files = fs::read_dir(&folder)?.count();
        assert!(app.save().is_err());
        assert_eq!(files, fs::read_dir(&folder)?.count());
        assert!(app.dirty(id));
        assert_eq!(fs::read(file)?, b"external edit");
        app.create_project(&source)?;
        assert_ne!(app.skin().unwrap().path, folder);
        let manifest = folder.join(PROJECT_FILE);
        let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&manifest)?)?;
        data["files"]["1"] = "../Steve.png".into();
        fs::write(&manifest, serde_json::to_vec(&data)?)?;
        assert!(thumbnail(&folder).is_err());
        Ok(())
    }
}
