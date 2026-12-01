use anyhow::{Context, Result};
use mcskin_storage::{AppPaths, Settings};
use std::{fs, path::Path};

pub(crate) struct SessionSetup {
    pub(crate) paths: AppPaths,
    pub(super) settings: Settings,
}

impl SessionSetup {
    pub(crate) fn read(paths: AppPaths) -> Result<Self> {
        let mut settings = Settings::load(&paths.settings)?;
        // Earlier versions used this existing library without recording it in settings.
        if settings.skin_directories.is_empty() && paths.skins.is_dir() {
            settings
                .skin_directories
                .push(dunce::canonicalize(&paths.skins)?);
        }
        Ok(Self { paths, settings })
    }

    pub(crate) fn needs_library(&self) -> bool {
        self.settings.skin_directories.is_empty()
    }

    pub(crate) fn choose(paths: AppPaths, folder: &Path) -> Result<Self> {
        let folder =
            dunce::canonicalize(folder).with_context(|| format!("Opening {}", folder.display()))?;
        fs::read_dir(&folder).with_context(|| format!("Reading {}", folder.display()))?;
        let directory = paths
            .settings
            .parent()
            .context("Missing settings directory")?;
        fs::create_dir_all(directory)?;
        // Two instances can show the first-run picker at once. Keep the first saved choice.
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join("library-setup.lock"))?;
        lock.lock()?;
        let mut settings = Settings::load(&paths.settings)?;
        if settings.skin_directories.is_empty() {
            settings.skin_directories.push(folder);
            settings.save(&paths.settings)?;
        }
        Ok(Self { paths, settings })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Session;

    fn paths(dir: &Path) -> AppPaths {
        AppPaths {
            settings: dir.join("config/settings.json"),
            database: dir.join("data/library.sqlite3"),
            skins: dir.join("data/Skins"),
        }
    }

    #[test]
    fn first_run_waits_for_an_existing_folder_and_remembers_an_empty_choice() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let paths = paths(directory.path());
        let setup = SessionSetup::read(paths.clone())?;
        assert!(setup.needs_library());
        assert!(Session::from_setup(setup, |_| {}).is_err());
        let folder = directory.path().join("My skin library");
        assert!(SessionSetup::choose(paths.clone(), &folder).is_err());
        assert!(!paths.settings.exists() && !paths.skins.exists() && !paths.database.exists());
        fs::create_dir(&folder)?;
        let chosen = SessionSetup::choose(paths.clone(), &folder)?;
        let session = Session::from_setup(chosen, |_| {})?;
        assert!(session.skin().is_none());
        assert_eq!(session.library, [dunce::canonicalize(&folder)?]);
        assert_eq!(session.primary_library(), dunce::canonicalize(&folder)?);
        assert_eq!(fs::read_dir(&folder)?.count(), 0);
        assert!(!paths.skins.exists());
        let other = directory.path().join("another");
        fs::create_dir(&other)?;
        let second = SessionSetup::choose(paths.clone(), &other)?;
        assert_eq!(second.settings.skin_directories, session.library);
        assert_eq!(
            SessionSetup::read(paths)?.settings.skin_directories,
            session.library
        );
        Ok(())
    }

    #[test]
    fn chosen_library_opens_existing_skins_and_legacy_roots_survive_upgrade() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let paths = paths(directory.path());
        let folder = directory.path().join("Skin library");
        fs::create_dir(&folder)?;
        let skin = folder.join("Existing skin.png");
        fs::write(&skin, mcskin_library::STARTER_SKIN)?;
        let chosen = SessionSetup::choose(paths.clone(), &folder)?;
        let session = Session::from_setup(chosen, |_| {})?;
        assert_eq!(session.skin().unwrap().path, dunce::canonicalize(skin)?);
        fs::create_dir_all(&paths.skins)?;
        assert_eq!(
            SessionSetup::read(paths.clone())?.settings.skin_directories,
            session.library
        );
        Settings::default().save(&paths.settings)?;
        let legacy = SessionSetup::read(paths.clone())?;
        assert_eq!(
            legacy.settings.skin_directories,
            [dunce::canonicalize(&paths.skins)?]
        );
        assert_eq!(fs::read_dir(&paths.skins)?.count(), 0);
        Ok(())
    }
}
