use anyhow::{Context, Result, ensure};
use std::collections::BTreeMap;
#[cfg(not(target_family = "wasm"))]
use std::fs;
#[cfg(not(target_family = "wasm"))]
use std::path::Path;

pub(crate) type Strings = BTreeMap<String, String>;

pub(crate) fn catalog(data: &[u8]) -> Result<Strings> {
    let text = if let Some(bytes) = data.strip_prefix(&[0xff, 0xfe]) {
        ensure!(bytes.len() % 2 == 0, "Incomplete UTF-16 language catalog");
        let units: Vec<_> = bytes
            .chunks_exact(2)
            .map(|s| u16::from_le_bytes([s[0], s[1]]))
            .collect();
        String::from_utf16(&units)?
    } else {
        std::str::from_utf8(data)?
            .trim_start_matches('\u{feff}')
            .to_owned()
    };
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with("//"));
    ensure!(
        lines.next() == Some("MCSkin3D Language File"),
        "Invalid language catalog header"
    );
    let mut strings = Strings::new();
    for line in lines {
        let (key, value) = line.split_once('=').context("Invalid language entry")?;
        strings.insert(
            key.trim().to_owned(),
            value
                .trim()
                .trim_matches(['"', '\''])
                .replace("\\r", "\r")
                .replace("\\n", "\n"),
        );
    }
    ensure!(strings.contains_key("#Name"), "Missing catalog name");
    Ok(strings)
}

pub(crate) fn english() -> Result<Strings> {
    catalog(include_bytes!("../assets/Languages/English.lang"))
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn save_catalog(path: &Path, strings: &Strings) -> Result<()> {
    use std::io::Write;
    ensure!(
        strings
            .get("#Name")
            .is_some_and(|name| !name.trim().is_empty()),
        "Give the catalog a name"
    );
    ensure!(
        strings
            .get("#Culture")
            .is_some_and(|culture| !culture.trim().is_empty()),
        "Set the catalog culture"
    );
    let mut text = String::from("MCSkin3D Language File\r\n");
    for (key, value) in strings {
        text.push_str(key);
        text.push('=');
        text.push_str(&value.replace('\r', "\\r").replace('\n', "\\n"));
        text.push_str("\r\n");
    }
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    file.write_all(&[0xff, 0xfe])?;
    for unit in text.encode_utf16() {
        file.write_all(&unit.to_le_bytes())?;
    }
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

pub struct Languages {
    catalogs: BTreeMap<String, Strings>,
    english_keys: Strings,
}

impl Languages {
    pub fn bundled() -> Result<Self> {
        let english = english()?;
        let mut english_keys: Strings = english
            .iter()
            .filter(|(key, _)| !key.starts_with('#'))
            .map(|(k, v)| (lookup_label(v), k.clone()))
            .collect();
        // These controls retained their commands when the port shortened their English labels.
        for (label, key) in [
            ("3D", "M_PERSPECTIVE"),
            ("2D", "M_TEXTURE"),
            ("Fill", "T_TOOL_BUCKET"),
            ("Eyedropper", "T_TOOL_DROPPER"),
            ("Dodge / Burn", "T_TOOL_DODGEBURN"),
            ("Darken / Lighten", "T_TOOL_DARKENLIGHTEN"),
            ("Duplicate", "M_CLONE"),
            ("Duplicate skin", "M_CLONE"),
            ("Reset camera", "T_RESETCAMERA"),
            ("Checkerboard", "M_ALPHACHECKER"),
            ("Texture guide", "M_OVERLAY"),
            ("Skin libraries", "M_SKINDIRS"),
            ("Raised outer layer", "M_3D_SKIN_LAYERS"),
            ("Raised layers", "M_3D_SKIN_LAYERS"),
            ("Double resolution", "T_INCRES"),
            ("Halve resolution", "T_DECRES"),
        ] {
            english_keys.insert(lookup_label(label), key.to_owned());
        }
        Ok(Self {
            catalogs: BTreeMap::from([("English".to_string(), english)]),
            english_keys,
        })
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn load(directory: &Path) -> Result<Self> {
        let mut languages = Self::bundled()?;
        if directory.is_dir() {
            for entry in fs::read_dir(directory)? {
                let path = entry?.path();
                if path
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("lang"))
                    && let Ok(strings) = fs::read(&path)
                        .map_err(anyhow::Error::from)
                        .and_then(|data| catalog(&data))
                {
                    languages.catalogs.insert(strings["#Name"].clone(), strings);
                }
            }
        }
        Ok(languages)
    }

    pub fn names(&self) -> Vec<String> {
        self.catalogs.keys().cloned().collect()
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn for_culture(&self, culture: &str) -> Option<String> {
        self.catalogs.iter().find_map(|(name, entries)| {
            entries
                .get("#Culture")
                .is_some_and(|code| code.eq_ignore_ascii_case(culture))
                .then(|| name.clone())
        })
    }

    pub fn translate(&self, name: &str, label: &str) -> String {
        if name == "English" {
            return label.to_owned();
        }
        let (text, suffix) = label
            .rsplit_once(" (")
            .and_then(|(text, suffix)| {
                (suffix.len() == 2 && suffix.ends_with(')')).then_some((text, &label[text.len()..]))
            })
            .unwrap_or((label, ""));
        self.english_keys
            .get(&lookup_label(text))
            .and_then(|key| self.catalogs.get(name)?.get(key))
            .map(|text| format!("{text}{suffix}"))
            .unwrap_or_else(|| label.to_owned())
    }
}

fn lookup_label(text: &str) -> String {
    text.trim().trim_end_matches(['.', '…']).to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_editor_round_trip_and_legacy_translations() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let document = Strings::from([
            ("#Name".into(), "Français".into()),
            ("#Culture".into(), "fr".into()),
            ("T_TOOL_BUCKET".into(), "Remplir".into()),
            ("M_SAVEAS".into(), "Enregistrer sous…".into()),
            ("M_EXAMPLE".into(), "Édition\nligne 2".into()),
        ]);
        let path = dir.path().join("French.lang");
        save_catalog(&path, &document)?;
        assert_eq!(catalog(&fs::read(&path)?)?, document);
        let languages = Languages::load(dir.path())?;
        assert_eq!(languages.translate("Français", "Fill (F)"), "Remplir (F)");
        assert_eq!(
            languages.translate("Français", "Save as…"),
            "Enregistrer sous…"
        );
        assert_eq!(
            languages.translate("Français", "Elytra spread"),
            "Elytra spread"
        );
        Ok(())
    }
}
