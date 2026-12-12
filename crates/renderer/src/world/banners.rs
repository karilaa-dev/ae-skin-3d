//! Apply the saved pattern stack to the colored cloth faces of the baked banner.
use super::{
    ChunkKind, CornerLight, LIBRARY, Material, WorldMesh, WorldQuad, entities::dye_tint,
    objects::ObjectFaces,
};
use crate::litematic::{Litematic, LoadCancellation};
use anyhow::Result;
use glam::{Vec2, Vec3};
use std::{collections::HashMap, sync::LazyLock};
use valence_nbt::{Compound, List, Value};

static SPRITES: LazyLock<HashMap<String, [u16; 4]>> = LazyLock::new(|| {
    serde_json::from_slice(include_bytes!("../../assets/world/banner-patterns.json"))
        .expect("bundled banner sprite rectangles")
});

fn pattern(layer: &Compound) -> Option<&[u16; 4]> {
    let id = match layer.get("pattern").or_else(|| layer.get("Pattern"))? {
        Value::String(id) => id,
        Value::Compound(inline) => match inline.get("asset_id")? {
            Value::String(id) => id,
            _ => return None,
        },
        _ => return None,
    };
    let id = id.strip_prefix("minecraft:").unwrap_or(id);
    SPRITES.get(&format!("pattern/{id}"))
}

pub(super) fn append(
    mesh: &mut WorldMesh,
    schematic: &Litematic,
    cancel: &LoadCancellation,
) -> Result<()> {
    let mut output = ObjectFaces::new(mesh, ChunkKind::Blocks);
    let atlas = &super::materials::ATLAS.image;
    let atlas_size = Vec2::new(atlas.width() as f32, atlas.height() as f32);
    for (cell, id, data) in schematic.block_entities_with_ids() {
        cancel.check()?;
        let Some(Value::List(List::Compound(layers))) =
            data.get("patterns").or_else(|| data.get("Patterns"))
        else {
            continue;
        };
        let state = &schematic.states()[id];
        let name = state.name.strip_prefix("minecraft:").unwrap_or(&state.name);
        let Some(dye) = name
            .strip_suffix("_wall_banner")
            .or_else(|| name.strip_suffix("_banner"))
        else {
            continue;
        };
        let Some(&[x, y, w, h]) = SPRITES.get(&format!("cloth/{dye}")) else {
            continue;
        };
        let patterns: Vec<_> = layers
            .iter()
            .take(16)
            .filter_map(|layer| {
                let &[x, y, w, h] = pattern(layer)?;
                Some((
                    Vec2::new(x.into(), y.into()),
                    Vec2::new(w.into(), h.into()),
                    dye_tint(layer),
                ))
            })
            .collect();
        if patterns.is_empty() {
            continue;
        }
        let source = Vec2::new(x.into(), y.into());
        let size = Vec2::new(w.into(), h.into());
        let material = Material::new(state);
        let Some(&(id, _)) = material.choices.first().and_then(|v| v.first()) else {
            continue;
        };
        let center = Vec3::from_array(cell.map(|c| c as f32));
        let (sky, block) = mesh.light_at(center.to_array());
        // The banner's rotation, placement, geometry and UVs are already baked.
        // Only the cloth uses the dyed sprite; the crossbar and pole use wood.
        for face in &LIBRARY.models[id].faces {
            let local = face.uv.map(|p| (p * atlas_size - source) / size);
            if !local
                .iter()
                .all(|p| p.cmpge(Vec2::ZERO).all() && p.cmple(Vec2::ONE).all())
            {
                continue;
            }
            for (i, &(origin, extent, tint)) in patterns.iter().enumerate() {
                let offset = face.normal * (0.00025 * (i + 1) as f32);
                output.push(
                    cell,
                    WorldQuad {
                        p: face.p.map(|p| p + center + offset),
                        uv: local.map(|p| (origin + p * extent) / atlas_size),
                        normal: face.normal,
                        tint,
                        shade: face.shade,
                        smooth: [CornerLight::flat(sky, block); 4],
                        sky_light: sky,
                        block_light: block,
                        translucent: false,
                        tiled: false,
                    },
                )?;
            }
        }
    }
    output.finish(mesh);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use valence_nbt::compound;

    #[test]
    fn current_and_legacy_patterns_share_the_registered_texture_and_dye() {
        let old = compound! {"Pattern" => "cs", "Color" => 14_i32};
        let current = compound! {"pattern" => "minecraft:stripe_center", "color" => "red"};
        assert!(pattern(&old).is_some());
        assert_eq!(pattern(&old), pattern(&current));
        assert_eq!(dye_tint(&old), dye_tint(&current));
        assert!(pattern(&compound! {"pattern" => "example:unregistered"}).is_none());
    }

    #[test]
    fn wall_banner_renders_six_cloth_faces_per_layer_in_saved_order() {
        use flate2::{Compression, write::GzEncoder};
        let layers = vec![
            compound! {"pattern" => "minecraft:stripe_center", "color" => "red"},
            compound! {"pattern" => "minecraft:creeper", "color" => "lime"},
        ];
        let region = compound! {
            "Position" => compound! { "x" => 0, "y" => 0, "z" => 0 },
            "Size" => compound! { "x" => 1, "y" => 1, "z" => 1 },
            "BlockStatePalette" => List::Compound(vec![compound! {
                "Name" => "minecraft:blue_wall_banner",
                "Properties" => compound! { "facing" => "east" },
            }]),
            "BlockStates" => vec![0_i64],
            "TileEntities" => List::Compound(vec![compound! {
                "x" => 0, "y" => 0, "z" => 0, "patterns" => List::Compound(layers.clone()),
            }]),
        };
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        valence_nbt::to_binary(
            &compound! {"Version" => 6, "Regions" => compound! {"banner" => region}},
            &mut encoder,
            "",
        )
        .unwrap();
        let scene = Litematic::from_bytes(&encoder.finish().unwrap()).unwrap();
        let mut mesh = WorldMesh::from_litematic(&scene).unwrap();
        mesh.chunks.clear();
        append(&mut mesh, &scene, &LoadCancellation::default()).unwrap();
        let quads: Vec<_> = mesh.chunks.iter().flat_map(|chunk| &chunk.quads).collect();
        assert_eq!(quads.len(), 12);
        for pair in quads.as_chunks::<2>().0 {
            assert_eq!(pair[0].tint, dye_tint(&layers[0]));
            assert_eq!(pair[1].tint, dye_tint(&layers[1]));
            assert!((pair[1].p[0] - pair[0].p[0]).dot(pair[0].normal) > 0.);
        }
    }
}
