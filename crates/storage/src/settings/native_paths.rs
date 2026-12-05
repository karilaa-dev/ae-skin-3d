//! Keep ordinary paths readable in JSON. Filesystem names can also contain arbitrary
//! Unix bytes or unpaired UTF-16 on Windows; serde's native OsString format preserves both.
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Name {
    Text(String),
    Native(OsString),
}

impl Name {
    fn from_path(path: &Path) -> Self {
        match path.to_str() {
            Some(text) => Self::Text(text.to_owned()),
            None => Self::Native(path.as_os_str().to_owned()),
        }
    }
    fn into_path(self) -> PathBuf {
        match self {
            Self::Text(text) => text.into(),
            Self::Native(raw) => raw.into(),
        }
    }
}

pub(super) mod single {
    use super::*;
    pub(crate) fn serialize<S: Serializer>(path: &Path, s: S) -> Result<S::Ok, S::Error> {
        Name::from_path(path).serialize(s)
    }
    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<PathBuf, D::Error> {
        Ok(Name::deserialize(d)?.into_path())
    }
}
pub(super) mod optional {
    use super::*;
    pub(crate) fn serialize<S: Serializer>(
        path: &Option<PathBuf>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        path.as_deref().map(Name::from_path).serialize(s)
    }
    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Option<PathBuf>, D::Error> {
        Ok(Option::<Name>::deserialize(d)?.map(Name::into_path))
    }
}
pub(super) mod list {
    use super::*;
    pub(crate) fn serialize<S: Serializer>(paths: &[PathBuf], s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(paths.iter().map(|p| Name::from_path(p)))
    }
    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<PathBuf>, D::Error> {
        Ok(Vec::<Name>::deserialize(d)?
            .into_iter()
            .map(Name::into_path)
            .collect())
    }
}
