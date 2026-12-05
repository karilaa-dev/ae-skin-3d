use mcskin_library::*;
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fs, io::ErrorKind};

#[path = "../cape_catalog.rs"]
mod cape_catalog;

#[test]
fn tree_and_moves_preserve_files_at_colliding_destinations() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("Skins");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("Steve.png"), STARTER_SKIN).unwrap();
    let folder = create_folder(&root, &root, "Players").unwrap();
    let file = duplicate_skin(&root, &root.join("Steve.png")).unwrap();
    let moved = move_entry(&root, &file, &folder, "Alex").unwrap();
    assert_eq!(fs::read(&moved).unwrap(), STARTER_SKIN);
    assert!(!file.exists());
    assert_eq!(
        move_entry(&root, &moved, &root, "Steve")
            .unwrap_err()
            .kind(),
        ErrorKind::AlreadyExists
    );
    assert!(move_entry(&root, &root, &folder, "all").is_err());
    assert!(move_entry(&root, &folder, &folder, "recursive").is_err());
    let tree = scan(&root).unwrap();
    assert_eq!(
        tree.iter()
            .map(|e| (e.name.as_str(), e.depth))
            .collect::<Vec<_>>(),
        [("Players", 0), ("Alex", 1), ("Steve", 0)]
    );
}

#[test]
fn imports_do_not_clobber_or_create_broken_entries() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    assert!(scan(root).unwrap().is_empty());
    assert!(import_bytes(root, root, "broken", b"broken").is_err());
    let names = std::thread::scope(|s| {
        let a = s.spawn(|| import_bytes(root, root, "Test", STARTER_SKIN));
        let b = s.spawn(|| import_bytes(root, root, "Test", STARTER_SKIN));
        [a.join().unwrap().unwrap(), b.join().unwrap().unwrap()]
    });
    assert_ne!(names[0], names[1]);
    for name in ["../outside", "AUX", "COM1", "bad:skin", "ends.", " "] {
        assert!(create_folder(root, root, name).is_err());
    }
    assert_eq!(scan(root).unwrap().len(), 2);
}

#[cfg(unix)]
#[test]
fn links_inside_library_cannot_move_or_overwrite_outside_files() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().join("Skins");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("Steve.png"), STARTER_SKIN).unwrap();
    std::os::unix::fs::symlink(t.path(), root.join("escape")).unwrap();
    assert!(
        move_entry(
            &root,
            &root.join("Steve.png"),
            &root.join("escape"),
            "Moved"
        )
        .is_err()
    );
    assert_eq!(scan(&root).unwrap().len(), 1);
}

#[test]
fn every_official_reference_matches_the_forks_catalog() {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/OfficialCapes");
    let pngs: BTreeSet<_> = fs::read_dir(&directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        })
        .collect();
    let embedded: BTreeSet<_> = OFFICIAL_CAPES
        .iter()
        .map(|cape| directory.join(format!("{}.png", cape.id)))
        .collect();
    assert_eq!(OFFICIAL_CAPES.len(), 51);
    assert_eq!(embedded, pngs);
    let manifest = include_str!("../assets/OfficialCapes/catalog.xml");
    let xml = roxmltree::Document::parse(manifest).unwrap();
    let ordered = cape_catalog::gallery_order(&xml).unwrap();
    assert_eq!(ordered.len(), OFFICIAL_CAPES.len());
    for (row, cape) in ordered.into_iter().zip(OFFICIAL_CAPES) {
        assert_eq!(row.attribute("id"), Some(cape.id));
        assert_eq!(row.attribute("name"), Some(cape.name));
        assert_eq!(row.attribute("released"), Some(cape.released));
        assert_eq!(row.attribute("sha256"), Some(cape.sha256));
        assert_eq!(
            format!("{:x}", Sha256::digest(cape.png)),
            cape.sha256,
            "{}",
            cape.id
        );
        let image = image::load_from_memory_with_format(cape.png, image::ImageFormat::Png).unwrap();
        assert_eq!(
            u64::from(image.width()),
            2 * u64::from(image.height()),
            "cape atlas {}",
            cape.id
        );
        for key in ["source", "reference"] {
            let id = cape.id;
            let url = row
                .attribute(key)
                .and_then(|text| reqwest::Url::parse(text).ok())
                .unwrap_or_else(|| panic!("cape {id} needs a {key} URL"));
            assert!(
                matches!(url.scheme(), "http" | "https") && url.has_host(),
                "cape {id}: {key}={url}"
            );
        }
    }
}

#[test]
fn release_precision_is_preserved_and_same_day_capes_sort_by_name() {
    let xml = roxmltree::Document::parse(
        r#"<capes>
        <cape name="Zed" released="2024-01-01"/>
        <cape name="Later" released="2024-02-29"/>
        <cape name="Early" released="2023-12-31"/>
        <cape name="Leap century" released="2000-02-29"/>
        <cape name="Alpha" released="2024"/>
        <cape name="Beta" released="2024-01-01"/>
    </capes>"#,
    )
    .unwrap();
    let rows: Vec<_> = cape_catalog::gallery_order(&xml)
        .unwrap()
        .into_iter()
        .map(|cape| {
            (
                cape.attribute("name").unwrap(),
                cape.attribute("released").unwrap(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("Later", "2024-02-29"),
            ("Alpha", "2024"),
            ("Beta", "2024-01-01"),
            ("Zed", "2024-01-01"),
            ("Early", "2023-12-31"),
            ("Leap century", "2000-02-29")
        ]
    );
}

#[test]
fn catalog_requires_real_dates_with_documented_precision() {
    for invalid in [
        "",
        "0000",
        "202",
        "20244",
        "2024-2-29",
        "2024-02",
        "2023-02-29",
        "1900-02-29",
        "2024-04-31",
        "2024-00-01",
        "2024-01-00",
        "2024-01-01Z",
        " 2024",
        "２０２４",
    ] {
        let manifest = format!(r#"<cape id="example" name="Sample" released="{invalid}"/>"#);
        let xml = roxmltree::Document::parse(&manifest).unwrap();
        let error = cape_catalog::gallery_order(&xml).unwrap_err();
        assert!(error.contains("example") && error.contains(&format!("{invalid:?}")));
    }
    let missing = roxmltree::Document::parse(r#"<cape id="example" name="Sample"/>"#).unwrap();
    let error = cape_catalog::gallery_order(&missing).unwrap_err();
    assert!(error.contains("example") && error.contains("release"));
}

#[test]
fn watcher_and_scan_include_the_same_files() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    let hidden = path.join(".backup");
    fs::create_dir(&hidden).unwrap();
    fs::write(hidden.join("hidden.png"), STARTER_SKIN).unwrap();
    fs::write(path.join("visible.PNG"), STARTER_SKIN).unwrap();
    fs::write(path.join("notes.txt"), "notes").unwrap();
    assert!(visible_library_entry(path, path));
    assert!(visible_library_entry(path, &path.join("visible.PNG")));
    assert!(!visible_library_entry(path, &hidden));
    assert!(!visible_library_entry(path, &hidden.join("hidden.png")));
    assert!(!visible_library_entry(path, &path.join("notes.txt")));
    assert_eq!(scan(path).unwrap().len(), 1);
}

#[test]
fn cross_root_directory_copy_preserves_children_and_refuses_recursive_moves() {
    let data = tempfile::tempdir().unwrap();
    let a = data.path().join("Library A");
    let b = data.path().join("Library B");
    fs::create_dir(&a).unwrap();
    fs::create_dir(&b).unwrap();
    let folder = create_folder(&a, &a, "Group").unwrap();
    fs::write(folder.join("notes.txt"), "preserved").unwrap();
    let child = create_folder(&a, &folder, "nested").unwrap();
    import_bytes(&a, &child, "Art", STARTER_SKIN).unwrap();
    assert!(copy_entry_between(&a, &folder, &a, &child).is_err());
    let one = copy_entry_between(&a, &folder, &b, &b).unwrap();
    let two = copy_entry_between(&a, &folder, &b, &b).unwrap();
    assert_ne!(one, two);
    assert_eq!(
        fs::read_to_string(one.join("notes.txt")).unwrap(),
        "preserved"
    );
    assert_eq!(fs::read(two.join("nested/Art.png")).unwrap(), STARTER_SKIN);
    assert!(move_entry_between(&a, &folder, &b, &b, "Group").is_err());
    let moved = move_entry_between(&a, &folder, &b, &b, "Relocated").unwrap();
    assert!(!folder.exists());
    assert_eq!(
        fs::read(moved.join("nested/Art.png")).unwrap(),
        STARTER_SKIN
    );
}
