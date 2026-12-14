use image::Rgba;
use mcskin_editor::{
    Editor, PaintOptions, ResizeMode, RgbaImage, Tool,
    project::{Content, Overlay, Preset, Project},
};

fn color(rgba: [u8; 4]) -> RgbaImage {
    RgbaImage::from_pixel(4, 4, Rgba(rgba))
}

#[test]
fn paint_preview_fill_and_replay_target_one_layer() {
    let mut editor = Editor::default();
    let mut p = Project::new("Base".into(), color([40, 80, 120, 255]));
    p.add_layer("Shoes".into(), color([0; 4]));
    let id = editor.insert_project(p).unwrap();
    let mut brush = PaintOptions {
        color: [255, 32, 90, 255],
        ..Default::default()
    };
    let preview = editor.preview_image(id, 2, 3, &brush).unwrap();
    assert_eq!(preview.get_pixel(2, 3).0, brush.color);
    assert_eq!(
        editor.document(id).unwrap().image().get_pixel(2, 3).0,
        [40, 80, 120, 255]
    );
    editor.begin(id);
    editor.paint(2, 3, &brush);
    editor.end();
    assert_eq!(editor.document(id).unwrap().image(), &preview);
    editor.mark_saved(id);

    brush.tool = Tool::Fill;
    editor.begin(id);
    editor.paint(0, 0, &brush);
    editor.select_layer(id, 0);
    assert_eq!(editor.document(id).unwrap().image(), &color(brush.color));
    editor.undo();
    let doc = editor.document(id).unwrap();
    assert!(!doc.is_dirty());
    assert_eq!(doc.project().unwrap().active, 1);
    assert_eq!(doc.image(), &preview);
    editor.edit_project(id, |p| p.move_layer(1, 0)).unwrap();
    assert_eq!(
        editor.document(id).unwrap().image(),
        &color([40, 80, 120, 255])
    );
    editor.undo();
    editor.undo();
    assert_eq!(
        editor.document(id).unwrap().image(),
        &color([40, 80, 120, 255])
    );
    editor.redo();
    assert_eq!(editor.document(id).unwrap().image(), &preview);
    editor.redo();
    let mut top = color([0; 4]);
    top.put_pixel(2, 3, Rgba(brush.color));
    assert_eq!(
        editor.document(id).unwrap().project().unwrap().layers[0]
            .pixels
            .as_ref(),
        &top
    );
}

#[test]
fn visibility_presets_and_resize_follow_layer_identity() {
    let mut p = Project::new("base".into(), color([255, 0, 0, 255]));
    p.add_layer("top".into(), color([0, 0, 255, 128]));
    assert_eq!(p.composite(None).get_pixel(0, 0).0, [127, 0, 128, 255]);
    p.toggle(0);
    p.presets.push(Preset {
        name: "Blue".into(),
        visible: p.visible_ids(),
        order: vec![], // Version 1 and 2 projects only saved visible IDs.
    });
    p.move_layer(1, 0);
    p.layers[0].name = "Jacket".into();
    p.add_layer("extra".into(), color([0, 255, 0, 255]));
    p.apply_preset(0);
    assert_eq!(p.visible_ids(), vec![2]);
    assert_eq!(p.composite(None), color([0, 0, 255, 128]));
    p.remove_layer(0);
    assert!(p.presets[0].visible.is_empty());
    let mut editor = Editor::default();
    let id = editor.insert_project(p).unwrap();
    editor.begin(id);
    editor.paint(0, 0, &PaintOptions::default());
    editor.end();
    assert!(!editor.can_undo());
    editor.resize(id, 8, 8, ResizeMode::Scale).unwrap();
    assert!(
        editor
            .document(id)
            .unwrap()
            .project()
            .unwrap()
            .layers
            .iter()
            .all(|l| l.pixels.dimensions() == (8, 8))
    );
    editor.undo();
    assert_eq!(editor.document(id).unwrap().image().dimensions(), (4, 4));
}

#[test]
fn presets_restore_their_own_stack_and_keep_the_paint_target() {
    let red = color([255, 0, 0, 255]);
    let mut p = Project::new("Red".into(), red.clone());
    p.add_layer("Hidden".into(), color([255; 4]));
    p.toggle(1);
    p.add_layer("Blue".into(), color([0, 0, 255, 128]));
    let mixed = p.composite(None);
    p.presets.push(p.preset("Blue on red".into()));
    p.move_layer(2, 0);
    p.presets.push(p.preset("Red on blue".into()));
    assert!(!p.presets[0].matches(&p));
    assert_eq!(p.composite_preset(&p.presets[0]), mixed);
    p.add_layer("New".into(), color([0; 4]));
    p.active = 0;
    p.apply_preset(0);
    assert_eq!(
        p.layers.iter().map(|l| l.id).collect::<Vec<_>>(),
        [1, 4, 2, 3]
    );
    assert_eq!(p.layers[p.active].id, 3);
    assert_eq!(p.visible_ids(), [1, 3]);
    assert_eq!(p.composite(None), mixed);
    assert!(p.presets[0].matches(&p));
    p.move_layer(2, 0);
    assert!(!p.presets[0].matches(&p)); // Only the hidden layer moved.
    p.apply_preset(1);
    assert_eq!(p.composite(None), red);
    p.presets[0].order.clear();
    p.apply_preset(0);
    assert_eq!(p.composite(None), mixed);
    p.remove_layer(p.active);
    p.validate().unwrap();
    p.presets[1].order.push(1);
    assert!(p.validate().is_err());
}

#[test]
fn merge_blends_and_updates_presets_as_one_undoable_edit() {
    let mut p = Project::new("Red".into(), color([255, 0, 0, 255]));
    p.add_layer("Blue".into(), color([0, 0, 255, 128]));
    p.presets.push(p.preset("Both".into()));
    let expected = p.composite(None);
    let mut editor = Editor::default();
    let id = editor.insert_project(p).unwrap();
    editor
        .edit_project(id, |p| p.merge_layers(&[1, 2].into()))
        .unwrap();
    let p = editor.document(id).unwrap().project().unwrap();
    assert_eq!(p.layers.len(), 1);
    assert_eq!(p.active, 0);
    assert_eq!(p.composite(None), expected);
    assert_eq!(p.composite_preset(&p.presets[0]), expected);
    editor.undo();
    let p = editor.document(id).unwrap().project().unwrap();
    assert_eq!(p.layers.len(), 2);
    assert_eq!(p.presets[0].order, [1, 2]);
    assert_eq!(p.active, 1);
    editor.redo();
    assert_eq!(editor.document(id).unwrap().image(), &expected);
}

#[test]
fn merge_retains_originals_when_saved_outfits_need_them() {
    let mut p = Project::new("Base".into(), color([255, 0, 0, 255]));
    p.add_layer("Blue".into(), color([0, 0, 255, 128]));
    p.move_layer(1, 0);
    p.presets.push(p.preset("Reverse".into()));
    p.move_layer(0, 1);
    assert!(p.merge_needs_sources(&[1, 2].into()));
    p.add_layer("Green".into(), color([0, 255, 0, 128]));
    p.move_layer(2, 1);
    p.presets[0] = p.preset("Between".into());
    p.move_layer(1, 2);
    assert!(p.merge_needs_sources(&[1, 2].into()));
    p.toggle(1);
    p.presets[0] = p.preset("Without blue".into());
    let without_blue = p.composite(None);
    p.toggle(1);
    let expected = p.composite(None);
    p.merge_layers(&[1, 2].into());
    p.validate().unwrap();
    assert_eq!(p.visible_ids(), [4, 3]);
    assert_eq!(p.composite(None), expected);
    p.apply_preset(0);
    assert_eq!(p.composite(None), without_blue);
    p.duplicate_layer(0, "Copy".into());
    assert_eq!(p.layers[p.active].id, 5);
    std::sync::Arc::make_mut(&mut p.layers[1].pixels).put_pixel(0, 0, Rgba([0; 4]));
    assert_ne!(p.layers[0].pixels, p.layers[1].pixels);
}

#[test]
fn strokes_share_a_drawing_but_undo_individually_after_a_transform() {
    let base = color([90; 4]);
    let mut project = Project::new("Base".into(), base.clone());
    let ink = |position, color| Overlay {
        visible: true,
        position,
        scale: 1.,
        content: Content::Ink {
            points: vec![[0., 0.], [1., 1.]].into(),
            color,
        },
    };
    let mut drawing = Overlay::drawing("Arrows".into());
    drawing.append_ink(ink([0., 0.], [255; 4]));
    drawing.position = [-1., 0.5];
    drawing.scale = 2.;
    project.overlays.push(drawing);
    let mut editor = Editor::default();
    let id = editor.insert_project(project).unwrap();
    editor
        .edit_project(id, |p| p.overlays[0].append_ink(ink([0., 1.], [1; 4])))
        .unwrap();
    let check = |editor: &Editor, count| {
        let doc = editor.document(id).unwrap();
        let p = doc.project().unwrap();
        assert_eq!(doc.image(), &base);
        assert_eq!(p.overlays.len(), 1);
        let Content::Drawing { strokes, .. } = &p.overlays[0].content else {
            panic!()
        };
        assert_eq!(strokes.len(), count);
        assert_eq!(strokes[0].color, [255; 4]);
        if count == 2 {
            assert_eq!(strokes[1].color, [1; 4]);
            assert_eq!(strokes[1].width, 0.5);
            assert_eq!(strokes[1].points.as_slice(), [[0.5, 0.25], [1., 0.75]]);
        }
    };
    check(&editor, 2);
    editor.undo();
    check(&editor, 1);
    editor.redo();
    check(&editor, 2);
}

#[test]
fn hiding_selected_layer_never_redirects_paint_to_base() {
    let mut project = Project::new("Base".into(), color([120, 80, 40, 255]));
    project.add_layer("Scarf".into(), color([0; 4]));
    project.toggle(1);
    let mut editor = Editor::default();
    let id = editor.insert_project(project).unwrap();
    editor.begin(id);
    editor.paint(1, 1, &PaintOptions::default());
    editor.end();
    assert!(!editor.can_undo());
    assert_eq!(
        editor.document(id).unwrap().image(),
        &color([120, 80, 40, 255])
    );
}

#[test]
fn merge_uses_only_selected_ids_in_stack_order_even_across_gaps() {
    let mut p = Project::new("Base".into(), color([20, 40, 60, 255]));
    p.add_layer("Blue".into(), color([0, 0, 255, 128]));
    p.add_layer("Gap".into(), color([5, 25, 50, 128]));
    p.add_layer("Green".into(), color([0, 255, 0, 128]));
    p.add_layer("Red".into(), color([255, 0, 0, 128]));
    p.move_layer(4, 1);
    let selected = [2, 4, 5].into();
    let gap = p.layers[3].clone();
    let mut merged = p.clone();
    merged.toggle(0);
    merged.toggle(3);
    let expected = merged.composite(None);
    p.merge_layers(&selected);
    p.validate().unwrap();
    assert_eq!(p.visible_ids(), [1, 5, 3]);
    assert_eq!(p.active, 1);
    assert_eq!(*p.layers[1].pixels, expected);
    assert_eq!(p.layers[2].pixels, gap.pixels);
}

#[test]
fn merge_rejects_single_hidden_and_stale_selections() {
    let mut p = Project::new("Base".into(), color([40; 4]));
    p.add_layer("Hidden".into(), color([100; 4]));
    p.toggle(1);
    p.add_layer("Top".into(), color([190; 4]));
    for ids in [[1].into(), [1, 2, 3].into(), [1, 3, 99].into()] {
        assert!(!p.can_merge(&ids));
        p.merge_layers(&ids);
        assert_eq!(p.layers.len(), 3);
        assert_eq!(p.visible_ids(), [1, 3]);
    }
}

#[test]
fn merging_three_layers_preserves_a_preset_that_uses_a_subset() {
    let mut p = Project::new("Base".into(), color([255; 4]));
    p.add_layer("A".into(), color([0, 0, 255, 128]));
    p.add_layer("B".into(), color([0, 255, 0, 128]));
    p.toggle(1);
    p.presets.push(p.preset("Without A".into()));
    let preset = p.composite(None);
    p.toggle(1);
    let visible = p.composite(None);
    p.merge_layers(&[1, 2, 3].into());
    p.validate().unwrap();
    assert_eq!(p.visible_ids(), [4]);
    assert_eq!(p.composite(None), visible);
    p.apply_preset(0);
    assert_eq!(p.visible_ids(), [1, 3]);
    assert_eq!(p.composite(None), preset);
}
