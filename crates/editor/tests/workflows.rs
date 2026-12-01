use image::Rgba;
use mcskin_editor::{
    Brush, DocId, Editor, PaintOptions, Palette, ResizeMode, RgbaImage, Swatch, Tool, decode_png,
    encode_png,
};

fn empty(editor: &mut Editor) -> DocId {
    editor.insert(RgbaImage::new(8, 8), false)
}

fn stroke(editor: &mut Editor, id: DocId, xy: (u32, u32), options: &PaintOptions) {
    editor.begin(id);
    editor.paint(xy.0, xy.1, options);
    editor.end();
}

#[test]
fn timeline_survives_document_changes_and_restores_saved_revision() {
    let mut editor = Editor::default();
    let player = empty(&mut editor);
    let cape = empty(&mut editor);
    let options = PaintOptions::default();
    stroke(&mut editor, player, (0, 0), &options);
    editor.mark_saved(player);
    stroke(&mut editor, cape, (0, 0), &options);
    stroke(&mut editor, player, (1, 1), &options);
    assert_eq!(editor.undo(), Some(player));
    assert!(!editor.document(player).unwrap().is_dirty());
    assert_eq!(editor.undo(), Some(cape));
    assert_eq!(editor.redo(), Some(cape));
    stroke(&mut editor, cape, (2, 2), &options);
    assert!(!editor.can_redo());
    editor.resize(cape, 16, 16, ResizeMode::Scale).unwrap();
    assert_eq!(editor.undo(), Some(player));
    assert!(editor.document(player).unwrap().is_dirty());
    assert!(editor.undo().is_none());
}

#[test]
fn saving_and_reopening_preserves_exact_rgba_and_size() {
    let original = RgbaImage::from_fn(128, 64, |x, y| {
        Rgba([x as u8, y as u8, 232, if x % 2 == 0 { 0 } else { 63 }])
    });
    assert_eq!(
        decode_png(&encode_png(&original).unwrap()).unwrap(),
        original
    );
}

#[test]
fn pencil_retrace_covers_once_and_records_one_stroke() {
    let mut editor = Editor::default();
    let id = empty(&mut editor);
    let opts = PaintOptions {
        color: [220, 180, 139, 64],
        ..Default::default()
    };
    editor.begin(id);
    editor.paint_line((0, 0), (7, 7), &opts);
    editor.paint_line((7, 7), (0, 0), &opts);
    editor.end();
    for i in 0..8 {
        assert_eq!(
            editor.document(id).unwrap().image().get_pixel(i, i).0,
            opts.color
        );
    }
    assert_eq!(editor.undo(), Some(id));
    assert!(editor.undo().is_none());
    assert_eq!(editor.redo(), Some(id));
    let incremental = PaintOptions {
        incremental: true,
        ..opts
    };
    editor.begin(id);
    editor.paint_line((0, 0), (7, 7), &incremental);
    editor.paint_line((7, 7), (0, 0), &incremental);
    editor.end();
    assert_eq!(
        editor.document(id).unwrap().image().get_pixel(1, 1).0[3],
        192
    );
}

#[test]
fn face_fill_honors_alpha_tolerance_and_does_not_cross_diagonal() {
    let mut image = RgbaImage::from_pixel(8, 8, Rgba([80, 80, 80, 255]));
    image.put_pixel(1, 1, Rgba([70, 81, 82, 255]));
    image.put_pixel(0, 2, Rgba([80, 80, 80, 0]));
    image.put_pixel(2, 0, Rgba([80, 80, 80, 0]));
    image.put_pixel(1, 3, Rgba([80, 80, 80, 0]));
    image.put_pixel(2, 2, Rgba([80, 80, 80, 0]));
    let mut editor = Editor::default();
    let id = editor.insert(image, false);
    let options = PaintOptions {
        tool: Tool::Fill,
        color: [200, 50, 91, 125],
        face: Some([0, 0, 3, 3]),
        threshold: 0.2,
        ..Default::default()
    };
    stroke(&mut editor, id, (1, 1), &options);
    let image = editor.document(id).unwrap().image();
    assert_eq!(image.get_pixel(0, 0).0, options.color);
    assert_eq!(image.get_pixel(2, 2).0, [80, 80, 80, 0]);
    assert_eq!(image.get_pixel(3, 0).0, [80, 80, 80, 255]);
}

#[test]
fn official_reference_has_no_editable_pixels_or_history() {
    let mut editor = Editor::default();
    let id = editor.insert(RgbaImage::new(64, 32), true);
    for tool in [Tool::Fill, Tool::Pencil, Tool::Noise, Tool::Stamp] {
        stroke(
            &mut editor,
            id,
            (0, 0),
            &PaintOptions {
                tool,
                ..Default::default()
            },
        );
    }
    assert!(editor.resize(id, 32, 16, ResizeMode::Canvas).is_err());
    assert!(!editor.document(id).unwrap().is_dirty());
    assert!(!editor.can_undo());
}

#[test]
fn stamped_pixels_and_filter_operations_undo_exactly() {
    let mut editor = Editor::default();
    let id = empty(&mut editor);
    let source = [81, 101, 147, 159];
    stroke(
        &mut editor,
        id,
        (0, 0),
        &PaintOptions {
            color: source,
            ..Default::default()
        },
    );
    let target = (4, 4);
    stroke(
        &mut editor,
        id,
        (0, 0),
        &PaintOptions {
            tool: Tool::Stamp,
            shift: true,
            ..Default::default()
        },
    );
    stroke(
        &mut editor,
        id,
        target,
        &PaintOptions {
            tool: Tool::Stamp,
            ..Default::default()
        },
    );
    for tool in [
        Tool::DodgeBurn,
        Tool::DarkenLighten,
        Tool::Noise,
        Tool::Eraser,
    ] {
        stroke(
            &mut editor,
            id,
            target,
            &PaintOptions {
                tool,
                ..Default::default()
            },
        );
        assert_ne!(
            editor.document(id).unwrap().image().get_pixel(4, 4).0,
            source
        );
        editor.undo();
        assert_eq!(
            editor.document(id).unwrap().image().get_pixel(4, 4).0,
            source
        );
    }
    editor.begin(id);
    assert_eq!(
        editor.paint(
            4,
            4,
            &PaintOptions {
                tool: Tool::Dropper,
                ..Default::default()
            }
        ),
        Some(source)
    );
    editor.end();
}

#[test]
fn png_brush_uses_alpha_and_clips_at_edges() {
    let mask = RgbaImage::from_fn(3, 1, |x, _| {
        Rgba([80, 190, 22, if x == 2 { 0 } else { 128 }])
    });
    let brush = Brush::from_png(&encode_png(&mask).unwrap()).unwrap();
    let mut editor = Editor::default();
    let id = empty(&mut editor);
    stroke(
        &mut editor,
        id,
        (0, 0),
        &PaintOptions {
            color: [0, 10, 80, 128],
            brush,
            ..Default::default()
        },
    );
    let image = editor.document(id).unwrap().image();
    assert_eq!(image.get_pixel(0, 0).0, [0, 10, 80, 64]);
    assert_eq!(image.get_pixel(1, 0).0, [0; 4]);
}

#[test]
fn palettes_round_trip_custom_names_and_alpha() {
    let palette = Palette {
        name: "Art".into(),
        colors: vec![Swatch {
            color: [20, 90, 45, 120],
            name: "2 · Moss 🌿".into(),
        }],
    };
    let decoded = Palette::decode("swtch", &palette.encode(".swtch").unwrap()).unwrap();
    assert_eq!(palette.colors, decoded.colors);
    for ext in ["gpl", "aco", "act"] {
        let decoded = Palette::decode(ext, &palette.encode(ext).unwrap()).unwrap();
        assert_eq!(decoded.colors[0].color, [20, 90, 45, 255]);
        if ext != "act" {
            assert_eq!(decoded.colors[0].name, palette.colors[0].name);
        }
    }
    assert!(!Palette::quick_picks().colors.is_empty());
}

#[test]
fn hovering_previews_the_next_noise_dab_without_editing() {
    let mut editor = Editor::default();
    let original = RgbaImage::from_pixel(8, 8, Rgba([130, 80, 154, 211]));
    let id = editor.insert(original.clone(), false);
    let options = PaintOptions {
        tool: Tool::Noise,
        brush: Brush::circle(5),
        ..Default::default()
    };
    let preview = editor.preview_image(id, 3, 3, &options).unwrap();
    assert_ne!(preview, original);
    assert_eq!(editor.document(id).unwrap().image(), &original);
    assert!(!editor.can_undo());
    stroke(&mut editor, id, (3, 3), &options);
    assert_eq!(editor.document(id).unwrap().image(), &preview);
}

#[test]
fn fill_cursor_previews_only_the_face_and_next_picked_pixel() {
    let mut editor = Editor::default();
    let id = empty(&mut editor);
    let options = PaintOptions {
        tool: Tool::Fill,
        face: Some([2, 2, 2, 2]),
        color: [44, 51, 63, 91],
        ..Default::default()
    };
    let preview = editor.preview_image(id, 2, 2, &options).unwrap();
    assert_eq!(preview.get_pixel(2, 2).0, options.color);
    assert_eq!(preview.get_pixel(3, 3).0, [0, 128, 0, 64]);
    assert_eq!(preview.get_pixel(4, 4).0, [0; 4]);
    assert!(!editor.document(id).unwrap().is_dirty());
}

#[test]
fn history_menu_lists_next_document_tool_and_unique_texel_count() {
    let mut editor = Editor::default();
    let a = empty(&mut editor);
    let b = empty(&mut editor);
    let pencil = PaintOptions::default();
    editor.begin(a);
    editor.paint_line((2, 2), (5, 2), &pencil);
    editor.paint(4, 2, &pencil);
    editor.end();
    let fill = PaintOptions {
        tool: Tool::Fill,
        face: Some([0, 0, 2, 2]),
        ..Default::default()
    };
    stroke(&mut editor, b, (0, 0), &fill);
    assert_eq!(
        editor.history(false).collect::<Vec<_>>(),
        vec![(b, Tool::Fill, 4), (a, Tool::Pencil, 4)]
    );
    editor.undo();
    editor.undo();
    assert_eq!(
        editor.history(true).collect::<Vec<_>>(),
        vec![(a, Tool::Pencil, 4), (b, Tool::Fill, 4)]
    );
}
