use crate::litematic::BlockState;
use flate2::read::GzDecoder;
use glam::{Vec2, Vec3};
use image::RgbaImage;
use serde_json::Value;
use std::{borrow::Cow, collections::HashMap, io::Read, sync::LazyLock};

type Rule = (Value, Vec<(usize, u32)>);
pub(super) struct Library {
    rules: HashMap<String, Vec<Rule>>,
    defaults: HashMap<String, HashMap<String, String>>,
    pub models: Vec<Model>,
    pub fluids: [Sprite; 5],
}

#[derive(Clone, Copy)]
pub(super) struct Sprite {
    origin: Vec2,
    size: Vec2,
}

impl Sprite {
    pub(super) fn uv(self, local: Vec2) -> Vec2 {
        atlas_uv(
            self.origin + local.clamp(Vec2::splat(0.0001), Vec2::splat(0.9999)) * self.size,
            0,
        )
    }
}

pub(super) struct Model {
    pub opaque_cube: bool,
    pub full_cube: bool,
    pub ambient_occlusion: bool,
    pub occluder: [[u16; 16]; 6],
    pub faces: Vec<ModelFace>,
}

/// Axis-aligned 16×16 sub-block coverage on one cell boundary plane (`[row_start..row_end)` × `col_mask`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FaceRect {
    pub row_start: u8,
    pub row_end: u8,
    pub col_mask: u16,
}

pub(super) struct ModelFace {
    pub p: [Vec3; 4],
    pub uv: [Vec2; 4],
    pub cull: Option<usize>,
    pub footprint: Option<FaceRect>,
    pub tinted: bool,
    pub translucent: bool,
    pub normal: Vec3,
    pub direction: usize,
    pub shade: f32,
    pub emission: u8,
    pub planar: bool,
    pub boundary: bool,
}

/// Block UVs, entity skins and sign glyphs share one texture binding.
pub(super) struct Atlas {
    pub image: RgbaImage,
    entity_x: u32,
    sign_x: u32,
}

pub(super) static ATLAS: LazyLock<Atlas> = LazyLock::new(|| {
    let decode = |bytes: &[u8]| {
        image::load_from_memory(bytes)
            .expect("bundled world atlas")
            .into_rgba8()
    };
    let blocks = decode(include_bytes!("../../assets/world/blocks.png"));
    let entities = decode(include_bytes!("../../assets/world/entities.png"));
    let signs = decode(include_bytes!("../../assets/world/signs.png"));
    // A single horizontal row keeps all three sheets within WebGL 2's
    // guaranteed 2048-pixel texture extent. Each sheet keeps its own stride.
    let entity_x = blocks.width();
    let sign_x = entity_x + entities.width();
    let mut image = RgbaImage::new(
        sign_x + signs.width(),
        blocks.height().max(entities.height()).max(signs.height()),
    );
    image::imageops::replace(&mut image, &blocks, 0, 0);
    image::imageops::replace(&mut image, &entities, entity_x.into(), 0);
    image::imageops::replace(&mut image, &signs, sign_x.into(), 0);
    Atlas {
        image,
        entity_x,
        sign_x,
    }
});

fn atlas_uv(pixel: Vec2, x_offset: u32) -> Vec2 {
    (pixel + Vec2::X * x_offset as f32)
        / Vec2::new(ATLAS.image.width() as f32, ATLAS.image.height() as f32)
}

pub(super) fn sign_uv(pixel: Vec2) -> Vec2 {
    atlas_uv(pixel, ATLAS.sign_x)
}

pub(super) fn entity_uv(pixel: Vec2) -> Vec2 {
    atlas_uv(pixel, ATLAS.entity_x)
}

pub(super) fn entity_alpha([x, y]: [u32; 2]) -> u8 {
    ATLAS.image.get_pixel(ATLAS.entity_x + x, y)[3]
}

pub(super) static LIBRARY: LazyLock<Library> = LazyLock::new(|| {
    let mut bytes = Vec::new();
    GzDecoder::new(include_bytes!("../../assets/world/models.bin.gz").as_slice())
        .read_to_end(&mut bytes)
        .expect("bundled block geometry");
    let mut models = Vec::new();
    let sprite_count = u16::from_le_bytes([bytes[0], bytes[1]]) as usize;
    let table_end = 2 + sprite_count * 8;
    let sprites: Vec<_> = bytes[2..table_end]
        .as_chunks::<8>()
        .0
        .iter()
        .map(|entry| {
            let px = |i| f32::from(u16::from_le_bytes([entry[i], entry[i + 1]]));
            Sprite {
                origin: Vec2::new(px(0), px(2)),
                size: Vec2::new(px(4), px(6)),
            }
        })
        .collect();
    let fluids = std::array::from_fn(|i| {
        let start = table_end + 2 * i;
        sprites[u16::from_le_bytes([bytes[start], bytes[start + 1]]) as usize]
    });
    let mut data = &bytes[table_end + 10..];
    while !data.is_empty() {
        let face_count = u16::from_le_bytes([data[0], data[1]]) as usize;
        let opaque_cube = data[2] & 1 != 0;
        let ambient_occlusion = data[2] & 2 != 0;
        let full_cube = data[2] & 4 != 0;
        data = &data[3..];
        let mut faces = Vec::with_capacity(face_count);
        let mut occluder = [[0u16; 16]; 6];
        for _ in 0..face_count {
            // Each signed coordinate is stored in 1/4096ths of a block or tile.
            let coordinate =
                |i: usize| i16::from_le_bytes([data[2 * i], data[2 * i + 1]]) as f32 / 4096.;
            let p = std::array::from_fn(|i| {
                Vec3::new(
                    coordinate(3 * i),
                    coordinate(3 * i + 1),
                    coordinate(3 * i + 2),
                )
            });
            let sprite = u16::from_le_bytes([data[40], data[41]]) as usize;
            let local_uv = std::array::from_fn(|i| {
                Vec2::new(coordinate(12 + 2 * i), coordinate(13 + 2 * i))
            });
            let uv = local_uv.map(|local| sprites[sprite].uv(local));
            let normal = (p[1] - p[0]).cross(p[3] - p[0]).normalize_or_zero();
            // Java's nearest cardinal direction supplies the sampling plane.
            let direction = super::DIRECTIONS
                .iter()
                .enumerate()
                .max_by(|(_, a), (_, b)| {
                    let dot = |d: &&[i32; 3]| Vec3::from_array(d.map(|v| v as f32)).dot(normal);
                    dot(a).total_cmp(&dot(b))
                })
                .map(|(i, _)| i)
                .unwrap();
            let axis = [1, 1, 2, 2, 0, 0][direction];
            let plane = p[0][axis];
            let planar = p.iter().all(|v| (v[axis] - plane).abs() < 0.0001);
            let boundary = planar
                && (if direction % 2 == 0 {
                    plane < 0.0001
                } else {
                    plane > 0.9999
                });
            let translucent = data[42] & 8 != 0;
            let footprint = boundary
                .then(|| face_footprint(&p, direction))
                .flatten();
            let shade_direction = ((data[43] >> 1) & 7)
                .checked_sub(1)
                .map(usize::from)
                .unwrap_or(direction);
            faces.push(ModelFace {
                p,
                uv,
                cull: (data[42] & 7 < 6).then_some((data[42] & 7) as usize),
                footprint,
                tinted: data[43] & 1 != 0,
                translucent,
                normal,
                direction,
                planar,
                boundary,
                shade: [0.5, 1., 0.8, 0.8, 0.6, 0.6][shade_direction],
                emission: data[43] >> 4,
            });
            if boundary && !translucent && sprite_rect_opaque(sprites[sprite], local_uv) {
                add_occluder_rect(&mut occluder[direction], &p, direction);
            }
            data = &data[44..];
        }
        models.push(Model {
            opaque_cube,
            full_cube,
            ambient_occlusion,
            occluder,
            faces,
        });
    }
    let rules = serde_json::from_reader(GzDecoder::new(
        include_bytes!("../../assets/world/states.json.gz").as_slice(),
    ))
    .expect("bundled blockstate definitions");
    let defaults = serde_json::from_reader(GzDecoder::new(
        include_bytes!("../../assets/world/defaults.json.gz").as_slice(),
    ))
    .expect("registered block state defaults");
    Library {
        rules,
        defaults,
        models,
        fluids,
    }
});

fn matches_rule(predicate: &Value, state: &BlockState) -> bool {
    predicate.as_object().is_some_and(|object| {
        object.iter().all(|(key, value)| match key.as_str() {
            "OR" => value
                .as_array()
                .is_some_and(|a| a.iter().any(|v| matches_rule(v, state))),
            "AND" => value
                .as_array()
                .is_some_and(|a| a.iter().all(|v| matches_rule(v, state))),
            _ => value.as_str().is_some_and(|expected| {
                state.properties.get(key).is_some_and(|actual| {
                    let (negative, alternatives) = expected
                        .strip_prefix('!')
                        .map_or((false, expected), |s| (true, s));
                    alternatives.split('|').any(|s| s == actual) != negative
                })
            }),
        })
    })
}

pub(super) struct Material {
    pub fluid: Option<super::fluid::Fluid>,
    pub water_overlay: bool,
    pub physics: super::collision::BlockPhysics,
    pub choices: Vec<Vec<(usize, u32)>>,
    pub opaque: bool,
    pub full_shape: bool,
    pub darkens_ambient: bool,
    pub fullbright: bool,
    pub dampening: u8,
    pub barriers: u8,
    pub occluder: [[u16; 16]; 6],
    pub occluder_any: u8,
    pub occluder_full: u8,
    pub tint: [f32; 3],
    pub emission: u8,
    pub merge: Option<Box<str>>,
}

impl Material {
    #[inline]
    pub fn occludes(&self, side: usize, rect: FaceRect) -> bool {
        let bit = 1u8 << side;
        if self.occluder_full & bit != 0 {
            return true;
        }
        if self.occluder_any & bit == 0 {
            return false;
        }
        let mask = rect.col_mask;
        self.occluder[side][usize::from(rect.row_start)..usize::from(rect.row_end)]
            .iter()
            .all(|&row| row & mask == mask)
    }

    pub fn new(state: &BlockState) -> Self {
        let name = state.name.strip_prefix("minecraft:").unwrap_or(&state.name);
        let mut resolved = Cow::Borrowed(state);
        if let Some(defaults) = LIBRARY.defaults.get(name) {
            for (key, value) in defaults {
                if !state.properties.contains_key(key) {
                    resolved
                        .to_mut()
                        .properties
                        .insert(key.clone(), value.clone());
                }
            }
        }
        let state = resolved.as_ref();
        let definitions = LIBRARY
            .rules
            .get(name)
            .unwrap_or(&LIBRARY.rules["_missing"]);
        let choices: Vec<_> = definitions
            .iter()
            .filter(|(predicate, _)| matches_rule(predicate, state))
            .map(|(_, choices)| choices.clone())
            .collect();
        let opaque = choices.iter().any(|variants| {
            variants
                .iter()
                .all(|(id, _)| LIBRARY.models[*id].opaque_cube)
        });
        let full_shape = choices
            .iter()
            .any(|variants| variants.iter().all(|(id, _)| LIBRARY.models[*id].full_cube));
        let transparent_glass = name.ends_with("glass") || name == "barrier";
        let darkens_ambient = full_shape && !transparent_glass;
        let dampening = if opaque || name == "tinted_glass" {
            15
        } else if (full_shape && !transparent_glass)
            || name == "water"
            || state
                .properties
                .get("waterlogged")
                .is_some_and(|s| s == "true")
        {
            1
        } else {
            0
        };
        // Java enables face-shape light occlusion on these partial block classes.
        // Keep their occupied boundary separate from volume opacity: a slab
        // closes one face while the empty side still receives lateral light.
        let shaped = name.ends_with("_slab")
            || name.ends_with("_stairs")
            || name.ends_with("_shelf")
            || matches!(
                name,
                "daylight_detector"
                    | "enchanting_table"
                    | "end_portal_frame"
                    | "farmland"
                    | "lectern"
                    | "dirt_path"
                    | "sculk_sensor"
                    | "calibrated_sculk_sensor"
                    | "sculk_shrieker"
                    | "snow"
                    | "stonecutter"
                    | "piston"
                    | "sticky_piston"
                    | "piston_head"
            );
        let barriers = if shaped && !opaque {
            choices.iter().fold(0, |mask, variants| {
                mask | variants.iter().fold(63, |shared, (id, _)| {
                    shared & boundary_mask(&LIBRARY.models[*id])
                })
            })
        } else {
            0
        };
        let tint = match name {
            "water" | "bubble_column" | "water_cauldron" => [63, 118, 228],
            "spruce_leaves" => [97, 153, 97],
            "birch_leaves" => [128, 167, 85],
            "lily_pad" => [32, 128, 48],
            "redstone_wire" => {
                let power = level(state, "power") as f32 / 15.;
                [
                    (if power == 0. { 0.3 } else { 0.4 + power * 0.6 } * 255.) as u8,
                    ((power * power * 0.7 - 0.5).max(0.) * 255.) as u8,
                    ((power * power * 0.6 - 0.7).max(0.) * 255.) as u8,
                ]
            }
            "vine" | "oak_leaves" | "jungle_leaves" | "acacia_leaves" | "dark_oak_leaves"
            | "mangrove_leaves" => [119, 171, 47],
            "leaf_litter" => [163, 117, 70],
            "attached_melon_stem" | "attached_pumpkin_stem" => [224, 199, 28],
            "melon_stem" | "pumpkin_stem" => {
                let age = level(state, "age").min(7);
                [age * 32, 255 - age * 8, age * 4]
            }
            "large_fern" | "tall_grass" | "fern" | "short_grass" | "potted_fern" | "bush"
            | "grass_block" | "pink_petals" | "wildflowers" | "sugar_cane" => [145, 189, 89],
            // Java leaves an unregistered tint white (e.g. the pink cherry canopy).
            _ => [255; 3],
        };
        let mut occluder = [[0u16; 16]; 6];
        for variants in &choices {
            let Some(&(first, _)) = variants.first() else {
                continue;
            };
            let mut shared = LIBRARY.models[first].occluder;
            for &(id, _) in &variants[1..] {
                let other = &LIBRARY.models[id].occluder;
                for d in 0..6 {
                    for row in 0..16 {
                        shared[d][row] &= other[d][row];
                    }
                }
            }
            for d in 0..6 {
                for row in 0..16 {
                    occluder[d][row] |= shared[d][row];
                }
            }
        }
        let mut occluder_any = 0u8;
        let mut occluder_full = 0u8;
        for (d, rows) in occluder.iter().enumerate() {
            if rows.iter().any(|&r| r != 0) {
                occluder_any |= 1 << d;
            }
            if rows.iter().all(|&r| r == u16::MAX) {
                occluder_full |= 1 << d;
            }
        }
        let merge =
            name.contains("glass") || matches!(name, "water" | "lava" | "ice" | "brittle_ice");
        Self {
            fluid: super::fluid::Fluid::from_state(name, state),
            water_overlay: name.ends_with("glass")
                || name.ends_with("_leaves")
                || matches!(name, "ice" | "brittle_ice"),
            physics: super::collision::BlockPhysics::from_state(state),
            choices,
            opaque,
            full_shape,
            darkens_ambient,
            fullbright: name == "magma_block"
                || (name.ends_with("sculk_sensor")
                    && state
                        .properties
                        .get("sculk_sensor_phase")
                        .is_some_and(|phase| phase == "active")),
            dampening,
            barriers,
            occluder,
            occluder_any,
            occluder_full,
            tint: tint.map(|n| n as f32 / 255.),
            emission: emission(name, state),
            merge: merge.then(|| name.into()),
        }
    }
}

fn sprite_rect_opaque(sprite: Sprite, local_uv: [Vec2; 4]) -> bool {
    let lo = local_uv
        .into_iter()
        .reduce(Vec2::min)
        .unwrap()
        .clamp(Vec2::ZERO, Vec2::ONE);
    let hi = local_uv
        .into_iter()
        .reduce(Vec2::max)
        .unwrap()
        .clamp(Vec2::ZERO, Vec2::ONE);
    let img = &ATLAS.image;
    let x0 = (sprite.origin.x + lo.x * sprite.size.x)
        .floor()
        .clamp(0., img.width() as f32) as u32;
    let y0 = (sprite.origin.y + lo.y * sprite.size.y)
        .floor()
        .clamp(0., img.height() as f32) as u32;
    let x1 = (sprite.origin.x + hi.x * sprite.size.x)
        .ceil()
        .clamp(0., img.width() as f32) as u32;
    let y1 = (sprite.origin.y + hi.y * sprite.size.y)
        .ceil()
        .clamp(0., img.height() as f32) as u32;
    if x1 <= x0 || y1 <= y0 {
        return false;
    }
    for y in y0..y1 {
        for x in x0..x1 {
            if img.get_pixel(x, y)[3] < 255 {
                return false;
            }
        }
    }
    true
}

/// Outward-rounded 16×16 footprint on a boundary plane; returns `None` if vertices extend
/// outside `[0, 1]` on the tangent axes.
fn face_footprint(p: &[Vec3; 4], direction: usize) -> Option<FaceRect> {
    let axis = [1, 1, 2, 2, 0, 0][direction];
    let a = (axis + 1) % 3;
    let b = (axis + 2) % 3;
    let lo = p.iter().copied().reduce(Vec3::min)?;
    let hi = p.iter().copied().reduce(Vec3::max)?;
    if lo[a] < -0.0001 || hi[a] > 1.0001 || lo[b] < -0.0001 || hi[b] > 1.0001 {
        return None;
    }
    let a0 = (lo[a].clamp(0., 1.) * 16. + 1e-4).floor().clamp(0., 16.) as u32;
    let a1 = (hi[a].clamp(0., 1.) * 16. - 1e-4).ceil().clamp(0., 16.) as u32;
    let b0 = (lo[b].clamp(0., 1.) * 16. + 1e-4).floor().clamp(0., 16.) as u8;
    let b1 = (hi[b].clamp(0., 1.) * 16. - 1e-4).ceil().clamp(0., 16.) as u8;
    if a1 <= a0 || b1 <= b0 {
        return None;
    }
    Some(FaceRect {
        row_start: b0,
        row_end: b1,
        col_mask: (((1u32 << (a1 - a0)) - 1) << a0) as u16,
    })
}

/// Inward-rounded 16×16 occluder rectangle for an axis-aligned opaque boundary face.
fn add_occluder_rect(rows: &mut [u16; 16], p: &[Vec3; 4], direction: usize) {
    let axis = [1, 1, 2, 2, 0, 0][direction];
    let a = (axis + 1) % 3;
    let b = (axis + 2) % 3;
    let edge = p[1] - p[0];
    if edge[a].abs() > 1e-4 && edge[b].abs() > 1e-4 {
        return;
    }
    let lo = p
        .iter()
        .copied()
        .reduce(Vec3::min)
        .unwrap()
        .clamp(Vec3::ZERO, Vec3::ONE)
        * 16.;
    let hi = p
        .iter()
        .copied()
        .reduce(Vec3::max)
        .unwrap()
        .clamp(Vec3::ZERO, Vec3::ONE)
        * 16.;
    let x0 = (lo[a] - 1e-4).ceil().clamp(0., 16.) as u32;
    let x1 = (hi[a] + 1e-4).floor().clamp(0., 16.) as u32;
    let y0 = (lo[b] - 1e-4).ceil().clamp(0., 16.) as usize;
    let y1 = (hi[b] + 1e-4).floor().clamp(0., 16.) as usize;
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let bits = (((1u32 << (x1 - x0)) - 1) << x0) as u16;
    for row in &mut rows[y0..y1] {
        *row |= bits;
    }
}

// Unite the axis-aligned rectangles in each boundary plane. A complete
// 16x16 mask covers the side, including stair faces made from two cuboids.
fn boundary_mask(model: &Model) -> u8 {
    let mut faces = [[0u16; 16]; 6];
    for q in &model.faces {
        if !q.boundary {
            continue;
        }
        let axis = [1, 1, 2, 2, 0, 0][q.direction];
        let a = (axis + 1) % 3;
        let b = (axis + 2) % 3;
        let edge = q.p[1] - q.p[0];
        if edge[a] != 0. && edge[b] != 0. {
            continue;
        }
        let lo =
            q.p.iter()
                .copied()
                .reduce(Vec3::min)
                .unwrap()
                .clamp(Vec3::ZERO, Vec3::ONE)
                * 16.;
        let hi =
            q.p.iter()
                .copied()
                .reduce(Vec3::max)
                .unwrap()
                .clamp(Vec3::ZERO, Vec3::ONE)
                * 16.;
        let (x0, x1) = (lo[a].ceil() as u32, hi[a].floor() as u32);
        if x1 <= x0 {
            continue;
        }
        let bits = (((1u32 << (x1 - x0)) - 1) << x0) as u16;
        for row in
            &mut faces[q.direction][lo[b].ceil() as usize..hi[b].floor().max(lo[b].ceil()) as usize]
        {
            *row |= bits;
        }
    }
    faces.into_iter().enumerate().fold(0, |mask, (d, rows)| {
        mask | (u8::from(rows.iter().all(|r| *r == u16::MAX)) << d)
    })
}

fn level(state: &BlockState, key: &str) -> u8 {
    state
        .properties
        .get(key)
        .and_then(|s| s.parse::<u8>().ok())
        .unwrap_or_default()
        .min(15)
}

fn emission(name: &str, state: &BlockState) -> u8 {
    let prop = |key| state.properties.get(key).map(String::as_str);
    let lit = prop("lit").map_or(
        matches!(
            name,
            "campfire" | "soul_campfire" | "redstone_torch" | "redstone_wall_torch"
        ),
        |s| s == "true",
    );
    match name {
        "light" => level(state, "level"),
        "glowstone"
        | "sea_lantern"
        | "shroomlight"
        | "jack_o_lantern"
        | "beacon"
        | "conduit"
        | "lava"
        | "lantern"
        | "fire"
        | "ochre_froglight"
        | "verdant_froglight"
        | "pearlescent_froglight"
        | "lava_cauldron"
        | "end_gateway"
        | "end_portal" => 15,
        n if n.ends_with("copper_lantern") => 15,
        n if n.ends_with("copper_bulb") && lit => {
            let n = n.strip_prefix("waxed_").unwrap_or(n);
            if n.starts_with("exposed") {
                12
            } else if n.starts_with("weathered") {
                8
            } else if n.starts_with("oxidized") {
                4
            } else {
                15
            }
        }
        "respawn_anchor" => 15 * level(state, "charges").min(4) / 4,
        "sea_pickle" if prop("waterlogged") != Some("false") => {
            3 + 3 * level(state, "pickles").clamp(1, 4)
        }
        "trial_spawner" => match prop("trial_spawner_state") {
            Some("waiting_for_players") => 4,
            Some("active" | "waiting_for_reward_ejection" | "ejecting_reward") => 8,
            _ => 0,
        },
        "vault" => {
            if matches!(
                prop("vault_state"),
                Some("active" | "unlocking" | "ejecting")
            ) {
                12
            } else {
                6
            }
        }
        "redstone_ore" | "deepslate_redstone_ore" if lit => 9,
        "crying_obsidian" => 10,
        "enchanting_table" | "ender_chest" => 7,
        "glow_lichen"
            if ["up", "down", "north", "south", "east", "west"]
                .into_iter()
                .any(|side| prop(side) == Some("true")) =>
        {
            7
        }
        "sculk_catalyst" => 6,
        "amethyst_cluster" => 5,
        "large_amethyst_bud" | "ice_crystal" => 4,
        "medium_amethyst_bud" | "firefly_bush" => 2,
        "brown_mushroom"
        | "brewing_stand"
        | "end_portal_frame"
        | "dragon_egg"
        | "small_amethyst_bud"
        | "sculk_sensor"
        | "calibrated_sculk_sensor" => 1,
        n if n.ends_with("candle_cake") && lit => 3,
        "campfire" | "redstone_lamp" if lit => 15,
        "torch" | "wall_torch" | "end_rod" | "copper_torch" | "copper_wall_torch" => 14,
        "furnace" | "smoker" | "blast_furnace" if lit => 13,
        "nether_portal" => 11,
        "soul_fire" | "soul_lantern" | "soul_torch" | "soul_wall_torch" => 10,
        "soul_campfire" if lit => 10,
        "redstone_torch" | "redstone_wall_torch" if lit => 7,
        "magma_block" => 3,
        n if n.ends_with("candle") && lit => 3 * level(state, "candles").clamp(1, 4),
        "cave_vines" | "cave_vines_plant"
            if state.properties.get("berries").is_some_and(|v| v == "true") =>
        {
            14
        }
        _ => 0,
    }
}

#[cfg(test)]
mod atlas_tests {
    use super::*;
    use image::GenericImageView;

    fn check_sheet(png: &[u8], uv: impl Fn(Vec2) -> Vec2) -> RgbaImage {
        let sheet = image::load_from_memory(png).unwrap().into_rgba8();
        let atlas = &ATLAS.image;
        let size = Vec2::new(atlas.width() as f32, atlas.height() as f32);
        let origin = (uv(Vec2::ZERO) * size).round();
        let [x, y] = origin.as_uvec2().to_array();
        let (width, height) = sheet.dimensions();
        assert!(atlas.view(x, y, width, height).to_image() == sheet);
        let last_center = Vec2::new(width as f32, height as f32) - 0.5;
        assert!((uv(last_center) * size - last_center - origin).length() < 0.001);
        sheet
    }

    #[test]
    fn fractional_model_uvs_keep_every_sign_texel_and_unprefixed_materials_resolve() {
        let model = |name: &str| {
            let material = Material::new(&BlockState {
                name: format!("minecraft:{name}"),
                properties: Default::default(),
            });
            &LIBRARY.models[material.choices[0][0].0]
        };
        let atlas = &ATLAS.image;
        let size = Vec2::new(atlas.width() as f32, atlas.height() as f32);
        let sign = model("oak_sign")
            .faces
            .iter()
            .find(|f| f.normal.y > 0.99)
            .unwrap();
        // The sign board's top strip spans [0,0,12,1] on a 32px texture.
        let span = (sign.uv[2] - sign.uv[0]).abs() * size;
        assert_eq!(span.round().as_uvec2().to_array(), [24, 2]);
        let origin = (sign.uv[0] * size).floor().as_uvec2();
        assert_eq!(
            atlas.get_pixel(origin.x + 1, origin.y + 1).0,
            [103, 80, 44, 255]
        );

        let core = model("heavy_core")
            .faces
            .iter()
            .find(|f| f.normal.y > 0.99)
            .unwrap();
        let origin = (core.uv[0] * size).floor().as_uvec2();
        assert_eq!(atlas.get_pixel(origin.x, origin.y).0, [146, 153, 171, 255]);
        assert!(model("glass").faces.iter().all(|f| f.translucent));
    }

    #[test]
    fn minecraft_26_4_blocks_resolve_with_z_rotations_light_and_ice_merging() {
        let material = |name: &str, properties: &[(&str, &str)]| {
            Material::new(&BlockState {
                name: format!("minecraft:{name}"),
                properties: properties
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            })
        };
        for name in [
            "icicle",
            "ice_crystal",
            "brittle_ice",
            "snow_bricks",
            "calcite_pillar",
        ] {
            assert!(LIBRARY.rules.contains_key(name), "{name} has no blockstate");
        }
        assert!(material("packed_ice_bricks", &[]).opaque);
        // An upward icicle is the downward model turned 180 degrees about Z,
        // so the top texel row moves from the block's top to its floor.
        let top_row_height = |direction: &str| {
            let icicle = material(
                "icicle",
                &[("thickness", "tip"), ("vertical_direction", direction)],
            );
            let face = &LIBRARY.models[icicle.choices[0][0].0].faces[0];
            let top = (0..4)
                .min_by(|&a, &b| face.uv[a].y.total_cmp(&face.uv[b].y))
                .unwrap();
            face.p[top].y
        };
        assert!(top_row_height("down") > 0.5 && top_row_height("up") < 0.5);
        assert_eq!(material("ice_crystal", &[]).emission, 4);
        let brittle = material("brittle_ice", &[("age", "2")]);
        assert!(brittle.water_overlay && brittle.merge.as_deref() == Some("brittle_ice"));
    }

    #[test]
    fn world_sheets_fit_downlevel_limits_and_sample_the_original_pixels() {
        assert!(ATLAS.image.width().max(ATLAS.image.height()) <= 2048);
        check_sheet(include_bytes!("../../assets/world/blocks.png"), |p| {
            atlas_uv(p, 0)
        });
        let entities = check_sheet(include_bytes!("../../assets/world/entities.png"), entity_uv);
        for alpha in [0, 255] {
            let (x, y, _) = entities
                .enumerate_pixels()
                .find(|(_, _, p)| p[3] == alpha)
                .unwrap();
            assert_eq!(entity_alpha([x, y]), alpha);
        }
        check_sheet(include_bytes!("../../assets/world/signs.png"), sign_uv);
    }
}
