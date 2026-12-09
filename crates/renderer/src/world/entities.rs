//! Litematica entity snapshots, using the bundled Java/Techne models and skin sheets.
mod painting;
use super::{CornerLight, WorldMesh, WorldQuad, materials, objects::ObjectFaces};
use crate::{Model, Part, litematic::Litematic, model::Quad};
use anyhow::Result;
use glam::{Mat4, Vec2, Vec3};
use std::{collections::HashMap, sync::LazyLock};
use valence_nbt::{Compound, List, Value};

struct Skin {
    parts: Vec<(Part, Vec<(Quad, bool)>)>,
    feet: f32,
    height: f32,
}

static SKINS: LazyLock<HashMap<String, Skin>> = LazyLock::new(|| {
    let manifest: HashMap<String, (String, [u32; 4])> =
        serde_json::from_str(include_str!("../../assets/world/entities.json"))
            .expect("entity manifest");
    let mut templates = HashMap::new();
    manifest
        .into_iter()
        .map(|(id, (name, [x, y, w, h]))| {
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
            (
                id,
                Skin {
                    parts,
                    feet,
                    height: (feet - top) / 16.,
                },
            )
        })
        .collect()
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

fn angles<const N: usize>(value: Option<&Value>) -> Option<[f32; N]> {
    let a: [f32; N] = match value? {
        Value::List(List::Float(v)) => v.as_slice().try_into().ok()?,
        Value::List(List::Double(v)) if v.len() == N => std::array::from_fn(|i| v[i] as f32),
        _ => return None,
    };
    a.iter().all(|v| v.is_finite()).then_some(a)
}

fn body_skin(id: &str, tag: &Compound) -> Option<&'static Skin> {
    let variant = match id {
        "villager" => {
            let biome = if let Some(Value::Compound(data)) =
                value(tag, &["VillagerData", "villager_data"])
            {
                string(data, &["type"])
            } else {
                None
            };
            return SKINS
                .get(&format!("villager/{}", biome.unwrap_or("plains")))
                .or_else(|| SKINS.get("villager/plains"));
        }
        "boat" => format!("{}_boat", string(tag, &["Type", "type"]).unwrap_or("oak")),
        "cat" | "wolf" => format!(
            "{id}/{}",
            string(tag, &["variant", "Variant"]).unwrap_or("")
        ),
        _ if id.contains('/') => return None,
        _ => return SKINS.get(id),
    };
    SKINS.get(&variant).or_else(|| SKINS.get(id))
}

fn entity_scale(id: &str, tag: &Compound) -> f32 {
    let base = match id {
        "cave_spider" => 0.7,
        "wither_skeleton" => 1.2,
        "elder_guardian" => 2.35,
        "ghast" => 4.,
        "slime" | "magma_cube" => {
            (value(tag, &["Size", "size"])
                .and_then(Value::as_i32)
                .unwrap_or(0)
                .clamp(0, 126)
                + 1) as f32
        }
        _ => 1.,
    };
    let small = flag(tag, &["Small", "small", "IsBaby", "is_baby"])
        || value(tag, &["Age", "age"])
            .and_then(Value::as_i32)
            .is_some_and(|v| v < 0);
    if small { 0.5 * base } else { base }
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
        faces: &mut ObjectFaces,
    ) -> Result<()> {
        for (part, quads) in &skin.parts {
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
            } else if name.starts_with("Head")
                || name.starts_with("head.")
                || matches!(
                    name,
                    "Nose"
                        | "Snout"
                        | "Bill"
                        | "Chin"
                        | "Jaw"
                        | "Right Ear"
                        | "Left Ear"
                        | "Ear Right"
                        | "Ear Left"
                )
            {
                Mat4::from_rotation_x(self.pitch)
            } else if matches!(self.id, "zombie" | "drowned" | "husk" | "frostbite")
                && name.contains("Arm")
            {
                Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2)
            } else {
                Mat4::IDENTITY
            };
            let mut part_matrix = self.root * part.pose * pose;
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
            for (q, translucent) in quads {
                let q = q.transformed(part_matrix);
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
            "horse" if name.contains("Mule") => false,
            "horse"
                if ["Saddle", "Metal", "Rein", "Ropes"]
                    .iter()
                    .any(|needle| name.contains(needle)) =>
            {
                matches!(self.tag.get("SaddleItem"),Some(Value::Compound(s)) if !s.is_empty())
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

fn draw_armor(instance: &Instance<'_>, faces: &mut ObjectFaces) -> Result<()> {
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
            instance.draw(skin, Layer::Armor(slot), tint, faces)?;
        }
    }
    Ok(())
}

pub(super) fn append(mesh: &mut WorldMesh, schematic: &Litematic) -> Result<()> {
    if schematic.entities().is_empty() {
        return Ok(());
    }
    let has_surface = mesh
        .chunks
        .iter()
        .flat_map(|c| &c.quads)
        .any(|q| q.normal.y > 0.99 && !q.translucent);
    let center = Vec3::from_array(mesh.spawn());
    let mut nearest = f32::INFINITY;
    let mut faces = ObjectFaces::new(mesh, true);
    for entity in schematic.entities() {
        let position = Vec3::from_array(entity.position.map(|v| v as f32));
        let before = faces.remaining();
        draw_entity(mesh, &mut faces, position, &entity.data)?;
        if !has_surface && before != faces.remaining() {
            let offset = position - center;
            let distance = offset.x * offset.x + offset.z * offset.z;
            if distance < nearest {
                nearest = distance;
                // Leave room for the player's skin beside the subject, at its saved elevation.
                mesh.spawn = (position + Vec3::X * 1.25).to_array();
            }
        }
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
    if id == "painting" {
        return painting::draw(mesh, faces, feet, tag);
    }
    let mut seat_height = 0.;
    if let Some(skin) = body_skin(id, tag) {
        let [yaw, pitch] = angles(value(tag, &["Rotation", "rotation"])).unwrap_or_default();
        let scale = entity_scale(id, tag);
        let boat = id.ends_with("_boat") || id == "boat";
        let heading = yaw + if boat || id == "minecart" { 90. } else { 0. };
        // Techne Y points down, with the front facing -Z. Java yaw zero faces +Z.
        let root = Mat4::from_translation(feet)
            * Mat4::from_rotation_y(-heading.to_radians())
            * Mat4::from_scale(Vec3::new(1., -1., -1.) * (scale / 16.))
            * Mat4::from_translation(Vec3::NEG_Y * skin.feet);
        let (sky, mut block) =
            mesh.light_at((feet + Vec3::Y * skin.height * scale * 0.85).to_array());
        if matches!(id, "glow_squid" | "blaze" | "magma_cube") {
            block = 15;
        }
        let instance = Instance {
            id,
            tag,
            root,
            pitch: pitch.to_radians(),
            cell: feet.floor().as_ivec3().to_array(),
            sky,
            block,
        };
        if !flag(tag, &["Invisible", "invisible"]) {
            instance.draw(skin, Layer::Body, [1.; 3], faces)?;
            if id == "sheep" && !flag(tag, &["Sheared", "sheared"]) {
                instance.draw(&SKINS["sheep_wool"], Layer::Wool, dye_tint(tag), faces)?;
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
        ) {
            draw_armor(&instance, faces)?;
        }
        seat_height = if boat {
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
        assert!(west.is_entity && east.is_entity);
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
            mesh.ray_hits(eye, segment, RayPurpose::Painting)
                .next()
                .is_some()
        );
        assert!(
            mesh.ray_hits(eye, segment, RayPurpose::Placement)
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
    }

    #[test]
    fn directional_entity_lighting_matches_the_overworld_skin_shader() {
        assert_eq!(entity_shade(Vec3::Y), 1.);
        assert_eq!(entity_shade(Vec3::NEG_Y), 0.4);
        assert!((entity_shade(Vec3::Z) - 0.73955).abs() < 0.001);
        assert!(entity_shade(Vec3::Z) > entity_shade(Vec3::X));
    }
}
