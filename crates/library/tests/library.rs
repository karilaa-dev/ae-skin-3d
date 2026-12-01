use mcskin_library::*;
use sha2::{Digest, Sha256};
use std::{fs, io::ErrorKind};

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
    assert_eq!(OFFICIAL_CAPES.len(), 51);
    for cape in OFFICIAL_CAPES {
        assert_eq!(format!("{:x}", Sha256::digest(cape.png)), cape.sha256);
        assert!(image::load_from_memory(cape.png).is_ok());
    }
    assert!(
        OFFICIAL_CAPES
            .windows(2)
            .all(|c| c[0].released >= c[1].released)
    );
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
