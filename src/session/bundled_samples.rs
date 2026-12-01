use super::{
    AppPaths, Settings,
    asset_files::{asset_paths, copy_asset},
};
use anyhow::{Context, Result};
use mcskin_editor::Palette;
use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
};

const PALETTES: &[&str] = &["swtch", "gpl", "gimp", "act", "aco"];
const LICENSE: &str = "samples license.txt";

/// Discover only an actual Full distribution next to the executable. Launch
/// directories, user imports and source checkouts never implicitly seed a library.
pub(super) fn location(executable: &Path) -> Option<PathBuf> {
    let bin = executable.parent()?;
    let contents = bin.parent();
    let in_bundle = bin.file_name() == Some(OsStr::new("MacOS"))
        && contents.and_then(Path::file_name) == Some(OsStr::new("Contents"))
        && contents.and_then(Path::parent).and_then(Path::extension) == Some(OsStr::new("app"));
    let extras = if in_bundle {
        contents?.join("Resources/extras")
    } else {
        bin.join("extras")
    };
    (extras.join("Skins").is_dir()
        && extras.join("Swatches").is_dir()
        && extras.join(LICENSE).is_file())
    .then_some(extras)
}

pub(super) fn install(paths: &AppPaths, extras: &Path, settings: &mut Settings) -> Result<()> {
    // Serialize first launch across editor processes. Reload the settings after
    // taking the lock so the second instance observes the completed import.
    let config = paths
        .settings
        .parent()
        .context("Missing configuration directory")?;
    fs::create_dir_all(config)?;
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(config.join("samples.lock"))?;
    lock.lock()?;
    let mut next = Settings::load(&paths.settings)?;
    if !next.sample_pack_installed {
        let default_library = next.skin_directories.is_empty();
        if default_library {
            mcskin_library::seed_library(&paths.skins)?;
        } else {
            fs::create_dir_all(&paths.skins)?;
        }
        let samples = paths.skins.join("Samples");
        let source = extras.join("Skins");
        for file in asset_paths(&source, &["png"])? {
            copy_asset(
                &file,
                &samples.join(file.strip_prefix(&source)?),
                &paths.skins,
            )?;
        }
        copy_asset(&extras.join(LICENSE), &samples.join(LICENSE), &paths.skins)?;

        if default_library {
            let starter = paths.skins.join("Steve.png");
            if next.last_skin.is_none() && starter.is_file() {
                next.last_skin = Some(dunce::canonicalize(starter)?);
            }
        } else {
            let samples = dunce::canonicalize(samples)?;
            if !next
                .skin_directories
                .iter()
                .any(|root| dunce::canonicalize(root).is_ok_and(|r| samples.starts_with(r)))
            {
                next.skin_directories.push(samples);
            }
        }
        for file in asset_paths(&extras.join("Swatches"), PALETTES)? {
            let name = file
                .file_stem()
                .context("Missing palette name")?
                .to_string_lossy()
                .into_owned();
            if next.swatch_palette == name || next.saved_palettes.contains_key(&name) {
                continue;
            }
            let ext = file.extension().and_then(OsStr::to_str).unwrap_or("");
            let palette = Palette::decode(ext, &fs::read(&file)?)
                .with_context(|| format!("Loading {}", file.display()))?;
            let entries = palette.colors.into_iter().map(|s| (s.color, s.name));
            if name == "Quick Picks" && next.swatch_palette.is_empty() {
                next.swatch_palette = name;
                if next.swatches.is_empty() {
                    (next.swatches, next.swatch_names) = entries.unzip();
                }
            } else {
                next.saved_palettes.insert(name, entries.collect());
            }
        }
        // Commit the import flag, attached roots and palette values together.
        // A partial run can safely retry. Individual file creations never replace data.
        next.sample_pack_installed = true;
        next.save(&paths.settings)?;
    }
    *settings = next;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resources() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("extras")
    }

    #[test]
    fn first_full_launch_seeds_every_sample_without_replacing_changes_or_recreating_deletions()
    -> Result<()> {
        let dir = tempfile::tempdir()?;
        let paths = AppPaths {
            settings: dir.path().join("config/settings.json"),
            database: dir.path().join("library.db"),
            skins: dir.path().join("Skins"),
        };
        let entries = asset_paths(&resources().join("Skins"), &["png"])?;
        assert_eq!(entries.len(), 93);
        let sample = |index: usize| {
            paths.skins.join("Samples").join(
                entries[index]
                    .strip_prefix(resources().join("Skins"))
                    .unwrap(),
            )
        };
        let edited = sample(0);
        fs::create_dir_all(edited.parent().unwrap())?;
        fs::write(&edited, mcskin_library::STARTER_SKIN)?;
        let custom = dir.path().join("My Skins");
        fs::create_dir(&custom)?;
        let mut settings = Settings::default();
        settings
            .skin_directories
            .push(dunce::canonicalize(&custom)?);
        settings.saved_palettes.insert(
            "Skin Colors".into(),
            vec![([1, 2, 3, 255], "My color".into())],
        );
        settings.save(&paths.settings)?;

        install(&paths, &resources(), &mut settings)?;
        assert_eq!(
            asset_paths(&paths.skins.join("Samples"), &["png"])?.len(),
            93
        );
        assert_eq!(fs::read(&edited)?, mcskin_library::STARTER_SKIN);
        assert_eq!(settings.saved_palettes.len() + 1, 18);
        assert_eq!(settings.swatch_palette, "Quick Picks");
        assert_eq!(settings.saved_palettes["Skin Colors"][0].1, "My color");
        assert_eq!(settings.saved_palettes["DIC Color Guide"].len(), 1280);
        assert_eq!(settings.skin_directories.len(), 2);
        assert_eq!(settings.skin_directories[0], dunce::canonicalize(&custom)?);
        assert!(paths.skins.join("Samples").join(LICENSE).is_file());

        fs::remove_file(sample(1))?;
        settings.saved_palettes.remove("Windows");
        settings.skin_directories.pop();
        settings.save(&paths.settings)?;
        install(&paths, &resources(), &mut settings)?;
        assert!(!sample(1).exists());
        assert!(!settings.saved_palettes.contains_key("Windows"));
        assert_eq!(settings.skin_directories.len(), 1);
        Ok(())
    }

    #[test]
    fn macos_bundle_and_portable_layouts_only_pick_up_full_packages() -> Result<()> {
        let dir = tempfile::tempdir()?;
        for (bin, extras) in [
            ("app/ae-skin-3d", "app/extras"),
            (
                "MCSkin3D.app/Contents/MacOS/ae-skin-3d",
                "MCSkin3D.app/Contents/Resources/extras",
            ),
        ] {
            let executable = dir.path().join(bin);
            assert!(location(&executable).is_none());
            let source = dir.path().join(extras);
            fs::create_dir_all(source.join("Skins"))?;
            fs::create_dir_all(source.join("Swatches"))?;
            fs::write(source.join(LICENSE), "Sample attribution")?;
            assert_eq!(location(&executable), Some(source));
        }
        Ok(())
    }
}
