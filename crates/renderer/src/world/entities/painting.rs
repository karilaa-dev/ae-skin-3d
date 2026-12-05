//! Each square of a painting samples its own room light, as in PaintingRenderer.
use super::{angles, string, value};
use crate::world::{CornerLight, WorldMesh, WorldQuad, materials::entity_uv, objects::ObjectFaces};
use anyhow::Result;
use glam::{Vec2, Vec3};
use std::{collections::HashMap, sync::LazyLock};
use valence_nbt::{Compound, Value};

type Art = ([u32; 4], [u32; 2]);
static ART: LazyLock<HashMap<String, Art>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../assets/world/paintings.json"))
        .expect("painting variants")
});

fn uvs([x, y, w, h]: [u32; 4], min: Vec2, extent: Vec2) -> [Vec2; 4] {
    let size = Vec2::new(w as f32, h as f32);
    // Bottom-left, bottom-right, top-right, top-left, viewed from the front.
    [Vec2::Y, Vec2::ONE, Vec2::X, Vec2::ZERO].map(|t| {
        let inset = (Vec2::splat(0.5) - t) * 0.002;
        entity_uv(Vec2::new(x as f32, y as f32) + (min + t * extent) * size + inset)
    })
}

pub(super) fn draw(
    mesh: &WorldMesh,
    faces: &mut ObjectFaces,
    center: Vec3,
    tag: &Compound,
) -> Result<()> {
    let name = string(tag, &["variant", "Motive"]).unwrap_or("kebab");
    let old = match name {
        "SkullAndRoses" => "skull_and_roses",
        "BurningSkull" => "burning_skull",
        "DonkeyKong" => "donkey_kong",
        n => n,
    };
    let Some(&(rect, [w, h])) = ART
        .get(&old.to_ascii_lowercase())
        .filter(|_| !name.starts_with('_'))
    else {
        return Ok(());
    };
    let facing = match string(tag, &["facing", "Facing", "Direction"]) {
        Some("south") => 0,
        Some("west") => 1,
        Some("north") => 2,
        Some("east") => 3,
        _ => value(tag, &["facing", "Facing", "Direction"])
            .and_then(Value::as_i32)
            .unwrap_or_else(|| {
                (angles::<2>(tag.get("Rotation")).unwrap_or_default()[0] / 90.).round() as i32
            }),
    };
    let normal = [Vec3::Z, Vec3::NEG_X, Vec3::NEG_Z, Vec3::X][facing.rem_euclid(4) as usize];
    let right = Vec3::Y.cross(normal);
    let back = ART["_back"].0;
    let back_uv = uvs(back, Vec2::ZERO, Vec2::ONE);
    // Java saves HangingEntity.Pos at the center of its 1/16-block deep AABB.
    let lower_left = center - 0.5 * (right * w as f32 + Vec3::Y * h as f32) + normal / 32.;
    let inv = Vec2::ONE / Vec2::new(w as f32, h as f32);
    let depth = -normal / 16.;
    for j in 0..h {
        for i in 0..w {
            let bl = lower_left + right * i as f32 + Vec3::Y * j as f32;
            let br = bl + right;
            let tl = bl + Vec3::Y;
            let tr = br + Vec3::Y;
            let sample = ((bl + tr) * 0.5 + normal * 0.01).to_array();
            let (sky, block) = mesh.light_at(sample);
            let cell = sample.map(|v| v.floor() as i32);
            let mut face = |p: [Vec3; 4], uv| {
                let n = (p[1] - p[0]).cross(p[3] - p[0]).normalize_or_zero();
                faces.push(
                    cell,
                    WorldQuad {
                        p,
                        uv,
                        normal: n,
                        tint: [1.; 3],
                        shade: 1.,
                        smooth: [CornerLight::flat(sky, block); 4],
                        sky_light: sky,
                        block_light: block,
                        translucent: false,
                        tiled: false,
                    },
                )
            };
            let pos = Vec2::new(i as f32, (h - 1 - j) as f32) * inv;
            face([bl, br, tr, tl], uvs(rect, pos, inv))?;
            face([br + depth, bl + depth, tl + depth, tr + depth], back_uv)?;
            let strip = uvs(back, Vec2::ZERO, Vec2::new(1., 1. / 16.));
            if i == 0 {
                face([bl + depth, bl, tl, tl + depth], strip)?;
            }
            if i + 1 == w {
                face([br, br + depth, tr + depth, tr], strip)?;
            }
            if j == 0 {
                face([bl + depth, br + depth, br, bl], strip)?;
            }
            if j + 1 == h {
                face([tl, tr, tr + depth, tl + depth], strip)?;
            }
        }
    }
    Ok(())
}
