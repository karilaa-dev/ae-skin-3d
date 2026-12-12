use super::{Cell, DIRECTIONS, LoadCancellation};
use crate::grid::{cell_local_index, chunk_coord};
use anyhow::{Result, ensure};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Mutex;

/// One 16×16×16 chunk of opaque block occupancy (`Full` = 0 bytes, `Bits` = 512 bytes).
enum OpaqueChunk {
    Full,
    Bits {
        words: Box<[u64; 64]>,
        count: u16,
    },
}

impl OpaqueChunk {
    fn new_empty() -> Self {
        Self::Bits {
            words: Box::new([0u64; 64]),
            count: 0,
        }
    }

    #[inline]
    fn get(&self, idx: usize) -> bool {
        match self {
            Self::Full => true,
            Self::Bits { words, .. } => (words[idx >> 6] >> (idx & 63)) & 1 != 0,
        }
    }

    fn full_layer(&self, y: usize) -> bool {
        match self {
            Self::Full => true,
            Self::Bits { words, .. } => words[y * 4..y * 4 + 4] == [u64::MAX; 4],
        }
    }

    #[inline]
    fn set(&mut self, idx: usize) {
        if let Self::Bits { words, count } = self {
            let word = &mut words[idx >> 6];
            let bit = 1u64 << (idx & 63);
            if *word & bit == 0 {
                *word |= bit;
                *count += 1;
                if *count == 4096 {
                    *self = Self::Full;
                }
            }
        }
    }
}

/// Compact 4-bit block light per cell in a 16×16×16 chunk (2048 bytes).
struct NibbleChunk {
    data: Box<[u8; 2048]>,
}

impl NibbleChunk {
    fn new() -> Self {
        Self {
            data: Box::new([0u8; 2048]),
        }
    }

    #[inline]
    fn get(&self, idx: usize) -> u8 {
        let byte = self.data[idx >> 1];
        if idx & 1 == 0 {
            byte & 0x0f
        } else {
            byte >> 4
        }
    }

    #[inline]
    fn set(&mut self, idx: usize, level: u8) -> u8 {
        let byte = &mut self.data[idx >> 1];
        if idx & 1 == 0 {
            let prev = *byte & 0x0f;
            *byte = (*byte & 0xf0) | (level & 0x0f);
            prev
        } else {
            let prev = *byte >> 4;
            *byte = (*byte & 0x0f) | ((level & 0x0f) << 4);
            prev
        }
    }
}

pub(super) type SkyCache = HashMap<Cell, Box<[u8; 4096]>>;

#[derive(Default)]
pub(super) struct LightField {
    opaque: HashMap<Cell, OpaqueChunk>,
    barriers: HashMap<[i32; 2], BTreeMap<i32, u8>>,
    /// Highest light-filtering Y per `(cx, cz)` 16×16 column chunk (`i32::MIN` = open sky).
    top: HashMap<[i32; 2], Box<[i32; 256]>>,
    block: HashMap<Cell, NibbleChunk>,
    block_lit_cells: usize,
    sky_chunks: Mutex<SkyCache>,
}

impl LightField {
    /// The loader visits the entire world. During editing we only sample
    /// around the player, so discard distant chunks computed for meshing.
    pub fn clear_sky_cache(&mut self) {
        self.sky_chunks = Mutex::default();
    }

    pub fn add_opaque(&mut self, pos: Cell) {
        let coord = chunk_coord(pos);
        self.opaque
            .entry(coord)
            .or_insert_with(OpaqueChunk::new_empty)
            .set(cell_local_index(pos));
        self.filter_skylight(pos);
    }

    pub fn add_opaque_chunk_full(&mut self, coord: Cell) {
        self.opaque.insert(coord, OpaqueChunk::Full);
        let top_y = coord[1] * 16 + 15;
        let col = self
            .top
            .entry([coord[0], coord[2]])
            .or_insert_with(|| Box::new([i32::MIN; 256]));
        for entry in col.iter_mut() {
            *entry = (*entry).max(top_y);
        }
    }

    #[inline]
    fn is_opaque(&self, pos: Cell) -> bool {
        self.opaque
            .get(&chunk_coord(pos))
            .is_some_and(|c| c.get(cell_local_index(pos)))
    }

    #[inline]
    fn top_at(&self, x: i32, z: i32) -> i32 {
        let cx = x.div_euclid(16);
        let cz = z.div_euclid(16);
        self.top.get(&[cx, cz]).map_or(i32::MIN, |col| {
            col[(z.rem_euclid(16) as usize) * 16 + (x.rem_euclid(16) as usize)]
        })
    }

    /// A light-dampening block ends the direct full-strength sky column;
    /// translucent cells can still receive and propagate indirect skylight.
    pub fn filter_skylight(&mut self, [x, y, z]: Cell) {
        let cx = x.div_euclid(16);
        let cz = z.div_euclid(16);
        let idx = (z.rem_euclid(16) as usize) * 16 + (x.rem_euclid(16) as usize);
        let col = self
            .top
            .entry([cx, cz])
            .or_insert_with(|| Box::new([i32::MIN; 256]));
        col[idx] = col[idx].max(y);
    }

    pub fn add_barriers(&mut self, [x, y, z]: Cell, mask: u8) {
        self.barriers.entry([x, z]).or_default().insert(y, mask);
        // A top cap stops direct sky from entering this cell; a bottom cap
        // stops it on the way out, towards the cell below.
        if mask & 2 != 0 {
            self.filter_skylight([x, y, z]);
        } else if mask & 1 != 0 {
            self.filter_skylight([x, y - 1, z]);
        }
    }

    fn barrier_at(&self, [x, y, z]: Cell) -> u8 {
        self.barriers
            .get(&[x, z])
            .and_then(|column| column.get(&y))
            .copied()
            .unwrap_or(0)
    }

    #[inline]
    fn block_light_at(&self, pos: Cell) -> u8 {
        self.block
            .get(&chunk_coord(pos))
            .map_or(0, |c| c.get(cell_local_index(pos)))
    }

    #[inline]
    fn set_block_light(&mut self, pos: Cell, level: u8) {
        let coord = chunk_coord(pos);
        let old = self
            .block
            .entry(coord)
            .or_insert_with(NibbleChunk::new)
            .set(cell_local_index(pos), level);
        if old == 0 && level > 0 {
            self.block_lit_cells += 1;
        }
    }

    pub fn propagate(
        &mut self,
        sources: Vec<(Cell, u8)>,
        max_cells: usize,
        cancel: &LoadCancellation,
    ) -> Result<()> {
        ensure!(
            sources.len() <= max_cells,
            "Schematic exceeds the block lighting memory budget"
        );
        let mut queue = VecDeque::with_capacity(sources.len());
        for (cell, level) in sources {
            cancel.check()?;
            if level > self.block_light_at(cell) {
                self.set_block_light(cell, level);
                queue.push_back((cell, level));
            }
        }
        let has_barriers = !self.barriers.is_empty();
        while let Some((cell, level)) = queue.pop_front() {
            cancel.check()?;
            if level <= 1 || self.block_light_at(cell) > level {
                continue;
            }
            let barrier = if has_barriers {
                self.barrier_at(cell)
            } else {
                0
            };
            let next_level = level - 1;
            for (d, delta) in DIRECTIONS.into_iter().enumerate() {
                let next = [cell[0] + delta[0], cell[1] + delta[1], cell[2] + delta[2]];
                // Most neighbors have already received this much light. Skip
                // their shape and barrier lookups before testing a new path.
                if barrier & (1 << d) != 0
                    || self.block_light_at(next) >= next_level
                    || self.is_opaque(next)
                    || (has_barriers && self.barrier_at(next) & (1 << (d ^ 1)) != 0)
                {
                    continue;
                }
                self.set_block_light(next, next_level);
                ensure!(
                    self.block_lit_cells <= max_cells,
                    "Schematic exceeds the block lighting memory budget"
                );
                queue.push_back((next, next_level));
            }
        }
        Ok(())
    }

    pub fn sample(&self, cell: Cell) -> (u8, u8) {
        self.sample_with_cache(cell, None)
    }

    pub fn sample_with_cache(&self, cell: Cell, local: Option<&mut SkyCache>) -> (u8, u8) {
        let [x, y, z] = cell;
        let sky = if y > self.top_at(x, z) {
            15
        } else if self.is_opaque(cell) {
            0
        } else {
            let chunk = chunk_coord(cell);
            // Each meshing worker visits a different range of chunks. Only
            // player and object queries need the shared cache.
            let mut shared;
            let cache = match local {
                Some(cache) => cache,
                None => {
                    shared = self.sky_chunks.lock().unwrap_or_else(|e| e.into_inner());
                    &mut *shared
                }
            };
            // Bound each cache to 2 MiB of sky data, including when the
            // player explores the air beneath a floating build.
            if cache.len() >= 512 && !cache.contains_key(&chunk) {
                cache.clear()
            }
            let light = cache
                .entry(chunk)
                .or_insert_with(|| self.skylight_chunk(chunk));
            light[cell_local_index(cell)]
        };
        (sky, self.block_light_at(cell))
    }

    // Skylight travels straight down exposed columns at 15. From there, vanilla's
    // flood fill loses one level per step in the six cardinal directions. A halo
    // of 15 cells is sufficient to resolve every indirect ray in the inner chunk.
    fn skylight_chunk(&self, chunk: Cell) -> Box<[u8; 4096]> {
        const SIDE: usize = 48;
        const LAYER: usize = SIDE * SIDE;
        const BLOCKED: u8 = 255;
        let [ox, oy, oz] = chunk.map(|c| c * 16 - 16);

        // Fetch the 3×3 column top chunks and 3×3×3 opaque chunks once.
        let top_grid: [[Option<&[i32; 256]>; 3]; 3] = std::array::from_fn(|dz| {
            std::array::from_fn(|dx| {
                self.top
                    .get(&[chunk[0] + dx as i32 - 1, chunk[2] + dz as i32 - 1])
                    .map(|b| b.as_ref())
            })
        });
        // Deep below a roof there is no source anywhere in the halo.
        let ceiling = oy + SIDE as i32 - 2;
        if top_grid
            .iter()
            .flatten()
            .all(|col| col.is_some_and(|ys| ys.iter().all(|&y| y >= ceiling)))
        {
            return Box::new([0; 4096]);
        }
        let opaque_grid: [[[Option<&OpaqueChunk>; 3]; 3]; 3] = std::array::from_fn(|dy| {
            std::array::from_fn(|dz| {
                std::array::from_fn(|dx| {
                    self.opaque.get(&[
                        chunk[0] + dx as i32 - 1,
                        chunk[1] + dy as i32 - 1,
                        chunk[2] + dz as i32 - 1,
                    ])
                })
            })
        });

        // For an unbroken, level ceiling, all indirect samples are dark.
        // Direct sky above it bypasses this cache in sample().
        if let Some(y) = top_grid[1][1].map(|col| col[0])
            && (oy..=ceiling).contains(&y)
            && top_grid
                .iter()
                .flatten()
                .all(|col| col.is_some_and(|ys| ys.iter().all(|&top| top == y)))
        {
            let layer = (y - oy) as usize;
            if opaque_grid[layer >> 4]
                .iter()
                .flatten()
                .all(|c| c.is_some_and(|c| c.full_layer(layer & 15)))
            {
                return Box::new([0; 4096]);
            }
        }

        let mut field = vec![BLOCKED; SIDE * LAYER];
        let mut masks = if self.barriers.is_empty() {
            Vec::new()
        } else {
            vec![0u8; SIDE * LAYER]
        };
        let mut tops = [(SIDE - 2) as u8; LAYER];
        for z in 1..SIDE - 1 {
            let cz = z >> 4;
            let lz = z & 15;
            let wz = oz + z as i32;
            for x in 1..SIDE - 1 {
                let cx = x >> 4;
                let lx = x & 15;
                let wx = ox + x as i32;
                let top = top_grid[cz][cx].map_or(i32::MIN, |col| col[lz * 16 + lx]);
                tops[z * SIDE + x] = top.clamp(oy, ceiling).abs_diff(oy) as u8;
                if let Some(column) = self.barriers.get(&[wx, wz]) {
                    for (&wy, &mask) in column.range((oy + 1)..(oy + SIDE as i32 - 1)) {
                        masks[(wy - oy) as usize * LAYER + z * SIDE + x] = mask;
                    }
                }
                for y in 1..SIDE - 1 {
                    let i = y * LAYER + z * SIDE + x;
                    let wy = oy + y as i32;
                    if wy > top {
                        field[i] = 15;
                    } else {
                        let cy = y >> 4;
                        let ly = y & 15;
                        let opaque = opaque_grid[cy][cz][cx]
                            .is_some_and(|c| c.get((ly << 8) | (lz << 4) | lx));
                        if !opaque {
                            field[i] = 0;
                        }
                    }
                }
            }
        }
        let neighbors = |i: usize| [i - LAYER, i + LAYER, i - SIDE, i + SIDE, i - 1, i + 1];
        let open = |i: usize, j: usize, d: usize| {
            masks.is_empty() || (masks[i] & (1 << d) == 0 && masks[j] & (1 << (d ^ 1)) == 0)
        };
        let mut queue = VecDeque::new();
        // Only cells at the top of the shadow or above a neighboring
        // column's top can touch direct sky. Avoid storing every dark cell.
        for z in 1..SIDE - 1 {
            for x in 1..SIDE - 1 {
                let col = z * SIDE + x;
                let top = tops[col];
                let start = top
                    .saturating_sub(1)
                    .min(tops[col - 1])
                    .min(tops[col + 1])
                    .min(tops[col - SIDE])
                    .min(tops[col + SIDE]);
                for y in start + 1..=top {
                    let i = y as usize * LAYER + col;
                    if field[i] == 0
                        && neighbors(i)
                            .into_iter()
                            .enumerate()
                            .any(|(d, j)| field[j] == 15 && open(i, j, d))
                    {
                        field[i] = 14;
                        queue.push_back(i);
                    }
                }
            }
        }
        while let Some(i) = queue.pop_front() {
            let next = field[i] - 1;
            if next == 0 {
                continue;
            }
            for (d, j) in neighbors(i).into_iter().enumerate() {
                if field[j] < next && open(i, j, d) {
                    field[j] = next;
                    queue.push_back(j);
                }
            }
        }
        let mut result = Box::new([0; 4096]);
        for y in 0..16 {
            for z in 0..16 {
                let i = (y + 16) * LAYER + (z + 16) * SIDE + 16;
                result[(y * 16 + z) * 16..(y * 16 + z + 1) * 16].copy_from_slice(&field[i..i + 16]);
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continuous_roof_shades_its_chunk_and_lower_chunks_after_eviction() {
        let mut field = LightField::default();
        for x in -16..32 {
            for z in -16..32 {
                field.add_opaque([x, 8, z]);
            }
        }
        for _ in 0..2 {
            for y in [-48, -1, 0, 7, 8] {
                assert_eq!(field.sample([0, y, 0]), (0, 0));
            }
            assert_eq!(field.sample([0, 9, 0]), (15, 0));
            field.clear_sky_cache();
        }
    }

    #[test]
    fn skylight_under_a_wide_roof_spreads_from_the_open_column_across_chunks() {
        let mut field = LightField::default();
        for x in -32..32 {
            for z in -32..32 {
                if [x, z] != [-1, 0] {
                    field.add_opaque([x, 20, z]);
                }
            }
        }
        for distance in 0..=16 {
            assert_eq!(
                field.sample([distance - 1, -1, 0]).0,
                15u8.saturating_sub(distance as u8)
            );
        }
        assert_eq!(field.sample([0, 20, 0]).0, 0);
        assert_eq!(field.sample([0, 21, 0]).0, 15);
        assert_eq!(field.sample([8, -1, -16]).0, 0);
    }
}
