//! Litematica stores each region in its own local palette and packed long array.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;

use anyhow::{Context, Result, bail, ensure};
use flate2::read::GzDecoder;
use valence_nbt::{Compound, List, Value};

// Bound both inflated input and expanded geometry. Widely separated regions do
// not require allocating the empty space between them.
const MAX_NBT_BYTES: u64 = 64 * 1024 * 1024;
const MAX_REGION_CELLS: usize = 16 * 1024 * 1024;
const MAX_SOLID_BLOCKS: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BlockState {
    pub name: String,
    pub properties: BTreeMap<String, String>,
}

#[derive(Debug)]
pub struct SchematicEntity {
    pub position: [f64; 3],
    pub data: Compound,
}

#[derive(Debug)]
pub struct Litematic {
    /// Inclusive block coordinates, relative to the schematic origin.
    pub min: [i32; 3],
    pub max: [i32; 3],
    states: Vec<BlockState>,
    blocks: HashMap<[i32; 3], usize>,
    block_entities: HashMap<[i32; 3], Compound>,
    entities: Vec<SchematicEntity>,
}

impl Litematic {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        Self::from_reader(bytes)
    }

    pub fn from_reader(reader: impl Read) -> Result<Self, String> {
        Self::decode(reader).map_err(|error| format!("{error:#}"))
    }

    pub fn blocks(&self) -> impl ExactSizeIterator<Item = ([i32; 3], &BlockState)> {
        self.blocks
            .iter()
            .map(|(&pos, &id)| (pos, &self.states[id]))
    }

    pub fn block(&self, pos: [i32; 3]) -> Option<&BlockState> {
        self.blocks.get(&pos).map(|&id| &self.states[id])
    }

    pub fn block_entities(&self) -> impl Iterator<Item = ([i32; 3], &Compound)> {
        self.block_entities.iter().map(|(&pos, data)| (pos, data))
    }

    pub(crate) fn block_entity(&self, pos: [i32; 3]) -> Option<&Compound> {
        self.block_entities.get(&pos)
    }

    pub fn entities(&self) -> &[SchematicEntity] {
        &self.entities
    }

    fn decode(reader: impl Read) -> Result<Self> {
        let mut bytes = Vec::new();
        GzDecoder::new(reader)
            .take(MAX_NBT_BYTES + 1)
            .read_to_end(&mut bytes)
            .context("Could not decompress the .litematic file")?;
        ensure!(
            bytes.len() as u64 <= MAX_NBT_BYTES,
            "Schematic exceeds the 64 MiB uncompressed limit"
        );
        let (mut root, _) = valence_nbt::from_binary::<String>(&mut bytes.as_slice())
            .context("Invalid schematic NBT")?;
        drop(bytes);
        ensure!(
            matches!(root.get("Version"), Some(Value::Int(version)) if *version > 0),
            "Missing or invalid Litematica version"
        );
        let Some(Value::Compound(regions)) = root.remove("Regions") else {
            bail!("Missing Litematica regions")
        };
        ensure!(!regions.is_empty(), "Schematic contains no regions");
        let mut scene = Self {
            min: [i32::MAX; 3],
            max: [i32::MIN; 3],
            states: Vec::new(),
            blocks: HashMap::new(),
            block_entities: HashMap::new(),
            entities: Vec::new(),
        };
        let mut remaining = MAX_REGION_CELLS;
        for (name, value) in regions {
            let Value::Compound(region) = value else {
                bail!("Invalid schematic region {name:?}")
            };
            scene
                .add_region(region, &mut remaining)
                .with_context(|| format!("Region {name:?}"))?;
        }
        Ok(scene)
    }

    fn add_region(&mut self, mut region: Compound, remaining: &mut usize) -> Result<()> {
        let pos = vector(&region, "Position")?;
        let size = vector(&region, "Size")?;
        let dims = size.map(|n| n.unsigned_abs() as usize);
        let cells = dims
            .into_iter()
            .try_fold(1usize, usize::checked_mul)
            .context("Region dimensions overflow")?;
        ensure!(cells > 0, "Empty region dimensions");
        *remaining = remaining
            .checked_sub(cells)
            .context("Schematic exceeds the 16 million region-cell limit")?;

        let mut min = pos;
        for axis in 0..3 {
            // Size includes its starting block even on a reversed axis. The
            // packed array still starts at the minimum corner on every axis.
            let end = pos[axis]
                .checked_add(size[axis] - size[axis].signum())
                .context("Region coordinate overflow")?;
            min[axis] = pos[axis].min(end);
            let max = pos[axis].max(end);
            ensure!(
                min[axis] >= -30_000_000 && max <= 30_000_000,
                "Region extends beyond Minecraft world coordinates"
            );
            self.min[axis] = self.min[axis].min(min[axis]);
            self.max[axis] = self.max[axis].max(max);
        }

        let Some(Value::List(List::Compound(entries))) = region.remove("BlockStatePalette") else {
            bail!("Missing block state palette")
        };
        ensure!(!entries.is_empty(), "Empty block state palette");
        let mut palette = Vec::with_capacity(entries.len());
        for entry in entries {
            let state = read_state(entry)?;
            let air = matches!(
                state.name.as_str(),
                "minecraft:air"
                    | "minecraft:cave_air"
                    | "minecraft:void_air"
                    | "minecraft:structure_void"
            );
            palette.push((!air).then(|| {
                self.states.push(state);
                self.states.len() - 1
            }));
        }
        let Some(Value::LongArray(words)) = region.remove("BlockStates") else {
            bail!("Missing packed block states")
        };
        // Litematica has a two-bit minimum and packs across 64-bit boundaries.
        let bits = ((usize::BITS - (palette.len() - 1).leading_zeros()) as usize).max(2);
        let total_bits = cells
            .checked_mul(bits)
            .context("Block state count overflow")?;
        ensure!(
            words.len() == total_bits.div_ceil(64),
            "Wrong packed block state array length"
        );
        let mask = (1u64 << bits) - 1;
        for i in 0..cells {
            let bit = i * bits;
            let shift = bit % 64;
            let mut index = words[bit / 64] as u64 >> shift;
            if shift + bits > 64 {
                index |= (words[bit / 64 + 1] as u64) << (64 - shift);
            }
            let state = palette
                .get((index & mask) as usize)
                .context("Block uses a missing palette entry")?;
            if let Some(id) = state {
                let pos = [
                    min[0] + (i % dims[0]) as i32,
                    min[1] + (i / dims[0] / dims[2]) as i32,
                    min[2] + (i / dims[0] % dims[2]) as i32,
                ];
                if self.blocks.insert(pos, *id).is_some() {
                    self.block_entities.remove(&pos);
                }
                ensure!(
                    self.blocks.len() <= MAX_SOLID_BLOCKS,
                    "Schematic exceeds the 2 million solid-block limit"
                );
            }
        }
        // Litematica saves block entities in block-array space (minimum corner),
        // but entities relative to Position (the originally selected corner).
        if let Some(Value::List(List::Compound(entries))) = region.remove("TileEntities") {
            for mut data in entries {
                let Some(local) = integer_position(&data) else {
                    continue;
                };
                if !(0..3).all(|axis| local[axis] >= 0 && (local[axis] as usize) < dims[axis]) {
                    continue;
                }
                let position = std::array::from_fn(|axis| min[axis] + local[axis]);
                if let Some(Value::Compound(inner)) = data.remove("TileNBT") {
                    data = inner;
                }
                if self.blocks.contains_key(&position) {
                    self.block_entities.insert(position, data);
                }
            }
        }
        if let Some(Value::List(List::Compound(entries))) = region.remove("Entities") {
            for mut data in entries {
                let local = if let Some(Value::Compound(inner)) = data.remove("EntityData") {
                    let coords = ["dx", "dy", "dz"].map(|key| match data.get(key) {
                        Some(Value::Double(value)) => Some(*value),
                        _ => None,
                    });
                    data = inner;
                    match coords {
                        [Some(x), Some(y), Some(z)] => Some([x, y, z]),
                        _ => None,
                    }
                } else {
                    match data.get("Pos") {
                        Some(Value::List(List::Double(coords))) => {
                            coords.as_slice().try_into().ok()
                        }
                        _ => None,
                    }
                };
                if let Some(local) = local {
                    let position: [f64; 3] = std::array::from_fn(|i| f64::from(pos[i]) + local[i]);
                    if position
                        .iter()
                        .all(|v| v.is_finite() && v.abs() <= 30_000_001.)
                    {
                        self.entities.push(SchematicEntity { position, data });
                    }
                }
            }
        }
        Ok(())
    }
}

fn integer_position(data: &Compound) -> Option<[i32; 3]> {
    let [
        Some(Value::Int(x)),
        Some(Value::Int(y)),
        Some(Value::Int(z)),
    ] = ["x", "y", "z"].map(|key| data.get(key))
    else {
        return None;
    };
    Some([*x, *y, *z])
}

fn vector(parent: &Compound, field: &str) -> Result<[i32; 3]> {
    let Some(Value::Compound(vector)) = parent.get(field) else {
        bail!("Missing {field}")
    };
    let mut result = [0; 3];
    for (i, axis) in ["x", "y", "z"].iter().enumerate() {
        let Some(Value::Int(value)) = vector.get(*axis) else {
            bail!("Missing integer {field}.{axis}")
        };
        result[i] = *value;
    }
    Ok(result)
}

pub(crate) fn read_state(mut entry: Compound) -> Result<BlockState> {
    let Some(Value::String(mut name)) = entry.remove("Name") else {
        bail!("Block state is missing its name")
    };
    ensure!(!name.is_empty(), "Block state has an empty name");
    if !name.contains(':') {
        name.insert_str(0, "minecraft:");
    }
    let mut properties = BTreeMap::new();
    if let Some(value) = entry.remove("Properties") {
        let Value::Compound(props) = value else {
            bail!("Invalid properties on {name}")
        };
        for (key, value) in props {
            let Value::String(value) = value else {
                bail!("Invalid property {key} on {name}")
            };
            properties.insert(key, value);
        }
    }
    // DataFixers renamed these vanilla IDs between schematic versions. Keep the
    // properties so the modern model, tint, collision and block entity agree.
    let renamed = match name.as_str() {
        "minecraft:chain" => "minecraft:iron_chain",
        "minecraft:grass" if properties.contains_key("snowy") => "minecraft:grass_block",
        "minecraft:grass" => "minecraft:short_grass",
        "minecraft:grass_path" => "minecraft:dirt_path",
        "minecraft:sign" => "minecraft:oak_sign",
        "minecraft:wall_sign" => "minecraft:oak_wall_sign",
        "minecraft:flowing_water" => "minecraft:water",
        "minecraft:flowing_lava" => "minecraft:lava",
        _ => return Ok(BlockState { name, properties }),
    };
    Ok(BlockState {
        name: renamed.into(),
        properties,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use valence_nbt::compound;

    #[test]
    fn renamed_palette_blocks_keep_their_properties_and_namespaces() {
        for (name, expected) in [
            ("chain", "minecraft:iron_chain"),
            ("minecraft:grass", "minecraft:short_grass"),
            ("minecraft:grass_path", "minecraft:dirt_path"),
            ("minecraft:sign", "minecraft:oak_sign"),
            ("minecraft:wall_sign", "minecraft:oak_wall_sign"),
            ("minecraft:flowing_water", "minecraft:water"),
            ("minecraft:flowing_lava", "minecraft:lava"),
            ("example:chain", "example:chain"),
        ] {
            assert_eq!(
                read_state(compound! { "Name" => name }).unwrap().name,
                expected
            );
        }
        let state = read_state(compound! {
            "Name" => "minecraft:grass", "Properties" => compound! { "snowy" => "true" }
        })
        .unwrap();
        assert_eq!(state.name, "minecraft:grass_block");
        assert_eq!(state.properties["snowy"], "true");
    }

    fn coords([x, y, z]: [i32; 3]) -> Compound {
        compound! { "x" => x, "y" => y, "z" => z }
    }

    fn region(pos: [i32; 3], size: [i32; 3], blocks: Vec<i64>) -> Compound {
        let palette = [
            "air",
            "stone",
            "minecraft:dirt",
            "minecraft:sand",
            "minecraft:glass",
        ]
        .map(|name| compound! { "Name" => name });
        let mut palette = palette.to_vec();
        palette.push(
            compound! { "Name" => "minecraft:oak_log", "Properties" => compound! {"axis" => "z"} },
        );
        compound! {
            "Position" => coords(pos),
            "Size" => coords(size),
            "BlockStatePalette" => List::Compound(palette),
            "BlockStates" => blocks,
        }
    }

    fn schematic(regions: Compound) -> Vec<u8> {
        let root = compound! { "Version" => 6_i32, "Regions" => regions };
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        valence_nbt::to_binary(&root, &mut encoder, "").unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn tile_entities_and_entities_use_their_own_signed_coordinate_spaces() {
        let mut r = region([12, -5, 40], [-2, 2, 1], vec![9]);
        let tile = compound! { "id" => "minecraft:sign", "Text1" => "West" };
        r.insert(
            "TileEntities",
            List::Compound(vec![
                compound! { "x" => 0, "y" => 0, "z" => 0, "TileNBT" => tile },
                compound! { "x" => 1, "y" => 0, "z" => 0, "id" => "minecraft:chest" },
            ]),
        );
        r.insert(
            "Entities",
            List::Compound(vec![
                compound! { "id" => "minecraft:pig", "Pos" => List::Double(vec![-0.75, 0.5, 0.5]) },
                compound! { "dx" => -0.25_f64, "dy" => 1_f64, "dz" => 0.25_f64,
                "EntityData" => compound! {"id" => "minecraft:armor_stand"} },
            ]),
        );
        let scene = Litematic::from_bytes(&schematic(compound! {"r" => r})).unwrap();
        let tiles: BTreeMap<_, _> = scene.block_entities().collect();
        assert_eq!(
            tiles[&[11, -5, 40]].get("Text1"),
            Some(&Value::String("West".into()))
        );
        assert_eq!(
            tiles[&[12, -5, 40]].get("id"),
            Some(&Value::String("minecraft:chest".into()))
        );
        assert_eq!(scene.entities()[0].position, [11.25, -4.5, 40.5]);
        assert_eq!(scene.entities()[1].position, [11.75, -4., 40.25]);
        assert_eq!(
            scene.entities()[1].data.get("id"),
            Some(&Value::String("minecraft:armor_stand".into()))
        );
    }

    #[test]
    fn saved_piston_cargo_mesh_uses_its_fractional_world_position() {
        let mut r = region([-2, 4, 8], [1; 3], vec![0]);
        r.insert(
            "BlockStatePalette",
            List::Compound(vec![compound! { "Name" => "minecraft:moving_piston" }]),
        );
        r.insert(
            "TileEntities",
            List::Compound(vec![compound! {
                "x" => 0, "y" => 0, "z" => 0, "id" => "minecraft:piston",
                "blockState" => compound! {"Name" => "minecraft:stone"},
                "facing" => 5, "extending" => 1i8, "progress" => 0.5f32,
            }]),
        );
        let scene = Litematic::from_bytes(&schematic(compound! { "r" => r })).unwrap();
        let mesh = crate::WorldMesh::from_litematic(&scene).unwrap();
        assert_eq!(mesh.chunks.len(), 1);
        assert_eq!(mesh.chunks[0].quads.len(), 6);
        assert_eq!(mesh.chunks[0].min.to_array(), [-2.5, 4., 8.]);
        assert_eq!(mesh.chunks[0].max.to_array(), [-1.5, 5., 9.]);
    }

    #[test]
    fn loads_signed_regions_and_cross_word_palette_indices() {
        // The 22nd three-bit index (5) starts in bit 63 of the first long.
        // Index 24 (1) sits in the second Y layer, at bit 8 of the second long.
        let first = region([2, -4, 7], [-8, 2, -3], vec![i64::MIN | 2, 2 | 256, 0]);
        let second = region([18, 5, -6], [1, 1, 1], vec![4]);
        let data = schematic(compound! { "building" => first, "window" => second });
        let scene = Litematic::from_bytes(&data).unwrap();
        assert_eq!(scene.min, [-5, -4, -6]);
        assert_eq!(scene.max, [18, 5, 7]);
        assert_eq!(scene.blocks().len(), 4);
        assert_eq!(scene.block([-5, -4, 5]).unwrap().name, "minecraft:dirt");
        let log = scene.block([0, -4, 7]).unwrap();
        assert_eq!(log.name, "minecraft:oak_log");
        assert_eq!(log.properties["axis"], "z");
        assert_eq!(scene.block([-5, -3, 5]).unwrap().name, "minecraft:stone");
        assert_eq!(scene.block([18, 5, -6]).unwrap().name, "minecraft:glass");
        assert!(scene.block([0, -3, 7]).is_none());
    }

    #[test]
    fn accepts_two_bit_palette_and_ignores_overlapping_air() {
        let mut r = region([1, 0, 0], [-2, 1, 1], vec![1 << 2]);
        r.insert(
            "BlockStatePalette",
            List::Compound(vec![
                compound! { "Name" => "minecraft:cave_air" },
                compound! { "Name" => "minecraft:stone" },
            ]),
        );
        let empty = region([1, 0, 0], [1; 3], vec![0]);
        let scene =
            Litematic::from_bytes(&schematic(compound! { "a" => r, "b" => empty })).unwrap();
        assert_eq!(scene.blocks().len(), 1);
        assert!(scene.block([0, 0, 0]).is_none());
        assert_eq!(scene.block([1, 0, 0]).unwrap().name, "minecraft:stone");
    }

    #[test]
    fn rejects_malformed_geometry_and_packed_indices() {
        let invalid = [
            region([0; 3], [2, 0, 1], vec![]),
            region([0; 3], [i32::MAX; 3], vec![]),
            region([0; 3], [257; 3], vec![]),
            region([i32::MAX; 3], [2; 3], vec![0]),
            region([0; 3], [22, 1, 1], vec![0]),
            region([0; 3], [1; 3], vec![7]),
        ];
        for r in invalid {
            assert!(Litematic::from_bytes(&schematic(compound! { "bad" => r })).is_err());
        }
        assert!(Litematic::from_bytes(b"").is_err());
        let mut bytes = schematic(compound! { "ok" => region([0; 3], [1; 3], vec![1]) });
        bytes.truncate(bytes.len() - 1);
        assert!(Litematic::from_bytes(&bytes).is_err());
    }
}
