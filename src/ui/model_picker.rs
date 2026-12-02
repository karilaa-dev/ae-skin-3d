//! Presentation paths for the model picker. Document IDs keep their original paths.
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Model(String),
    Folder(String),
    Back,
}

impl Target {
    pub(super) fn is_selected(&self, model: Option<&str>) -> bool {
        matches!(self, Self::Model(id) if Some(id.as_str()) == model)
    }

    /// Enter a folder, go up one level, or return the selected document model ID.
    pub(super) fn open(self, folder: &mut String) -> Option<String> {
        match self {
            Self::Model(id) => return Some(id),
            Self::Folder(path) => *folder = path,
            Self::Back => folder.truncate(parent(folder).len()),
        }
        None
    }

    pub(super) fn icon(&self) -> &'static str {
        match self {
            Self::Model(id) => model_icon(id),
            Self::Folder(_) => "folder",
            Self::Back => "arrow-left",
        }
    }
}

pub(super) fn model_icon(id: &str) -> &'static str {
    match id {
        "Players/Alex" | "Players/Alex (Minimal)" => "alex",
        "Players/Steve" | "Players/Steve (Minimal)" => "steve",
        "Players/Cape" => "model-cape",
        _ => "view-3d",
    }
}

fn parent(folder: &str) -> &str {
    folder.rsplit_once('/').map_or("", |(parent, _)| parent)
}

fn display_path(id: &str) -> String {
    // Imported Techne project names can contain separators. Empty components
    // must never become folders that point back to the current menu.
    let path = id
        .split('/')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("/");
    let path = path.strip_prefix("Players/").unwrap_or(&path);
    if path.is_empty() {
        return "(Unnamed model)".to_owned();
    }
    match path.strip_suffix(" (Minimal)") {
        Some(base) => format!("Minimal/{base}"),
        None => path.to_owned(),
    }
}

pub(super) fn entries(ids: &[String], folder: &str, query: &str) -> Vec<(String, Target)> {
    if !query.is_empty() {
        let query = query.to_lowercase();
        return ids
            .iter()
            .filter(|id| id.to_lowercase().contains(&query))
            .map(|id| (id.clone(), Target::Model(id.clone())))
            .collect();
    }
    let mut rows = Vec::new();
    let mut subfolders = BTreeSet::new();
    let prefix = if folder.is_empty() {
        String::new()
    } else {
        format!("{folder}/")
    };
    for id in ids {
        let path = display_path(id);
        let Some(relative) = path.strip_prefix(&prefix) else {
            continue;
        };
        if let Some((child, _)) = relative.split_once('/') {
            if subfolders.insert(child.to_owned()) {
                rows.push((child.to_owned(), Target::Folder(format!("{prefix}{child}"))));
            }
        } else {
            rows.push((relative.to_owned(), Target::Model(id.clone())));
        }
    }
    let priority = |target: &Target| match target {
        Target::Model(id) if id == "Players/Alex" => 0,
        Target::Model(id) if id == "Players/Steve" => 1,
        Target::Model(id) if id == "Players/Cape" => 2,
        Target::Folder(path) if path == "Minimal" => 3,
        Target::Folder(path) if path == "Mobs" => 4,
        Target::Folder(path) if path == "Blocks" => 5,
        _ => 6,
    };
    rows.sort_by(|(a, x), (b, y)| priority(x).cmp(&priority(y)).then_with(|| a.cmp(b)));
    if !folder.is_empty() {
        let parent = parent(folder);
        let label = if parent.is_empty() {
            "All models"
        } else {
            parent
        };
        rows.insert(0, (label.into(), Target::Back));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn browse(folder: &str, query: &str) -> Vec<(String, Target)> {
        let ids = [
            "Items/Shield",
            "Blocks/Chest",
            "Players/Steve (Minimal)",
            "Players/Steve",
            "Mobs/Witch",
            "Players/Alex (Minimal)",
            "Players/Alex",
            "Players/Cape",
            "Custom/Animals/Fox",
        ];
        entries(&ids.map(str::to_owned), folder, query)
    }

    #[test]
    fn imported_names_with_empty_path_components_keep_their_original_id() {
        let ids = ["/Custom//Bird/".to_owned()];
        assert_eq!(entries(&ids, "", "")[0].1, Target::Folder("Custom".into()));
        assert_eq!(
            entries(&ids, "Custom", "")[1],
            ("Bird".into(), Target::Model(ids[0].clone()))
        );
    }

    #[test]
    fn icons_use_builtin_model_ids_including_minimal_variants() {
        for (id, icon) in [
            ("Players/Alex", "alex"),
            ("Players/Alex (Minimal)", "alex"),
            ("Players/Steve", "steve"),
            ("Players/Steve (Minimal)", "steve"),
            ("Players/Cape", "model-cape"),
            ("Custom/Steve", "view-3d"),
            ("Items/Elytra", "view-3d"),
        ] {
            assert_eq!(Target::Model(id.to_owned()).icon(), icon);
        }
        assert_eq!(Target::Folder("Minimal".into()).icon(), "folder");
        assert_eq!(Target::Back.icon(), "arrow-left");
    }

    #[test]
    fn orders_the_root_and_preserves_model_ids_at_every_depth() {
        let labels: Vec<_> = browse("", "").into_iter().map(|(s, _)| s).collect();
        assert_eq!(
            labels,
            [
                "Alex", "Steve", "Cape", "Minimal", "Mobs", "Blocks", "Custom", "Items"
            ]
        );
        assert_eq!(
            browse("Minimal", "")[1],
            (
                "Alex".into(),
                Target::Model("Players/Alex (Minimal)".into())
            )
        );
        assert_eq!(
            browse("Custom", "")[1],
            ("Animals".into(), Target::Folder("Custom/Animals".into()))
        );
        assert_eq!(
            browse("Custom/Animals", ""),
            [
                ("Custom".into(), Target::Back),
                ("Fox".into(), Target::Model("Custom/Animals/Fox".into()))
            ]
        );
        assert_eq!(
            browse("Blocks", "fOX"),
            [(
                "Custom/Animals/Fox".into(),
                Target::Model("Custom/Animals/Fox".into())
            )]
        );
    }
}
