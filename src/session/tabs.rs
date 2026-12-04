use super::*;

#[derive(Clone, Copy)]
pub(crate) enum CloseTabs {
    This,
    Others,
    ToRight,
    Saved,
    All,
}

impl Session {
    pub(crate) fn preview_tab(&self) -> Option<DocId> {
        self.preview.filter(|&id| {
            self.editor
                .document(id)
                .is_some_and(|doc| !doc.edited_since_open())
        })
    }

    pub(crate) fn set_preview_tabs(&mut self, enabled: bool) {
        self.settings.preview_skin_tabs = enabled;
        if !enabled {
            self.preview = None;
        }
    }

    pub(crate) fn keep_tab(&mut self, id: DocId) {
        if self.preview == Some(id) {
            self.preview = None;
        }
    }

    pub(crate) fn toggle_pin(&mut self, id: DocId) {
        if let Some(file) = self.documents.get_mut(&id) {
            file.pinned = !file.pinned;
            self.keep_tab(id);
        }
    }

    pub(crate) fn preview_path(&mut self, path: &Path) -> Result<()> {
        if !self.settings.preview_skin_tabs {
            return self.load_path(path);
        }
        let (id, opened) = self.find_or_open(path)?;
        self.activate(id)?;
        if opened {
            // A player or cape still in a workspace slot stays available for editing.
            if let Some(old) = self.preview_tab()
                && self.skin_slot != Some(old)
                && self.cape_slot != Some(old)
            {
                self.close_document(old)?;
            }
            self.preview = Some(id);
        }
        Ok(())
    }

    pub(crate) fn tab_ids(&self) -> Vec<DocId> {
        let mut ids: Vec<_> = self
            .documents
            .iter()
            .filter_map(|(&id, file)| (!file.read_only).then_some(id))
            .collect();
        ids.sort_by_key(|&id| (!self.documents[&id].pinned, id));
        ids
    }

    pub(crate) fn close_documents(&mut self, ids: &[DocId]) -> Result<()> {
        ids.iter().try_for_each(|&id| self.close_document(id))
    }

    pub(crate) fn tabs_to_close(&self, tab: DocId, action: CloseTabs) -> Vec<DocId> {
        let ids = self.tab_ids();
        let Some(at) = ids.iter().position(|&id| id == tab) else {
            return Vec::new();
        };
        ids.into_iter()
            .enumerate()
            .filter_map(|(index, id)| {
                let close = match action {
                    CloseTabs::This => id == tab,
                    _ if self.documents[&id].pinned => false,
                    CloseTabs::Others => id != tab,
                    CloseTabs::ToRight => index > at,
                    CloseTabs::Saved => !self.dirty(id),
                    CloseTabs::All => true,
                };
                close.then_some(id)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcskin_editor::PaintOptions;

    fn library(dir: &Path) -> Result<Session> {
        Session::at(AppPaths {
            settings: dir.join("settings.json"),
            database: dir.join("data/library.sqlite3"),
            skins: dir.join("skins"),
        })
    }

    fn skin(app: &Session, name: &str) -> Result<PathBuf> {
        let path = app.primary_library().join(name);
        fs::write(&path, library::STARTER_SKIN)?;
        Ok(path)
    }

    #[test]
    fn preview_replaces_only_an_unedited_preview() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = library(dir.path())?;
        let first = app.active.unwrap();
        let second = skin(&app, "second.png")?;
        let third = skin(&app, "third.png")?;
        assert_eq!(app.preview_tab(), Some(first));
        app.preview_path(&second)?;
        let edited = app.active.unwrap();
        assert_eq!(app.tab_ids(), vec![edited]);
        app.editor.begin(edited);
        app.editor.paint(
            0,
            0,
            &PaintOptions {
                color: [201, 37, 73, 255],
                ..Default::default()
            },
        );
        assert_eq!(app.preview_tab(), None);
        app.undo()?;
        assert!(!app.dirty(edited));
        app.preview_path(&third)?;
        let preview = app.active.unwrap();
        assert_eq!(app.tab_ids(), vec![edited, preview]);
        app.load_path(&third)?;
        app.preview_path(&second)?;
        assert_eq!(app.active, Some(edited));
        assert_eq!(app.preview_tab(), None);
        assert_eq!(app.tab_ids(), vec![edited, preview]);
        Ok(())
    }

    #[test]
    fn resizing_and_editing_a_model_keep_preview_tabs_after_the_automatic_save() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = library(dir.path())?;
        let resized = app.active.unwrap();
        app.resize(128, 128, ResizeMode::Scale)?;
        assert!(!app.dirty(resized));
        let other = skin(&app, "other.png")?;
        app.preview_path(&other)?;
        let reassigned = app.active.unwrap();
        assert_eq!(app.tab_ids(), vec![resized, reassigned]);
        let model = if app.skin().unwrap().model == "Players/Alex" {
            "Players/Steve"
        } else {
            "Players/Alex"
        };
        app.set_model(model)?;
        assert!(!app.dirty(reassigned));
        assert_eq!(app.preview_tab(), None);
        Ok(())
    }

    #[test]
    fn pinning_and_bulk_close_follow_display_order_and_preserve_pins() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = library(dir.path())?;
        let first = app.active.unwrap();
        app.keep_tab(first);
        let pinned = skin(&app, "pinned.png")?;
        app.preview_path(&pinned)?;
        let pin = app.active.unwrap();
        app.toggle_pin(pin);
        let other = skin(&app, "other.png")?;
        app.preview_path(&other)?;
        let last = app.active.unwrap();
        app.editor.begin(last);
        app.editor.paint(
            0,
            0,
            &PaintOptions {
                color: [79, 119, 173, 255],
                ..Default::default()
            },
        );
        app.editor.end();
        assert_eq!(app.tab_ids(), vec![pin, first, last]);
        assert_eq!(app.tabs_to_close(pin, CloseTabs::This), vec![pin]);
        assert_eq!(app.tabs_to_close(first, CloseTabs::Others), vec![last]);
        assert_eq!(app.tabs_to_close(first, CloseTabs::ToRight), vec![last]);
        assert_eq!(app.tabs_to_close(last, CloseTabs::Saved), vec![first]);
        let unpinned = app.tabs_to_close(last, CloseTabs::All);
        assert_eq!(unpinned, vec![first, last]);
        app.close_documents(&unpinned)?;
        assert_eq!(app.active, Some(pin));
        Ok(())
    }

    #[test]
    fn disabling_preview_commits_current_tab_and_opens_permanent_tabs() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = library(dir.path())?;
        let initial = app.active.unwrap();
        app.set_preview_tabs(false);
        let other = skin(&app, "other.png")?;
        app.preview_path(&other)?;
        assert_eq!(app.preview_tab(), None);
        let permanent = app.active.unwrap();
        app.persist_settings()?;
        assert!(!Settings::load(&app.paths.settings)?.preview_skin_tabs);
        app.set_preview_tabs(true);
        let third = skin(&app, "third.png")?;
        app.preview_path(&third)?;
        let preview = app.active.unwrap();
        assert_eq!(app.tab_ids(), vec![initial, permanent, preview]);
        assert!(
            app.preview_path(&other.with_file_name("missing.png"))
                .is_err()
        );
        assert_eq!(app.preview_tab(), Some(preview));
        Ok(())
    }
}
