use super::{Cell, DIRECTIONS};
use anyhow::{Result, ensure};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;

#[derive(Default)]
pub(super) struct LightField {
    opaque: HashSet<Cell>,
    top: HashMap<[i32; 2], i32>,
    block: HashMap<Cell, u8>,
    sky_chunks: Mutex<HashMap<Cell, Box<[u8; 4096]>>>,
}

impl LightField {
    pub fn add_opaque(&mut self, [x, y, z]: Cell) {
        self.opaque.insert([x, y, z]);
        self.top
            .entry([x, z])
            .and_modify(|top| *top = (*top).max(y))
            .or_insert(y);
    }

    pub fn propagate(&mut self, sources: Vec<(Cell, u8)>, max_cells: usize) -> Result<()> {
        ensure!(
            sources.len() <= max_cells,
            "Schematic exceeds the block lighting memory budget"
        );
        let mut queue = VecDeque::from(sources);
        for &(cell, level) in &queue {
            self.block.insert(cell, level);
        }
        while let Some((cell, level)) = queue.pop_front() {
            if level <= 1 || self.block[&cell] > level {
                continue;
            }
            for delta in DIRECTIONS {
                let next = std::array::from_fn(|i| cell[i] + delta[i]);
                if self.opaque.contains(&next)
                    || self.block.get(&next).copied().unwrap_or(0) >= level - 1
                {
                    continue;
                }
                self.block.insert(next, level - 1);
                ensure!(
                    self.block.len() <= max_cells,
                    "Schematic exceeds the block lighting memory budget"
                );
                queue.push_back((next, level - 1));
            }
        }
        Ok(())
    }

    pub fn sample(&self, cell: Cell) -> (u8, u8) {
        let [x, y, z] = cell;
        let sky = if self.top.get(&[x, z]).is_none_or(|top| y > *top) {
            15
        } else if self.opaque.contains(&cell) {
            0
        } else {
            let chunk = cell.map(|c| c.div_euclid(16));
            let mut cache = self.sky_chunks.lock().unwrap_or_else(|e| e.into_inner());
            // Only shaded chunks need storage. Limit the cache when exploring far
            // underneath a floating build, where otherwise air could grow it forever.
            if cache.len() >= 2048 && !cache.contains_key(&chunk) {
                cache.clear()
            }
            let light = cache
                .entry(chunk)
                .or_insert_with(|| self.skylight_chunk(chunk));
            light[((y & 15) * 256 + (z & 15) * 16 + (x & 15)) as usize]
        };
        (sky, self.block.get(&cell).copied().unwrap_or(0))
    }

    // Skylight travels straight down exposed columns at 15. From there, vanilla's
    // flood fill loses one level per step in the six cardinal directions. A halo
    // of 15 cells is sufficient to resolve every indirect ray in the inner chunk.
    fn skylight_chunk(&self, chunk: Cell) -> Box<[u8; 4096]> {
        const SIDE: usize = 48;
        const LAYER: usize = SIDE * SIDE;
        const BLOCKED: u8 = 255;
        let mut field = vec![BLOCKED; SIDE * LAYER];
        let [ox, oy, oz] = chunk.map(|c| c * 16 - 16);
        let mut shadow = Vec::new();
        for z in 1..SIDE - 1 {
            for x in 1..SIDE - 1 {
                let wx = ox + x as i32;
                let wz = oz + z as i32;
                let top = self.top.get(&[wx, wz]).copied().unwrap_or(i32::MIN);
                for y in 1..SIDE - 1 {
                    let i = y * LAYER + z * SIDE + x;
                    let wy = oy + y as i32;
                    if wy > top {
                        field[i] = 15
                    } else if !self.opaque.contains(&[wx, wy, wz]) {
                        field[i] = 0;
                        shadow.push(i);
                    }
                }
            }
        }
        let neighbors = |i: usize| [i + 1, i - 1, i + SIDE, i - SIDE, i + LAYER, i - LAYER];
        let mut queue = VecDeque::new();
        for i in shadow {
            if neighbors(i).iter().any(|&j| field[j] == 15) {
                field[i] = 14;
                queue.push_back(i);
            }
        }
        while let Some(i) = queue.pop_front() {
            let next = field[i] - 1;
            if next == 0 {
                continue;
            }
            for j in neighbors(i) {
                if field[j] < next {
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
