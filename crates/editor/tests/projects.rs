use image::Rgba;
use mcskin_editor::{
    Editor, PaintOptions, ResizeMode, RgbaImage, Tool,
    project::{Preset, Project},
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
