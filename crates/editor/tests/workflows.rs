use image::Rgba;
use mcskin_editor::{
    Brush, DocId, Editor, HistoryAction, PaintOptions, Palette, ResizeMode, RgbaImage, Swatch,
    Tool, decode_png, encode_png,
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
    assert_eq!(editor.undo(), Some(cape));
    assert_eq!(editor.document(cape).unwrap().image().dimensions(), (8, 8));
    assert_eq!(editor.undo(), Some(cape));
    assert_eq!(editor.undo(), Some(cape));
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
fn paired_effects_at_seven_percent_match_original_rgba() {
    let source = Rgba([56, 113, 177, 130]);
    for (tool, inverted, expected, reversed) in [
        (
            Tool::DodgeBurn,
            false,
            [57, 115, 179, 131],
            [55, 112, 175, 130],
        ),
        (
            Tool::DodgeBurn,
            true,
            [55, 112, 175, 130],
            [57, 115, 179, 131],
        ),
        (
            Tool::DarkenLighten,
            false,
            [58, 117, 184, 130],
            [55, 110, 173, 130],
        ),
        (
            Tool::DarkenLighten,
            true,
            [55, 110, 173, 130],
            [58, 117, 184, 130],
        ),
    ] {
        for (shift, expected) in [(false, expected), (true, reversed)] {
            let options = PaintOptions {
                tool,
                inverted,
                shift,
                secondary: [0; 4],
                exposure: 0.07,
                ..Default::default()
            };
            let mut editor = Editor::default();
            let id = editor.insert(RgbaImage::from_pixel(1, 1, source), false);
            stroke(&mut editor, id, (0, 0), &options);
            assert_eq!(
                editor.document(id).unwrap().image().get_pixel(0, 0).0,
                expected
            );
        }
    }
}

#[test]
fn soft_brush_retraces_use_remaining_alpha_unless_incremental() {
    let mask = RgbaImage::from_pixel(1, 1, Rgba([0, 0, 0, 128]));
    let brush = Brush::from_png(&encode_png(&mask).unwrap()).unwrap();
    for (incremental, expected_alpha) in [(false, 90), (true, 128)] {
        let options = PaintOptions {
            color: [0, 0, 0, 128],
            secondary: [210, 110, 25, 90],
            shift: true,
            incremental,
            brush: brush.clone(),
            ..Default::default()
        };
        let mut editor = Editor::default();
        let id = empty(&mut editor);
        editor.begin(id);
        editor.paint(0, 0, &options);
        assert_eq!(
            editor.document(id).unwrap().image().get_pixel(0, 0).0,
            [210, 110, 25, 64]
        );
        editor.paint(1, 0, &options);
        editor.paint(0, 0, &options);
        editor.end();
        assert_eq!(
            editor.document(id).unwrap().image().get_pixel(0, 0)[3],
            expected_alpha
        );
    }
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

    // Clicking a series of identical texels with Noise starts a new
    // sample sequence on each click, just as lifting the brush does.
    let single_pixel = PaintOptions {
        brush: Brush::default(),
        ..options
    };
    let mut colors = std::collections::HashSet::new();
    for x in 0..8 {
        stroke(&mut editor, id, (x, 7), &single_pixel);
        colors.insert(editor.document(id).unwrap().image().get_pixel(x, 7).0);
    }
    assert!(colors.len() > 1);
}

#[test]
fn sampled_stamp_previews_on_another_skin_before_its_first_edit() {
    let mut editor = Editor::default();
    let source = RgbaImage::from_fn(8, 8, |x, y| Rgba([(x * 28) as u8, (y * 28) as u8, 91, 180]));
    let source_id = editor.insert(source.clone(), false);
    let brush = Brush::circle(3);
    let mut options = PaintOptions {
        tool: Tool::Stamp,
        brush,
        shift: true,
        ..Default::default()
    };
    stroke(&mut editor, source_id, (3, 3), &options);
    assert_eq!(editor.document(source_id).unwrap().image(), &source);
    assert!(!editor.document(source_id).unwrap().edited_since_open());

    // A single-click explorer preview may close the source as the target opens.
    editor.remove(source_id);
    let original = RgbaImage::from_pixel(16, 16, Rgba([9, 34, 60, 255]));
    let target = editor.insert(original.clone(), false);
    options.shift = false;
    let preview = editor.preview_image(target, 7, 8, &options).unwrap();
    assert_ne!(preview.get_pixel(7, 8), original.get_pixel(7, 8));
    assert_eq!(preview.get_pixel(6, 7), original.get_pixel(6, 7)); // outside the circle
    let document = editor.document(target).unwrap();
    assert_eq!(document.image(), &original);
    assert!(!document.edited_since_open());
    assert!(!editor.can_undo());
    stroke(&mut editor, target, (7, 8), &options);
    assert_eq!(editor.document(target).unwrap().image(), &preview);
    assert_eq!(editor.undo(), Some(target));
    assert_eq!(editor.document(target).unwrap().image(), &original);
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
    let pencil_entry = (
        a,
        HistoryAction::Paint {
            tool: Tool::Pencil,
            pixels: 4,
        },
    );
    let fill_entry = (
        b,
        HistoryAction::Paint {
            tool: Tool::Fill,
            pixels: 4,
        },
    );
    assert_eq!(
        editor.history(false).collect::<Vec<_>>(),
        vec![fill_entry, pencil_entry]
    );
    editor.undo();
    editor.undo();
    assert_eq!(
        editor.history(true).collect::<Vec<_>>(),
        vec![pencil_entry, fill_entry]
    );
}

#[test]
fn half_double_and_canvas_restore_exact_rgba_and_saved_revisions() {
    for mode in [ResizeMode::Scale, ResizeMode::Canvas] {
        let mut editor = Editor::default();
        let original = RgbaImage::from_fn(8, 4, |x, y| {
            Rgba([x as u8, (x + y) as u8, y as u8, (48 * y) as u8])
        });
        let id = editor.insert(original.clone(), false);
        editor.resize(id, 4, 2, mode).unwrap();
        let half = editor.document(id).unwrap().image().clone();
        editor.mark_saved(id);
        editor.resize(id, 8, 4, mode).unwrap();
        let double = editor.document(id).unwrap().image().clone();
        assert_eq!(
            editor.history(false).next(),
            Some((
                id,
                HistoryAction::Resize {
                    from: (4, 2),
                    to: (8, 4)
                }
            ))
        );
        stroke(&mut editor, id, (7, 3), &PaintOptions::default());
        for expected in [&double, &half, &original] {
            assert_eq!(editor.undo(), Some(id));
            let doc = editor.document(id).unwrap();
            assert_eq!(doc.image(), expected);
            assert_eq!(doc.is_dirty(), expected != &half);
        }
        for expected in [&half, &double] {
            assert_eq!(editor.redo(), Some(id));
            let doc = editor.document(id).unwrap();
            assert_eq!(doc.image(), expected);
            assert_eq!(doc.is_dirty(), expected != &half);
        }
        assert_eq!(editor.redo(), Some(id));
        assert_ne!(editor.document(id).unwrap().image(), &double);
    }
}

#[test]
fn only_a_real_resize_invalidates_redo_across_documents() {
    let mut editor = Editor::default();
    let a = empty(&mut editor);
    let b = empty(&mut editor);
    stroke(&mut editor, a, (0, 0), &PaintOptions::default());
    assert_eq!(editor.undo(), Some(a));
    editor.resize(b, 8, 8, ResizeMode::Scale).unwrap();
    assert!(editor.resize(b, 0, 4, ResizeMode::Canvas).is_err());
    assert!(editor.can_redo());
    editor.resize(b, 4, 4, ResizeMode::Scale).unwrap();
    assert!(!editor.can_redo());
    editor.remove(b);
    assert!(!editor.can_undo());
}
