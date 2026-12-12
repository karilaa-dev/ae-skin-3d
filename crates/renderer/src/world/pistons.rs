//! Geometry of a moving piston at the progress saved in its block entity.
use super::{Cell, DIRECTIONS, Litematic, Material};
use crate::litematic::{BlockState, LoadCancellation, read_state};
use glam::Vec3;
use std::collections::HashMap;
use valence_nbt::{Compound, Value};

pub(super) struct Part {
    pub sample: Cell,
    pub origin: Vec3,
    pub material: usize,
}

pub(super) fn collect(
    schematic: &Litematic,
    materials: &mut Vec<Material>,
    cancel: &LoadCancellation,
) -> anyhow::Result<Vec<Part>> {
    let mut parts = Vec::new();
    let mut ids = HashMap::new();
    for (cell, id, data) in schematic.block_entities_with_ids() {
        cancel.check()?;
        if schematic.states()[id].name == "minecraft:moving_piston" {
            visit_parts(cell, data, |state, sample, origin| {
                let material = *ids.entry(state).or_insert_with_key(|s| {
                    materials.push(Material::new(s));
                    materials.len() - 1
                });
                parts.push(Part {
                    sample,
                    origin,
                    material,
                });
            });
        }
    }
    Ok(parts)
}

fn visit_parts(cell: Cell, data: &Compound, mut emit: impl FnMut(BlockState, Cell, Vec3)) {
    let Some(Value::Compound(payload)) = data.get("blockState") else {
        return;
    };
    let Ok(mut state) = read_state(payload.clone()) else {
        return;
    };
    if matches!(
        state.name.as_str(),
        "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
    ) {
        return;
    }
    let facing = data.get("facing").and_then(Value::as_i32).unwrap_or(0);
    let direction = DIRECTIONS.get(facing as usize).unwrap_or(&DIRECTIONS[0]);
    let progress = data
        .get("progress")
        .and_then(Value::as_f32)
        .filter(|v| v.is_finite())
        .unwrap_or(0.)
        .clamp(0., 1.);
    let extending = data
        .get("extending")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let source = data.get("source").and_then(Value::as_bool).unwrap_or(false);
    let movement = direction.map(|d| if extending { d } else { -d });
    let sample = std::array::from_fn(|i| cell[i] - movement[i]);
    let origin = Vec3::from_array(cell.map(|v| v as f32));
    let offset = Vec3::from_array(movement.map(|v| v as f32)) * (progress - 1.);
    if state.name == "minecraft:piston_head" {
        state
            .properties
            .insert("short".into(), (progress <= 0.5).to_string());
    } else if source
        && !extending
        && matches!(
            state.name.as_str(),
            "minecraft:piston" | "minecraft:sticky_piston"
        )
    {
        // The base stays extended while its head retracts from the adjacent cell.
        let head = BlockState {
            name: "minecraft:piston_head".into(),
            properties: [
                (
                    "type".into(),
                    if state.name == "minecraft:sticky_piston" {
                        "sticky"
                    } else {
                        "normal"
                    }
                    .into(),
                ),
                ("short".into(), (progress >= 0.5).to_string()),
                (
                    "facing".into(),
                    state
                        .properties
                        .get("facing")
                        .cloned()
                        .unwrap_or_else(|| "north".into()),
                ),
            ]
            .into(),
        };
        emit(head, sample, origin + offset);
        state.properties.insert("extended".into(), "true".into());
        emit(state, cell, origin);
        return;
    }
    emit(state, sample, origin + offset);
}

#[cfg(test)]
mod tests {
    use super::*;
    use valence_nbt::compound;

    #[test]
    fn extending_cargo_and_retracting_source_use_the_saved_progress() {
        let cell = [12, 0, -4];
        let parts = |data: Compound| {
            let mut parts = Vec::new();
            visit_parts(cell, &data, |state, sample, origin| {
                parts.push((state, sample, origin))
            });
            parts
        };
        let cargo = parts(compound! {
            "blockState" => compound! {"Name" => "minecraft:oak_log", "Properties" => compound! {"axis" => "x"}},
            "facing" => 3, "extending" => 1i8, "progress" => 0.25f32,
        });
        assert_eq!(cargo.len(), 1);
        assert_eq!(cargo[0].0.properties["axis"], "x");
        assert_eq!(cargo[0].1, [12, 0, -5]);
        assert_eq!(cargo[0].2, Vec3::new(12., 0., -4.75));

        let source = parts(compound! {
            "blockState" => compound! {"Name" => "minecraft:sticky_piston", "Properties" => compound! {"facing" => "east"}},
            "facing" => 5, "source" => 1i8, "progress" => 0.5f32,
        });
        assert_eq!(source.len(), 2);
        assert_eq!(source[0].0.properties["type"], "sticky");
        assert_eq!(source[0].0.properties["short"], "true");
        assert_eq!(source[0].0.properties["facing"], "east");
        assert_eq!(source[0].2, Vec3::new(12.5, 0., -4.));
        assert_eq!(source[1].0.properties["extended"], "true");
        assert_eq!(source[1].2, Vec3::new(12., 0., -4.));
    }
}
