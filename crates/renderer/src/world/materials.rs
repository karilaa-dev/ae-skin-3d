use crate::litematic::BlockState;
use flate2::read::GzDecoder;
use glam::{Vec2, Vec3};
use image::RgbaImage;
use serde_json::Value;
use std::{collections::HashMap, io::Read, sync::LazyLock};

type Rule = (Value, Vec<(usize, u32)>);
pub(super) struct Library {
    rules: HashMap<String, Vec<Rule>>,
    pub models: Vec<Model>,
}

pub(super) struct Model {
    pub opaque_cube: bool,
    pub faces: Vec<ModelFace>,
}

pub(super) struct ModelFace {
    pub p: [Vec3; 4],
    pub uv: [Vec2; 4],
    pub cull: Option<usize>,
    pub tinted: bool,
    pub translucent: bool,
    pub normal: Vec3,
}

pub(super) static ATLAS: LazyLock<RgbaImage> = LazyLock::new(|| {
    image::load_from_memory(include_bytes!("../../assets/world/blocks.png"))
        .expect("bundled block atlas")
        .into_rgba8()
});

pub(super) static LIBRARY: LazyLock<Library> = LazyLock::new(|| {
    let tiles_wide = ATLAS.width() / 16;
    let alpha: Vec<_> = (0..tiles_wide * tiles_wide)
        .map(|tile| {
            let x = (tile % tiles_wide) * 16;
            let y = (tile / tiles_wide) * 16;
            (0..16).any(|v| (0..16).any(|u| (1..255).contains(&ATLAS.get_pixel(x + u, y + v)[3])))
        })
        .collect();
    let mut bytes = Vec::new();
    GzDecoder::new(include_bytes!("../../assets/world/models.bin.gz").as_slice())
        .read_to_end(&mut bytes)
        .expect("bundled block geometry");
    let mut models = Vec::new();
    let mut data = bytes.as_slice();
    while !data.is_empty() {
        let face_count = u16::from_le_bytes([data[0], data[1]]) as usize;
        let opaque_cube = data[2] != 0;
        data = &data[3..];
        let mut faces = Vec::with_capacity(face_count);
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
            let tile = u16::from_le_bytes([data[40], data[41]]) as u32;
            let origin = Vec2::new((tile % tiles_wide) as f32, (tile / tiles_wide) as f32);
            let uv = std::array::from_fn(|i| {
                let local = Vec2::new(coordinate(12 + 2 * i), coordinate(13 + 2 * i));
                (origin + local.clamp(Vec2::splat(0.0001), Vec2::splat(0.9999))) / tiles_wide as f32
            });
            faces.push(ModelFace {
                p,
                uv,
                cull: (data[42] < 6).then_some(data[42] as usize),
                tinted: data[43] != 0,
                translucent: alpha[tile as usize],
                normal: (p[1] - p[0]).cross(p[3] - p[0]).normalize_or_zero(),
            });
            data = &data[44..];
        }
        models.push(Model { opaque_cube, faces });
    }
    let rules = serde_json::from_reader(GzDecoder::new(
        include_bytes!("../../assets/world/states.json.gz").as_slice(),
    ))
    .expect("bundled blockstate definitions");
    Library { rules, models }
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
    pub choices: Vec<Vec<(usize, u32)>>,
    pub opaque: bool,
    pub tint: [f32; 3],
    pub emission: u8,
    pub merge: Option<Box<str>>,
}

impl Material {
    pub fn new(state: &BlockState) -> Self {
        let name = state.name.strip_prefix("minecraft:").unwrap_or(&state.name);
        let definitions = LIBRARY
            .rules
            .get(name)
            .unwrap_or(&LIBRARY.rules["_missing"]);
        let mut choices: Vec<_> = definitions
            .iter()
            .filter(|(predicate, _)| matches_rule(predicate, state))
            .map(|(_, choices)| choices.clone())
            .collect();
        // Older files can omit properties introduced by newer versions of the block.
        if choices.is_empty() {
            choices.extend(definitions.first().map(|(_, choices)| choices.clone()));
        }
        let opaque = choices.iter().any(|variants| {
            variants
                .iter()
                .all(|(id, _)| LIBRARY.models[*id].opaque_cube)
        });
        let tint = match name {
            "water" | "bubble_column" => [63, 118, 228],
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
            "vine" => [119, 171, 47],
            n if n.ends_with("_leaves") => [119, 171, 47],
            _ => [145, 189, 89], // Plains at temperature 0.8 and downfall 0.4.
        };
        let merge = name.contains("glass") || matches!(name, "water" | "lava" | "ice");
        Self {
            choices,
            opaque,
            tint: tint.map(|n| n as f32 / 255.),
            emission: emission(name, state),
            merge: merge.then(|| name.into()),
        }
    }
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
    let lit = state.properties.get("lit").is_none_or(|s| s == "true");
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
        | "end_portal" => 15,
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
