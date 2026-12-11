use super::Session;
use crate::watch::Changes;

impl Session {
    pub(crate) fn apply_index(&mut self, changes: Changes) {
        if changes.reset {
            self.indexed.clear();
        }
        // A delayed removal can arrive after a new PNG has taken its place.
        for removed in changes.removed {
            let vanished: Vec<_> = self
                .indexed
                .range(removed.clone()..)
                .take_while(|(p, _)| p.starts_with(&removed))
                .filter(|(p, _)| !p.is_file() && !mcskin_library::is_project(p))
                .map(|(p, _)| p.clone())
                .collect();
            for path in vanished {
                self.indexed.remove(&path);
            }
        }
        self.indexed.extend(changes.projects);
        let active_database_id = self.skin().and_then(|doc| doc.database_id);
        for (path, id, mut model) in changes.records {
            if let Some(doc) = self
                .documents
                .values_mut()
                .find(|doc| doc.database_id == Some(id))
            {
                // A save/selection may have changed the model while the worker queued a batch.
                model.clone_from(&doc.model);
                if doc.path != path
                    && self
                        .db
                        .cached(&path)
                        .is_ok_and(|row| row.is_some_and(|row| row.0 == id))
                {
                    doc.path.clone_from(&path);
                    if active_database_id == Some(id) {
                        self.settings.last_skin = Some(path.clone());
                    }
                }
            }
            self.indexed.insert(path, model);
        }
        // Explicitly opened skins can live outside every explorer root.
        for file in self.documents.values().filter(|f| !f.read_only) {
            if (file.database_id.is_none() && mcskin_library::is_project(&file.path))
                || self
                    .db
                    .cached(&file.path)
                    .is_ok_and(|row| row.is_some_and(|row| Some(row.0) == file.database_id))
            {
                self.indexed.insert(file.path.clone(), file.model.clone());
            }
        }
        self.library_version += 1;
        self.indexed_version = Some(self.library_version);
        if let Some(error) = changes.error {
            self.status = error;
        }
    }
}
