use crate::litematic::BlockState;
use valence_nbt::{Compound, List, Value};

const SIDES: [&str; 4] = ["back", "left", "right", "front"];

fn item_pattern(id: &str) -> &str {
    id.strip_prefix("minecraft:")
        .unwrap_or(id)
        .strip_suffix("_pottery_sherd")
        .unwrap_or("brick")
}

fn stack_pattern(stack: &Value) -> &str {
    match stack {
        Value::String(id) => item_pattern(id),
        Value::Compound(stack) => {
            if let Some(Value::Compound(components)) = stack.get("components") {
                if let Some(Value::String(pattern)) =
                    components.get("minecraft:provides_pottery_pattern")
                {
                    return pattern.strip_prefix("minecraft:").unwrap_or(pattern);
                }
                if components.contains_key("!minecraft:provides_pottery_pattern") {
                    return "brick";
                }
            }
            match stack.get("id") {
                Some(Value::String(id)) => item_pattern(id),
                _ => "brick",
            }
        }
        _ => "brick",
    }
}

pub(super) fn patterns(data: Option<&Compound>) -> [&str; 4] {
    let sherds = data.and_then(|data| data.get("sherds").or_else(|| data.get("shards")));
    match sherds {
        // Current PotDecorations stores an optional ItemStackTemplate for each named side.
        Some(Value::Compound(sides)) => {
            SIDES.map(|side| sides.get(side).map_or("brick", stack_pattern))
        }
        // Older saves use the same back, left, right, front order in a list of item IDs.
        Some(Value::List(List::String(items))) => {
            std::array::from_fn(|i| items.get(i).map_or("brick", |id| item_pattern(id)))
        }
        _ => ["brick"; 4],
    }
}

pub(super) fn render_state(base: &BlockState, patterns: [&str; 4]) -> BlockState {
    let mut state = base.clone();
    for (side, pattern) in SIDES.into_iter().zip(patterns) {
        state
            .properties
            .insert(format!("pot_{side}"), pattern.to_owned());
    }
    state
}

#[cfg(test)]
mod tests {
    use super::*;
    use valence_nbt::compound;

    #[test]
    fn pot_sides_use_item_components_and_legacy_slot_order() {
        let legacy = compound! { "sherds" => List::String(vec![
            "minecraft:angler_pottery_sherd".into(), "minecraft:brick".into(),
            "skull_pottery_sherd".into(),
        ]) };
        assert_eq!(
            patterns(Some(&legacy)),
            ["angler", "brick", "skull", "brick"]
        );
        let current = compound! { "sherds" => compound! {
            "front" => compound! { "id" => "minecraft:archer_pottery_sherd" },
            "left" => compound! { "id" => "minecraft:brick", "components" => compound! {
                "minecraft:provides_pottery_pattern" => "minecraft:flow"
            } },
            "right" => compound! { "id" => "minecraft:skull_pottery_sherd", "components" => compound! {
                "!minecraft:provides_pottery_pattern" => Compound::new()
            } },
            "back" => "minecraft:arms_up_pottery_sherd",
        } };
        assert_eq!(
            patterns(Some(&current)),
            ["arms_up", "flow", "brick", "archer"]
        );
        assert_eq!(patterns(None), ["brick"; 4]);
    }

    #[test]
    fn sherds_replace_only_their_own_baked_face() {
        let base = BlockState {
            name: "minecraft:decorated_pot".into(),
            properties: Default::default(),
        };
        let material =
            |patterns| super::super::Material::new(&render_state(&base, patterns)).choices;
        let blank = material(["brick"; 4]);
        assert_eq!(blank.len(), 5);
        assert_eq!(blank, material(["missing:custom_pattern"; 4]));
        for side in 0..4 {
            let mut sides = ["brick"; 4];
            sides[side] = "angler";
            let decorated = material(sides);
            assert_eq!(decorated.len(), blank.len());
            let changed: Vec<_> = decorated
                .iter()
                .zip(&blank)
                .enumerate()
                .filter_map(|(index, (a, b))| (a != b).then_some(index))
                .collect();
            assert_eq!(changed, [side + 1]); // The first model is the shared neck and base.
        }
    }
}
