//! Litematica entity snapshots, using vanilla 26.4 entity models and bundled Techne templates.
mod painting;
use super::{
    ChunkKind, CornerLight, LIBRARY, Material, WorldMesh, WorldQuad, materials,
    objects::ObjectFaces,
};
use crate::{
    Model, Part,
    litematic::{BlockState, Litematic, LoadCancellation},
    model::Quad,
};
use anyhow::Result;
use flate2::read::GzDecoder;
use glam::{Mat4, Vec2, Vec3};
use std::{
    collections::{BTreeMap, HashMap},
    f32::consts::FRAC_PI_2,
    io::Read,
    sync::LazyLock,
};
use valence_nbt::{Compound, List, Value};

type TechneManifest = HashMap<String, (String, [u32; 4])>;
type VanillaManifest = HashMap<String, (usize, [u32; 4], [u32; 4])>;

struct RawVanillaPart {
    is_head: bool,
    thin: bool,
    pivot: Vec3,
    quads: Vec<Quad>,
}

struct RawVanillaModel {
    anchor_y: f32,
    height: f32,
    yaw_offset: f32,
    parts: Vec<RawVanillaPart>,
}

struct VanillaPart {
    is_head: bool,
    pivot: Vec3,
    quads: Vec<(Quad, bool)>,
}

enum SkinGeometry {
    Techne(Vec<(Part, Vec<(Quad, bool)>)>),
    Vanilla(Vec<VanillaPart>),
}

struct Skin {
    geometry: SkinGeometry,
    anchor_y: f32,
    height: f32,
    yaw_offset: f32,
}

fn load_vanilla_models() -> Vec<RawVanillaModel> {
    let mut bytes = Vec::new();
    GzDecoder::new(include_bytes!("../../assets/world/entity-models.bin.gz").as_slice())
        .read_to_end(&mut bytes)
        .expect("bundled entity geometry");
    let mut data = bytes.as_slice();
    let read_u8 = |d: &mut &[u8]| -> u8 {
        let v = d[0];
        *d = &d[1..];
        v
    };
    let read_u16 = |d: &mut &[u8]| -> u16 {
        let v = u16::from_le_bytes([d[0], d[1]]);
        *d = &d[2..];
        v
    };
    let read_i16 = |d: &mut &[u8]| -> i16 {
        let v = i16::from_le_bytes([d[0], d[1]]);
        *d = &d[2..];
        v
    };
    let read_f32 = |d: &mut &[u8]| -> f32 {
        let v = f32::from_le_bytes([d[0], d[1], d[2], d[3]]);
        *d = &d[4..];
        v
    };

    let model_count = read_u16(&mut data) as usize;
    let mut models = Vec::with_capacity(model_count);
    for _ in 0..model_count {
        let anchor_y = read_f32(&mut data);
        let height = read_f32(&mut data);
        let yaw_offset = read_f32(&mut data);
        let part_count = read_u16(&mut data) as usize;
        let mut parts = Vec::with_capacity(part_count);
        for _ in 0..part_count {
            let flags = read_u8(&mut data);
            let pivot = Vec3::new(
                read_f32(&mut data),
                read_f32(&mut data),
                read_f32(&mut data),
            );
            let quad_count = read_u16(&mut data) as usize;
            let mut quads = Vec::with_capacity(quad_count);
            for _ in 0..quad_count {
                let p = std::array::from_fn(|_| {
                    Vec3::new(
                        f32::from(read_i16(&mut data)) / 1024.,
                        f32::from(read_i16(&mut data)) / 1024.,
                        f32::from(read_i16(&mut data)) / 1024.,
                    )
                });
                let uv = std::array::from_fn(|_| {
                    Vec2::new(
                        f32::from(read_u16(&mut data)) / 65535.,
                        f32::from(read_u16(&mut data)) / 65535.,
                    )
                });
                quads.push(Quad { p, uv });
            }
            parts.push(RawVanillaPart {
                is_head: flags & 1 != 0,
                thin: flags & 2 != 0,
                pivot,
                quads,
            });
        }
        models.push(RawVanillaModel {
            anchor_y,
            height,
            yaw_offset,
            parts,
        });
    }
    models
}

static SKINS: LazyLock<HashMap<String, Skin>> = LazyLock::new(|| {
    let mut root: HashMap<String, serde_json::Value> =
        serde_json::from_str(include_str!("../../assets/world/entities.json"))
            .expect("entity manifest");
    let techne: TechneManifest =
        serde_json::from_value(root.remove("techne").expect("techne manifest"))
            .expect("techne entries");
    let vanilla: VanillaManifest =
        serde_json::from_value(root.remove("vanilla").expect("vanilla manifest"))
            .expect("vanilla entries");
    let raw_models = load_vanilla_models();
    let mut skins = HashMap::with_capacity(techne.len() + vanilla.len());
    let mut templates = HashMap::new();

    for (id, (name, [x, y, w, h])) in techne {
        let model = templates
            .entry(name.clone())
            .or_insert_with(|| Model::builtin(&name).expect("bundled entity model"));
        let origin = Vec2::new(x as f32, y as f32);
        let size = Vec2::new(w as f32, h as f32);
        let mut top = f32::INFINITY;
        let mut feet = f32::NEG_INFINITY;
        let parts = model
            .parts
            .iter()
            .map(|part| {
                let faces = part
                    .faces
                    .iter()
                    .filter_map(|q| {
                        for p in q.p {
                            let level = part.pose.transform_point3(p).y;
                            top = top.min(level);
                            feet = feet.max(level);
                        }
                        let [x0, y0, x1, y1] = q.bounds([w, h]);
                        let mut visible = false;
                        let mut translucent = false;
                        for v in y0..y1 {
                            for u in x0..x1 {
                                let alpha = materials::entity_alpha([x + u, y + v]);
                                visible |= alpha > 0;
                                translucent |= (1..255).contains(&alpha);
                            }
                        }
                        let mut q = *q;
                        let center = (q.uv[0] + q.uv[2]) * 0.5;
                        q.uv = q.uv.map(|uv| {
                            let px = (uv * size).clamp(Vec2::ZERO, size);
                            // Sample inside the outermost texel even on the exact edge of a box.
                            materials::entity_uv(origin + px + (center - uv).signum() * 0.001)
                        });
                        visible.then_some((q, translucent))
                    })
                    .collect();
                (part.clone(), faces)
            })
            .collect();
        skins.insert(
            id,
            Skin {
                geometry: SkinGeometry::Techne(parts),
                anchor_y: feet / 16.,
                height: (feet - top) / 16.,
                yaw_offset: 0.,
            },
        );
    }

    for (id, (model_id, [rx, ry, rw, rh], [ow, oh, ox, oy])) in vanilla {
        let raw = &raw_models[model_id];
        let sheet_origin = Vec2::new(rx as f32, ry as f32);
        let crop_offset = Vec2::new(ox as f32, oy as f32);
        let crop_size = Vec2::new(rw as f32, rh as f32);
        let orig_size = Vec2::new(ow as f32, oh as f32);
        let parts = raw
            .parts
            .iter()
            .map(|part| {
                let mut quads: Vec<(Quad, bool)> = part
                    .quads
                    .iter()
                    .filter_map(|q| {
                        let [qx0, qy0, qx1, qy1] = q.bounds([ow, oh]);
                        let ix0 = qx0.max(ox);
                        let iy0 = qy0.max(oy);
                        let ix1 = qx1.min(ox + rw);
                        let iy1 = qy1.min(oy + rh);
                        if ix0 >= ix1 || iy0 >= iy1 {
                            return None;
                        }
                        let mut visible = false;
                        let mut translucent = false;
                        for v in iy0..iy1 {
                            for u in ix0..ix1 {
                                let alpha = materials::entity_alpha([rx + (u - ox), ry + (v - oy)]);
                                visible |= alpha > 0;
                                translucent |= (1..255).contains(&alpha);
                            }
                        }
                        if !visible {
                            return None;
                        }
                        let mut q = *q;
                        let center = (q.uv[0] + q.uv[2]) * 0.5;
                        q.uv = q.uv.map(|uv| {
                            let local_px = (uv * orig_size - crop_offset).clamp(Vec2::ZERO, crop_size);
                            materials::entity_uv(
                                sheet_origin + local_px + (center - uv).signum() * 0.001,
                            )
                        });
                        Some((q, translucent))
                    })
                    .collect();
                // Zero-thickness planes (wings, fins, hat brims) are rendered NoCull in vanilla,
                // so Mojang often paints only one side of the box. Duplicate single-sided faces.
                if part.thin && !quads.is_empty() {
                    let count = quads.len();
                    for i in 0..count {
                        let (q, translucent) = quads[i];
                        let n = q.normal();
                        let center = (q.p[0] + q.p[2]) * 0.5;
                        let paired = (0..count).any(|j| {
                            if j == i {
                                return false;
                            }
                            let other = quads[j].0;
                            let oc = (other.p[0] + other.p[2]) * 0.5;
                            oc.distance_squared(center) < 1e-6 && other.normal().dot(n) < -0.99
                        });
                        if !paired {
                            let back = Quad {
                                p: [q.p[0], q.p[3], q.p[2], q.p[1]],
                                uv: [q.uv[0], q.uv[3], q.uv[2], q.uv[1]],
                            };
                            quads.push((back, translucent));
                        }
                    }
                }
                VanillaPart {
                    is_head: part.is_head,
                    pivot: part.pivot,
                    quads,
                }
            })
            .collect();
        skins.insert(
            id,
            Skin {
                geometry: SkinGeometry::Vanilla(parts),
                anchor_y: raw.anchor_y,
                height: raw.height,
                yaw_offset: raw.yaw_offset,
            },
        );
    }

    skins
});

fn value<'a>(tag: &'a Compound, keys: &[&str]) -> Option<&'a Value> {
    keys.iter().find_map(|k| tag.get(*k))
}

fn string<'a>(tag: &'a Compound, keys: &[&str]) -> Option<&'a str> {
    match value(tag, keys)? {
        Value::String(s) => Some(s.strip_prefix("minecraft:").unwrap_or(s)),
        _ => None,
    }
}

fn flag(tag: &Compound, keys: &[&str]) -> bool {
    value(tag, keys).and_then(Value::as_bool).unwrap_or(false)
}

fn int_value(tag: &Compound, keys: &[&str]) -> Option<i32> {
    value(tag, keys).and_then(Value::as_i32)
}

fn angles<const N: usize>(value: Option<&Value>) -> Option<[f32; N]> {
    let a: [f32; N] = match value? {
        Value::List(List::Float(v)) => v.as_slice().try_into().ok()?,
        Value::List(List::Double(v)) if v.len() == N => std::array::from_fn(|i| v[i] as f32),
        _ => return None,
    };
    a.iter().all(|v| v.is_finite()).then_some(a)
}

fn is_baby(tag: &Compound) -> bool {
    flag(tag, &["Small", "small", "IsBaby", "is_baby"])
        || int_value(tag, &["Age", "age"]).is_some_and(|v| v < 0)
}

fn is_minecart(id: &str) -> bool {
    id == "minecart" || id.ends_with("_minecart")
}

fn is_boat(id: &str) -> bool {
    matches!(id, "boat" | "chest_boat" | "bamboo_raft" | "bamboo_chest_raft")
        || id.ends_with("_boat")
        || id.ends_with("_chest_boat")
}

/// Decoration and vehicle entities stay visible when the user disables mob rendering.
fn is_mob(id: &str) -> bool {
    !matches!(
        id,
        "painting"
            | "item_frame"
            | "glow_item_frame"
            | "armor_stand"
            | "end_crystal"
            | "leash_knot"
            | "shulker_bullet"
    ) && !is_boat(id)
        && !is_minecart(id)
}

fn body_skin(id: &str, tag: &Compound) -> Option<&'static Skin> {
    if is_minecart(id) {
        return SKINS.get("minecart");
    }
    let variant = match id {
        "villager" | "zombie_villager" => {
            let biome = if let Some(Value::Compound(data)) =
                value(tag, &["VillagerData", "villager_data"])
            {
                string(data, &["type"])
            } else {
                None
            };
            return SKINS
                .get(&format!("{id}/{}", biome.unwrap_or("plains")))
                .or_else(|| SKINS.get(&format!("{id}/plains")))
                .or_else(|| SKINS.get(id));
        }
        "boat" => match string(tag, &["Type", "type"]).unwrap_or("oak") {
            "bamboo" => "bamboo_raft".to_string(),
            kind => format!("{kind}_boat"),
        },
        "chest_boat" => match string(tag, &["Type", "type"]).unwrap_or("oak") {
            "bamboo" => "bamboo_chest_raft".to_string(),
            kind => format!("{kind}_chest_boat"),
        },
        "happy_ghast" if is_baby(tag) => "happy_ghast_baby".to_string(),
        "cat" | "wolf" | "pig" | "cow" | "chicken" | "frog" => {
            format!("{id}/{}", string(tag, &["variant", "Variant"]).unwrap_or(""))
        }
        "axolotl" => {
            let color = string(tag, &["variant", "Variant"]).unwrap_or_else(|| {
                match int_value(tag, &["Variant", "variant"]).unwrap_or(0) {
                    1 => "wild",
                    2 => "gold",
                    3 => "cyan",
                    4 => "blue",
                    _ => "",
                }
            });
            format!("axolotl/{color}")
        }
        "fox" => format!("fox/{}", string(tag, &["Type", "type"]).unwrap_or("")),
        "parrot" => {
            let color = string(tag, &["variant", "Variant"]).unwrap_or_else(|| {
                match int_value(tag, &["Variant", "variant"]).unwrap_or(0) {
                    1 => "blue",
                    2 => "green",
                    3 => "yellow_blue",
                    4 => "grey",
                    _ => "",
                }
            });
            format!("parrot/{color}")
        }
        "horse" => {
            let color = match int_value(tag, &["Variant", "variant"]).unwrap_or(3) & 0xFF {
                0 => "white",
                1 => "creamy",
                2 => "chestnut",
                4 => "black",
                5 => "gray",
                6 => "darkbrown",
                _ => "",
            };
            format!("horse/{color}")
        }
        "llama" | "trader_llama" => {
            let color = match int_value(tag, &["Variant", "variant"]).unwrap_or(0) {
                1 => "white",
                2 => "brown",
                3 => "gray",
                _ => "",
            };
            format!("llama/{color}")
        }
        "mooshroom" => format!("mooshroom/{}", string(tag, &["Type", "type"]).unwrap_or("")),
        "rabbit" => {
            let color = match int_value(tag, &["RabbitType", "rabbit_type"]).unwrap_or(0) {
                1 => "white",
                2 => "black",
                3 => "white_splotched",
                4 => "gold",
                5 => "salt",
                _ => "",
            };
            format!("rabbit/{color}")
        }
        "panda" => format!(
            "panda/{}",
            string(tag, &["MainGene", "main_gene"]).unwrap_or("")
        ),
        "shulker" => {
            let color = int_value(tag, &["Color", "color"])
                .and_then(|index| DYES.get(index as usize))
                .map(|(name, _)| *name)
                .unwrap_or("");
            format!("shulker/{color}")
        }
        "copper_golem" => format!(
            "copper_golem/{}",
            string(tag, &["weather_state", "WeatherState"]).unwrap_or("")
        ),
        _ if id.contains('/') => return None,
        _ => return SKINS.get(id),
    };
    SKINS.get(&variant).or_else(|| SKINS.get(id))
}

fn entity_scale(id: &str, tag: &Compound) -> f32 {
    // Fixed mob scales (ghast, happy_ghast, cave_spider, wither_skeleton, elder_guardian, giant)
    // are baked directly into the vanilla LayerDefinitions geometry.
    let base = match id {
        "slime" | "magma_cube" => (int_value(tag, &["Size", "size"]).unwrap_or(0).clamp(0, 126) + 1) as f32,
        _ => 1.,
    };
    if is_baby(tag) && id != "happy_ghast" {
        0.5 * base
    } else {
        base
    }
}

fn armor_pose(tag: &Compound, name: &str) -> Mat4 {
    let (key, modern, default) = match name {
        "Right Arm" => ("RightArm", "right_arm", [-15., 0., 10.]),
        "Left Arm" => ("LeftArm", "left_arm", [-10., 0., -10.]),
        "Right Leg" => ("RightLeg", "right_leg", [1., 0., 1.]),
        "Left Leg" => ("LeftLeg", "left_leg", [-1., 0., -1.]),
        "Head" => ("Head", "head", [0.; 3]),
        "Body" | "Left Side" | "Right Side" | "Waist" => ("Body", "body", [0.; 3]),
        _ => return Mat4::IDENTITY,
    };
    let pose = match value(tag, &["Pose", "pose"]) {
        Some(Value::Compound(pose)) => angles(value(pose, &[key, modern])),
        _ => None,
    };
    let [x, y, z] = pose.unwrap_or(default).map(f32::to_radians);
    Mat4::from_rotation_z(z) * Mat4::from_rotation_y(y) * Mat4::from_rotation_x(x)
}

/// Vanilla Lighting.updateLevel(DEFAULT) and light.glsl, matching the skin shader.
fn entity_shade(normal: Vec3) -> f32 {
    let n = (normal.clamp(-Vec3::ONE, Vec3::ONE) * 127.).trunc() / 127.;
    let diffuse = [Vec3::new(0.2, 1., -0.7), Vec3::new(-0.2, 1., 0.7)]
        .map(|light| n.dot(light.normalize()).max(0.));
    (0.4 + 0.6 * (diffuse[0] + diffuse[1])).min(1.)
}

struct Instance<'a> {
    id: &'a str,
    tag: &'a Compound,
    root: Mat4,
    pitch: f32,
    cell: [i32; 3],
    sky: u8,
    block: u8,
}

enum Layer<'a> {
    Body,
    Wool,
    Armor(&'a str),
}

impl Instance<'_> {
    fn draw(
        &self,
        skin: &Skin,
        layer: Layer<'_>,
        tint: [f32; 3],
        local: Mat4,
        faces: &mut ObjectFaces,
    ) -> Result<()> {
        match &skin.geometry {
            SkinGeometry::Techne(parts) => self.draw_techne(parts, layer, tint, local, faces),
            SkinGeometry::Vanilla(parts) => self.draw_vanilla(parts, tint, local, faces),
        }
    }

    fn draw_vanilla(
        &self,
        parts: &[VanillaPart],
        tint: [f32; 3],
        local: Mat4,
        faces: &mut ObjectFaces,
    ) -> Result<()> {
        let base = self.root * local;
        for part in parts {
            let part_matrix = if part.is_head && self.pitch.abs() > 1e-4 {
                base * Mat4::from_translation(part.pivot)
                    * Mat4::from_rotation_x(self.pitch)
                    * Mat4::from_translation(-part.pivot)
            } else {
                base
            };
            self.emit_quads(&part.quads, part_matrix, tint, faces)?;
        }
        Ok(())
    }

    fn draw_techne(
        &self,
        parts: &[(Part, Vec<(Quad, bool)>)],
        layer: Layer<'_>,
        tint: [f32; 3],
        local: Mat4,
        faces: &mut ObjectFaces,
    ) -> Result<()> {
        let base = self.root * local * Mat4::from_scale(Vec3::splat(1. / 16.));
        for (part, quads) in parts {
            let name = part.name.as_str();
            if let Layer::Armor(slot) = layer {
                let show = match slot {
                    "head" => name == "Head",
                    "chest" => matches!(name, "Body" | "Left Arm" | "Right Arm"),
                    "legs" => matches!(name, "Body" | "Left Leg" | "Right Leg"),
                    "feet" => matches!(name, "Left Leg" | "Right Leg"),
                    _ => false,
                };
                if !show {
                    continue;
                }
            } else if !self.visible(name) {
                continue;
            }
            let pose = if self.id == "armor_stand" {
                armor_pose(self.tag, name)
            } else if name.starts_with("Head") {
                Mat4::from_rotation_x(self.pitch)
            } else if matches!(
                self.id,
                "zombie" | "drowned" | "husk" | "frostbite" | "zombified_piglin" | "giant"
            ) && name.contains("Arm")
            {
                Mat4::from_rotation_x(-FRAC_PI_2)
            } else {
                Mat4::IDENTITY
            };
            let mut part_matrix = base * part.pose * pose;
            if let Layer::Armor(slot) = layer {
                let expansion = if slot == "legs" { 0.5 } else { 1. };
                let center = part.min + part.size * 0.5;
                part_matrix = part_matrix
                    * Mat4::from_translation(center)
                    * Mat4::from_scale(
                        Vec3::ONE + Vec3::splat(2. * expansion) / part.size.max(Vec3::ONE),
                    )
                    * Mat4::from_translation(-center);
            }
            self.emit_quads(quads, part_matrix, tint, faces)?;
        }
        Ok(())
    }

    fn emit_quads(
        &self,
        quads: &[(Quad, bool)],
        matrix: Mat4,
        tint: [f32; 3],
        faces: &mut ObjectFaces,
    ) -> Result<()> {
        for (q, translucent) in quads {
            let q = q.transformed(matrix);
            let normal = q.normal();
            if normal == Vec3::ZERO {
                continue;
            }
            let shade = entity_shade(normal);
            faces.push(
                self.cell,
                WorldQuad {
                    p: q.p,
                    uv: q.uv,
                    normal,
                    tint,
                    shade,
                    sky_light: self.sky,
                    block_light: self.block,
                    smooth: [CornerLight::flat(self.sky, self.block); 4],
                    translucent: *translucent,
                    tiled: false,
                },
            )?;
        }
        Ok(())
    }

    fn visible(&self, name: &str) -> bool {
        match self.id {
            "armor_stand" if name.ends_with("Arm") => flag(self.tag, &["ShowArms", "show_arms"]),
            "armor_stand" if name == "Base" => {
                !flag(self.tag, &["NoBasePlate", "no_base_plate"])
                    && !matches!(
                        self.tag.get("show_base_plate").and_then(Value::as_bool),
                        Some(false)
                    )
            }
            _ => name != "Depth box",
        }
    }
}

const DYES: [(&str, u32); 16] = [
    ("white", 0xF9FFFE),
    ("orange", 0xF9801D),
    ("magenta", 0xC74EBD),
    ("light_blue", 0x3AB3DA),
    ("yellow", 0xFED83D),
    ("lime", 0x80C71F),
    ("pink", 0xF38BAA),
    ("gray", 0x474F52),
    ("light_gray", 0x9D9D97),
    ("cyan", 0x169C9C),
    ("purple", 0x8932B8),
    ("blue", 0x3C44AA),
    ("brown", 0x835432),
    ("green", 0x5E7C16),
    ("red", 0xB02E26),
    ("black", 0x1D1D21),
];

fn rgb(color: u32) -> [f32; 3] {
    [16, 8, 0].map(|shift| ((color >> shift) & 255) as f32 / 255.)
}

pub(super) fn dye_tint(tag: &Compound) -> [f32; 3] {
    let color = value(tag, &["Color", "color"]);
    let dye = string(tag, &["color"])
        .and_then(|name| DYES.iter().find(|(s, _)| *s == name))
        .or_else(|| {
            color
                .and_then(Value::as_i32)
                .and_then(|index| DYES.get(index as usize))
        });
    rgb(dye.unwrap_or(&DYES[0]).1)
}

fn equipment<'a>(tag: &'a Compound, slot: &str, index: usize) -> Option<&'a Compound> {
    if let Some(Value::Compound(slots)) = tag.get("equipment")
        && let Some(Value::Compound(stack)) = slots.get(slot)
    {
        return Some(stack);
    }
    match tag.get("ArmorItems") {
        Some(Value::List(List::Compound(slots))) => slots.get(index),
        _ => None,
    }
}

fn harness_skin(tag: &Compound) -> Option<&'static Skin> {
    let stack = match tag.get("equipment") {
        Some(Value::Compound(slots)) => match slots.get("body") {
            Some(Value::Compound(stack)) => Some(stack),
            _ => None,
        },
        _ => None,
    }
    .or_else(|| match tag.get("body_armor_item") {
        Some(Value::Compound(stack)) => Some(stack),
        _ => None,
    })?;
    let color = string(stack, &["id"])?.strip_suffix("_harness")?;
    SKINS.get(&format!("harness/{color}"))
}

fn draw_armor(instance: &Instance<'_>, faces: &mut ObjectFaces) -> Result<()> {
    let armor_scale = match instance.id {
        "wither_skeleton" => 1.2,
        "giant" => 6.0,
        _ => 1.0,
    };
    let local = if armor_scale == 1.0 {
        Mat4::IDENTITY
    } else {
        Mat4::from_translation(Vec3::Y * 1.5)
            * Mat4::from_scale(Vec3::splat(armor_scale))
            * Mat4::from_translation(Vec3::NEG_Y * 1.5)
    };
    for (index, (slot, suffix)) in [
        ("feet", "_boots"),
        ("legs", "_leggings"),
        ("chest", "_chestplate"),
        ("head", "_helmet"),
    ]
    .into_iter()
    .enumerate()
    {
        let Some(stack) = equipment(instance.tag, slot, index) else {
            continue;
        };
        let Some(kind) = string(stack, &["id"]).and_then(|id| id.strip_suffix(suffix)) else {
            continue;
        };
        let kind = match kind {
            "golden" => "gold",
            "turtle" => "turtle_scute",
            s => s,
        };
        let layer = if slot == "legs" { "leggings" } else { "armor" };
        if let Some(skin) = SKINS.get(&format!("{layer}/{kind}")) {
            let mut tint = [1.; 3];
            if kind == "leather" {
                let dye = match stack.get("components") {
                    Some(Value::Compound(c)) => {
                        c.get("minecraft:dyed_color").and_then(Value::as_i32)
                    }
                    _ => None,
                };
                tint = rgb(dye.unwrap_or(0xA06540) as u32);
            }
            instance.draw(skin, Layer::Armor(slot), tint, local, faces)?;
        }
    }
    Ok(())
}

fn draw_block_model(
    state: &BlockState,
    transform: Mat4,
    cell: [i32; 3],
    sky: u8,
    block: u8,
    faces: &mut ObjectFaces,
) -> Result<()> {
    let material = Material::new(state);
    for variants in &material.choices {
        let Some(&(model_id, _)) = variants.first() else {
            continue;
        };
        for face in &LIBRARY.models[model_id].faces {
            let p = face.p.map(|v| transform.transform_point3(v));
            let normal = (p[1] - p[0]).cross(p[3] - p[0]).normalize_or_zero();
            if normal == Vec3::ZERO {
                continue;
            }
            let face_block = block.max(material.emission).saturating_add(face.emission).min(15);
            faces.push(
                cell,
                WorldQuad {
                    p,
                    uv: face.uv,
                    normal,
                    tint: if face.tinted { material.tint } else { [1.; 3] },
                    shade: entity_shade(normal),
                    sky_light: sky,
                    block_light: face_block,
                    smooth: [CornerLight::flat(sky, face_block); 4],
                    translucent: face.translucent,
                    tiled: false,
                },
            )?;
        }
    }
    Ok(())
}

fn draw_item_frame(
    mesh: &WorldMesh,
    faces: &mut ObjectFaces,
    id: &str,
    pos: Vec3,
    tag: &Compound,
) -> Result<()> {
    if flag(tag, &["Invisible", "invisible"]) {
        return Ok(());
    }
    let facing = int_value(tag, &["Facing", "facing"]).unwrap_or(2);
    let (rotation, outward) = match facing {
        0 => (Mat4::from_rotation_x(-FRAC_PI_2), Vec3::NEG_Y),
        1 => (Mat4::from_rotation_x(FRAC_PI_2), Vec3::Y),
        2 => (Mat4::IDENTITY, Vec3::NEG_Z),
        3 => (Mat4::from_rotation_y(std::f32::consts::PI), Vec3::Z),
        4 => (Mat4::from_rotation_y(FRAC_PI_2), Vec3::NEG_X),
        5 => (Mat4::from_rotation_y(-FRAC_PI_2), Vec3::X),
        _ => (Mat4::IDENTITY, Vec3::NEG_Z),
    };
    let has_map = match tag.get("Item") {
        Some(Value::Compound(item)) => string(item, &["id"]) == Some("filled_map"),
        _ => false,
    };
    let state = BlockState {
        name: format!("minecraft:{id}"),
        properties: BTreeMap::from([("map".into(), if has_map { "true" } else { "false" }.into())]),
    };
    let (sky, mut block) = mesh.light_at((pos + outward * 0.1).to_array());
    if id == "glow_item_frame" {
        block = 15;
    }
    // Baked item_frame sits at z = 15/16..16/16 with its front facing -Z.
    let transform = Mat4::from_translation(pos)
        * rotation
        * Mat4::from_translation(-Vec3::new(0.5, 0.5, 15.5 / 16.));
    draw_block_model(
        &state,
        transform,
        pos.floor().as_ivec3().to_array(),
        sky,
        block,
        faces,
    )
}

fn minecart_cargo(id: &str, tag: &Compound) -> Option<(BlockState, i32)> {
    if let Some(Value::Compound(display)) = tag.get("DisplayState")
        && let Some(Value::String(name)) = display.get("Name")
    {
        let mut properties = BTreeMap::new();
        if let Some(Value::Compound(props)) = display.get("Properties") {
            for (k, v) in props {
                if let Value::String(s) = v {
                    properties.insert(k.clone(), s.clone());
                }
            }
        }
        let offset = int_value(tag, &["DisplayOffset"]).unwrap_or(6);
        return Some((
            BlockState {
                name: name.clone(),
                properties,
            },
            offset,
        ));
    }
    let (name, props, default_offset): (&str, &[(&str, &str)], i32) = match id {
        "hopper_minecart" => ("minecraft:hopper", &[("facing", "down")], 1),
        "chest_minecart" => (
            "minecraft:chest",
            &[("facing", "north"), ("type", "single")],
            8,
        ),
        "tnt_minecart" => ("minecraft:tnt", &[], 6),
        "furnace_minecart" => {
            let lit = if int_value(tag, &["Fuel"]).unwrap_or(0) > 0 {
                "true"
            } else {
                "false"
            };
            ("minecraft:furnace", &[("facing", "north"), ("lit", lit)], 6)
        }
        "command_block_minecart" => (
            "minecraft:command_block",
            &[("facing", "north"), ("conditional", "false")],
            6,
        ),
        "spawner_minecart" => ("minecraft:spawner", &[], 6),
        _ => return None,
    };
    let offset = int_value(tag, &["DisplayOffset"]).unwrap_or(default_offset);
    let properties = props
        .iter()
        .map(|&(k, v)| (k.to_string(), v.to_string()))
        .collect();
    Some((
        BlockState {
            name: name.to_string(),
            properties,
        },
        offset,
    ))
}

pub(super) fn append(
    mesh: &mut WorldMesh,
    schematic: &Litematic,
    cancel: &LoadCancellation,
) -> Result<()> {
    if schematic.entities().is_empty() {
        return Ok(());
    }
    let has_surface = mesh
        .chunks
        .iter()
        .flat_map(|c| &c.quads)
        .any(|q| q.normal.y > 0.99 && !q.translucent);
    let center = Vec3::from_array(mesh.spawn());
    let mut nearest_entity = (f32::INFINITY, None);
    let mut nearest_mob = (f32::INFINITY, None);
    let mut faces = ObjectFaces::new(mesh, ChunkKind::Entity);
    for entity in schematic.entities() {
        cancel.check()?;
        let position = Vec3::from_array(entity.position.map(|v| v as f32));
        let before = faces.remaining();
        draw_entity(mesh, &mut faces, position, &entity.data)?;
        if !has_surface && before != faces.remaining() {
            let offset = position - center;
            let distance = offset.x * offset.x + offset.z * offset.z;
            let id = string(&entity.data, &["id"]).unwrap_or("");
            let slot = if is_mob(id) {
                &mut nearest_mob
            } else {
                &mut nearest_entity
            };
            if distance < slot.0 {
                // Leave room for the player's skin beside the subject, at its saved elevation.
                *slot = (distance, Some((position + Vec3::X * 1.25).to_array()));
            }
        }
    }
    if let Some(spawn) = nearest_entity.1.or(nearest_mob.1) {
        mesh.spawn = spawn;
    }
    faces.finish(mesh);
    Ok(())
}

fn draw_entity(
    mesh: &WorldMesh,
    faces: &mut ObjectFaces,
    feet: Vec3,
    tag: &Compound,
) -> Result<()> {
    let id = string(tag, &["id"]).unwrap_or("");
    faces.set_kind(if is_mob(id) {
        ChunkKind::Mob
    } else {
        ChunkKind::Entity
    });
    if id == "painting" {
        return painting::draw(mesh, faces, feet, tag);
    }
    if matches!(id, "item_frame" | "glow_item_frame") {
        return draw_item_frame(mesh, faces, id, feet, tag);
    }
    let mut seat_height = 0.;
    if let Some(skin) = body_skin(id, tag) {
        let [yaw, pitch] = angles(value(tag, &["Rotation", "rotation"])).unwrap_or_default();
        let scale = entity_scale(id, tag);
        let heading = yaw + skin.yaw_offset;
        // Vanilla/Techne models have Y down and front facing -Z; Java yaw zero faces +Z.
        let root = Mat4::from_translation(feet)
            * Mat4::from_rotation_y(-heading.to_radians())
            * Mat4::from_scale(Vec3::new(1., -1., -1.) * scale)
            * Mat4::from_translation(Vec3::NEG_Y * skin.anchor_y);
        let (sky, mut block) =
            mesh.light_at((feet + Vec3::Y * skin.height * scale * 0.85).to_array());
        if matches!(id, "allay" | "vex" | "glow_squid" | "blaze" | "magma_cube") {
            block = 15;
        }
        let cell = feet.floor().as_ivec3().to_array();
        let instance = Instance {
            id,
            tag,
            root,
            pitch: pitch.to_radians(),
            cell,
            sky,
            block,
        };
        if !flag(tag, &["Invisible", "invisible"]) {
            let harness = if id == "happy_ghast" && !is_baby(tag) {
                harness_skin(tag)
            } else {
                None
            };
            // HappyGhastModel squeezes its body to 0.9375 around model-space (0, -0.5, 0) when harnessed.
            let body_local = if harness.is_some() {
                Mat4::from_translation(Vec3::new(0., -0.5, 0.))
                    * Mat4::from_scale(Vec3::splat(0.9375))
                    * Mat4::from_translation(Vec3::new(0., 0.5, 0.))
            } else {
                Mat4::IDENTITY
            };
            instance.draw(skin, Layer::Body, [1.; 3], body_local, faces)?;
            if let Some(harness) = harness {
                instance.draw(harness, Layer::Body, [1.; 3], Mat4::IDENTITY, faces)?;
            }
            if id == "sheep" && !flag(tag, &["Sheared", "sheared"]) {
                instance.draw(&SKINS["sheep_wool"], Layer::Wool, dye_tint(tag), Mat4::IDENTITY, faces)?;
            }
            if let Some(outer) = match id {
                "slime" => SKINS.get("slime_outer"),
                "drowned" => SKINS.get("drowned_outer"),
                "frostbite" => SKINS.get("frostbite_outer"),
                "stray" => SKINS.get("stray_outer"),
                "bogged" => SKINS.get("bogged_outer"),
                _ => None,
            } {
                instance.draw(outer, Layer::Body, [1.; 3], Mat4::IDENTITY, faces)?;
            }
            if is_minecart(id)
                && let Some((cargo_state, display_offset)) = minecart_cargo(id, tag)
            {
                let cargo_xform = Mat4::from_translation(feet + Vec3::Y * 0.375)
                    * Mat4::from_rotation_y((180. - yaw).to_radians())
                    * Mat4::from_scale(Vec3::splat(0.75))
                    * Mat4::from_translation(Vec3::new(
                        -0.5,
                        (display_offset - 8) as f32 / 16.,
                        0.5,
                    ))
                    * Mat4::from_rotation_y(FRAC_PI_2);
                draw_block_model(&cargo_state, cargo_xform, cell, sky, block, faces)?;
            }
        }
        if matches!(
            id,
            "armor_stand"
                | "zombie"
                | "husk"
                | "drowned"
                | "frostbite"
                | "skeleton"
                | "stray"
                | "wither_skeleton"
                | "bogged"
                | "parched"
                | "piglin"
                | "piglin_brute"
                | "zombified_piglin"
                | "zombie_villager"
                | "giant"
        ) {
            draw_armor(&instance, faces)?;
        }
        seat_height = if is_boat(id) || is_minecart(id) {
            0.3
        } else {
            skin.height * scale * 0.75
        };
    }
    if let Some(Value::List(List::Compound(passengers))) = tag.get("Passengers") {
        // Passenger.Pos in a Litematic retains the original world's coordinates.
        for passenger in passengers {
            draw_entity(mesh, faces, feet + Vec3::Y * seat_height, passenger)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::RayPurpose;
    use flate2::{Compression, write::GzEncoder};
    use valence_nbt::compound;

    fn region(x: i32, data: Compound) -> Compound {
        compound! {
            "Position" => compound! {"x" => x, "y" => -2, "z" => 5},
            "Size" => compound! {"x" => -2, "y" => 4, "z" => 2},
            "BlockStatePalette" => List::Compound(vec![compound! {"Name" => "minecraft:air"}]),
            "BlockStates" => vec![0i64],
            "Entities" => List::Compound(vec![data]),
        }
    }

    fn mesh(regions: Compound) -> WorldMesh {
        let root = compound! {"Version" => 6, "Regions" => regions};
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        valence_nbt::to_binary(&root, &mut encoder, "").unwrap();
        let schematic = Litematic::from_bytes(&encoder.finish().unwrap()).unwrap();
        WorldMesh::from_litematic(&schematic).unwrap()
    }

    #[test]
    fn signed_entity_only_regions_follow_saved_position_and_yaw_and_occlude_the_skin() {
        let pig = |yaw| {
            compound! {
                "id" => "minecraft:pig", "Pos" => List::Double(vec![-0.5, 1., 0.5]),
                "Rotation" => List::Float(vec![yaw, 0.]),
            }
        };
        let mesh = mesh(compound! {
            "east" => region(32, pig(0.)), "west" => region(-32, pig(90.)),
        });
        assert_eq!(mesh.chunks.len(), 2);
        let (west, east) = (&mesh.chunks[0], &mesh.chunks[1]);
        assert!(west.is_entity() && east.is_entity());
        assert!(west.is_mob() && east.is_mob());
        assert_eq!(west.min.y, -1.);
        assert!(west.max.x < -31. && east.min.x > 30.);
        let a = west.max - west.min;
        let b = east.max - east.min;
        assert!(a.x > a.z && b.x < b.z);
        assert!((a.x - b.z).abs() < 0.001 && (a.z - b.x).abs() < 0.001);
        let eye = Vec3::new(31.5, -0.4, 8.);
        let segment = -Vec3::Z * 5.;
        let movement = mesh.move_player(
            eye.as_dvec3().to_array(),
            segment.as_dvec3().to_array(),
            false,
            0.,
        );
        assert_eq!(movement.displacement, segment.as_dvec3().to_array());
        assert!(
            mesh.ray_hits(eye, segment, RayPurpose::Painting, true)
                .next()
                .is_some()
        );
        assert!(
            mesh.ray_hits(eye, segment, RayPurpose::Painting, false)
                .next()
                .is_none()
        );
        assert!(
            mesh.ray_hits(eye, segment, RayPurpose::Placement, true)
                .next()
                .is_none()
        );
    }

    #[test]
    fn entity_only_scene_frames_elevated_visible_subject() {
        let tag = |id: &str| {
            compound! {
                "id" => id, "Pos" => List::Double(vec![0.5,100.,0.5]),
            }
        };
        let mesh = mesh(compound! {
            "stand" => region(30, tag("minecraft:armor_stand")),
            "marker" => region(0, tag("minecraft:marker")),
        });
        let spawn = Vec3::from_array(mesh.spawn());
        assert_eq!(spawn.y, 98.);
        assert!(spawn.distance(Vec3::new(30.5, 98., 5.5)) < 2.);
    }

    #[test]
    fn painting_uses_registry_size_and_legacy_horizontal_facing() {
        let painting = compound! {
            "id" => "minecraft:painting", "Pos" => List::Double(vec![0.5,2.,0.5]),
            "variant" => "minecraft:wanderer", "facing" => 1_i8,
        };
        let mesh = mesh(compound! {"art" => region(0,painting)});
        let min = mesh.chunks.iter().map(|c| c.min).reduce(Vec3::min).unwrap();
        let max = mesh.chunks.iter().map(|c| c.max).reduce(Vec3::max).unwrap();
        assert_eq!(max - min, Vec3::new(1. / 16., 2., 1.));
        assert_eq!((max + min) * 0.5, Vec3::new(0.5, 0., 5.5));
        let front: Vec<_> = mesh
            .chunks
            .iter()
            .flat_map(|c| &c.quads)
            .filter(|f| f.normal == Vec3::NEG_X)
            .collect();
        assert_eq!(front.len(), 2);
        assert_ne!(front[0].uv, front[1].uv);
    }

    #[test]
    fn invisible_armor_stand_renders_its_equipped_helmet() {
        let stand = compound! {
            "id" => "minecraft:armor_stand", "Pos" => List::Double(vec![0.,1.,0.]),
            "Invisible" => 1_i8, "equipment" => compound! {"head" => compound! {"id" => "minecraft:diamond_helmet"}},
        };
        let mesh = mesh(compound! {"armory" => region(0,stand)});
        let helmet = &mesh.chunks[0];
        assert!(helmet.quads.len() <= 6 && helmet.quads.len() >= 4);
        assert!(helmet.min.y > 0.3);
        assert!(helmet.is_entity() && !helmet.is_mob());
    }

    #[test]
    fn modern_mobs_and_non_mob_entities_render_in_separate_chunks() {
        let ghast = compound! {
            "id" => "minecraft:happy_ghast",
            "Pos" => List::Double(vec![0.5, 2., 0.5]),
            "equipment" => compound! {
                "body" => compound! { "id" => "minecraft:purple_harness" }
            },
        };
        let allay = compound! {
            "id" => "minecraft:allay",
            "Pos" => List::Double(vec![4.5, 2., 0.5]),
        };
        let cart = compound! {
            "id" => "minecraft:hopper_minecart",
            "Pos" => List::Double(vec![2.5, 2., 0.5]),
            "Rotation" => List::Float(vec![-90., 0.]),
        };
        let frame = compound! {
            "id" => "minecraft:item_frame",
            "Pos" => List::Double(vec![1.96875, 2.5, 0.5]),
            "Facing" => 4_i8,
        };
        let root = compound! {
            "Version" => 7,
            "Regions" => compound! {
                "main" => compound! {
                    "Position" => compound! {"x" => 0, "y" => 0, "z" => 0},
                    "Size" => compound! {"x" => 8, "y" => 8, "z" => 8},
                    "BlockStatePalette" => List::Compound(vec![compound! {"Name" => "minecraft:air"}]),
                    "BlockStates" => vec![0i64; 16],
                    "Entities" => List::Compound(vec![ghast, allay, cart, frame]),
                }
            }
        };
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        valence_nbt::to_binary(&root, &mut encoder, "").unwrap();
        let schematic = Litematic::from_bytes(&encoder.finish().unwrap()).unwrap();
        let mesh = WorldMesh::from_litematic(&schematic).unwrap();

        let mob_quads: usize = mesh
            .chunks
            .iter()
            .filter(|c| c.is_mob())
            .map(|c| c.quads.len())
            .sum();
        let entity_quads: usize = mesh
            .chunks
            .iter()
            .filter(|c| c.kind == ChunkKind::Entity)
            .map(|c| c.quads.len())
            .sum();
        // Happy ghast (body + tentacles + harness) + allay.
        assert!(mob_quads >= 90, "expected happy_ghast + allay quads, got {mob_quads}");
        // Hopper minecart (cart + hopper block) + item frame.
        assert!(entity_quads >= 50, "expected hopper_minecart + item_frame quads, got {entity_quads}");
        // Allay quads glow at full block light.
        assert!(
            mesh.chunks
                .iter()
                .filter(|c| c.is_mob())
                .flat_map(|c| &c.quads)
                .any(|q| q.block_light == 15)
        );
    }

    #[test]
    fn directional_entity_lighting_matches_the_overworld_skin_shader() {
        assert_eq!(entity_shade(Vec3::Y), 1.);
        assert_eq!(entity_shade(Vec3::NEG_Y), 0.4);
        assert!((entity_shade(Vec3::Z) - 0.73955).abs() < 0.001);
        assert!(entity_shade(Vec3::Z) > entity_shade(Vec3::X));
    }
}
