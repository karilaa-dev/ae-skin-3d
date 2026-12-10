use image::{Rgb, RgbImage, Rgba, RgbaImage};
use mcskin_renderer::{Camera, Hand, Model, Options, Renderer, Scene};
use sha2::{Digest, Sha256};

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
#[test]
#[ignore = "requires a graphics adapter"]
fn wgsl_frame_and_picker_agree_with_native_png_colors() {
    let mut renderer = pollster::block_on(Renderer::new()).unwrap();
    let mut model = Model::builtin("Players/Steve").unwrap();
    for part in &mut model.parts {
        part.visible = !part.overlay;
    }
    let texture = RgbaImage::from_fn(64, 64, |x, y| Rgba([x as u8 * 3, y as u8 * 3, 190, 255]));
    let camera = Camera::default();
    let mut options = Options {
        grass: false,
        lighting: false,
        ..Options::default()
    };
    for percent in [100, 150] {
        options.resolution_percent = percent;
        let scene = Scene::new(&model, &texture, &camera, &options);
        let image = renderer.render(&scene, [312, 351]).unwrap();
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

#[test]
#[ignore = "requires a graphics adapter"]
fn first_person_layers_lighting_and_elytra_use_their_own_transforms() {
    let mut renderer = pollster::block_on(Renderer::new()).unwrap();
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
        let frame = renderer.render(&scene, size).unwrap();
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
        let layer_frame = renderer
            .render(&Scene::new(&model, &texture, &camera, &opts), size)
            .unwrap();
        assert_ne!(frame, layer_frame, "show the corresponding raised sleeve");
        // The per-part mod setting restores the flat sleeve for either hand.
        opts.layer_parts = 0;
        let disabled = renderer
            .render(&Scene::new(&model, &texture, &camera, &opts), size)
            .unwrap();
        assert_eq!(frame, disabled);
        opts.layer_parts = 63;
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
    let raised = renderer
        .render(&Scene::new(&model, &isolated, &camera, &opts), size)
        .unwrap();
    opts.layers = false;
    let flat = renderer
        .render(&Scene::new(&model, &isolated, &camera, &opts), size)
        .unwrap();
    let colored = |img: &RgbaImage| img.pixels().filter(|p| p.0 == [240, 25, 96, 255]).count();
    assert!(colored(&raised) > 0 && colored(&flat) > 0 && raised != flat);

    for part in &mut model.parts {
        part.visible = !part.overlay;
    }
    let white = RgbaImage::from_pixel(64, 64, Rgba([211, 235, 234, 255]));
    opts.lighting = true;
    for (level, expected) in [(0, [23u8, 26, 26]), (15, [156, 174, 173])] {
        opts.level = level;
        let lit = renderer
            .render(&Scene::new(&model, &white, &camera, &opts), size)
            .unwrap();
        let actual = lit.get_pixel(size[0] / 2, size[1] / 2);
        for channel in 0..3 {
            assert!(
                actual[channel].abs_diff(expected[channel]) <= 1,
                "level {level}, actual {actual:?}"
            );
        }
    }

    // Mouselook changes the arm's shading in world space and keeps its HUD
    // geometry in place. Orbiting the full skin uses its own camera.
    let mut looking_east = camera;
    looking_east.look_drag(-600., -120.);
    for hand in [None, Some(Hand::Right)] {
        opts.first_person = hand;
        let normal = renderer
            .render(&Scene::new(&model, &white, &camera, &opts), size)
            .unwrap();
        let rotated = renderer
            .render(&Scene::new(&model, &white, &looking_east, &opts), size)
            .unwrap();
        assert_eq!(normal == rotated, hand.is_none());
        if hand.is_some() {
            let background = normal.get_pixel(0, 0);
            assert!(
                normal
                    .pixels()
                    .zip(rotated.pixels())
                    .all(|(a, b)| (a == background) == (b == background))
            );
        }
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
        let frame = renderer.render(&scene, size).unwrap();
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

fn reference_png(png: &[u8]) -> RgbImage {
    image::load_from_memory(png).unwrap().to_rgb8()
}

fn front_reference() -> RgbImage {
    // The published RGB fingerprint excludes the orientation cube at the right.
    let mut frame = RgbImage::from_pixel(800, 575, Rgb([135, 206, 235]));
    let model = reference_png(include_bytes!("fixtures/steve-front-v2.1.0.0.png"));
    image::imageops::replace(&mut frame, &model, 392, 141);
    frame
}

#[test]
fn front_reference_matches_the_original_opentk_capture() {
    let digest = Sha256::digest(front_reference().as_raw());
    assert_eq!(
        format!("{digest:x}"),
        "155d11b59a2c8a4d22f70e08be83db202c109dd41bd110b2f337f0987e0e9b3a"
    );
}

#[test]
#[ignore = "requires a graphics adapter"]
fn first_person_classic_grass_follows_the_camera_behind_the_hand() {
    let mut renderer = pollster::block_on(Renderer::new()).unwrap();
    let model = Model::builtin("Players/Steve").unwrap();
    let texture = RgbaImage::from_pixel(64, 64, Rgba([138, 100, 75, 255]));
    let mut camera = Camera::default();
    let mut options = Options {
        first_person: Some(Hand::Right),
        lighting: false,
        ..Default::default()
    };
    let size = [160, 120];
    let mut frame = |camera: &Camera, options: &Options| {
        renderer
            .render(&Scene::new(&model, &texture, camera, options), size)
            .unwrap()
    };
    let horizon = frame(&camera, &options);
    camera.look_drag(-120., 340.);
    let grass = frame(&camera, &options);
    options.grass = false;
    let blank = frame(&camera, &options);
    assert_ne!(horizon, grass);
    assert_ne!(grass.get_pixel(20, 90), blank.get_pixel(20, 90));
    // The hand remains paintable and opaque in front of both backgrounds.
    let scene = Scene::new(&model, &texture, &camera, &options);
    let mut hand_pixels = 0;
    for y in (2..size[1]).step_by(6) {
        for x in (2..size[0]).step_by(6) {
            if scene.pick(size, [x as f32 + 0.5, y as f32 + 0.5]).is_some() {
                assert_eq!(grass.get_pixel(x, y), blank.get_pixel(x, y));
                hand_pixels += 1;
            }
        }
    }
    assert!(hand_pixels > 10);
}

#[test]
#[ignore = "requires a graphics adapter"]
fn empty_hand_punches_mirror_in_the_hud_and_keep_their_projection() {
    let mut renderer = pollster::block_on(Renderer::new()).unwrap();
    let model = Model::builtin("Players/Steve").unwrap();
    let color = Rgba([209, 87, 53, 255]);
    let skin = RgbaImage::from_pixel(64, 64, color);
    let camera = Camera::default();
    let size = [192, 144];
    let mut frame = |hand, phase, fov| {
        let options = Options {
            first_person: Some(hand),
            hand_swing: phase,
            first_person_fov: fov,
            lighting: false,
            grass: false,
            background: [0., 0., 0., 1.],
            ..Default::default()
        };
        renderer
            .render(&Scene::new(&model, &skin, &camera, &options), size)
            .unwrap()
    };
    for phase in [0., 1. / 3.] {
        let right = frame(Hand::Right, phase, 70);
        let left = frame(Hand::Left, phase, 70);
        let mut hand_pixels = 0;
        let mut mirror_error = 0;
        for (x, y, p) in right.enumerate_pixels() {
            hand_pixels += usize::from(*p == color);
            let opposite = left[(size[0] - 1 - x, y)];
            mirror_error += usize::from((*p == color) != (opposite == color));
        }
        assert!(hand_pixels > 300);
        assert!(mirror_error < 15, "{mirror_error} silhouette pixels differ");
        assert_eq!(right, frame(Hand::Right, phase, 110));
        assert_eq!(left, frame(Hand::Left, phase, 30));
    }
    for hand in [Hand::Left, Hand::Right] {
        let rest = frame(hand, 0., 70);
        let punch = frame(hand, 1. / 3., 70);
        assert!(
            rest.pixels()
                .zip(punch.pixels())
                .filter(|(a, b)| a != b)
                .count()
                > 1000
        );
    }
}

/// Original OpenTK screenshots include the entire model plus a two-pixel sky
/// margin, clipped to the viewport edge for the first-person hand crops.
#[test]
#[ignore = "requires a graphics adapter"]
fn steve_matches_the_forks_camera_and_first_person_views() {
    let model = Model::builtin("Players/Steve").unwrap();
    let texture = model.default_texture().unwrap();
    let mut renderer = pollster::block_on(Renderer::new()).unwrap();
    let mut compare = |reference: RgbImage,
                       [left, top]: [u32; 2],
                       size,
                       camera: &Camera,
                       hand,
                       input: &RgbaImage,
                       layers: Option<bool>| {
        let options = Options {
            grass: false,
            first_person: hand,
            layers: layers.is_some(),
            fast_layers: layers.unwrap_or_default(),
            ..Options::default()
        };
        let scene = Scene::new(&model, input, camera, &options);
        let frame = renderer.render(&scene, size).unwrap();
        let mut mismatched = 0;
        for (x, y, expected) in reference.enumerate_pixels() {
            let actual = frame.get_pixel(left + x, top + y);
            // The legacy fork used unit normals for all the green raised walls.
            // The mod's nonuniform scale changes those two face shades while
            // preserving the original color on its fast exterior quads.
            let wall = match (layers.is_some(), expected.0) {
                (true, [19, 148, 104]) => [18, 139, 97],
                (true, [13, 99, 70]) => [13, 97, 68],
                _ => expected.0,
            };
            let matches = |rgb: [u8; 3]| (0..3).all(|i| rgb[i].abs_diff(actual[i]) <= 1);
            if !matches(expected.0) && !matches(wall) {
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
        front_reference(),
        [0, 0],
        [930, 575],
        &front,
        None,
        &texture,
        None,
    );
    compare(
        reference_png(include_bytes!("fixtures/steve-orbit-v2.1.0.0.png")),
        [391, 144],
        [930, 575],
        &orbit,
        None,
        &texture,
        None,
    );
    compare(
        reference_png(include_bytes!("fixtures/steve-left-v2.1.0.0.png")),
        [38, 414],
        [930, 591],
        &front,
        Some(Hand::Left),
        &texture,
        None,
    );
    compare(
        reference_png(include_bytes!("fixtures/steve-right-v2.1.0.0.png")),
        [678, 414],
        [930, 591],
        &front,
        Some(Hand::Right),
        &texture,
        None,
    );
    let striped = image::load_from_memory(include_bytes!("fixtures/steve-striped-input.png"))
        .unwrap()
        .to_rgba8();
    for fast in [false, true] {
        compare(
            reference_png(include_bytes!("fixtures/steve-raised-v2.1.0.0.png")),
            [386, 136],
            [930, 575],
            &orbit,
            None,
            &striped,
            Some(fast),
        );
    }
}

#[test]
#[ignore = "requires a graphics adapter"]
fn timed_world_shares_camera_depth_and_light_with_skin() {
    use mcskin_renderer::WorldMesh;
    use std::sync::Arc;

    let mut renderer = pollster::block_on(Renderer::new()).unwrap();
    let mut model = Model::builtin("Players/Steve").unwrap();
    for part in &mut model.parts {
        part.visible = !part.overlay;
    }
    let texture = RgbaImage::from_pixel(64, 64, Rgba([200, 200, 200, 255]));
    let camera = Camera::default();
    let options = Options::default();
    let mesh = Arc::new(WorldMesh::plains());
    let size = [160, 180];
    let spawn = [0.5, 0., 0.5];
    let scene = |feet, ticks, locked| {
        Scene::new(&model, &texture, &camera, &options).with_world(&mesh, feet, ticks, locked)
    };
    let noon = scene(spawn, 6000, true);
    assert!(noon.pick(size, [80., 90.]).is_some());
    let day = renderer.render(&noon, size).unwrap();
    let night = renderer.render(&scene(spawn, 18000, true), size).unwrap();
    assert_ne!(day.get_pixel(0, 0), night.get_pixel(0, 0));
    assert!(day.get_pixel(80, 90)[0] > night.get_pixel(80, 90)[0]);
    let independent = renderer.render(&scene(spawn, 18000, false), size).unwrap();
    assert_eq!(night.get_pixel(0, 0), independent.get_pixel(0, 0));
    assert_eq!(day.get_pixel(80, 90), independent.get_pixel(80, 90));

    let underground = scene([0.5, -1.8, 0.5], 6000, true);
    let mut above = camera;
    above.snap("Top");
    let hidden = Scene::new(&model, &texture, &above, &options).with_world(
        &mesh,
        [0.5, -2.5, 0.5],
        6000,
        true,
    );
    assert!(hidden.pick(size, [80., 90.]).is_none());
    let moved = renderer.render(&underground, size).unwrap();
    assert_ne!(moved, day);
}

#[test]
#[ignore = "requires a graphics adapter"]
fn oriented_skin_and_paint_picker_share_the_fixed_world_camera() {
    let mut renderer = pollster::block_on(Renderer::new()).unwrap();
    let mut model = Model::builtin("Players/Steve").unwrap();
    for part in &mut model.parts {
        part.visible = !part.overlay;
    }
    let texture = RgbaImage::from_fn(64, 64, |x, y| Rgba([x as u8 * 3, y as u8 * 3, 205, 255]));
    let camera = Camera::default();
    let options = Options {
        lighting: false,
        ..Options::default()
    };
    let world = std::sync::Arc::new(mcskin_renderer::WorldMesh::superflat());
    let size = [212, 200];
    let spawn = world.spawn();
    let initial =
        Scene::new(&model, &texture, &camera, &options).with_world(&world, spawn, 6000, true);
    let anchor = initial.camera_anchor();
    let scene = Scene::new(&model, &texture, &camera, &options)
        .with_world(&world, spawn, 6000, true)
        .with_player_transform(
            [spawn[0] + 0.8, 0.3, spawn[2]],
            [12., 54., -8.],
            Some(anchor),
        );
    let frame = renderer.render(&scene, size).unwrap();
    let initial_frame = renderer.render(&initial, size).unwrap();
    assert_ne!(frame, initial_frame);
    // Outside the body the stationary camera renders exactly the same world.
    assert_eq!(frame.get_pixel(15, 20), initial_frame.get_pixel(15, 20));
    assert_eq!(frame.get_pixel(15, 190), initial_frame.get_pixel(15, 190));
    let mut checked = 0;
    for y in (15..180).step_by(3) {
        for x in (15..192).step_by(3) {
            let pos = [x as f32 + 0.5, y as f32 + 0.5];
            if let Some(hit) = scene.pick(size, pos) {
                let samples = scene.pick_path(
                    size,
                    [pos[0] - 0.5, pos[1] - 0.5],
                    [pos[0] + 0.5, pos[1] + 0.5],
                    false,
                );
                if samples.iter().all(|h| *h == Some(hit)) {
                    assert_eq!(
                        frame.get_pixel(x, y),
                        texture.get_pixel(hit.pixel[0], hit.pixel[1])
                    );
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 60, "only {checked} visible interior texels");
}

#[test]
#[ignore = "requires a graphics adapter"]
fn day_and_noon_render_the_sun_at_the_vanilla_elevations() {
    let mut renderer = pollster::block_on(Renderer::new()).unwrap();
    let world = std::sync::Arc::new(mcskin_renderer::WorldMesh::superflat());
    let model = Model::builtin("Players/Steve").unwrap();
    let texture = model.default_texture().unwrap();
    let options = Options {
        first_person: Some(Hand::Right),
        ..Options::default()
    };
    let mut sample = |elevation: f32, time| {
        let mut camera = Camera::default();
        camera.look_drag(-90.0 / 0.15, -elevation / 0.15);
        // Stand above the cloud layer to keep it from occluding the sun.
        let scene = Scene::new(&model, &texture, &camera, &options).with_world(
            &world,
            [0.0, 200.0, 0.0],
            time,
            true,
        );
        *renderer
            .render(&scene, [129, 129])
            .unwrap()
            // Sample the solar disc just off both arms of the first-person crosshair.
            .get_pixel(66, 66)
    };

    let sun = Rgba([255, 255, 255, 255]);
    assert_eq!(sample(12.3711, 0), sun);
    assert_eq!(sample(27.54568, 1000), sun);
    assert_eq!(sample(90.0, 6000), sun);
    let eastern_sky = sample(27.54568, 6000);
    let overhead_sky = sample(90.0, 1000);
    assert!(eastern_sky[0] < 150 && overhead_sky[0] < eastern_sky[0]);
    assert_eq!((eastern_sky[2], overhead_sky[2]), (255, 255));
}

#[test]
#[ignore = "requires a graphics adapter"]
fn walking_bobs_the_foreground_while_the_sky_tracks_only_the_look_direction() {
    use mcskin_renderer::{WalkController, WalkView, WorldMesh};
    use std::sync::Arc;

    let mut renderer = pollster::block_on(Renderer::new()).unwrap();
    let model = Model::builtin("Players/Steve").unwrap();
    let skin = model.default_texture().unwrap();
    let world = Arc::new(WorldMesh::superflat());
    let feet = world.spawn();
    let options = Options {
        first_person: Some(Hand::Right),
        ..Options::default()
    };
    let still =
        WalkController::new(feet.map(f64::from), -std::f32::consts::FRAC_PI_2, -0.20).view();
    let mut render = |view: WalkView| {
        let camera = Camera::default().with_walk_view(view);
        let scene =
            Scene::new(&model, &skin, &camera, &options).with_world(&world, feet, 1000, true);
        renderer.render(&scene, [180, 128]).unwrap()
    };
    let idle = render(still);
    let stride = render(WalkView {
        bob_phase: 1.2,
        bob_amplitude: 0.1,
        ..still
    });
    let turned = render(WalkView {
        yaw: still.yaw + 1.,
        ..still
    });
    let sky = |frame: &RgbaImage| image::imageops::crop_imm(frame, 0, 0, 180, 42).to_image();
    assert_eq!(sky(&idle), sky(&stride));
    assert_ne!(sky(&idle), sky(&turned));
    assert_ne!(idle, stride);
}

#[test]
#[ignore = "requires a graphics adapter"]
fn mob_toggle_hides_mobs_while_keeping_non_mob_entities_and_blocks() {
    use flate2::{Compression, write::GzEncoder};
    use mcskin_renderer::{WalkController, WorldMesh, litematic::Litematic};
    use std::sync::Arc;
    use valence_nbt::{List, compound};

    let ghast = compound! {
        "id" => "minecraft:happy_ghast",
        "Pos" => List::Double(vec![1.5, 1., 1.5]),
        "Rotation" => List::Float(vec![0., 0.]),
        "equipment" => compound! {
            "body" => compound! { "id" => "minecraft:purple_harness" }
        },
    };
    let cart = compound! {
        "id" => "minecraft:hopper_minecart",
        "Pos" => List::Double(vec![14.5, 1., 1.5]),
        "Rotation" => List::Float(vec![0., 0.]),
    };
    let root = compound! {
        "Version" => 7,
        "Regions" => compound! {
            "main" => compound! {
                "Position" => compound! {"x" => 0, "y" => 0, "z" => 0},
                "Size" => compound! {"x" => 16, "y" => 8, "z" => 8},
                "BlockStatePalette" => List::Compound(vec![compound! {"Name" => "minecraft:air"}]),
                "BlockStates" => vec![0i64; 32],
                "Entities" => List::Compound(vec![ghast, cart]),
            }
        }
    };
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    valence_nbt::to_binary(&root, &mut encoder, "").unwrap();
    let schematic = Litematic::from_bytes(&encoder.finish().unwrap()).unwrap();
    let world = Arc::new(WorldMesh::from_litematic(&schematic).unwrap());

    let mut renderer = pollster::block_on(Renderer::new()).unwrap();
    let model = Model::builtin("Players/Steve").unwrap();
    let skin = model.default_texture().unwrap();
    let mut render = |eye: [f64; 3], yaw: f32, show_mobs: bool| {
        let view = WalkController::new(eye, yaw, 0.).view();
        let camera = Camera::default().with_walk_view(view);
        let options = Options {
            first_person: Some(Hand::Right),
            show_mobs,
            ..Options::default()
        };
        let scene = Scene::new(&model, &skin, &camera, &options)
            .with_world(&world, [eye[0] as f32, eye[1] as f32, eye[2] as f32], 6000, true);
        renderer.render(&scene, [160, 120]).unwrap()
    };

    // Looking straight at the happy ghast from z = 9 toward -Z (yaw = PI).
    let with_mobs = render([1.5, 2.0, 9.0], std::f32::consts::PI, true);
    let without_mobs = render([1.5, 2.0, 9.0], std::f32::consts::PI, false);
    assert_ne!(with_mobs, without_mobs);

    // Looking toward +X at the hopper minecart (with the happy ghast behind the camera) keeps it visible.
    let cart_with = render([10.5, 0.2, 1.5], -std::f32::consts::FRAC_PI_2, true);
    let cart_without = render([10.5, 0.2, 1.5], -std::f32::consts::FRAC_PI_2, false);
    assert_eq!(cart_with, cart_without);
    let empty_sky = render([10.5, 0.2, 1.5], std::f32::consts::FRAC_PI_2, false);
    assert_ne!(cart_without, empty_sky);
}
