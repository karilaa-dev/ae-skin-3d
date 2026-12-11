use anyhow::Result;
use image::{Rgba, RgbaImage};
use mcskin_storage::{
    EditorLayout, IconSet, MetadataDb, SceneId, SceneKind, SceneOptions, Settings, Theme,
    UpdateChannel,
};
use sha2::{Digest, Sha256};
use std::{ffi::OsStr, fs, path::Path, time::UNIX_EPOCH};
use tempfile::tempdir;

#[test]
fn hybrid_layout_defaults_to_an_even_vertical_split_and_round_trips() -> Result<()> {
    use mcskin_storage::{PreviewSide, ViewMode};
    let dir = tempdir()?;
    let file = dir.path().join("settings.json");
    fs::write(&file, r#"{"view_mode":"hybrid"}"#)?;
    let mut settings = Settings::load(&file)?;
    assert_eq!(settings.preview_side, PreviewSide::Top);
    assert_eq!(settings.preview_fraction, 0.5);
    settings.preview_side = PreviewSide::Right;
    settings.preview_fraction = 0.32;
    settings.save(&file)?;
    let restored = Settings::load(&file)?;
    assert_eq!(restored.view_mode, ViewMode::Hybrid);
    assert_eq!(restored.preview_side, PreviewSide::Right);
    assert_eq!(restored.preview_fraction, 0.32);
    settings.preview_fraction = 1.5;
    settings.save(&file)?;
    assert_eq!(Settings::load(&file)?.preview_fraction, 0.85);
    Ok(())
}

fn skin(path: &Path, w: u32, h: u32) -> Result<()> {
    RgbaImage::new(w, h).save(path)?;
    Ok(())
}

fn chunk(kind: &[u8; 4], value: &[u8]) -> Vec<u8> {
    let mut data = Vec::from((value.len() as u32).to_be_bytes());
    data.extend(kind);
    data.extend(value);
    data.extend(crc32fast::hash(&data[4..]).to_be_bytes());
    data
}

#[test]
fn legacy_tags_migrate_once_without_changing_png() -> Result<()> {
    let temp = tempdir()?;
    let root = temp.path();
    let path = root.join("Cape.png");
    let database = root.join("prefs.db");
    skin(&path, 64, 32)?;
    let mut bytes = fs::read(&path)?;
    let mut tags = chunk(b"tEXt", b"Author\0Example");
    tags.extend(chunk(
        b"iTXt",
        "Model\0\0\0en\0model\0Players/自作".as_bytes(),
    ));
    tags.extend(chunk(b"tEXt", b"ModelChecked\x001"));
    bytes.splice(bytes.len() - 12..bytes.len() - 12, tags);
    fs::write(&path, &bytes)?;
    let mut db = MetadataDb::open(&database)?;
    assert_eq!(db.resolve(&path)?, "Players/自作");
    db.remember(&path, "Players/Steve (Minimal)")?;
    drop(db);
    let moved = root.join("renamed.png");
    fs::rename(path, &moved)?;
    let mut db = MetadataDb::open(&database)?;
    assert_eq!(db.resolve(&moved)?, "Players/Steve (Minimal)");
    assert_eq!(fs::read(moved)?, bytes);
    Ok(())
}

#[test]
fn payload_crc_after_iend_and_latin1_survive_import() -> Result<()> {
    let temp = tempdir()?;
    let path = temp.path().join("old.png");
    skin(&path, 64, 64)?;
    let mut png = fs::read(&path)?;
    let mut old = chunk(b"tEXt", b"Model\0Mobs/Gu\xe9pard");
    let end = old.len();
    old[end - 4..].copy_from_slice(&crc32fast::hash(b"Model\0Mobs/Gu\xe9pard").to_be_bytes());
    png.extend(old);
    fs::write(&path, png)?;
    assert_eq!(
        MetadataDb::open(&temp.path().join("db"))?.resolve(&path)?,
        "Mobs/Guépard"
    );
    Ok(())
}

#[test]
fn identical_siblings_keep_separate_choices_after_moves_and_atomic_save() -> Result<()> {
    let tmp = tempdir()?;
    let (a, b, c, d) = (
        tmp.path().join("a.png"),
        tmp.path().join("b.png"),
        tmp.path().join("c.png"),
        tmp.path().join("d.png"),
    );
    let mut db = MetadataDb::open(&tmp.path().join("db"))?;
    skin(&a, 64, 64)?;
    fs::copy(&a, &b)?;
    db.remember(&a, "Players/Alex")?;
    db.remember(&b, "Mobs/Cat")?;
    let first = db.identify(&a)?;
    let second = db.identify(&b)?;
    assert_ne!(first.0, second.0);
    fs::rename(&b, &c)?;
    assert_eq!(db.identify(&c)?, second);
    fs::rename(&a, &b)?;
    assert_eq!(db.identify(&b)?, first);
    skin(&d, 128, 128)?;
    fs::remove_file(&b)?;
    fs::rename(&d, &b)?;
    db.record_save(first.0, &b, "Players/Alex")?;
    assert_eq!(db.identify(&b)?, first);
    assert_eq!(db.identify(&c)?, second);
    Ok(())
}

#[test]
fn copy_then_delete_and_reencoding_can_recover_model() -> Result<()> {
    let tmp = tempdir()?;
    let src = tmp.path().join("original.png");
    let dest = tmp.path().join("moved.png");
    let mut db = MetadataDb::open(&tmp.path().join("db"))?;
    skin(&src, 64, 64)?;
    db.remember(&src, "Custom/Model")?;
    let expected = db.identify(&src)?;
    let mut bytes = fs::read(&src)?;
    bytes.splice(
        bytes.len() - 12..bytes.len() - 12,
        chunk(b"tEXt", b"Artist\0Owner"),
    );
    fs::write(&dest, bytes)?;
    fs::remove_file(src)?;
    assert_eq!(db.identify(&dest)?, expected);
    Ok(())
}

#[test]
fn read_only_fallback_cache_overrides_embedded_model() -> Result<()> {
    let temp = tempdir()?;
    let root = temp.path();
    let path = root.join("Library PNG.png");
    let cache = root.join("ModelChoices");
    fs::create_dir(&cache)?;
    skin(&path, 64, 64)?;
    let mut bytes = fs::read(&path)?;
    bytes.extend(chunk(b"tEXt", b"Model\0Mobs/FromPNG"));
    fs::write(&path, &bytes)?;
    fs::File::options()
        .write(true)
        .open(&path)?
        .set_modified(UNIX_EPOCH)?;
    let path_upper = dunce::canonicalize(&path)?.to_str().unwrap().to_uppercase();
    let key = format!("{}\n{}\n621355968000000000", path_upper, bytes.len());
    fs::write(
        cache.join(format!("{:X}", Sha256::digest(key))),
        "Mobs/FromCache",
    )?;
    let mut db = MetadataDb::open_with_legacy_cache(&root.join("db"), Some(cache.clone()))?;
    assert_eq!(db.resolve(&path)?, "Mobs/FromCache");
    fs::remove_dir_all(cache)?;
    assert_eq!(db.resolve(&path)?, "Mobs/FromCache");
    assert_eq!(fs::read(&path)?, bytes);
    Ok(())
}

#[test]
fn detect_scaled_arm_markers_on_first_use_and_honor_explicit_model() -> Result<()> {
    let tmp = tempdir()?;
    let mut db = MetadataDb::open(&tmp.path().join("db"))?;
    for (file, h, expected) in [
        ("alex.png", 128, "Players/Alex"),
        ("legacy.png", 64, "Players/Alex (Minimal)"),
    ] {
        let path = tmp.path().join(file);
        let mut image = RgbaImage::new(128, h);
        image.put_pixel(90, 48, Rgba([202, 98, 1, 255]));
        image.save(&path)?;
        assert_eq!(db.resolve(&path)?, expected);
    }
    let path = tmp.path().join("profile.png");
    let mut image = RgbaImage::new(128, 128);
    image.put_pixel(93, 109, Rgba([200, 0, 0, 255]));
    image.save(&path)?;
    let wide = tmp.path().join("wide.png");
    fs::copy(&path, &wide)?;
    assert_eq!(db.resolve(&wide)?, "Players/Steve");
    let mut png = fs::read(&path)?;
    png.extend(chunk(b"tEXt", b"Model\0Players/Alex"));
    png.extend(chunk(b"tEXt", b"ModelChecked\x001"));
    fs::write(&path, png)?;
    assert_eq!(db.resolve(&path)?, "Players/Alex");
    Ok(())
}

#[test]
fn scene_light_lock_and_manual_values_survive_switches_and_restart() -> Result<()> {
    let tmp = tempdir()?;
    let path = tmp.path().join("settings.json");
    fs::write(&path, br#"{"light_level":6,"light_angle":30}"#)?;
    let mut s = Settings::load(&path)?;
    assert_eq!(s.scene, SceneKind::Studio);
    assert!(s.smooth_lighting);
    assert!(!s.scene_time_visible());
    assert!(!s.scene_lighting_locked());
    let village = tmp.path().join("Village.litematic");
    s.register_custom_scene(village.clone(), [0.; 3]);
    s.activate_scene(&SceneId::Custom(village));
    assert!(s.scene_lighting_locked());
    s.scene_light_locked = false;
    s.smooth_lighting = false;
    s.scene_time = 18_000;
    s.scene_position = [-7.5, 64., 9.25];
    s.save(&path)?;
    let mut restored = Settings::load(&path)?;
    assert_eq!(restored.litematic_path, s.litematic_path);
    assert_eq!(restored.scene_position, s.scene_position);
    assert_eq!(restored.scene_time, 18_000);
    assert!(!restored.smooth_lighting);
    assert!(restored.scene_time_visible());
    assert!(!restored.scene_lighting_locked());
    restored.set_minecraft_lighting(false);
    assert!(!restored.scene_time_visible());
    assert_eq!(restored.scene_time, 18_000);
    restored.set_minecraft_lighting(true);
    assert!(restored.scene_lighting_locked());
    restored.activate_scene(&SceneId::Studio);
    assert!(!restored.scene_time_visible());
    assert!(!restored.scene_lighting_locked());
    assert_eq!((restored.light_level, restored.light_angle), (6, 30));
    Ok(())
}

#[test]
fn scenes_keep_independent_settings_and_import_order_across_restarts() -> Result<()> {
    let tmp = tempdir()?;
    let file = tmp.path().join("settings.json");
    let mut s = Settings::default();
    let a = tmp.path().join("first").join("Village.litematic");
    let b = tmp.path().join("second").join("Village.litematic");
    let first = SceneId::Custom(a.clone());
    let second = SceneId::Custom(b.clone());
    s.register_custom_scene(a.clone(), [1., 8., 3.]);
    s.register_custom_scene(b.clone(), [-10., 80., 3.]);
    s.activate_scene(&first);
    assert_eq!(s.scene_position, [1., 8., 3.]);
    s.scene_time = 14_200;
    s.scene_light_locked = false;
    s.scene_show_mobs = false;
    s.scene_position = [-1.5, 22., -3.];
    s.register_custom_scene(a.clone(), [99.; 3]);
    let first_options = s.scene_options(&first);
    let second_options = SceneOptions {
        time: 18_000,
        position: [-12., 68., 3.],
        position_set: true,
        ..Default::default()
    };
    s.set_scene_options(&second, second_options);
    s.set_scene_options(
        &SceneId::Plains,
        SceneOptions {
            time: 900,
            ..Default::default()
        },
    );
    assert_eq!(s.active_scene(), first);
    assert_eq!(s.scene_time, 14_200);
    s.save(&file)?;
    let mut s = Settings::load(&file)?;
    assert_eq!(s.custom_scene_paths().collect::<Vec<_>>(), [&a, &b]);
    assert_eq!(s.active_scene(), first);
    assert!(!s.scene_show_mobs);
    assert_eq!(s.scene_options(&first), first_options);
    assert_eq!(s.scene_options(&second), second_options);
    assert!(s.scene_options(&second).show_mobs);
    s.activate_scene(&SceneId::Plains);
    assert_eq!(s.scene_time, 900);
    s.activate_scene(&SceneId::Superflat);
    assert_eq!(s.scene_time, 6_000);
    s.activate_scene(&second);
    assert_eq!(s.scene_position, second_options.position);
    s.activate_scene(&first);
    assert!(!s.scene_lighting_locked());
    assert_eq!(s.scene_time, first_options.time);
    assert_eq!(s.scene_position, first_options.position);
    let edited = SceneOptions {
        time: 1_500,
        ..first_options
    };
    s.set_scene_options(&first, edited);
    assert_eq!(s.scene_time, edited.time);
    assert_eq!(s.scene_options(&second), second_options);
    Ok(())
}

#[test]
fn custom_scene_rename_persists_without_changing_the_import_or_placement() -> Result<()> {
    let directory = tempdir()?;
    let settings = directory.path().join("settings.json");
    let path = directory.path().join("Village.litematic");
    fs::write(&path, b"schematic contents")?;
    let scene = SceneId::Custom(path.clone());
    let mut s = Settings::default();
    s.register_custom_scene(path.clone(), [1., 12., 3.]);
    s.activate_scene(&scene);
    s.scene_time = 18_000;
    s.scene_rotation = [0., 45., 0.];
    let placement = s.scene_options(&scene);
    assert!(s.custom_scene_name(&scene).is_none());
    s.rename_custom_scene(&scene, "  Oak Village  ")?;
    assert!(s.rename_custom_scene(&scene, " ").is_err());
    assert!(s.rename_custom_scene(&scene, "one\ntwo").is_err());
    assert!(
        s.rename_custom_scene(&SceneId::Plains, "New plains")
            .is_err()
    );
    s.activate_scene(&SceneId::Studio);
    s.register_custom_scene(path.clone(), [0.; 3]);
    s.save(&settings)?;
    let mut restored = Settings::load(&settings)?;
    assert_eq!(restored.custom_scene_paths().collect::<Vec<_>>(), [&path]);
    assert_eq!(restored.custom_scene_name(&scene), Some("Oak Village"));
    restored.activate_scene(&scene);
    assert_eq!(restored.scene_options(&scene), placement);
    assert_eq!(fs::read(path)?, b"schematic contents");
    Ok(())
}

#[test]
fn deleting_a_custom_scene_survives_reload_and_preserves_the_source() -> Result<()> {
    let directory = tempdir()?;
    let settings = directory.path().join("settings.json");
    let path = directory.path().join("House.litematic");
    fs::write(&path, b"original schematic")?;
    let house = SceneId::Custom(path.clone());
    let mut s = Settings::default();
    for other in [Some(SceneId::Plains), None] {
        s.register_custom_scene(path.clone(), [0., 8., 0.]);
        s.activate_scene(&house);
        if let Some(id) = &other {
            s.activate_scene(id);
        }
        assert!(!s.remove_custom_scene(&SceneId::Plains));
        assert!(s.remove_custom_scene(&house));
        assert!(!s.remove_custom_scene(&house));
        s.save(&settings)?;
        s = Settings::load(&settings)?;
        assert_eq!(s.active_scene(), other.unwrap_or(SceneId::Studio));
        assert!(s.litematic_path.is_none());
        assert_eq!(s.custom_scene_paths().count(), 0);
    }
    assert_eq!(fs::read(&path)?, b"original schematic");
    Ok(())
}

#[test]
fn migrates_previous_schematic_even_when_another_scene_is_active() -> Result<()> {
    let tmp = tempdir()?;
    let file = tmp.path().join("settings.json");
    let path = tmp.path().join("house.litematic");
    let house = SceneId::Custom(path.clone());
    for (kind, active) in [
        ("litematica", house.clone()),
        ("studio", SceneId::Studio),
        ("plains", SceneId::Plains),
    ] {
        fs::write(
            &file,
            serde_json::to_vec(&serde_json::json!({
                "scene": kind, "scene_time": 30_500, "scene_position": [0.5, 24, 2.5],
                "scene_rotation": [24, 60, -38],
                "scene_light_locked": false, "litematic_path": path
            }))?,
        )?;
        let mut s = Settings::load(&file)?;
        assert_eq!(s.active_scene(), active);
        assert_eq!(s.custom_scene_paths().collect::<Vec<_>>(), [&path]);
        s.activate_scene(&house);
        assert_eq!(s.scene_time, 6_500);
        assert_eq!(s.scene_position, [0.5, 24., 2.5]);
        assert_eq!(s.scene_rotation, [24., 60., -38.]);
        assert!(!s.scene_light_locked);
        s.activate_scene(&SceneId::Superflat);
        s.scene_time = 400;
        s.save(&file)?;
        let s = Settings::load(&file)?;
        assert_eq!(s.scene_options(&house).time, 6_500);
        assert_eq!(s.scene_time, 400);
    }
    Ok(())
}

#[test]
fn old_builtin_tilts_migrate_once_without_altering_custom_or_new_rotations() -> Result<()> {
    let tmp = tempdir()?;
    let file = tmp.path().join("settings.json");
    let path = tmp.path().join("house.litematic");
    let custom = SceneId::Custom(path.clone());
    fs::write(
        &file,
        serde_json::to_vec(&serde_json::json!({
            "scene": "plains", "scene_rotation": [18, 135, -27],
            "scene_position": [1, 2, 3], "scene_time": 600,
            "scene_catalog": [
                {"id": "plains"},
                {"id": "superflat", "options": {"rotation": [-32, 44, -14], "light_locked": false}},
                {"id": {"custom": path}, "options": {"rotation": [35, 24, -87]}}
            ]
        }))?,
    )?;
    let mut s = Settings::load(&file)?;
    assert_eq!(s.scene_rotation, [0., 135., 0.]);
    assert_eq!(s.scene_position, [1., 2., 3.]);
    assert_eq!(s.scene_time, 600);
    let mut flat = s.scene_options(&SceneId::Superflat);
    assert_eq!(flat.rotation, [0., 44., 0.]);
    assert!(!flat.light_locked);
    assert_eq!(s.scene_options(&custom).rotation, [35., 24., -87.]);

    flat.rotation = [-22., 9., 61.];
    s.set_scene_options(&SceneId::Superflat, flat);
    s.scene_rotation = [37., 13., -4.];
    s.save(&file)?;
    let mut s = Settings::load(&file)?;
    assert_eq!(s.scene_rotation, [37., 13., -4.]);
    s.activate_scene(&SceneId::Superflat);
    assert_eq!(s.scene_rotation, flat.rotation);
    Ok(())
}

#[test]
fn legacy_placements_distinguish_builtin_spawn_from_schematic_origin() -> Result<()> {
    let tmp = tempdir()?;
    let file = tmp.path().join("settings.json");
    let path = tmp.path().join("origin.litematic");
    fs::write(
        &file,
        serde_json::to_vec(&serde_json::json!({
            "scene": "plains", "scene_position": [0, 0, 0], "litematic_path": path,
            "scene_catalog": [
                {"id":"plains"},
                {"id":"superflat", "options":{"position":[2.5, -7, 0]}},
                {"id":{"custom":path}, "options":{"position":[0,0,0]}}
            ]
        }))?,
    )?;
    let spawn = [10., 64., 10.];
    let s = Settings::load(&file)?;
    assert_eq!(
        s.scene_options(&SceneId::Plains).resolved_position(spawn),
        spawn
    );
    assert_eq!(s.scene_options(&SceneId::Plains).rotation, [0.; 3]);
    assert_eq!(
        s.scene_options(&SceneId::Superflat)
            .resolved_position(spawn),
        [2.5, -7., 0.]
    );
    assert_eq!(
        s.scene_options(&SceneId::Custom(path))
            .resolved_position(spawn),
        [0.; 3]
    );
    Ok(())
}

#[test]
fn each_environment_retains_explicit_origin_and_three_axis_rotation() -> Result<()> {
    let tmp = tempdir()?;
    let file = tmp.path().join("settings.json");
    let mut s = Settings::default();
    let studio_position = [1.5, -2.75, 0.25];
    let mut studio = s.scene_options(&SceneId::Studio);
    studio.set_position(studio_position);
    studio.rotation = [25., -110.5, 7.5];
    s.set_scene_options(&SceneId::Studio, studio);
    let mut plains = s.scene_options(&SceneId::Plains);
    plains.set_position([0.; 3]);
    plains.rotation = [-90., 0., 90.];
    s.set_scene_options(&SceneId::Plains, plains);
    s.activate_scene(&SceneId::Superflat);
    let spawn = [-3.5, 64., 5.5];
    assert_eq!(
        s.scene_options(&SceneId::Superflat)
            .resolved_position(spawn),
        spawn
    );
    s.activate_scene(&SceneId::Plains);
    s.save(&file)?;
    let mut s = Settings::load(&file)?;
    assert_eq!(s.active_scene(), SceneId::Plains);
    assert_eq!(
        s.scene_options(&SceneId::Plains).resolved_position(spawn),
        [0.; 3]
    );
    assert_eq!(s.scene_rotation, plains.rotation);
    s.activate_scene(&SceneId::Studio);
    assert_eq!(s.scene_position, studio_position);
    assert_eq!(s.scene_rotation, studio.rotation);
    Ok(())
}

#[test]
fn minecraft_first_person_field_of_view_defaults_and_bounds() -> Result<()> {
    let tmp = tempdir()?;
    let path = tmp.path().join("fov.json");
    assert_eq!(Settings::load(&path)?.first_person_fov, 70);
    for (saved, expected) in [(5, 30), (95, 95), (145, 110)] {
        fs::write(&path, format!(r#"{{"first_person_fov":{saved}}}"#))?;
        let settings = Settings::load(&path)?;
        assert_eq!(settings.first_person_fov, expected);
        settings.save(&path)?;
        assert_eq!(Settings::load(&path)?.first_person_fov, expected);
    }
    Ok(())
}

#[test]
fn disabling_skin_layers_mod_clears_raised_layers_across_restarts() -> Result<()> {
    let tmp = tempdir()?;
    let path = tmp.path().join("settings.json");
    fs::write(&path, br#"{"skin_layers_3d":true}"#)?;
    let mut settings = Settings::load(&path)?;
    assert!(settings.skin_layers_mod && settings.skin_layers_3d);
    settings.set_skin_layers_mod(false);
    assert!(!settings.skin_layers_3d);
    settings.save(&path)?;
    let mut restored = Settings::load(&path)?;
    assert!(!restored.skin_layers_mod);
    restored.set_skin_layers_mod(true);
    assert!(!restored.skin_layers_3d);
    Ok(())
}

#[test]
fn settings_defaults_atomic_roundtrip_and_invalid_input() -> Result<()> {
    let tmp = tempdir()?;
    let path = tmp.path().join("nested").join("prefs.json");
    let defaults = Settings::load(&path)?;
    assert_eq!(defaults.theme, Theme::Light);
    assert_eq!(defaults.update_channel(), UpdateChannel::installed());
    assert_eq!(defaults.accent_color, None);
    assert_eq!(defaults.icons, IconSet::Lucid);
    assert_eq!(defaults.layout, EditorLayout::Toolbars);
    defaults.save(&path)?;
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
    assert!(saved.get("update_channel").is_none());
    assert_eq!(Settings::load(&path)?.update_channel, None);
    fs::write(
        &path,
        br#"{"theme":"dark","future":42,"layer_distance":5,"multisamples":8,"light_angle":120,"preview_resolution":10}"#,
    )?;
    let mut loaded = Settings::load(&path)?;
    assert_eq!(loaded.theme, Theme::Dark);
    assert_eq!(
        loaded.checkerboard_colors,
        [[127, 127, 127, 255], [80, 80, 80, 255]]
    );
    assert_eq!(loaded.update_channel, None);
    assert_eq!(loaded.update_channel(), UpdateChannel::installed());
    for (channel, name) in [
        (UpdateChannel::Stable, "stable"),
        (UpdateChannel::PreRelease, "prerelease"),
        (UpdateChannel::Nightly, "nightly"),
    ] {
        loaded.update_channel = Some(channel);
        loaded.save(&path)?;
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
        assert_eq!(saved["update_channel"], name);
        let persisted = Settings::load(&path)?;
        assert_eq!(persisted.update_channel, Some(channel));
        assert_eq!(persisted.update_channel(), channel);
    }
    assert_eq!(loaded.accent_color, None);
    loaded.theme = Theme::Gray;
    loaded.accent_color = Some([66, 88, 111, 192]);
    loaded.checkerboard_colors = [[25, 100, 180, 255], [180, 30, 40, 255]];
    loaded.save(&path)?;
    let restored = Settings::load(&path)?;
    assert_eq!(restored.theme, Theme::Gray);
    assert_eq!(restored.accent_color, loaded.accent_color);
    assert_eq!(restored.checkerboard_colors, loaded.checkerboard_colors);
    assert_eq!(loaded.preview_resolution, 50);
    assert_eq!(loaded.light_angle, -60);
    assert_eq!(loaded.icons, IconSet::Lucid);
    for (set, key) in [(IconSet::Lucid, "lucid"), (IconSet::Classic, "classic")] {
        loaded.icons = set;
        loaded.save(&path)?;
        let json: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
        assert_eq!(json["future"], 42);
        assert!(json.get("layer_distance").is_none());
        assert!(json.get("multisamples").is_none());
        assert_eq!(json["icons"], key);
        assert_eq!(Settings::load(&path)?.icons, set);
    }
    // Preferences written before the layout choice open with the toolbar layout.
    assert_eq!(loaded.layout, EditorLayout::Toolbars);
    for (layout, key) in [
        (EditorLayout::Floating, "floating"),
        (EditorLayout::Toolbars, "toolbars"),
    ] {
        loaded.layout = layout;
        loaded.save(&path)?;
        let json: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
        assert_eq!(json["layout"], key);
        assert_eq!(Settings::load(&path)?.layout, layout);
    }
    for (old, set, canonical) in [
        ("original", IconSet::Classic, "classic"),
        ("lucide", IconSet::Lucid, "lucid"),
        ("skin_studio", IconSet::Lucid, "lucid"),
    ] {
        fs::write(
            &path,
            serde_json::to_vec(&serde_json::json!({"icons": old}))?,
        )?;
        let migrated = Settings::load(&path)?;
        assert_eq!(migrated.icons, set);
        migrated.save(&path)?;
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
        assert_eq!(saved["icons"], canonical);
    }
    fs::write(&path, "{")?;
    assert!(Settings::load(&path).is_err());
    assert_eq!(fs::read(&path)?, b"{");
    Ok(())
}

#[test]
fn foreground_save_absorbs_provisional_id_from_worker() -> Result<()> {
    let tmp = tempdir()?;
    let path = tmp.path().join("skin.png");
    let replacement = tmp.path().join("new.png");
    skin(&path, 64, 64)?;
    let database = tmp.path().join("db");
    let mut ui = MetadataDb::open(&database)?;
    let mut worker = MetadataDb::open(&database)?;
    let (id, _) = ui.identify(&path)?;
    ui.remember(&path, "Custom/Bird")?;
    assert_eq!(worker.cached(&path)?, Some((id, "Custom/Bird".into())));
    skin(&replacement, 128, 128)?;
    fs::remove_file(&path)?;
    fs::rename(&replacement, &path)?;
    assert_eq!(worker.cached(&path)?, None);
    let provisional = worker.identify_cached(&path)?.0;
    assert_ne!(provisional, id);
    ui.record_save(id, &path, "Custom/Bird")?;
    assert_eq!(worker.identify_cached(&path)?, (id, "Custom/Bird".into()));
    assert_eq!(worker.identify(&path)?, (id, "Custom/Bird".into()));
    Ok(())
}

#[test]
fn physically_distinct_ambiguous_moves_do_not_steal_an_open_document() -> Result<()> {
    let tmp = tempdir()?;
    let p = |name: &str| tmp.path().join(name);
    skin(&p("first.png"), 64, 64)?;
    fs::copy(p("first.png"), p("second.png"))?;
    let mut db = MetadataDb::open(&p("db"))?;
    db.remember(&p("first.png"), "One")?;
    db.remember(&p("second.png"), "Two")?;
    let first = db.identify(&p("first.png"))?.0;
    let second = db.identify(&p("second.png"))?.0;
    fs::copy(p("first.png"), p("third.png"))?;
    fs::remove_file(p("first.png"))?;
    fs::remove_file(p("second.png"))?;
    let (id, model) = db.identify(&p("third.png"))?;
    assert!(id != first && id != second);
    assert_eq!(model, "Players/Steve");
    Ok(())
}

#[test]
fn orphan_checked_flag_does_not_disable_model_detection() -> Result<()> {
    let tmp = tempdir()?;
    let path = tmp.path().join("slim.png");
    let mut image = RgbaImage::new(64, 64);
    image.put_pixel(45, 24, Rgba([255, 20, 30, 255]));
    image.save(&path)?;
    let mut bytes = fs::read(&path)?;
    bytes.extend(chunk(b"tEXt", b"ModelChecked\x001"));
    fs::write(&path, bytes)?;
    assert_eq!(
        MetadataDb::open(&tmp.path().join("db"))?.resolve(&path)?,
        "Players/Alex"
    );
    Ok(())
}

#[test]
fn unicode_library_and_skin_names_roundtrip_and_restore_after_rename() -> Result<()> {
    check_renamed_skin_paths(
        "Bibliothèque".as_ref(),
        "勇者.png".as_ref(),
        "Été.png".as_ref(),
    )
}

// Linux permits non-UTF-8 filenames. The macOS runner's APFS volume rejects them.
#[cfg(target_os = "linux")]
#[test]
fn non_unicode_library_and_skin_names_roundtrip_and_restore_after_rename() -> Result<()> {
    use std::os::unix::ffi::OsStrExt;
    check_renamed_skin_paths(
        OsStr::from_bytes(b"lib\xff"),
        OsStr::from_bytes(b"a\xff.png"),
        OsStr::from_bytes(b"b\xfe.png"),
    )
}

fn check_renamed_skin_paths(folder: &OsStr, original: &OsStr, renamed: &OsStr) -> Result<()> {
    let root = tempdir()?;
    let library = root.path().join(folder);
    fs::create_dir(&library)?;
    let a = library.join(original);
    let b = library.join(renamed);
    skin(&a, 64, 64)?;
    let mut db = MetadataDb::open(&root.path().join("db"))?;
    db.remember(&a, "Custom/Creature")?;
    fs::rename(&a, &b)?;
    assert_eq!(db.resolve(&b)?, "Custom/Creature");
    let mut preferences = Settings::default();
    preferences.skin_directories.push(library.clone());
    let schematic = library.join("City.litematic");
    preferences.register_custom_scene(schematic.clone(), [0.; 3]);
    preferences.activate_scene(&SceneId::Custom(schematic.clone()));
    preferences.last_skin = Some(b.clone());
    let path = root.path().join("settings.json");
    preferences.save(&path)?;
    let read = Settings::load(&path)?;
    assert_eq!(read.custom_scene_paths().collect::<Vec<_>>(), [&schematic]);
    assert_eq!(read.active_scene(), SceneId::Custom(schematic));
    assert_eq!(read.skin_directories, vec![library]);
    assert_eq!(read.last_skin, Some(b));
    Ok(())
}

#[test]
fn published_replacement_recovers_identity_across_restart_and_rejects_stale_writers() -> Result<()>
{
    use std::io::Write;
    let tmp = tempdir()?;
    let path = tmp.path().join("skin.png");
    let database = tmp.path().join("db");
    skin(&path, 64, 64)?;
    let original: [u8; 32] = Sha256::digest(fs::read(&path)?).into();
    let mut db = MetadataDb::open(&database)?;
    let (id, initial_model) = db.identify(&path)?;
    let source = tmp.path().join("edit.png");
    skin(&source, 128, 128)?;
    let updated = fs::read(&source)?;
    let stage = || -> Result<tempfile::NamedTempFile> {
        let mut file = tempfile::NamedTempFile::new_in(tmp.path())?;
        file.write_all(&updated)?;
        file.as_file().sync_all()?;
        Ok(file)
    };
    db.publish_save(id, &path, stage()?, &original, &initial_model, "Custom/New")?;
    drop(db);
    let moved = tmp.path().join("outside rename.png");
    fs::copy(&path, &moved)?;
    fs::remove_file(&path)?;
    let mut reopened = MetadataDb::open(&database)?;
    // Index an independent copy of the old pixels before discovering the saved PNG.
    let sibling = tmp.path().join("another skin.png");
    skin(&sibling, 64, 64)?;
    let sibling_id = reopened.identify(&sibling)?.0;
    assert_ne!(sibling_id, id);
    assert_eq!(reopened.identify(&moved)?, (id, "Custom/New".into()));
    assert_eq!(reopened.identify(&sibling)?.0, sibling_id);
    assert!(
        reopened
            .publish_save(id, &moved, stage()?, &original, "Custom/New", "Outdated")
            .is_err()
    );
    assert_eq!(fs::read(&moved)?, updated);
    assert_eq!(reopened.identify(&moved)?, (id, "Custom/New".into()));
    Ok(())
}

#[test]
fn pending_model_notice_is_delivered_once_after_indexing_but_never_for_manual_choices() -> Result<()>
{
    let tmp = tempdir()?;
    let db_path = tmp.path().join("db");
    let mut db = MetadataDb::open(&db_path)?;
    let path = tmp.path().join("slim.png");
    let mut image = RgbaImage::new(64, 64);
    image.put_pixel(45, 24, Rgba([255, 20, 30, 255]));
    image.save(&path)?;
    let (id, choice) = db.identify_cached(&path)?;
    assert_eq!(choice, "Players/Alex");
    drop(db);
    let mut db = MetadataDb::open(&db_path)?;
    let moved = tmp.path().join("Renamed.png");
    fs::rename(path, moved.clone())?;
    assert_eq!(db.identify(&moved)?.0, id);
    assert_eq!(
        db.take_detection_notice(id)?.as_deref(),
        Some("Players/Alex")
    );
    assert_eq!(db.take_detection_notice(id)?, None);
    let checked = tmp.path().join("tagged.png");
    let mut tagged = fs::read(&moved)?;
    tagged.extend(chunk(b"tEXt", b"Model\0Players/Steve"));
    tagged.extend(chunk(b"tEXt", b"ModelChecked\x001"));
    fs::write(&checked, tagged)?;
    let (tagged_id, model) = db.identify_cached(&checked)?;
    assert_eq!(model, "Players/Steve");
    assert_eq!(db.take_detection_notice(tagged_id)?, None);
    let explicit = tmp.path().join("manual.png");
    image.put_pixel(12, 12, Rgba([0, 70, 5, 255]));
    image.save(&explicit)?;
    let manual_id = db.identify_cached(&explicit)?.0;
    db.remember(&explicit, "Players/Steve")?;
    assert_eq!(db.take_detection_notice(manual_id)?, None);
    Ok(())
}
