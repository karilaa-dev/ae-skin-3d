mod preferences;

use super::*;
use mcskin_editor::Palette;
use std::{
    ffi::OsStr,
    io::{self, Read},
};

use super::asset_files::{asset_paths, copy_asset, linked};

fn old_ini(path: &Path) -> Result<String> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(String::new()),
        Err(e) => return Err(e.into()),
    };
    const LIMIT: u64 = 8 * 1024 * 1024;
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= LIMIT,
        "Legacy settings.ini exceeds 8 MiB"
    );
    if let Some(raw) = bytes.strip_prefix(&[0xff, 0xfe]) {
        ensure!(raw.len() % 2 == 0, "Incomplete UTF-16 settings");
        Ok(String::from_utf16(
            &raw.as_chunks::<2>()
                .0
                .iter()
                .map(|&p| u16::from_le_bytes(p))
                .collect::<Vec<_>>(),
        )?)
    } else {
        Ok(String::from_utf8(bytes)?
            .trim_start_matches('\u{feff}')
            .to_owned())
    }
}

fn resolve(base: &Path, old_path: &str, first_root: Option<&Path>) -> Option<PathBuf> {
    let mut value = old_path.trim().trim_matches('"').replace('\\', "/");
    if value.is_empty() {
        return None;
    }
    // Treat the leading macro as a path root. Rebuilding a verbatim Windows
    // path as text with slash separators makes subsequent components literal.
    let (base, tail) = if let Some(tail) = value.strip_prefix("$(DataLocation)") {
        (base, tail.trim_start_matches('/'))
    } else if let Some(tail) = value.strip_prefix("$(DefaultSkinFolder)") {
        (first_root?, tail.trim_start_matches('/'))
    } else {
        (base, value.as_str())
    };
    value = tail.to_owned();
    // Expand only filesystem locations used by legacy libraries.
    for key in [
        "USERPROFILE",
        "HOME",
        "APPDATA",
        "LOCALAPPDATA",
        "PUBLIC",
        "HOMEDRIVE",
        "HOMEPATH",
        "OneDrive",
    ] {
        let token = format!("%{key}%");
        if value.contains(&token)
            && let Some(folder) = std::env::var_os(key)
        {
            value = value.replace(&token, &folder.to_string_lossy());
        }
    }
    let native = value.replace('/', std::path::MAIN_SEPARATOR_STR);
    if let Ok(found) = dunce::canonicalize(base.join(native)) {
        return Some(found);
    }
    // A Windows portable installation may have moved to another drive or OS.
    // Match its original installation component before rebasing the tail.
    let basename = base.file_name()?.to_str()?;
    let components: Vec<_> = value.split('/').filter(|s| !s.is_empty()).collect();
    let index = components
        .iter()
        .rposition(|part| part.eq_ignore_ascii_case(basename))?;
    let rebased = components[index + 1..]
        .iter()
        .fold(base.to_path_buf(), |p, c| p.join(c));
    dunce::canonicalize(rebased).ok()
}

impl Session {
    pub fn asset_files(&self, group: &str) -> Vec<(String, PathBuf)> {
        if !matches!(group, "Brushes" | "Overlays") {
            return Vec::new();
        }
        let Some(parent) = self.paths.database.parent() else {
            return Vec::new();
        };
        let base = parent.join(group);
        asset_paths(&base, &["png"])
            .unwrap_or_default()
            .into_iter()
            .filter_map(|path| {
                let label = path
                    .strip_prefix(&base)
                    .ok()?
                    .with_extension("")
                    .to_string_lossy()
                    .replace('\\', "/");
                Some((label, path))
            })
            .collect()
    }

    /// Attach valid existing skin roots in place, importing embedded model choices
    /// into SQLite through the same identification path as the explorer.
    pub fn import_installation(&mut self, selected: &Path) -> Result<()> {
        let installation =
            dunce::canonicalize(selected).context("Cannot open installation directory")?;
        ensure!(
            installation.join("settings.ini").is_file()
                || installation.join("Skins").is_dir()
                || installation.join("MCSkin3D.exe").is_file(),
            "Choose a folder containing an MCSkin3D installation"
        );
        let ini = old_ini(&installation.join("settings.ini"))?;
        let prefs = preferences::Legacy::parse(&ini);
        let data = self
            .paths
            .database
            .parent()
            .context("Missing data folder")?
            .to_path_buf();
        let mut next = self.settings.clone();
        let first_import = !next.imported_installations.contains(&installation);
        let mut imported = 0;
        for (group, extensions) in [
            ("Models", &["xml", "tcn"][..]),
            ("Languages", &["lang"][..]),
            ("Brushes", &["png"][..]),
            ("Overlays", &["png"][..]),
            ("Swatches", &["swtch", "gpl", "gimp", "act", "aco"][..]),
        ] {
            let source = installation.join(group);
            for path in asset_paths(&source, extensions)? {
                let target = data.join(group).join(path.strip_prefix(&source)?);
                if copy_asset(&path, &target, &data)? {
                    imported += 1;
                }
                if group == "Swatches" && !linked(&fs::symlink_metadata(&target)?) {
                    let name = path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    if name == next.swatch_palette || next.saved_palettes.contains_key(&name) {
                        continue;
                    }
                    let ext = target.extension().and_then(OsStr::to_str).unwrap_or("");
                    if let Ok(palette) = Palette::decode(ext, &fs::read(&target)?) {
                        next.saved_palettes.insert(
                            name,
                            palette
                                .colors
                                .into_iter()
                                .map(|s| (s.color, s.name))
                                .collect(),
                        );
                    }
                }
            }
        }
        let languages = Languages::load(&data.join("Languages"))?;
        let models = models::discover(&data.join("Models"))?;
        let mut missing = 0;
        let mut roots = Vec::new();
        for old in prefs
            .get("SkinDirectories")
            .unwrap_or(".\\Skins\\")
            .split(';')
            .filter(|s| !s.trim().is_empty())
        {
            if let Some(root) = resolve(&installation, old, roots.first().map(PathBuf::as_path))
                .filter(|r| r.is_dir())
            {
                if !roots.contains(&root) {
                    roots.push(root);
                }
            } else {
                missing += 1;
            }
        }
        if roots.is_empty() && installation.join("Skins").is_dir() {
            roots.push(dunce::canonicalize(installation.join("Skins"))?);
        }
        let mut library = self.library.clone();
        for root in &roots {
            if !library.contains(root) {
                library.push(root.clone());
            }
        }
        next.skin_directories = library.clone();
        if first_import {
            prefs.apply(&mut next, &languages);
            next.imported_installations.push(installation.clone());
        }
        next.save(&self.paths.settings)?;
        self.settings = next;
        self.library = library;
        self.custom_models = models;
        self.languages = languages;
        self.refresh()?;

        if first_import {
            let last = prefs.get("LastSkin").and_then(|p| {
                resolve(&installation, p, roots.first().map(PathBuf::as_path))
                    .or_else(|| roots.iter().find_map(|root| resolve(root, p, None)))
            });
            if let Some(path) = last.filter(|p| {
                roots
                    .iter()
                    .any(|root| library::visible_library_entry(root, p))
                    && p.is_file()
            }) {
                self.load_path(&path)?;
                self.persist_settings()?;
            }
        }
        self.status = format!(
            "Imported {imported} assets and attached {} skin folders.",
            roots.len()
        );
        if missing > 0 {
            self.status.push_str(&format!(
                " {missing} old folder paths could not be located."
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_import_restores_custom_model_and_preserves_native_edits_on_retry() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let root = dunce::canonicalize(folder.path())?;
        let native = root.join("native");
        let old = root.join("MCSkin3D");
        for dir in [
            "Skins",
            "Personal",
            "Models/Animals",
            "Swatches",
            "Languages",
            "Brushes/Favorites",
            "Overlays",
        ] {
            fs::create_dir_all(old.join(dir))?;
        }
        fs::write(
            old.join("settings.ini"),
            r#"[GlobalSettings]
SkinDirectories=$(DataLocation)\Skins\;.\Personal
LastSkin=$(DefaultSkinFolder)\Example.png
Grass=False
PreviewLightLevel=7
NoiseSaturation=0.43
DarkenLightenIncremental=True
LanguageFile=xy
ShortcutKeys=T_TOOL_ERASER=X+Shift, Control
LastPassword=should-never-be-imported
LastUsername=private-legacy-username
"#,
        )?;
        let model = include_str!("../../crates/renderer/assets/Models/Players/Steve.xml")
            .replace("<Name>Steve</Name>", "<Name>Kitten</Name>");
        fs::write(old.join("Models/Animals/renamed.xml"), model)?;
        fs::write(
            old.join("Swatches/custom.gpl"),
            "GIMP Palette\n1 2 3 Named color\n",
        )?;
        fs::write(
            old.join("Languages/custom.lang"),
            "MCSkin3D Language File\n#Name=Test language\n#Culture=xy\n",
        )?;
        fs::write(
            old.join("Brushes/Favorites/Star.png"),
            library::STARTER_SKIN,
        )?;
        fs::write(old.join("Overlays/Outline.png"), library::STARTER_SKIN)?;
        let mut legacy = library::STARTER_SKIN.to_vec();
        // Legacy writers appended a tEXt Model chunk after IEND.
        let value = b"Model\0Animals/Kitten";
        legacy.extend_from_slice(&(value.len() as u32).to_be_bytes());
        legacy.extend_from_slice(b"tEXt");
        legacy.extend_from_slice(value);
        legacy.extend_from_slice(&0x20a4588eu32.to_be_bytes());
        let path = old.join("Skins/Example.png");
        fs::write(&path, &legacy)?;
        let paths = AppPaths {
            settings: native.join("settings.json"),
            database: native.join("library.db"),
            skins: native.join("Skins"),
        };
        let mut app = Session::at(paths.clone())?;
        app.import_installation(&old)?;
        assert_eq!(app.skin().unwrap().path, path);
        assert_eq!(app.skin().unwrap().model, "Animals/Kitten");
        assert_eq!(app.model("Animals/Kitten")?.name, "Kitten");
        assert_eq!(app.settings.language, "Test language");
        assert_eq!(app.settings.shortcuts["Eraser"], "mod-shift-x");
        assert_eq!(app.settings.light_level, 7);
        assert_eq!(app.settings.noise_saturation, 0.43);
        assert!(app.settings.darken_lighten_incremental);
        assert_eq!(app.asset_files("Brushes")[0].0, "Favorites/Star");
        assert_eq!(app.settings.saved_palettes["custom"][0].0, [1, 2, 3, 255]);
        assert_eq!(fs::read(&path)?, legacy);
        let json = fs::read_to_string(&paths.settings)?;
        assert!(
            !json.contains("should-never-be-imported") && !json.contains("private-legacy-username")
        );
        let existing = native.join("Overlays/Outline.png");
        fs::write(&existing, b"my newer overlay")?;
        app.settings.grass = true;
        app.import_installation(&old)?;
        assert!(app.settings.grass);
        assert_eq!(app.library.len(), 3);
        assert_eq!(fs::read(&existing)?, b"my newer overlay");
        drop(app);
        let reopened = Session::at(paths)?;
        assert_eq!(reopened.skin().unwrap().model, "Animals/Kitten");
        assert_eq!(reopened.model("Animals/Kitten")?.name, "Kitten");
        Ok(())
    }
}
