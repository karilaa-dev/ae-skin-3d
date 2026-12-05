use crate::legacy::{model_from_cache, model_from_png};
use anyhow::{Context, Result, ensure};
use directories::BaseDirs;
#[cfg(not(unix))]
use file_id::{FileId, get_file_id};
use image::{DynamicImage, RgbaImage, codecs::png::PngDecoder};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

pub struct MetadataDb {
    conn: Connection,
    cache: Option<PathBuf>,
}

impl MetadataDb {
    pub fn open(path: &Path) -> Result<Self> {
        let cache =
            BaseDirs::new().map(|base| base.data_local_dir().join("MCSkin3D").join("ModelChoices"));
        Self::open_with_legacy_cache(path, cache)
    }

    /// `cache` can point to a portable copy of the fork's read-only model preferences.
    pub fn open_with_legacy_cache(path: &Path, cache: Option<PathBuf>) -> Result<Self> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        let mut conn =
            Connection::open(path).with_context(|| format!("Opening {}", path.display()))?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA temp_store = MEMORY; PRAGMA cache_size = -8000;",
        )?;
        const MIGRATIONS: [&str; 4] = [
            "CREATE TABLE skin (id INTEGER PRIMARY KEY, path BLOB NOT NULL, native_id BLOB, birth TEXT, pixels BLOB NOT NULL, encoded BLOB NOT NULL, model TEXT NOT NULL);
             CREATE INDEX by_native_id ON skin(native_id, birth);
             CREATE INDEX by_pixels ON skin(pixels); PRAGMA user_version = 1;",
            "ALTER TABLE skin ADD COLUMN revision BLOB; CREATE INDEX by_path ON skin(path); PRAGMA user_version = 2;",
            "CREATE TABLE pending_save (token BLOB PRIMARY KEY, document INTEGER NOT NULL, destination BLOB NOT NULL, native_id BLOB, encoded BLOB NOT NULL, model TEXT NOT NULL);
             CREATE INDEX pending_digest ON pending_save(encoded); PRAGMA user_version = 3;",
            "CREATE TABLE detection_notice(document INTEGER PRIMARY KEY, model TEXT NOT NULL); PRAGMA user_version = 4;",
        ];
        let version: u32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version < 4 {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let v: u32 = tx.query_row("PRAGMA user_version", [], |row| row.get(0))?;
            ensure!(v <= 4, "The skin database uses unsupported version {v}");
            for sql in &MIGRATIONS[v as usize..] {
                tx.execute_batch(sql)?;
            }
            tx.commit()?;
        } else {
            ensure!(
                version == 4,
                "The skin database uses unsupported version {version}"
            );
        }
        Ok(Self { conn, cache })
    }

    pub fn resolve(&mut self, path: &Path) -> Result<String> {
        Ok(self.identify(path)?.1)
    }

    /// Reads a real skin and returns its stable document ID and selected model.
    pub fn identify(&mut self, path: &Path) -> Result<(i64, String)> {
        self.record(path, None, RecordTarget::Identify)
    }

    /// Indexing may skip decoding a known path when the file ID and high-resolution
    /// revision still match. Opening or explicitly selecting a model checks the contents.
    pub fn identify_cached(&mut self, path: &Path) -> Result<(i64, String)> {
        if let Some(entry) = self.cached(path)? {
            return Ok(entry);
        }
        self.identify(path)
    }

    pub fn cached(&self, path: &Path) -> Result<Option<(i64, String)>> {
        let path = dunce::canonicalize(path)?;
        let meta = fs::metadata(&path)?;
        let mut stmt = self.conn.prepare_cached(
            "SELECT id,model FROM skin WHERE path=?1 AND revision=?2 AND native_id IS ?3 ORDER BY id LIMIT 1",
        )?;
        Ok(stmt
            .query_row(
                params![
                    path_key(&path),
                    revision(&meta)?,
                    native_key_meta(&path, &meta)
                ],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }

    /// Library discovery can run before the first selection. Consume its automatic model
    /// correction on opening a document, including after a restart or external rename.
    pub fn take_detection_notice(&self, id: i64) -> Result<Option<String>> {
        let mut stmt = self
            .conn
            .prepare_cached("DELETE FROM detection_notice WHERE document=?1 RETURNING model")?;
        Ok(stmt.query_row([id], |row| row.get(0)).optional()?)
    }

    /// A model selection changes the database immediately, including on read-only libraries.
    pub fn remember(&mut self, path: &Path, model: &str) -> Result<()> {
        self.record(path, Some(model), RecordTarget::Identify)?;
        Ok(())
    }

    /// After the app replaces a saved PNG, bind its new pixels and file ID to the same document.
    pub fn record_save(&mut self, id: i64, path: &Path, model: &str) -> Result<()> {
        self.record(path, Some(model), RecordTarget::Rebind(id))?;
        Ok(())
    }

    /// Update an open document's model without rewriting or rebinding its PNG.
    pub fn save_model(
        &mut self,
        id: i64,
        path: &Path,
        expected: &[u8; 32],
        expected_model: &str,
        model: &str,
    ) -> Result<()> {
        self.record(
            path,
            Some(model),
            RecordTarget::Original(id, expected, expected_model),
        )?;
        Ok(())
    }

    /// Persist the metadata intent before publishing a staged PNG. Readers can then
    /// finish rebinding its document ID even if the process stops immediately after rename.
    pub fn publish_save(
        &mut self,
        id: i64,
        destination: &Path,
        staged: tempfile::NamedTempFile,
        expected: &[u8; 32],
        expected_model: &str,
        model: &str,
    ) -> Result<[u8; 32]> {
        validate_model(model)?;
        let path = dunce::canonicalize(destination)?;
        ensure!(
            self.identify_cached(&path)?.0 == id,
            "The original skin moved or was replaced"
        );
        let staged_path = dunce::canonicalize(staged.path())?;
        let token = path_key(&staged_path);
        let encoded: [u8; 32] = Sha256::digest(fs::read(&staged_path)?).into();
        self.conn.execute("INSERT INTO pending_save(token,document,destination,native_id,encoded,model) VALUES(?1,?2,?3,?4,?5,?6)",
            params![token,id,path_key(&path),native_key(&staged_path),encoded.as_slice(),model])?;
        // Serialize competing publishers. A second writer rechecks the on-disk revision
        // after the first releases this transaction, before replacing the file.
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let result = (|| -> Result<()> {
            let (original_native, original_model): (Option<Vec<u8>>, String) = tx.query_row(
                "SELECT native_id, model FROM skin WHERE id=?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            ensure!(
                original_model == expected_model,
                "The model changed in another editor. Use Save As to keep both versions"
            );
            ensure!(
                original_native == native_key(&path)
                    && Sha256::digest(fs::read(&path)?).as_slice() == expected,
                "The file changed outside AE Skin 3D. Use Save As to keep both versions"
            );
            staged
                .persist(&path)
                .with_context(|| format!("Saving {}", path.display()))?;
            Ok(())
        })();
        if let Err(error) = result {
            tx.execute("DELETE FROM pending_save WHERE token=?1", [&token])?;
            tx.commit()?;
            return Err(error);
        }
        // The intent is committed and the matching file now exists. A lookup folds the
        // intent into the main index; a crash or failed index write preserves it for retry.
        drop(tx);
        Ok(encoded)
    }

    fn record(
        &mut self,
        path: &Path,
        choice: Option<&str>,
        target: RecordTarget<'_>,
    ) -> Result<(i64, String)> {
        if let Some(value) = choice {
            validate_model(value)?;
        }
        let file = SkinFile::read(path)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let stamp = revision(&file.meta)?;
        ensure!(
            stamp == revision(&fs::metadata(&file.path)?)? && file.native == native_key(&file.path),
            "The skin changed while reading {}",
            file.path.display()
        );
        let Found {
            id: found,
            model: prior_choice,
            published,
        } = find_skin(&tx, &file)?;
        let known_id = match target {
            RecordTarget::Identify => None,
            RecordTarget::Rebind(id) => Some(id),
            RecordTarget::Original(id, expected, expected_model) => {
                ensure!(
                    found == Some(id) && file.encoded.as_slice() == expected,
                    "The file changed outside AE Skin 3D. Use Save As to keep both versions"
                );
                ensure!(
                    prior_choice.as_deref() == Some(expected_model),
                    "The model changed in another editor. Use Save As to keep both versions"
                );
                None
            }
        };
        let matched = known_id.or(found);
        let (model, switched) = if let Some(value) = choice {
            (value.to_owned(), false)
        } else if matched.is_some() {
            (prior_choice.context("Missing stored model choice")?, false)
        } else {
            let legacy = match &self.cache {
                Some(directory) => model_from_cache(directory, &file.path, &file.meta)?,
                None => None,
            };
            legacy
                .or(prior_choice)
                .map(|model| (model, false))
                .unwrap_or_else(|| model_from_png(&file.bytes, &file.image))
        };
        let id = if let Some(id) = matched {
            if known_id.is_some() || published.is_some() {
                // A background scan can observe the new inode between the atomic PNG replacement
                // and record_save. Discard that provisional ID under the same write transaction.
                tx.execute(
                    "DELETE FROM skin WHERE path=?1 AND native_id IS ?2 AND encoded=?3 AND id<>?4",
                    params![path_key(&file.path), file.native, file.encoded, id],
                )?;
            }
            let changed = tx.execute("UPDATE skin SET path=?1,native_id=?2,birth=?3,pixels=?4,encoded=?5,model=?6,revision=?8 WHERE id=?7",
                params![path_key(&file.path),file.native,file.birth,file.pixels,file.encoded,model,id,stamp])?;
            ensure!(
                changed == 1,
                "The saved skin is missing from the local database"
            );
            id
        } else {
            tx.execute("INSERT INTO skin(path,native_id,birth,pixels,encoded,model,revision) VALUES(?1,?2,?3,?4,?5,?6,?7)",
                params![path_key(&file.path),file.native,file.birth,file.pixels,file.encoded,model,stamp])?;
            tx.last_insert_rowid()
        };
        if switched {
            tx.execute(
                "INSERT OR REPLACE INTO detection_notice(document,model) VALUES(?1,?2)",
                params![id, model],
            )?;
        } else if choice.is_some() || published.is_some() {
            tx.execute("DELETE FROM detection_notice WHERE document=?1", [id])?;
        }
        if let Some(token) = published {
            tx.execute("DELETE FROM pending_save WHERE token=?1", [token])?;
        }
        tx.commit()?;
        Ok((id, model))
    }
}

fn validate_model(model: &str) -> Result<()> {
    ensure!(
        !model.is_empty() && !model.contains('\0'),
        "Invalid model name"
    );
    Ok(())
}

enum RecordTarget<'a> {
    Identify,
    Rebind(i64),
    Original(i64, &'a [u8; 32], &'a str),
}

struct SkinFile {
    path: PathBuf,
    meta: fs::Metadata,
    bytes: Vec<u8>,
    image: RgbaImage,
    native: Option<Vec<u8>>,
    birth: Option<String>,
    pixels: Vec<u8>,
    encoded: Vec<u8>,
}

impl SkinFile {
    fn read(path: &Path) -> Result<Self> {
        let path =
            dunce::canonicalize(path).with_context(|| format!("Locating {}", path.display()))?;
        let mut handle = fs::File::open(&path)?;
        let meta = handle.metadata()?;
        let native = native_key_meta(&path, &meta);
        let birth = meta
            .created()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|t| t.as_nanos().to_string());
        let mut bytes = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(0).min(16 << 20));
        handle.read_to_end(&mut bytes)?;
        let decoder = PngDecoder::new(Cursor::new(&bytes))
            .with_context(|| format!("Decoding {}", path.display()))?;
        let image = DynamicImage::from_decoder(decoder)
            .with_context(|| format!("Decoding {}", path.display()))?
            .into_rgba8();
        let mut hash = Sha256::new();
        hash.update(image.width().to_le_bytes());
        hash.update(image.height().to_le_bytes());
        hash.update(image.as_raw());
        let pixels = hash.finalize().to_vec();
        let encoded = Sha256::digest(&bytes).to_vec();
        Ok(Self {
            path,
            meta,
            native,
            birth,
            pixels,
            encoded,
            bytes,
            image,
        })
    }
}

fn revision(meta: &fs::Metadata) -> Result<Vec<u8>> {
    let mtime = match meta.modified()?.duration_since(UNIX_EPOCH) {
        Ok(t) => t.as_nanos() as i128,
        Err(e) => -(e.duration().as_nanos() as i128),
    };
    let mut bytes = meta.len().to_be_bytes().to_vec();
    bytes.extend(mtime.to_be_bytes());
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        bytes.extend(meta.ctime().to_be_bytes());
        bytes.extend(meta.ctime_nsec().to_be_bytes());
    }
    Ok(bytes)
}

struct Candidate {
    id: i64,
    path: PathBuf,
    native: Option<Vec<u8>>,
    encoded: Vec<u8>,
    model: String,
    birth: Option<String>,
    staged: Option<Vec<u8>>,
}

#[derive(Default)]
struct Found {
    id: Option<i64>,
    model: Option<String>,
    published: Option<Vec<u8>>,
}
impl Candidate {
    fn found(&self) -> Found {
        Found {
            id: Some(self.id),
            model: Some(self.model.clone()),
            published: self.staged.clone(),
        }
    }
}

fn find_skin(tx: &Transaction<'_>, file: &SkinFile) -> Result<Found> {
    // Search committed replacements first, including the crash window before indexing.
    // Birth timestamps distinguish surviving edits from a recycled inode. When birth is
    // unavailable, a native-ID match still requires the same image digest.
    let mut statement = tx.prepare_cached(
        "WITH candidates AS (SELECT * FROM skin WHERE pixels=?1 OR (native_id=?2 AND birth=?3))
         SELECT document,destination,native_id,encoded,model,NULL,token,0 FROM pending_save
           WHERE encoded=?4 OR document IN (SELECT id FROM candidates)
         UNION ALL SELECT id,path,native_id,encoded,model,birth,NULL,1 FROM candidates ORDER BY 8,1",
    )?;
    let rows = statement.query_map(
        params![file.pixels, file.native, file.birth, file.encoded],
        |row| {
            Ok(Candidate {
                id: row.get(0)?,
                path: key_path(row.get(1)?),
                native: row.get(2)?,
                encoded: row.get(3)?,
                model: row.get(4)?,
                birth: row.get(5)?,
                staged: row.get(6)?,
            })
        },
    )?;
    let mut missing = Vec::new();
    let mut copies = std::collections::BTreeSet::new();
    let mut superseded = std::collections::BTreeSet::new();
    for row in rows {
        let candidate = row?;
        if let Some(token) = &candidate.staged {
            if key_path(token.clone()).try_exists().unwrap_or(true) {
                continue;
            }
            // Lookups can encounter a copy of the old pixels before the saved PNG
            // is indexed, including when the application restarts after the rename.
            superseded.insert(candidate.id);
            if candidate.encoded != file.encoded {
                continue;
            }
        } else if superseded.contains(&candidate.id) && was_moved(&candidate) {
            // The previous version no longer owns this identity. Checking its
            // path also preserves the original if a staging file was only removed.
            continue;
        }

        if (file.native.is_some()
            && candidate.native == file.native
            && (candidate.birth.is_none() || file.birth.is_none() || candidate.birth == file.birth))
            || (candidate.path == file.path
                && (file.native.is_none() || candidate.native.is_none()))
        {
            return Ok(candidate.found());
        }
        if candidate.path != file.path && was_moved(&candidate) {
            if !missing.iter().any(|old: &Candidate| old.id == candidate.id) {
                missing.push(candidate);
            }
        } else if candidate.encoded == file.encoded {
            copies.insert(candidate.model);
        }
    }
    // Existing byte-identical siblings remain independent. A cross-volume move can change
    // the native ID, so use a missing source and prefer its original PNG encoding.
    if missing
        .iter()
        .any(|candidate| candidate.encoded == file.encoded)
    {
        missing.retain(|candidate| candidate.encoded == file.encoded);
    }
    match missing.as_slice() {
        [one] => Ok(one.found()),
        [first, rest @ ..] if rest.iter().all(|one| one.model == first.model) => Ok(Found {
            model: Some(first.model.clone()),
            ..Default::default()
        }),
        [] if copies.len() == 1 => Ok(Found {
            model: copies.pop_first(),
            ..Default::default()
        }),
        _ => Ok(Found::default()),
    }
}

fn was_moved(candidate: &Candidate) -> bool {
    match candidate.path.try_exists() {
        Ok(false) => true,
        Ok(true) => {
            matches!((&candidate.native, native_key(&candidate.path)), (Some(old), Some(new)) if *old != new)
        }
        Err(_) => false,
    }
}

fn native_key(path: &Path) -> Option<Vec<u8>> {
    native_key_meta(path, &fs::metadata(path).ok()?)
}

#[cfg(unix)]
fn native_key_meta(_path: &Path, meta: &fs::Metadata) -> Option<Vec<u8>> {
    use std::os::unix::fs::MetadataExt;
    let mut key = Vec::with_capacity(25);
    key.push(0u8);
    key.extend(meta.dev().to_be_bytes());
    key.extend((meta.ino() as u128).to_be_bytes());
    Some(key)
}

#[cfg(not(unix))]
fn native_key_meta(path: &Path, _meta: &fs::Metadata) -> Option<Vec<u8>> {
    // Store fixed-width big-endian values for all platforms (SQLite integers are signed).
    let (platform, volume, index) = match get_file_id(path).ok()? {
        FileId::Inode {
            device_id,
            inode_number,
        } => (0u8, device_id, inode_number as u128),
        FileId::LowRes {
            volume_serial_number,
            file_index,
        } => (1, volume_serial_number as u64, file_index as u128),
        FileId::HighRes {
            volume_serial_number,
            file_id,
        } => (2, volume_serial_number, file_id),
    };
    let mut key = Vec::with_capacity(25);
    key.push(platform);
    key.extend(volume.to_be_bytes());
    key.extend(index.to_be_bytes());
    Some(key)
}

#[cfg(unix)]
fn path_key(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_owned()
}
#[cfg(unix)]
fn key_path(bytes: Vec<u8>) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    OsString::from_vec(bytes).into()
}
#[cfg(windows)]
fn path_key(path: &Path) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect()
}
#[cfg(windows)]
fn key_path(bytes: Vec<u8>) -> PathBuf {
    use std::os::windows::ffi::OsStringExt;
    let wide: Vec<_> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&p| u16::from_le_bytes(p))
        .collect();
    OsString::from_wide(&wide).into()
}
