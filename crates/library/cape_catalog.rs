use chrono::{Datelike, NaiveDate};
use roxmltree::{Document, Node};
use std::cmp::Reverse;

fn release_day(label: &str) -> Option<NaiveDate> {
    let expanded;
    let iso = match label.len() {
        4 => {
            expanded = format!("{label}-01-01");
            &expanded
        }
        10 => label,
        _ => return None,
    };
    let day: NaiveDate = iso.parse().ok()?;
    (day.year() > 0 && day.to_string() == iso).then_some(day)
}

pub fn gallery_order<'a, 'input>(
    doc: &'a Document<'input>,
) -> Result<Vec<Node<'a, 'input>>, String> {
    let mut entries = Vec::new();
    for cape in doc.descendants().filter(|node| node.has_tag_name("cape")) {
        let id = cape.attribute("id").unwrap_or("<missing id>");
        let name = cape
            .attribute("name")
            .filter(|name| !name.trim().is_empty())
            .ok_or_else(|| format!("cape {id} needs a display name"))?;
        let label = cape.attribute("released").unwrap_or("");
        let day = release_day(label)
            .ok_or_else(|| format!("cape {id} has invalid release date {label:?}"))?;
        entries.push(((Reverse(day), name), cape));
    }
    entries.sort_by_key(|(key, _)| *key);
    Ok(entries.into_iter().map(|(_, cape)| cape).collect())
}
