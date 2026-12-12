//! Compact 16×16×16 paletted voxel grid shared by Litematica loading, meshing, and collision.

use std::collections::HashMap;

pub(crate) type Cell = [i32; 3];

#[inline]
pub(crate) fn chunk_coord(pos: Cell) -> Cell {
    [
        pos[0].div_euclid(16),
        pos[1].div_euclid(16),
        pos[2].div_euclid(16),
    ]
}

#[inline]
pub(crate) fn local_index(lx: usize, ly: usize, lz: usize) -> usize {
    (ly << 8) | (lz << 4) | lx
}

#[inline]
pub(crate) fn cell_local_index(pos: Cell) -> usize {
    local_index(
        pos[0].rem_euclid(16) as usize,
        pos[1].rem_euclid(16) as usize,
        pos[2].rem_euclid(16) as usize,
    )
}

#[inline]
pub(crate) fn index_to_local(idx: usize) -> [usize; 3] {
    [idx & 15, idx >> 8, (idx >> 4) & 15]
}

/// One 16×16×16 chunk of raw block IDs (`0` = empty/air, `id >= 1` = palette index `id - 1`).
#[derive(Clone, Debug)]
pub(crate) enum BlockChunk {
    Uniform(u32),
    Bits1 {
        palette: [u32; 2],
        data: Box<[u64; 64]>,
    },
    Bits2 {
        palette: [u32; 4],
        data: Box<[u64; 128]>,
    },
    Bits4 {
        palette: Box<[u32]>,
        data: Box<[u64; 256]>,
    },
    Bits8 {
        palette: Box<[u32]>,
        data: Box<[u8; 4096]>,
    },
    Direct(Box<[u32; 4096]>),
}

impl BlockChunk {
    /// Compress a 4096-entry raw buffer (`0` = air). Returns `None` if every cell is air,
    /// along with the exact count of non-air cells.
    pub fn pack(cells: &[u32; 4096]) -> (Option<Self>, usize) {
        let first = cells[0];
        let Some(&second) = cells.iter().find(|&&v| v != first) else {
            return if first == 0 {
                (None, 0)
            } else {
                (Some(Self::Uniform(first)), 4096)
            };
        };

        // Wide regions can flush each chunk once per Y row. Pack common
        // two-state slabs directly, without building 4096 palette indices.
        if cells.iter().all(|&v| v == first || v == second) {
            let mut data = Box::new([0u64; 64]);
            for (word, row) in data.iter_mut().zip(cells.as_chunks::<64>().0) {
                if row.iter().all(|&v| v == row[0]) {
                    *word = if row[0] == first { 0 } else { u64::MAX };
                } else {
                    for (i, &v) in row.iter().enumerate() {
                        *word |= u64::from(v == second) << i;
                    }
                }
            }
            let chunk = Self::Bits1 {
                palette: [first, second],
                data,
            };
            let count = chunk.non_air_count();
            return (Some(chunk), count);
        }
        let non_air = cells.iter().filter(|&&v| v != 0).count();

        // Collect unique raw IDs in first-seen order. Use a tiny linear scan up to 16 entries,
        // and switch to a HashMap only for dense multi-material chunks.
        let mut palette: Vec<u32> = Vec::with_capacity(16);
        let mut lookup: Option<HashMap<u32, u8>> = None;
        let mut indices = [0u8; 4096];
        let mut overflow = false;

        for (i, &v) in cells.iter().enumerate() {
            let slot = if let Some(map) = lookup.as_mut() {
                if let Some(&s) = map.get(&v) {
                    s
                } else if palette.len() < 256 {
                    let s = palette.len() as u8;
                    palette.push(v);
                    map.insert(v, s);
                    s
                } else {
                    overflow = true;
                    break;
                }
            } else if let Some(pos) = palette.iter().position(|&p| p == v) {
                pos as u8
            } else if palette.len() < 16 {
                let s = palette.len() as u8;
                palette.push(v);
                s
            } else {
                let mut map = HashMap::with_capacity(64);
                for (k, &p) in palette.iter().enumerate() {
                    map.insert(p, k as u8);
                }
                let s = palette.len() as u8;
                palette.push(v);
                map.insert(v, s);
                lookup = Some(map);
                s
            };
            indices[i] = slot;
        }

        if overflow {
            return (Some(Self::Direct(Box::new(*cells))), non_air);
        }

        let chunk = match palette.len() {
            0..=4 => {
                let mut data = Box::new([0u64; 128]);
                for (i, &s) in indices.iter().enumerate() {
                    data[i >> 5] |= u64::from(s) << ((i & 31) * 2);
                }
                let mut pal = [0u32; 4];
                pal[..palette.len()].copy_from_slice(&palette);
                Self::Bits2 { palette: pal, data }
            }
            5..=16 => {
                let mut data = Box::new([0u64; 256]);
                for (i, &s) in indices.iter().enumerate() {
                    data[i >> 4] |= u64::from(s) << ((i & 15) * 4);
                }
                Self::Bits4 {
                    palette: palette.into_boxed_slice(),
                    data,
                }
            }
            _ => Self::Bits8 {
                palette: palette.into_boxed_slice(),
                data: Box::new(indices),
            },
        };
        (Some(chunk), non_air)
    }

    pub fn unpack(&self, out: &mut [u32; 4096]) {
        match self {
            Self::Uniform(v) => out.fill(*v),
            Self::Bits1 { palette, data } => {
                for (dst, &word) in out.as_chunks_mut::<64>().0.iter_mut().zip(data.iter()) {
                    if word == 0 || word == u64::MAX {
                        dst.fill(palette[(word & 1) as usize]);
                    } else {
                        for (bit, v) in dst.iter_mut().enumerate() {
                            *v = palette[((word >> bit) & 1) as usize];
                        }
                    }
                }
            }
            Self::Bits2 { palette, data } => {
                for (w_idx, &word) in data.iter().enumerate() {
                    let base = w_idx << 5;
                    for slot in 0..32 {
                        out[base + slot] = palette[((word >> (slot * 2)) & 3) as usize];
                    }
                }
            }
            Self::Bits4 { palette, data } => {
                for (w_idx, &word) in data.iter().enumerate() {
                    let base = w_idx << 4;
                    for slot in 0..16 {
                        out[base + slot] = palette[((word >> (slot * 4)) & 15) as usize];
                    }
                }
            }
            Self::Bits8 { palette, data } => {
                for (dst, &idx) in out.iter_mut().zip(data.iter()) {
                    *dst = palette[idx as usize];
                }
            }
            Self::Direct(raw) => *out = **raw,
        }
    }

    #[inline]
    pub fn get_raw(&self, idx: usize) -> u32 {
        match self {
            Self::Uniform(v) => *v,
            Self::Bits1 { palette, data } => palette[((data[idx >> 6] >> (idx & 63)) & 1) as usize],
            Self::Bits2 { palette, data } => {
                palette[((data[idx >> 5] >> ((idx & 31) * 2)) & 3) as usize]
            }
            Self::Bits4 { palette, data } => {
                palette[((data[idx >> 4] >> ((idx & 15) * 4)) & 15) as usize]
            }
            Self::Bits8 { palette, data } => palette[data[idx] as usize],
            Self::Direct(raw) => raw[idx],
        }
    }

    #[inline]
    pub fn uniform_raw(&self) -> Option<u32> {
        match self {
            Self::Uniform(v) => Some(*v),
            _ => None,
        }
    }

    /// Count non-air entries in this chunk.
    pub fn non_air_count(&self) -> usize {
        match self {
            Self::Uniform(v) => {
                if *v != 0 {
                    4096
                } else {
                    0
                }
            }
            Self::Bits1 { palette, data } => {
                let ones: usize = data.iter().map(|w| w.count_ones() as usize).sum();
                let zeros = 4096 - ones;
                (if palette[0] != 0 { zeros } else { 0 }) + (if palette[1] != 0 { ones } else { 0 })
            }
            Self::Bits2 { palette, data } => {
                let mut count = 0;
                for &word in data.iter() {
                    for slot in 0..32 {
                        if palette[((word >> (slot * 2)) & 3) as usize] != 0 {
                            count += 1;
                        }
                    }
                }
                count
            }
            Self::Bits4 { palette, data } => {
                let mut count = 0;
                for &word in data.iter() {
                    for slot in 0..16 {
                        if palette[((word >> (slot * 4)) & 15) as usize] != 0 {
                            count += 1;
                        }
                    }
                }
                count
            }
            Self::Bits8 { palette, data } => data
                .iter()
                .filter(|&&idx| palette[idx as usize] != 0)
                .count(),
            Self::Direct(raw) => raw.iter().filter(|&&v| v != 0).count(),
        }
    }

    /// Remap non-zero raw IDs in-place (preserving air as `0`). Returns `false` if every cell
    /// became air after remapping.
    pub fn remap_raw(&mut self, mut map: impl FnMut(u32) -> u32) -> bool {
        let mut any = false;
        match self {
            Self::Uniform(v) => {
                if *v != 0 {
                    *v = map(*v);
                    any = *v != 0;
                }
            }
            Self::Bits1 { palette, .. } => {
                for v in palette.iter_mut() {
                    if *v != 0 {
                        *v = map(*v);
                        any |= *v != 0;
                    }
                }
            }
            Self::Bits2 { palette, .. } => {
                for v in palette.iter_mut() {
                    if *v != 0 {
                        *v = map(*v);
                        any |= *v != 0;
                    }
                }
            }
            Self::Bits4 { palette, .. } => {
                for v in palette.iter_mut() {
                    if *v != 0 {
                        *v = map(*v);
                        any |= *v != 0;
                    }
                }
            }
            Self::Bits8 { palette, .. } => {
                for v in palette.iter_mut() {
                    if *v != 0 {
                        *v = map(*v);
                        any |= *v != 0;
                    }
                }
            }
            Self::Direct(raw) => {
                for v in raw.iter_mut() {
                    if *v != 0 {
                        *v = map(*v);
                        any |= *v != 0;
                    }
                }
            }
        }
        any
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct BlockGrid {
    chunks: HashMap<Cell, BlockChunk>,
    count: usize,
}

impl BlockGrid {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_map(cells: HashMap<Cell, usize>) -> Self {
        let mut by_chunk: HashMap<Cell, Box<[u32; 4096]>> = HashMap::new();
        for (pos, id) in cells {
            let chunk = by_chunk
                .entry(chunk_coord(pos))
                .or_insert_with(|| Box::new([0; 4096]));
            chunk[cell_local_index(pos)] = id as u32 + 1;
        }
        let mut grid = Self::new();
        for (coord, raw) in by_chunk {
            let (packed, n) = BlockChunk::pack(&raw);
            if let Some(chunk) = packed {
                grid.chunks.insert(coord, chunk);
                grid.count += n;
            }
        }
        grid
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.count
    }

    #[inline]
    pub fn get_raw(&self, pos: Cell) -> u32 {
        self.chunks
            .get(&chunk_coord(pos))
            .map_or(0, |c| c.get_raw(cell_local_index(pos)))
    }

    #[inline]
    pub fn get(&self, pos: Cell) -> Option<usize> {
        let raw = self.get_raw(pos);
        (raw != 0).then(|| (raw - 1) as usize)
    }

    #[inline]
    pub fn chunk(&self, coord: Cell) -> Option<&BlockChunk> {
        self.chunks.get(&coord)
    }

    pub fn chunks(&self) -> impl Iterator<Item = (Cell, &BlockChunk)> {
        self.chunks.iter().map(|(&c, chunk)| (c, chunk))
    }

    pub fn sorted_chunk_coords(&self) -> Vec<Cell> {
        let mut coords: Vec<Cell> = self.chunks.keys().copied().collect();
        coords.sort_unstable();
        coords
    }

    /// Replace or insert a single compacted chunk, updating the exact non-air count.
    pub fn put_chunk(&mut self, coord: Cell, raw: &[u32; 4096]) {
        if let Some(old) = self.chunks.remove(&coord) {
            self.count -= old.non_air_count();
        }
        let (packed, n) = BlockChunk::pack(raw);
        if let Some(chunk) = packed {
            self.chunks.insert(coord, chunk);
            self.count += n;
        }
    }

    /// Set a single cell's 0-based ID (convenience for rare per-cell overrides like decorated pots).
    pub fn set(&mut self, pos: Cell, id: usize) {
        let coord = chunk_coord(pos);
        let mut buf = [0u32; 4096];
        if let Some(chunk) = self.chunks.get(&coord) {
            chunk.unpack(&mut buf);
        }
        buf[cell_local_index(pos)] = id as u32 + 1;
        self.put_chunk(coord, &buf);
    }

    /// Retain only chunks that have at least one non-air block satisfying `keep_id(0_based_id)`,
    /// zeroing out excluded IDs in their palettes.
    pub fn retain_ids(&mut self, mut keep_id: impl FnMut(usize) -> bool) {
        let mut total = 0;
        self.chunks.retain(|_, chunk| {
            let any = chunk.remap_raw(|raw| {
                if keep_id((raw - 1) as usize) {
                    raw
                } else {
                    0
                }
            });
            if any {
                total += chunk.non_air_count();
            }
            any
        });
        self.count = total;
    }

    pub fn iter(&self) -> BlockGridIter<'_> {
        let mut chunks = self.chunks.iter();
        let current = chunks.next().map(|(&coord, chunk)| (coord, chunk, 0usize));
        BlockGridIter {
            chunks,
            current,
            remaining: self.count,
        }
    }
}

pub(crate) struct BlockGridIter<'a> {
    chunks: std::collections::hash_map::Iter<'a, Cell, BlockChunk>,
    current: Option<(Cell, &'a BlockChunk, usize)>,
    remaining: usize,
}

impl Iterator for BlockGridIter<'_> {
    type Item = (Cell, usize);

    fn next(&mut self) -> Option<Self::Item> {
        while let Some((coord, chunk, idx)) = &mut self.current {
            while *idx < 4096 {
                let i = *idx;
                *idx += 1;
                let raw = chunk.get_raw(i);
                if raw != 0 {
                    self.remaining -= 1;
                    let [lx, ly, lz] = index_to_local(i);
                    return Some((
                        [
                            coord[0] * 16 + lx as i32,
                            coord[1] * 16 + ly as i32,
                            coord[2] * 16 + lz as i32,
                        ],
                        (raw - 1) as usize,
                    ));
                }
            }
            self.current = self
                .chunks
                .next()
                .map(|(&coord, chunk)| (coord, chunk, 0usize));
        }
        None
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl ExactSizeIterator for BlockGridIter<'_> {
    fn len(&self) -> usize {
        self.remaining
    }
}

/// Streaming single-Y-layer chunk staging buffer used while unpacking Litematica regions.
/// Caps active 16 KB slabs so wide sparse regions stay within ~16 MiB of scratch memory.
pub(crate) struct LayerWriter {
    cy: Option<i32>,
    active: HashMap<[i32; 2], Box<[u32; 4096]>>,
    pool: Vec<Box<[u32; 4096]>>,
    pending_delta: usize,
}

impl LayerWriter {
    const MAX_ACTIVE_SLABS: usize = 1024;

    pub fn new() -> Self {
        Self {
            cy: None,
            active: HashMap::new(),
            pool: Vec::new(),
            pending_delta: 0,
        }
    }

    pub fn set_layer(
        &mut self,
        cy: i32,
        grid: &mut BlockGrid,
        max_blocks: usize,
    ) -> anyhow::Result<()> {
        if self.cy == Some(cy) {
            return Ok(());
        }
        self.flush(grid, max_blocks)?;
        self.cy = Some(cy);
        Ok(())
    }

    /// Overlay one run within a chunk row. Air leaves earlier regions intact.
    /// The returned bitset marks replaced cells whose old block entity must go.
    pub fn write_row(
        &mut self,
        grid: &mut BlockGrid,
        [cx, cz]: [i32; 2],
        local: usize,
        row: &[u32],
        max_blocks: usize,
    ) -> anyhow::Result<u16> {
        debug_assert!((local & 15) + row.len() <= 16);
        let cy = self.cy.expect("layer selected before writing");
        if self.active.len() >= Self::MAX_ACTIVE_SLABS && !self.active.contains_key(&[cx, cz]) {
            self.flush_active(grid, max_blocks)?;
        }
        let buf = self.active.entry([cx, cz]).or_insert_with(|| {
            let mut slab = self.pool.pop().unwrap_or_else(|| Box::new([0u32; 4096]));
            if let Some(existing) = grid.chunk([cx, cy, cz]) {
                existing.unpack(&mut slab);
            } else {
                slab.fill(0);
            }
            slab
        });
        let mut replaced = 0;
        for (i, (dst, &raw)) in buf[local..local + row.len()]
            .iter_mut()
            .zip(row)
            .enumerate()
        {
            if raw != 0 {
                if *dst == 0 {
                    self.pending_delta += 1;
                } else {
                    replaced |= 1 << i;
                }
                *dst = raw;
            }
        }
        anyhow::ensure!(
            grid.len() + self.pending_delta <= max_blocks,
            "Schematic exceeds the {} million solid-block limit",
            max_blocks / 1_000_000
        );
        Ok(replaced)
    }

    fn flush_active(&mut self, grid: &mut BlockGrid, max_blocks: usize) -> anyhow::Result<()> {
        let Some(cy) = self.cy else {
            return Ok(());
        };
        for ([cx, cz], slab) in self.active.drain() {
            grid.put_chunk([cx, cy, cz], &slab);
            if self.pool.len() < 64 {
                self.pool.push(slab);
            }
            anyhow::ensure!(
                grid.len() <= max_blocks,
                "Schematic exceeds the {} million solid-block limit",
                max_blocks / 1_000_000
            );
        }
        self.pending_delta = 0;
        Ok(())
    }

    pub fn flush(&mut self, grid: &mut BlockGrid, max_blocks: usize) -> anyhow::Result<()> {
        self.flush_active(grid, max_blocks)?;
        self.cy = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packing_and_reopening_slabs_preserves_ids_and_block_counts() {
        let check = |cells: [u32; 4096]| {
            let (chunk, count) = BlockChunk::pack(&cells);
            assert_eq!(count, cells.iter().filter(|&&id| id != 0).count());
            let Some(chunk) = chunk else {
                assert_eq!(count, 0);
                return;
            };
            assert_eq!(chunk.non_air_count(), count);
            let mut unpacked = [u32::MAX; 4096];
            chunk.unpack(&mut unpacked);
            assert_eq!(unpacked, cells);
            for (i, &id) in cells.iter().enumerate() {
                assert_eq!(chunk.get_raw(i), id);
            }
        };
        check([0; 4096]);
        check([123; 4096]);
        // A mix of all-zero, all-one and partial words, with air in either slot.
        for [a, b] in [[0, 27], [27, 0], [27, 35]] {
            check(std::array::from_fn(|i| if i % 193 < 95 { a } else { b }));
        }
        for states in [3, 4, 5, 16, 17, 256, 257] {
            check(std::array::from_fn(|i| (i % states) as u32));
        }
    }
}
