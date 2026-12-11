use anyhow::Result;
use mcskin_storage::MetadataDb;
use notify::{Config, Event, EventKind, PollWatcher, RecursiveMode, Watcher};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(crate) struct Changes {
    pub roots: Vec<PathBuf>,
    pub reset: bool,
    pub removed: Vec<PathBuf>,
    pub projects: Vec<(PathBuf, String)>,
    pub records: Vec<(PathBuf, i64, String)>,
    pub error: Option<String>,
    pub(super) changed: bool,
}

pub(super) enum Command {
    Roots(Vec<PathBuf>),
    Event(notify::Result<Event>),
    Stop,
}

struct Index {
    db: MetadataDb,
    roots: Vec<PathBuf>,
    entries: BTreeSet<PathBuf>,
}

impl Index {
    fn scan(&mut self, path: &Path, out: &mut Changes, alive: &AtomicBool) {
        let visible = self
            .roots
            .iter()
            .any(|root| mcskin_library::visible_library_entry(root, path));
        if !visible {
            if self.entries.remove(path) {
                let descendants: Vec<_> = self
                    .entries
                    .range(path.to_owned()..)
                    .take_while(|p| p.starts_with(path))
                    .cloned()
                    .collect();
                for removed in descendants {
                    self.entries.remove(&removed);
                }
                out.removed.push(path.to_owned());
                out.changed = true;
            }
            return;
        }
        let file = path.is_file();
        if file || mcskin_library::is_project(path) {
            // A directory called e.g. pack.png can be replaced by a file in one event burst.
            let descendants: Vec<_> = self
                .entries
                .range(path.to_owned()..)
                .take_while(|p| p.starts_with(path))
                .filter(|p| p.as_path() != path)
                .cloned()
                .collect();
            for removed in descendants {
                self.entries.remove(&removed);
                out.removed.push(removed);
            }
            self.index_file(path.to_owned(), !file, out);
            return;
        }
        let children = match mcskin_library::scan(path) {
            Ok(found) => found,
            Err(error) => {
                out.error = Some(format!("{}: {error}", path.display()));
                return;
            }
        };
        let mut fresh = BTreeSet::from([path.to_owned()]);
        for child in children {
            if !alive.load(Ordering::Acquire) {
                return;
            }
            fresh.insert(child.path.clone());
            if !child.is_dir {
                self.index_file(child.path, child.is_project, out);
            }
        }
        self.entries.retain(|entry| {
            if entry.starts_with(path) && !fresh.contains(entry) {
                out.removed.push(entry.clone());
                false
            } else {
                true
            }
        });
        self.entries.extend(fresh);
        out.changed = true;
    }

    fn index_file(&mut self, path: PathBuf, project: bool, out: &mut Changes) {
        if project {
            if let Ok(model) = crate::session::projects::model(&path) {
                out.projects.push((path.clone(), model));
            }
        } else {
            match self.db.identify_cached(&path) {
                Ok((id, model)) => out.records.push((path.clone(), id, model)),
                Err(error) => out.error = Some(format!("{}: {error:#}", path.display())),
            }
        }
        self.entries.insert(path);
        out.changed = true;
    }
}

struct Backend {
    watcher: Box<dyn Watcher>,
    watching: BTreeMap<PathBuf, RecursiveMode>,
}

impl Backend {
    fn new(commands: mpsc::Sender<Command>) -> Result<Self> {
        let notify = move |event: notify::Result<Event>| {
            // Reading PNGs must not generate another round of indexing.
            if matches!(&event, Ok(e) if matches!(e.kind, EventKind::Access(kind) if kind != notify::event::AccessKind::Close(notify::event::AccessMode::Write)))
            {
                return;
            }
            let _ = commands.send(Command::Event(event));
        };
        let watcher: Box<dyn Watcher> = match notify::recommended_watcher(notify.clone()) {
            Ok(backend) => Box::new(backend),
            Err(_) => Box::new(PollWatcher::new(
                notify,
                Config::default().with_poll_interval(Duration::from_secs(2)),
            )?),
        };
        Ok(Self {
            watcher,
            watching: BTreeMap::new(),
        })
    }

    fn configure(&mut self, roots: &[PathBuf], out: &mut Changes) {
        // Watch a parent too so the recursive watch can be re-established after a root is
        // replaced. For missing roots, watch the closest existing ancestor until it returns.
        let mut wanted = BTreeMap::new();
        for root in roots {
            if let Some(parent) = root.ancestors().skip(1).find(|p| p.is_dir()) {
                wanted
                    .entry(parent.to_owned())
                    .or_insert(RecursiveMode::NonRecursive);
            }
            if root.is_dir() {
                wanted.insert(root.clone(), RecursiveMode::Recursive);
            }
        }
        self.watching.retain(|path, mode| {
            if wanted.get(path) == Some(mode) {
                true
            } else {
                let _ = self.watcher.unwatch(path);
                false
            }
        });
        for (path, mode) in wanted {
            if self.watching.contains_key(&path) {
                continue;
            }
            match self.watcher.watch(&path, mode) {
                Ok(()) => {
                    self.watching.insert(path, mode);
                }
                Err(e) => out.error = Some(format!("Watching {}: {e}", path.display())),
            }
        }
    }
}

pub(super) fn run(
    database: &Path,
    events: mpsc::Sender<Command>,
    commands: mpsc::Receiver<Command>,
    output: &async_channel::Sender<Changes>,
    alive: &AtomicBool,
) -> Result<()> {
    let mut backend = Backend::new(events)?;
    let mut index = Index {
        db: MetadataDb::open(database)?,
        roots: Vec::new(),
        entries: BTreeSet::new(),
    };
    let mut selected = Vec::new();
    while let Ok(first) = commands.recv() {
        let mut next = Some(first);
        let deadline = Instant::now() + Duration::from_millis(400);
        let mut paths = BTreeSet::new();
        let mut structural = BTreeSet::new();
        let mut reset = false;
        let mut error = None;
        while let Some(cmd) = next.take() {
            match cmd {
                Command::Stop => return Ok(()),
                Command::Roots(roots) => {
                    selected = roots;
                    index.roots = selected
                        .iter()
                        .map(|p| {
                            dunce::canonicalize(p)
                                .unwrap_or_else(|_| dunce::simplified(p).to_owned())
                        })
                        .collect();
                    reset = true;
                    break;
                }
                Command::Event(Ok(event)) => {
                    reset |= event.need_rescan() || event.paths.is_empty();
                    if matches!(
                        event.kind,
                        EventKind::Create(_)
                            | EventKind::Remove(_)
                            | EventKind::Modify(notify::event::ModifyKind::Name(_))
                    ) {
                        structural
                            .extend(event.paths.iter().map(|p| dunce::simplified(p).to_owned()));
                    }
                    paths.extend(event.paths.iter().map(|p| dunce::simplified(p).to_owned()));
                }
                Command::Event(Err(e)) => {
                    reset = true;
                    error = Some(format!("Skin library: {e}"));
                }
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            next = commands
                .recv_timeout(remaining.min(Duration::from_millis(100)))
                .ok();
        }
        if !alive.load(Ordering::Acquire) {
            return Ok(());
        }
        let mut out = Changes {
            roots: selected.clone(),
            reset,
            error,
            ..Default::default()
        };
        let roots = index.roots.clone();
        // Changes to an ancestor of an unavailable root can bring it back online.
        if reset || paths.iter().any(|p| roots.iter().any(|r| r.starts_with(p))) {
            for root in &roots {
                if structural.iter().any(|path| root.starts_with(path))
                    && backend.watching.remove(root).is_some()
                {
                    let _ = backend.watcher.unwatch(root);
                }
            }
            backend.configure(&roots, &mut out);
        }
        if reset {
            index.entries.clear();
            paths = roots.iter().cloned().collect();
        } else {
            for root in &roots {
                if paths.iter().any(|p| root.starts_with(p)) {
                    paths.insert(root.clone());
                }
            }
        }
        // A new manifest turns a folder into a single document, and replacing
        // it changes the gallery thumbnail and the portable model selection.
        paths = paths
            .into_iter()
            .map(|path| {
                if path
                    .file_name()
                    .is_some_and(|n| n == mcskin_library::PROJECT_FILE)
                    && let Some(parent) = path.parent()
                {
                    return parent.to_owned();
                }
                path
            })
            .collect();
        let mut processed: Option<PathBuf> = None;
        for path in paths {
            if !roots.iter().any(|r| path.starts_with(r))
                || processed
                    .as_ref()
                    .is_some_and(|parent| path.starts_with(parent))
            {
                continue;
            }
            if !alive.load(Ordering::Acquire) {
                return Ok(());
            }
            index.scan(&path, &mut out, alive);
            processed = Some(path);
        }
        if (reset || out.changed || out.error.is_some()) && output.send_blocking(out).is_err() {
            return Ok(());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::thread;

    fn wait_for(
        receiver: &async_channel::Receiver<Changes>,
        predicate: impl Fn(&Changes) -> bool,
    ) -> Result<Changes> {
        let deadline = Instant::now() + Duration::from_secs(12);
        while Instant::now() < deadline {
            match receiver.try_recv() {
                Ok(changes) if predicate(&changes) => return Ok(changes),
                Ok(_) | Err(async_channel::TryRecvError::Empty) => {
                    thread::sleep(Duration::from_millis(25))
                }
                Err(async_channel::TryRecvError::Closed) => {
                    anyhow::bail!("Library watcher stopped early")
                }
            }
        }
        anyhow::bail!("Timed out waiting for the library event")
    }

    #[test]
    fn watcher_migrates_and_follows_external_rename_deletion_and_root_changes() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("Skins");
        fs::create_dir(&root)?;
        let root = dunce::canonicalize(root)?;
        let a = root.join("a.png");
        let b = root.join("b.PNG");
        let database = temp.path().join("metadata.sqlite");
        fs::write(&a, mcskin_library::STARTER_SKIN)?;
        let (commands, input) = mpsc::channel();
        let (out, receiver) = async_channel::unbounded();
        let sender = commands.clone();
        let worker =
            thread::spawn(move || run(&database, sender, input, &out, &AtomicBool::new(true)));
        commands.send(Command::Roots(vec![root.clone()]))?;
        let first = wait_for(&receiver, |batch| {
            batch.reset && batch.records.iter().any(|r| r.0 == a)
        })?;
        let id = first.records[0].1;
        fs::rename(&a, &b)?;
        wait_for(&receiver, |batch| {
            batch.records.iter().any(|r| r.0 == b && r.1 == id)
        })?;
        fs::remove_file(&b)?;
        wait_for(&receiver, |batch| batch.removed.contains(&b))?;
        let other = temp.path().join("New Library");
        fs::create_dir(&other)?;
        let other = dunce::canonicalize(other)?;
        let c = other.join("c.png");
        fs::write(&c, mcskin_library::STARTER_SKIN)?;
        commands.send(Command::Roots(vec![other.clone()]))?;
        wait_for(&receiver, |batch| {
            batch.reset && batch.records.iter().any(|r| r.0 == c)
        })?;
        let d = other.join("d.png");
        fs::rename(&c, &d)?;
        wait_for(&receiver, |batch| batch.records.iter().any(|r| r.0 == d))?;
        commands.send(Command::Stop)?;
        worker.join().expect("watch worker panicked")?;
        Ok(())
    }
}
