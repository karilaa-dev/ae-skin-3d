//! Flat preset PNGs are disposable copies. Only replace or retire files
//! that still match the last output recorded in the project manifest.
use super::*;

const PRESETS: &str = "presets";

struct Write {
    path: PathBuf,
    staged: tempfile::NamedTempFile,
    previous: Option<String>,
}

#[derive(Default)]
pub(super) struct Plan {
    pub(super) files: BTreeMap<String, String>,
    writes: Vec<Write>,
    obsolete: BTreeMap<PathBuf, String>,
}

fn matches_output(path: &Path, digest: &str) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && !asset_files::linked(&m))
        && fs::read(path).is_ok_and(|bytes| format!("{:x}", Sha256::digest(bytes)) == digest)
}

fn stem(name: &str) -> String {
    if name.len() <= 192 && library::validate_name(name, ".png").is_ok() {
        return name.to_owned();
    }
    let safe = safe_stem(name, "Preset");
    if library::validate_name(&safe, ".png").is_ok() {
        safe
    } else {
        format!("Preset {safe}")
    }
}

impl Plan {
    pub(super) fn prepare(
        folder: &Path,
        project: &Project,
        previous: Option<&BTreeMap<String, String>>,
    ) -> Result<Self> {
        let dir = project_dir(folder, PRESETS, true)?;
        let mut plan = Self::default();
        // Derive cleanup paths from actual directory entries, never from JSON.
        if let Some(previous) = previous.filter(|p| !p.is_empty()) {
            for entry in fs::read_dir(&dir)? {
                let entry = entry?;
                if let Some(name) = entry.file_name().to_str()
                    && name.ends_with(".png")
                    && let Some(hash) = previous.get(&format!("{PRESETS}/{name}"))
                {
                    plan.obsolete.insert(entry.path(), hash.clone());
                }
            }
        }
        let mut used = BTreeSet::new();
        for preset in &project.presets {
            let label = stem(&preset.name);
            let bytes = encode_png(&project.composite_preset(preset))?;
            let hash = format!("{:x}", Sha256::digest(&bytes));
            for n in 1u64.. {
                let name = if n == 1 {
                    format!("{label}.png")
                } else {
                    format!("{label} ({n}).png")
                };
                if !used.insert(name.to_lowercase()) {
                    continue;
                }
                let path = dir.join(&name);
                let previous = match fs::symlink_metadata(&path) {
                    Ok(_) => {
                        let Some(hash) = plan.obsolete.remove(&path) else {
                            continue;
                        };
                        if !matches_output(&path, &hash) {
                            continue;
                        }
                        Some(hash)
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                    Err(e) => return Err(e.into()),
                };
                if previous.as_ref() != Some(&hash) {
                    plan.writes.push(Write {
                        staged: stage_png(&path, &bytes)?,
                        path,
                        previous,
                    });
                }
                plan.files.insert(format!("{PRESETS}/{name}"), hash);
                break;
            }
        }
        Ok(plan)
    }

    pub(super) fn publish(&mut self) -> Result<()> {
        for write in self.writes.drain(..) {
            if let Some(previous) = write.previous {
                ensure!(
                    matches_output(&write.path, &previous),
                    "Preset changed on disk: {}",
                    write.path.display()
                );
                write.staged.persist(write.path)?;
            } else {
                write.staged.persist_noclobber(write.path)?;
            }
        }
        Ok(())
    }

    pub(super) fn clean_up(self) {
        for (path, hash) in self.obsolete {
            if matches_output(&path, &hash) {
                let _ = fs::remove_file(path);
            }
        }
    }
}
