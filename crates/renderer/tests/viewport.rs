use image::{Rgba, RgbaImage};
#[cfg(feature = "gpu")]
use mcskin_renderer::Renderer;
use mcskin_renderer::{Camera, Hand, Model, Options, Scene};

#[test]
fn all_factory_models_keep_their_geometry_and_textures() {
    let ids = Model::ids();
    assert_eq!(ids.len(), 48);
    for id in ids {
        let model = Model::builtin(id).unwrap_or_else(|| panic!("Missing {id}"));
        let texture = model.default_texture().unwrap();
        assert_eq!(
            [texture.width(), texture.height()],
            model.texture_size,
            "{id}"
        );
        assert!(!model.parts.is_empty(), "{id}");
    }
}

#[test]
fn picking_uses_the_rendered_face_and_editable_document() {
    let mut steve = Model::builtin("Players/Steve").unwrap();
    let mut opts = Options::default();
    let camera = Camera::default();
    let image = RgbaImage::new(64, 64);
    // A blank overlay is paintable without first seeding its alpha on the sheet.
    let overlay = Scene::new(&steve, &image, &camera, &opts)
        .pick([400, 400], [200., 200.])
        .unwrap();
    assert_eq!(steve.parts[overlay.part].kind, "ChestArmor");
    for part in &mut steve.parts {
        part.visible = !part.overlay;
    }
    let torso = Scene::new(&steve, &image, &camera, &opts)
        .pick([400, 400], [200., 200.])
        .unwrap();
    assert_eq!(torso.bounds, [20, 20, 28, 32]);
    assert_eq!(steve.face_bounds(torso.pixel, [64, 64]), Some(torso.bounds));
    opts.first_person = Some(Hand::Right);
    let scene = Scene::new(&steve, &image, &camera, &opts);
    let hits = scene.pick_path([400, 400], [100., 385.], [380., 385.], false);
    assert!(hits.iter().flatten().count() > 0);
    assert!(
        hits.iter()
            .flatten()
            .all(|h| steve.parts[h.part].kind == "RightArm")
    );
    opts.first_person = None;
    let mut back = Camera::default();
    back.snap("Back");
    let cape = Model::builtin("Players/Cape").unwrap();
    let texture = RgbaImage::from_pixel(64, 32, Rgba([255; 4]));
    let combined = Scene::new(&steve, &image, &back, &opts).with_accessory(&cape, &texture, 0.);
    assert!(
        combined
            .pick_target([400, 400], [200., 200.], false)
            .is_none()
    );
    assert!(
        combined
            .pick_target([400, 400], [200., 200.], true)
            .unwrap()
            .accessory
    );
}

// Run explicitly on a machine with a native or software wgpu adapter.
#[cfg(feature = "gpu")]
#[test]
#[ignore = "requires a graphics adapter"]
fn wgsl_frame_and_picker_agree_with_native_png_colors() {
    let mut renderer = pollster::block_on(Renderer::new()).unwrap();
    check_frame_and_picker(&Camera::default(), |scene, size| {
        renderer.render(scene, size).unwrap()
    });
}

#[cfg(feature = "software")]
#[test]
fn software_frame_matches_picked_texels_across_camera_angles() {
    for (dx, dy) in [(0., 0.), (60., -20.)] {
        let mut camera = Camera::default();
        camera.orbit(dx, dy);
        check_frame_and_picker(&camera, |scene, size| {
            mcskin_renderer::SoftwareRenderer
                .render(scene, size)
                .unwrap()
        });
    }
}

#[cfg(any(feature = "gpu", feature = "software"))]
fn check_frame_and_picker(
    camera: &Camera,
    mut render: impl FnMut(&Scene<'_>, [u32; 2]) -> RgbaImage,
) {
    let mut model = Model::builtin("Players/Steve").unwrap();
    for part in &mut model.parts {
        part.visible = !part.overlay;
    }
    let texture = RgbaImage::from_fn(64, 64, |x, y| Rgba([x as u8 * 3, y as u8 * 3, 190, 255]));
    let mut options = Options {
        grass: false,
        lighting: false,
        ..Options::default()
    };
    for percent in [100, 150] {
        options.resolution_percent = percent;
        let scene = Scene::new(&model, &texture, camera, &options);
        let image = render(&scene, [312, 351]);
        assert_eq!(image.dimensions(), (312, 351));
        // Find a pixel surrounded by the same texel to avoid sampling a rescaled texel boundary.
        let mut checked = 0;
        for y in (90..250).step_by(6) {
            for x in (100..215).step_by(6) {
                let point = [x as f32 + 0.5, y as f32 + 0.5];
                if let Some(hit) = scene.pick([312, 351], point) {
                    let samples = scene.pick_path(
                        [312, 351],
                        [point[0] - 1., point[1] - 1.],
                        [point[0] + 1., point[1] + 1.],
                        false,
                    );
                    if samples.iter().all(|&h| h == Some(hit)) {
                        assert_eq!(
                            image.get_pixel(x, y),
                            texture.get_pixel(hit.pixel[0], hit.pixel[1])
                        );
                        checked += 1;
                    }
                }
            }
        }
        assert!(checked > 15, "too few interior test pixels: {checked}");
    }
}

#[cfg(feature = "gpu")]
#[test]
#[ignore = "requires a graphics adapter"]
fn first_person_layers_lighting_and_elytra_use_their_own_transforms() {
    let mut renderer = pollster::block_on(Renderer::new()).unwrap();
    check_model_transforms(|scene, size| renderer.render(scene, size).unwrap());
}

#[cfg(feature = "software")]
#[test]
fn software_preview_preserves_first_person_layers_lighting_and_elytra() {
    check_model_transforms(|scene, size| {
        mcskin_renderer::SoftwareRenderer
            .render(scene, size)
            .unwrap()
    });
}

#[cfg(any(feature = "gpu", feature = "software"))]
fn check_model_transforms(mut render: impl FnMut(&Scene<'_>, [u32; 2]) -> RgbaImage) {
    let mut model = Model::builtin("Players/Alex").unwrap();
    let camera = Camera::default();
    let mut opts = Options {
        grass: false,
        lighting: false,
        ..Options::default()
    };
    let texture = RgbaImage::from_fn(64, 64, |x, y| Rgba([x as u8 * 3, y as u8 * 3, 190, 255]));
    let size = [267, 213];
    let mut hands = Vec::new();
    for hand in [Hand::Left, Hand::Right] {
        opts.first_person = Some(hand);
        opts.layers = false;
        let scene = Scene::new(&model, &texture, &camera, &opts);
        let frame = render(&scene, size);
        let mut visible = 0;
        for y in (0..size[1]).step_by(8) {
            for x in (0..size[0]).step_by(8) {
                if let Some(hit) = scene.pick(size, [x as f32 + 0.5, y as f32 + 0.5]) {
                    let expected = texture.get_pixel(hit.pixel[0], hit.pixel[1]);
                    // A sample on a triangle edge can differ by an adjacent texel.
                    let actual = frame.get_pixel(x, y);
                    assert!(
                        expected[0].abs_diff(actual[0]) <= 3
                            && expected[1].abs_diff(actual[1]) <= 3
                    );
                    visible += 1;
                }
            }
        }
        assert!(visible > 35);
        opts.layers = true;
        let layer_frame = render(&Scene::new(&model, &texture, &camera, &opts), size);
        assert_eq!(frame, layer_frame);
        hands.push(frame);
    }
    assert_ne!(hands[0], hands[1]);
    opts.first_person = None;
    let mut isolated = RgbaImage::new(64, 64);
    // Sparse colored pixels on the hat and sleeve expose raised side walls.
    for y in 8..16 {
        for x in 40..48 {
            if (x + y) % 3 == 0 {
                isolated.put_pixel(x, y, Rgba([240, 25, 96, 255]));
            }
        }
    }
    opts.layers = true;
    let raised = render(&Scene::new(&model, &isolated, &camera, &opts), size);
    opts.layers = false;
    let flat = render(&Scene::new(&model, &isolated, &camera, &opts), size);
    let colored = |img: &RgbaImage| img.pixels().filter(|p| p.0 == [240, 25, 96, 255]).count();
    assert!(colored(&raised) > 0 && colored(&flat) > 0 && raised != flat);

    for part in &mut model.parts {
        part.visible = !part.overlay;
    }
    let white = RgbaImage::from_pixel(64, 64, Rgba([211, 235, 234, 255]));
    opts.lighting = true;
    for (level, expected) in [(0, [23u8, 26, 26]), (15, [156, 174, 173])] {
        opts.level = level;
        let lit = render(&Scene::new(&model, &white, &camera, &opts), size);
        let actual = lit.get_pixel(size[0] / 2, size[1] / 2);
        for channel in 0..3 {
            assert!(
                actual[channel].abs_diff(expected[channel]) <= 1,
                "level {level}, actual {actual:?}"
            );
        }
    }

    // A saved hand-light angle must never rotate the vanilla lighting on a full skin.
    for hand in [None, Some(Hand::Right)] {
        opts.first_person = hand;
        opts.angle = 0.;
        let normal = render(&Scene::new(&model, &white, &camera, &opts), size);
        opts.angle = 65.;
        let rotated = render(&Scene::new(&model, &white, &camera, &opts), size);
        assert_eq!(normal == rotated, hand.is_none());
    }
    opts.first_person = None;

    let mut back = Camera::default();
    back.snap("Back");
    let elytra = Model::builtin("Items/Elytra").unwrap();
    let cape = Model::builtin("Players/Cape").unwrap();
    let accessory = RgbaImage::from_pixel(64, 32, Rgba([24, 208, 154, 255]));
    opts.lighting = false;
    let mut poses = Vec::new();
    for (m, spread) in [(&cape, 0.), (&elytra, 0.), (&elytra, 0.5), (&elytra, 1.)] {
        let scene = Scene::new(&model, &white, &back, &opts).with_accessory(m, &accessory, spread);
        let frame = render(&scene, size);
        let mut matched = 0;
        for y in (70..145).step_by(5) {
            for x in (75..195).step_by(5) {
                if frame.get_pixel(x, y).0 == [24, 208, 154, 255] {
                    assert!(
                        scene
                            .pick_target(size, [x as f32 + 0.5, y as f32 + 0.5], true)
                            .is_some()
                    );
                    matched += 1;
                }
            }
        }
        assert!(matched > 4);
        poses.push(frame);
    }
    assert!(poses.windows(2).all(|pair| pair[0] != pair[1]));
}

/// Original OpenTK screenshots include the entire model plus a two-pixel sky
/// margin, clipped to the viewport edge for the first-person hand crops.
#[cfg(feature = "gpu")]
#[test]
#[ignore = "requires a graphics adapter"]
fn steve_matches_the_forks_camera_and_first_person_views() {
    let model = Model::builtin("Players/Steve").unwrap();
    let texture = model.default_texture().unwrap();
    let mut renderer = pollster::block_on(Renderer::new()).unwrap();
    let mut compare = |image: &[u8],
                       [left, top]: [u32; 2],
                       size,
                       camera: &Camera,
                       hand,
                       input: &RgbaImage,
                       layers| {
        let reference = image::load_from_memory(image).unwrap().to_rgb8();
        let options = Options {
            grass: false,
            first_person: hand,
            layers,
            ..Options::default()
        };
        let scene = Scene::new(&model, input, camera, &options);
        let frame = renderer.render(&scene, size).unwrap();
        let mut mismatched = 0;
        for (x, y, expected) in reference.enumerate_pixels() {
            let actual = frame.get_pixel(left + x, top + y);
            // A one-unit rounding difference is possible across GPU drivers.
            if (0..3).any(|i| expected[i].abs_diff(actual[i]) > 1) {
                mismatched += 1;
            }
        }
        // Allow a handful of pixels at texture and triangle boundaries.
        assert!(
            mismatched <= 32,
            "{mismatched} differences at {size:?}, {hand:?}, camera {:?}",
            camera.angles()
        );
    };
    let front = Camera::default();
    let mut orbit = Camera::default();
    orbit.orbit_drag(930., 130., 48.);
    compare(
        include_bytes!("fixtures/steve-front-v2.1.0.0.png"),
        [392, 141],
        [930, 575],
        &front,
        None,
        &texture,
        false,
    );
    compare(
        include_bytes!("fixtures/steve-orbit-v2.1.0.0.png"),
        [391, 144],
        [930, 575],
        &orbit,
        None,
        &texture,
        false,
    );
    compare(
        include_bytes!("fixtures/steve-left-v2.1.0.0.png"),
        [38, 414],
        [930, 591],
        &front,
        Some(Hand::Left),
        &texture,
        false,
    );
    compare(
        include_bytes!("fixtures/steve-right-v2.1.0.0.png"),
        [678, 414],
        [930, 591],
        &front,
        Some(Hand::Right),
        &texture,
        false,
    );
    let striped = image::load_from_memory(include_bytes!("fixtures/steve-striped-input.png"))
        .unwrap()
        .to_rgba8();
    compare(
        include_bytes!("fixtures/steve-raised-v2.1.0.0.png"),
        [386, 136],
        [930, 575],
        &orbit,
        None,
        &striped,
        true,
    );
}
