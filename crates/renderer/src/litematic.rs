//! Litematica stores each region in its own local palette and packed long array.
//!
//! Files are streamed directly out of gzip into a 16×16×16 paletted chunk grid
//! without buffering the uncompressed NBT in memory.

use std::collections::{BTreeMap, HashMap};
use std::io::{self, BufReader, Read};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use anyhow::{Context, Result, bail, ensure};
use flate2::read::GzDecoder;
use valence_nbt::{Compound, List, Value};

use crate::grid::{BlockGrid, LayerWriter, local_index};

// Streaming bounds guard against malformed or hostile inputs while allowing
// very large builds without buffering the full decompressed NBT.
const MAX_NBT_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_REGION_CELLS: usize = 512 * 1024 * 1024;
const MAX_SOLID_BLOCKS: usize = 64 * 1024 * 1024;
const MAX_INLINE_WORDS: usize = 4 * 1024 * 1024; // 32 MiB before deferring to pass 2
const MAX_NBT_DEPTH: usize = 512;

/// Shared by the decoder and mesh builder for a single background load.
/// Cancelling one clone stops every phase, including a deferred second pass.
#[derive(Clone, Default)]
pub struct LoadCancellation(Arc<AtomicBool>);

impl LoadCancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    pub(crate) fn check(&self) -> Result<()> {
        ensure!(!self.is_cancelled(), "Scene load cancelled");
        Ok(())
    }
}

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

// Keep each tile's palette index when resolving its position. The owned
// mesher moves the grid into collision storage before drawing tile details.
type BlockEntities = HashMap<[i32; 3], (usize, Compound)>;

#[derive(Debug)]
pub struct Litematic {
    /// Inclusive block coordinates, relative to the schematic origin.
    pub min: [i32; 3],
    pub max: [i32; 3],
    states: Vec<BlockState>,
    grid: BlockGrid,
    block_entities: BlockEntities,
    entities: Vec<SchematicEntity>,
}

impl Litematic {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        Self::from_reader(bytes)
    }

    pub fn from_reader(reader: impl Read) -> Result<Self, String> {
        let mut reader = Some(reader);
        Self::decode_passes(
            &mut || Ok(reader.take().expect("single pass")),
            false,
            &LoadCancellation::default(),
        )
        .map_err(|error| format!("{error:#}"))
    }

    /// Decode a `.litematic` from a reopenable source (such as a file on disk).
    /// When a large region places `BlockStates` ahead of `Position`/`Size`/`BlockStatePalette`,
    /// the second pass streams those packed words directly without buffering them in RAM.
    pub fn from_reopenable<R: Read>(open: impl FnMut() -> io::Result<R>) -> Result<Self, String> {
        Self::from_reopenable_with_cancel(open, &LoadCancellation::default())
    }

    /// Decode a reopenable source, stopping when the caller cancels the load.
    /// Share the same token with the mesh builder to cancel both stages.
    pub fn from_reopenable_with_cancel<R: Read>(
        mut open: impl FnMut() -> io::Result<R>,
        cancel: &LoadCancellation,
    ) -> Result<Self, String> {
        Self::decode_passes(&mut open, true, cancel).map_err(|error| format!("{error:#}"))
    }

    pub fn blocks(&self) -> impl ExactSizeIterator<Item = ([i32; 3], &BlockState)> {
        self.grid
            .iter()
            .map(|(pos, id)| (pos, &self.states[id]))
    }

    pub fn block(&self, pos: [i32; 3]) -> Option<&BlockState> {
        self.grid.get(pos).map(|id| &self.states[id])
    }

    pub(crate) fn grid(&self) -> &BlockGrid {
        &self.grid
    }

    pub(crate) fn take_grid(&mut self) -> BlockGrid {
        std::mem::replace(&mut self.grid, BlockGrid::new())
    }

    pub(crate) fn states(&self) -> &[BlockState] {
        &self.states
    }

    pub fn block_entities(&self) -> impl Iterator<Item = ([i32; 3], &Compound)> {
        self.block_entities_with_ids()
            .map(|(pos, _, data)| (pos, data))
    }

    pub(crate) fn block_entities_with_ids(
        &self,
    ) -> impl Iterator<Item = ([i32; 3], usize, &Compound)> {
        self.block_entities
            .iter()
            .map(|(&pos, (id, data))| (pos, *id, data))
    }

    fn insert_block_entity(&mut self, position: [i32; 3], data: Compound) {
        if let Some(id) = self.grid.get(position) {
            self.block_entities.insert(position, (id, data));
        }
    }

    pub fn entities(&self) -> &[SchematicEntity] {
        &self.entities
    }

    fn decode_passes<R: Read>(
        open: &mut impl FnMut() -> io::Result<R>,
        can_reopen: bool,
        cancel: &LoadCancellation,
    ) -> Result<Self> {
        cancel.check()?;
        let mut scene = Self {
            min: [i32::MAX; 3],
            max: [i32::MIN; 3],
            states: Vec::new(),
            grid: BlockGrid::new(),
            block_entities: HashMap::new(),
            entities: Vec::new(),
        };
        let mut state_ids: HashMap<BlockState, u32> = HashMap::new();
        let mut remaining_cells = MAX_REGION_CELLS;
        let mut deferred: Vec<DeferredRegion> = Vec::new();
        let mut writer = LayerWriter::new();

        {
            let source = open().context("Could not open the .litematic file")?;
            let mut nbt = NbtStream::new(source, cancel);
            let root_tag = nbt
                .read_u8()
                .context("Could not decompress the .litematic file")?;
            ensure!(root_tag == TAG_COMPOUND, "Invalid schematic NBT");
            let _root_name = nbt.read_string().context("Invalid schematic NBT")?;

            let mut valid_version = false;
            let mut region_count = 0usize;

            loop {
                let tag = nbt.read_u8().context("Invalid schematic NBT")?;
                if tag == TAG_END {
                    break;
                }
                let name = nbt.read_string().context("Invalid schematic NBT")?;
                match name.as_str() {
                    "Version" => {
                        if tag == TAG_INT {
                            valid_version = nbt.read_i32()? > 0;
                        } else {
                            nbt.skip_payload(tag, 0)?;
                        }
                    }
                    "Regions" => {
                        ensure!(tag == TAG_COMPOUND, "Missing Litematica regions");
                        loop {
                            let rtag = nbt.read_u8()?;
                            if rtag == TAG_END {
                                break;
                            }
                            let rname = nbt.read_string()?;
                            ensure!(rtag == TAG_COMPOUND, "Invalid schematic region {rname:?}");
                            let region_index = region_count;
                            region_count += 1;
                            scene
                                .read_region_pass1(
                                    &mut nbt,
                                    region_index,
                                    can_reopen,
                                    &mut state_ids,
                                    &mut remaining_cells,
                                    &mut writer,
                                    &mut deferred,
                                )
                                .with_context(|| format!("Region {rname:?}"))?;
                        }
                    }
                    _ => nbt.skip_payload(tag, 0)?,
                }
            }
            nbt.finish_gzip()?;
            ensure!(valid_version, "Missing or invalid Litematica version");
            ensure!(region_count > 0, "Schematic contains no regions");
        }

        if !deferred.is_empty() {
            let mut by_index: HashMap<usize, DeferredRegion> = deferred
                .into_iter()
                .map(|r| (r.index, r))
                .collect();
            cancel.check()?;
            let source = open().context("Could not reopen the .litematic file")?;
            let mut nbt = NbtStream::new(source, cancel);
            ensure!(nbt.read_u8()? == TAG_COMPOUND, "Invalid schematic NBT");
            let _ = nbt.read_string()?;
            let mut pass2_region_index = 0usize;
            loop {
                let tag = nbt.read_u8()?;
                if tag == TAG_END {
                    break;
                }
                let name = nbt.read_string()?;
                if name == "Regions" && tag == TAG_COMPOUND {
                    loop {
                        let rtag = nbt.read_u8()?;
                        if rtag == TAG_END {
                            break;
                        }
                        let rname = nbt.read_string()?;
                        let idx = pass2_region_index;
                        pass2_region_index += 1;
                        if let Some(meta) = by_index.remove(&idx) {
                            scene
                                .stream_deferred_region(&mut nbt, &meta, &mut writer)
                                .with_context(|| format!("Region {rname:?}"))?;
                            for (position, data) in meta.tiles {
                                cancel.check()?;
                                scene.insert_block_entity(position, data);
                            }
                        } else {
                            nbt.skip_payload(rtag, 0)?;
                        }
                    }
                } else {
                    nbt.skip_payload(tag, 0)?;
                }
            }
            nbt.finish_gzip()?;
            ensure!(
                by_index.is_empty(),
                "Schematic changed while reading deferred regions"
            );
        }

        Ok(scene)
    }

    #[allow(clippy::too_many_arguments)]
    fn read_region_pass1<R: Read>(
        &mut self,
        nbt: &mut NbtStream<R>,
        region_index: usize,
        can_reopen: bool,
        state_ids: &mut HashMap<BlockState, u32>,
        remaining_cells: &mut usize,
        writer: &mut LayerWriter,
        deferred: &mut Vec<DeferredRegion>,
    ) -> Result<()> {
        let mut pos: Option<[i32; 3]> = None;
        let mut size: Option<[i32; 3]> = None;
        let mut palette: Option<Vec<Option<u32>>> = None;
        let mut buffered_words: Option<Vec<u64>> = None;
        let mut streamed_blocks = false;
        let mut deferred_word_count: Option<usize> = None;
        let mut tile_entries: Vec<Compound> = Vec::new();
        let mut entity_entries: Vec<Compound> = Vec::new();

        loop {
            let tag = nbt.read_u8()?;
            if tag == TAG_END {
                break;
            }
            let field = nbt.read_string()?;
            match field.as_str() {
                "Position" => {
                    ensure!(tag == TAG_COMPOUND, "Missing Position");
                    pos = Some(nbt.read_vector("Position")?);
                }
                "Size" => {
                    ensure!(tag == TAG_COMPOUND, "Missing Size");
                    size = Some(nbt.read_vector("Size")?);
                }
                "BlockStatePalette" => {
                    ensure!(tag == TAG_LIST, "Missing block state palette");
                    let elem = nbt.read_u8()?;
                    let len = nbt.read_i32()?;
                    ensure!(len > 0 && elem == TAG_COMPOUND, "Empty block state palette");
                    let cap = nbt.capped_capacity(len as usize, 1)?;
                    let mut pal = Vec::with_capacity(cap);
                    for _ in 0..len {
                        let entry = nbt.read_compound(0, false)?;
                        let state = read_state(entry)?;
                        let air = matches!(
                            state.name.as_str(),
                            "minecraft:air"
                                | "minecraft:cave_air"
                                | "minecraft:void_air"
                                | "minecraft:structure_void"
                        );
                        pal.push((!air).then(|| {
                            *state_ids.entry(state).or_insert_with_key(|s| {
                                self.states.push(s.clone());
                                self.states.len() as u32
                            })
                        }));
                    }
                    palette = Some(pal);
                }
                "BlockStates" => {
                    ensure!(tag == TAG_LONG_ARRAY, "Missing packed block states");
                    let len = nbt.read_i32()?;
                    ensure!(len >= 0, "Wrong packed block state array length");
                    let word_count = len as usize;
                    if let (Some(p), Some(s), Some(pal)) = (pos, size, palette.as_ref())
                        && deferred.is_empty()
                    {
                        let geom = RegionGeometry::new(p, s, pal.len(), remaining_cells)?;
                        ensure!(
                            word_count == geom.expected_words,
                            "Wrong packed block state array length"
                        );
                        self.update_bounds(geom.min, geom.max);
                        let mut stream_words = StreamWordReader::new(nbt, word_count);
                        unpack_region_words(
                            &mut stream_words,
                            &geom,
                            pal,
                            &mut self.grid,
                            &mut self.block_entities,
                            writer,
                        )?;
                        streamed_blocks = true;
                    } else if can_reopen && (!deferred.is_empty() || word_count > MAX_INLINE_WORDS)
                    {
                        nbt.skip_bytes(word_count as u64 * 8)?;
                        deferred_word_count = Some(word_count);
                    } else {
                        buffered_words = Some(nbt.read_u64_be_vec(word_count)?);
                    }
                }
                "TileEntities" => {
                    if tag == TAG_LIST {
                        let elem = nbt.read_u8()?;
                        let len = nbt.read_i32()?;
                        if len > 0 && elem == TAG_COMPOUND {
                            let cap = nbt.capped_capacity(len as usize, 1)?;
                            tile_entries.reserve(cap);
                            for _ in 0..len {
                                tile_entries.push(nbt.read_compound(0, true)?);
                            }
                        } else if len > 0 {
                            for _ in 0..len {
                                nbt.skip_payload(elem, 1)?;
                            }
                        }
                    } else {
                        nbt.skip_payload(tag, 0)?;
                    }
                }
                "Entities" => {
                    if tag == TAG_LIST {
                        let elem = nbt.read_u8()?;
                        let len = nbt.read_i32()?;
                        if len > 0 && elem == TAG_COMPOUND {
                            let cap = nbt.capped_capacity(len as usize, 1)?;
                            entity_entries.reserve(cap);
                            for _ in 0..len {
                                entity_entries.push(nbt.read_compound(0, false)?);
                            }
                        } else if len > 0 {
                            for _ in 0..len {
                                nbt.skip_payload(elem, 1)?;
                            }
                        }
                    } else {
                        nbt.skip_payload(tag, 0)?;
                    }
                }
                // Skip PendingBlockTicks, PendingFluidTicks, and any other unused fields.
                _ => nbt.skip_payload(tag, 0)?,
            }
        }

        let pos = pos.context("Missing Position")?;
        let size = size.context("Missing Size")?;
        let palette = palette.context("Missing block state palette")?;
        ensure!(!palette.is_empty(), "Empty block state palette");

        let mut region_deferred = false;
        let (min, dims) = if streamed_blocks {
            let (min, _, dims) = region_bounds(pos, size)?;
            (min, dims)
        } else if let Some(words) = buffered_words {
            let geom = RegionGeometry::new(pos, size, palette.len(), remaining_cells)?;
            ensure!(
                words.len() == geom.expected_words,
                "Wrong packed block state array length"
            );
            self.update_bounds(geom.min, geom.max);
            let mut slice_words = SliceWordReader {
                words: &words,
                pos: 0,
                cancel: &nbt.cancel,
            };
            unpack_region_words(
                &mut slice_words,
                &geom,
                &palette,
                &mut self.grid,
                &mut self.block_entities,
                writer,
            )?;
            (geom.min, geom.dims)
        } else if let Some(word_count) = deferred_word_count {
            let geom = RegionGeometry::new(pos, size, palette.len(), remaining_cells)?;
            ensure!(
                word_count == geom.expected_words,
                "Wrong packed block state array length"
            );
            self.update_bounds(geom.min, geom.max);
            let min = geom.min;
            let dims = geom.dims;
            deferred.push(DeferredRegion {
                index: region_index,
                geom,
                palette,
                tiles: Vec::new(),
            });
            region_deferred = true;
            (min, dims)
        } else {
            bail!("Missing packed block states");
        };

        // Litematica saves block entities in block-array space (minimum corner),
        // but entities relative to Position (the originally selected corner).
        for mut data in tile_entries {
            nbt.cancel.check()?;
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
            if region_deferred {
                deferred.last_mut().unwrap().tiles.push((position, data));
            } else {
                self.insert_block_entity(position, data);
            }
        }

        for mut data in entity_entries {
            nbt.cancel.check()?;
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
                    Some(Value::List(List::Double(coords))) => coords.as_slice().try_into().ok(),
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

        Ok(())
    }

    fn stream_deferred_region<R: Read>(
        &mut self,
        nbt: &mut NbtStream<R>,
        meta: &DeferredRegion,
        writer: &mut LayerWriter,
    ) -> Result<()> {
        loop {
            let tag = nbt.read_u8()?;
            if tag == TAG_END {
                break;
            }
            let field = nbt.read_string()?;
            if field == "BlockStates" {
                ensure!(tag == TAG_LONG_ARRAY, "Missing packed block states");
                let len = nbt.read_i32()?;
                ensure!(
                    len >= 0 && len as usize == meta.geom.expected_words,
                    "Wrong packed block state array length"
                );
                let mut stream_words = StreamWordReader::new(nbt, meta.geom.expected_words);
                unpack_region_words(
                    &mut stream_words,
                    &meta.geom,
                    &meta.palette,
                    &mut self.grid,
                    &mut self.block_entities,
                    writer,
                )?;
            } else {
                nbt.skip_payload(tag, 0)?;
            }
        }
        Ok(())
    }

    fn update_bounds(&mut self, min: [i32; 3], max: [i32; 3]) {
        for axis in 0..3 {
            self.min[axis] = self.min[axis].min(min[axis]);
            self.max[axis] = self.max[axis].max(max[axis]);
        }
    }
}

struct RegionGeometry {
    min: [i32; 3],
    max: [i32; 3],
    dims: [usize; 3],
    bits: usize,
    expected_words: usize,
}

impl RegionGeometry {
    fn new(
        pos: [i32; 3],
        size: [i32; 3],
        palette_len: usize,
        remaining_cells: &mut usize,
    ) -> Result<Self> {
        let (min, max, dims) = region_bounds(pos, size)?;
        let cells = dims
            .into_iter()
            .try_fold(1usize, usize::checked_mul)
            .context("Region dimensions overflow")?;
        ensure!(cells > 0, "Empty region dimensions");
        *remaining_cells = remaining_cells
            .checked_sub(cells)
            .context("Schematic exceeds the 512 million region-cell limit")?;
        // Litematica has a two-bit minimum and packs across 64-bit boundaries.
        let bits = ((usize::BITS - (palette_len - 1).leading_zeros()) as usize).max(2);
        let total_bits = cells
            .checked_mul(bits)
            .context("Block state count overflow")?;
        Ok(Self {
            min,
            max,
            dims,
            bits,
            expected_words: total_bits.div_ceil(64),
        })
    }
}

struct DeferredRegion {
    index: usize,
    geom: RegionGeometry,
    palette: Vec<Option<u32>>,
    tiles: Vec<([i32; 3], Compound)>,
}

fn region_bounds(pos: [i32; 3], size: [i32; 3]) -> Result<([i32; 3], [i32; 3], [usize; 3])> {
    let dims = size.map(|n| n.unsigned_abs() as usize);
    ensure!(dims.iter().all(|&d| d > 0), "Empty region dimensions");
    let mut min = pos;
    let mut max = pos;
    for axis in 0..3 {
        // Size includes its starting block even on a reversed axis. The
        // packed array still starts at the minimum corner on every axis.
        let end = pos[axis]
            .checked_add(size[axis] - size[axis].signum())
            .context("Region coordinate overflow")?;
        min[axis] = pos[axis].min(end);
        max[axis] = pos[axis].max(end);
        ensure!(
            min[axis] >= -30_000_000 && max[axis] <= 30_000_000,
            "Region extends beyond Minecraft world coordinates"
        );
    }
    Ok((min, max, dims))
}

trait WordSource {
    fn next_word(&mut self) -> Result<u64>;
}

struct SliceWordReader<'a> {
    words: &'a [u64],
    pos: usize,
    cancel: &'a LoadCancellation,
}

impl WordSource for SliceWordReader<'_> {
    #[inline]
    fn next_word(&mut self) -> Result<u64> {
        if self.pos.is_multiple_of(1024) {
            self.cancel.check()?;
        }
        let w = *self
            .words
            .get(self.pos)
            .context("Wrong packed block state array length")?;
        self.pos += 1;
        Ok(w)
    }
}

struct StreamWordReader<'a, R: Read> {
    nbt: &'a mut NbtStream<R>,
    remaining: usize,
    buf: [u64; 1024],
    pos: usize,
    len: usize,
}

impl<'a, R: Read> StreamWordReader<'a, R> {
    fn new(nbt: &'a mut NbtStream<R>, total: usize) -> Self {
        Self {
            nbt,
            remaining: total,
            buf: [0; 1024],
            pos: 0,
            len: 0,
        }
    }
}

impl<R: Read> WordSource for StreamWordReader<'_, R> {
    #[inline]
    fn next_word(&mut self) -> Result<u64> {
        if self.pos == self.len {
            let take = self.remaining.min(self.buf.len());
            ensure!(take > 0, "Wrong packed block state array length");
            self.nbt.read_u64_be_slice(&mut self.buf[..take])?;
            self.remaining -= take;
            self.pos = 0;
            self.len = take;
        }
        let w = self.buf[self.pos];
        self.pos += 1;
        Ok(w)
    }
}

fn unpack_region_words(
    words: &mut impl WordSource,
    geom: &RegionGeometry,
    palette: &[Option<u32>],
    grid: &mut BlockGrid,
    block_entities: &mut BlockEntities,
    writer: &mut LayerWriter,
) -> Result<()> {
    let bits = geom.bits;
    // Region palettes have a positive i32 length. Decode up to a chunk row
    // at once, keeping any bits left over for the next row or layer.
    let mask = (1u64 << bits) - 1;
    let per_word = 64 / bits;
    let mut pending = 0u128;
    let mut avail = 0usize;
    let [dx, dy, dz] = geom.dims;
    let [min_x, min_y, min_z] = geom.min;
    let has_tiles = !block_entities.is_empty();

    for y in 0..dy {
        let wy = min_y + y as i32;
        let cy = wy.div_euclid(16);
        let ly = wy.rem_euclid(16) as usize;
        writer.set_layer(cy, grid, MAX_SOLID_BLOCKS)?;
        for z in 0..dz {
            let wz = min_z + z as i32;
            let cz = wz.div_euclid(16);
            let lz = wz.rem_euclid(16) as usize;
            let yz_local = local_index(0, ly, lz);
            let mut x = 0;
            while x < dx {
                let wx = min_x + x as i32;
                let lx = wx.rem_euclid(16) as usize;
                let len = (dx - x).min(16 - lx).min(per_word);
                let take = len * bits;
                if avail < take {
                    pending |= u128::from(words.next_word()?) << avail;
                    avail += 64;
                }
                let mut packed = pending as u64 & (u64::MAX >> (64 - take));
                pending >>= take;
                avail -= take;
                x += len;
                if packed == 0 && palette[0].is_none() {
                    continue;
                }
                let mut row = [0; 16];
                let row = &mut row[..len];
                for raw in row.iter_mut() {
                    *raw = palette
                        .get((packed & mask) as usize)
                        .context("Block uses a missing palette entry")?
                        .unwrap_or(0);
                    packed >>= bits;
                }
                if row.iter().all(|&v| v == 0) {
                    continue;
                }
                let mut replaced = writer.write_row(
                    grid,
                    [wx.div_euclid(16), cz],
                    yz_local | lx,
                    row,
                    MAX_SOLID_BLOCKS,
                )?;
                if has_tiles {
                    while replaced != 0 {
                        block_entities.remove(&[wx + replaced.trailing_zeros() as i32, wy, wz]);
                        replaced &= replaced - 1;
                    }
                }
            }
        }
    }
    writer.flush(grid, MAX_SOLID_BLOCKS)?;
    Ok(())
}

// --- Streaming Java NBT reader ---

const TAG_END: u8 = 0;
const TAG_BYTE: u8 = 1;
const TAG_SHORT: u8 = 2;
const TAG_INT: u8 = 3;
const TAG_LONG: u8 = 4;
const TAG_FLOAT: u8 = 5;
const TAG_DOUBLE: u8 = 6;
const TAG_BYTE_ARRAY: u8 = 7;
const TAG_STRING: u8 = 8;
const TAG_LIST: u8 = 9;
const TAG_COMPOUND: u8 = 10;
const TAG_INT_ARRAY: u8 = 11;
const TAG_LONG_ARRAY: u8 = 12;

struct NbtStream<R: Read> {
    reader: BufReader<GzDecoder<R>>,
    bytes_read: u64,
    cancel: LoadCancellation,
}

impl<R: Read> NbtStream<R> {
    fn new(reader: R, cancel: &LoadCancellation) -> Self {
        Self {
            reader: BufReader::with_capacity(64 * 1024, GzDecoder::new(reader)),
            bytes_read: 0,
            cancel: cancel.clone(),
        }
    }

    fn remaining_bytes(&self) -> u64 {
        MAX_NBT_BYTES.saturating_sub(self.bytes_read)
    }

    fn capped_capacity(&self, len: usize, min_elem_bytes: usize) -> Result<usize> {
        let needed = (len as u64).saturating_mul(min_elem_bytes as u64);
        ensure!(
            needed <= self.remaining_bytes(),
            "Schematic exceeds the uncompressed limit"
        );
        Ok(len.min(4096))
    }

    fn count(&mut self, n: u64) -> Result<()> {
        self.cancel.check()?;
        self.bytes_read = self.bytes_read.saturating_add(n);
        ensure!(
            self.bytes_read <= MAX_NBT_BYTES,
            "Schematic exceeds the uncompressed limit"
        );
        Ok(())
    }

    fn read_exact(&mut self, buf: &mut [u8]) -> Result<()> {
        self.count(buf.len() as u64)?;
        self.reader
            .read_exact(buf)
            .context("Could not decompress the .litematic file")
    }

    fn finish_gzip(&mut self) -> Result<()> {
        let mut drain = [0u8; 4096];
        loop {
            let n = self
                .reader
                .read(&mut drain)
                .context("Could not decompress the .litematic file")?;
            if n == 0 {
                return Ok(());
            }
            self.count(n as u64)?;
        }
    }

    fn skip_bytes(&mut self, mut remaining: u64) -> Result<()> {
        self.count(remaining)?;
        let mut sink = [0u8; 8192];
        while remaining > 0 {
            self.cancel.check()?;
            let chunk = (remaining as usize).min(sink.len());
            self.reader
                .read_exact(&mut sink[..chunk])
                .context("Could not decompress the .litematic file")?;
            remaining -= chunk as u64;
        }
        Ok(())
    }

    fn read_u8(&mut self) -> Result<u8> {
        let mut b = [0u8; 1];
        self.read_exact(&mut b)?;
        Ok(b[0])
    }

    fn read_i8(&mut self) -> Result<i8> {
        Ok(self.read_u8()? as i8)
    }

    fn read_i16(&mut self) -> Result<i16> {
        let mut b = [0u8; 2];
        self.read_exact(&mut b)?;
        Ok(i16::from_be_bytes(b))
    }

    fn read_u16(&mut self) -> Result<u16> {
        let mut b = [0u8; 2];
        self.read_exact(&mut b)?;
        Ok(u16::from_be_bytes(b))
    }

    fn read_i32(&mut self) -> Result<i32> {
        let mut b = [0u8; 4];
        self.read_exact(&mut b)?;
        Ok(i32::from_be_bytes(b))
    }

    fn read_i64(&mut self) -> Result<i64> {
        let mut b = [0u8; 8];
        self.read_exact(&mut b)?;
        Ok(i64::from_be_bytes(b))
    }

    fn read_f32(&mut self) -> Result<f32> {
        let mut b = [0u8; 4];
        self.read_exact(&mut b)?;
        Ok(f32::from_be_bytes(b))
    }

    fn read_f64(&mut self) -> Result<f64> {
        let mut b = [0u8; 8];
        self.read_exact(&mut b)?;
        Ok(f64::from_be_bytes(b))
    }

    fn read_u64_be_slice(&mut self, out: &mut [u64]) -> Result<()> {
        let mut raw = [0u8; 4096];
        let mut offset = 0;
        while offset < out.len() {
            let words = (out.len() - offset).min(raw.len() / 8);
            let bytes = &mut raw[..words * 8];
            self.read_exact(bytes)?;
            for (dst, chunk) in out[offset..offset + words]
                .iter_mut()
                .zip(bytes.as_chunks::<8>().0)
            {
                *dst = u64::from_be_bytes(*chunk);
            }
            offset += words;
        }
        Ok(())
    }

    fn read_u64_be_vec(&mut self, count: usize) -> Result<Vec<u64>> {
        let cap = self.capped_capacity(count, 8)?;
        let mut out = Vec::with_capacity(cap);
        let mut chunk = [0u64; 4096];
        let mut remaining = count;
        while remaining > 0 {
            let take = remaining.min(chunk.len());
            self.read_u64_be_slice(&mut chunk[..take])?;
            out.extend_from_slice(&chunk[..take]);
            remaining -= take;
        }
        Ok(out)
    }

    fn read_string(&mut self) -> Result<String> {
        let len = usize::from(self.read_u16()?);
        ensure!(
            len as u64 <= self.remaining_bytes(),
            "Schematic exceeds the uncompressed limit"
        );
        let mut bytes = vec![0u8; len];
        self.read_exact(&mut bytes)?;
        decode_java_utf8(bytes)
    }

    fn read_vector(&mut self, field: &str) -> Result<[i32; 3]> {
        let mut coords = [None; 3];
        loop {
            let tag = self.read_u8()?;
            if tag == TAG_END {
                break;
            }
            let name = self.read_string()?;
            let axis = match name.as_str() {
                "x" => Some(0),
                "y" => Some(1),
                "z" => Some(2),
                _ => None,
            };
            if let Some(axis) = axis
                && tag == TAG_INT
            {
                coords[axis] = Some(self.read_i32()?);
            } else {
                self.skip_payload(tag, 0)?;
            }
        }
        let names = ["x", "y", "z"];
        let mut result = [0; 3];
        for i in 0..3 {
            let Some(v) = coords[i] else {
                bail!("Missing integer {field}.{}", names[i]);
            };
            result[i] = v;
        }
        Ok(result)
    }

    fn skip_payload(&mut self, tag: u8, depth: usize) -> Result<()> {
        ensure!(depth <= MAX_NBT_DEPTH, "Invalid schematic NBT");
        match tag {
            TAG_END => Ok(()),
            TAG_BYTE => self.skip_bytes(1),
            TAG_SHORT => self.skip_bytes(2),
            TAG_INT | TAG_FLOAT => self.skip_bytes(4),
            TAG_LONG | TAG_DOUBLE => self.skip_bytes(8),
            TAG_BYTE_ARRAY => {
                let len = self.read_i32()?;
                ensure!(len >= 0, "Invalid schematic NBT");
                self.skip_bytes(len as u64)
            }
            TAG_STRING => {
                let len = u64::from(self.read_u16()?);
                self.skip_bytes(len)
            }
            TAG_LIST => {
                let elem = self.read_u8()?;
                let len = self.read_i32()?;
                if len <= 0 {
                    return Ok(());
                }
                let count = len as u64;
                match elem {
                    TAG_END => Ok(()),
                    TAG_BYTE => self.skip_bytes(count),
                    TAG_SHORT => self.skip_bytes(count * 2),
                    TAG_INT | TAG_FLOAT => self.skip_bytes(count * 4),
                    TAG_LONG | TAG_DOUBLE => self.skip_bytes(count * 8),
                    _ => {
                        for _ in 0..len {
                            self.skip_payload(elem, depth + 1)?;
                        }
                        Ok(())
                    }
                }
            }
            TAG_COMPOUND => loop {
                let child = self.read_u8()?;
                if child == TAG_END {
                    return Ok(());
                }
                let name_len = u64::from(self.read_u16()?);
                self.skip_bytes(name_len)?;
                self.skip_payload(child, depth + 1)?;
            },
            TAG_INT_ARRAY => {
                let len = self.read_i32()?;
                ensure!(len >= 0, "Invalid schematic NBT");
                self.skip_bytes(len as u64 * 4)
            }
            TAG_LONG_ARRAY => {
                let len = self.read_i32()?;
                ensure!(len >= 0, "Invalid schematic NBT");
                self.skip_bytes(len as u64 * 8)
            }
            _ => bail!("Invalid schematic NBT"),
        }
    }

    fn read_compound(&mut self, depth: usize, skip_tile_items: bool) -> Result<Compound> {
        ensure!(depth <= MAX_NBT_DEPTH, "Invalid schematic NBT");
        let mut map = Compound::new();
        loop {
            let tag = self.read_u8()?;
            if tag == TAG_END {
                return Ok(map);
            }
            let name = self.read_string()?;
            // Chest/hopper/barrel inventories are unused for rendering and can be huge.
            if skip_tile_items && depth <= 1 && name == "Items" {
                self.skip_payload(tag, depth + 1)?;
                continue;
            }
            let child_skip = skip_tile_items && depth == 0 && name == "TileNBT";
            let value = self.read_value(tag, depth + 1, child_skip)?;
            map.insert(name, value);
        }
    }

    fn read_value(&mut self, tag: u8, depth: usize, skip_tile_items: bool) -> Result<Value> {
        ensure!(depth <= MAX_NBT_DEPTH, "Invalid schematic NBT");
        Ok(match tag {
            TAG_BYTE => Value::Byte(self.read_i8()?),
            TAG_SHORT => Value::Short(self.read_i16()?),
            TAG_INT => Value::Int(self.read_i32()?),
            TAG_LONG => Value::Long(self.read_i64()?),
            TAG_FLOAT => Value::Float(self.read_f32()?),
            TAG_DOUBLE => Value::Double(self.read_f64()?),
            TAG_BYTE_ARRAY => {
                let len = self.read_i32()?;
                ensure!(len >= 0, "Invalid schematic NBT");
                let cap = self.capped_capacity(len as usize, 1)?;
                let mut out = Vec::with_capacity(cap);
                let mut buf = [0u8; 4096];
                let mut remaining = len as usize;
                while remaining > 0 {
                    let take = remaining.min(buf.len());
                    self.read_exact(&mut buf[..take])?;
                    out.extend(buf[..take].iter().map(|&b| b as i8));
                    remaining -= take;
                }
                Value::ByteArray(out)
            }
            TAG_STRING => Value::String(self.read_string()?),
            TAG_LIST => Value::List(self.read_list(depth)?),
            TAG_COMPOUND => Value::Compound(self.read_compound(depth, skip_tile_items)?),
            TAG_INT_ARRAY => {
                let len = self.read_i32()?;
                ensure!(len >= 0, "Invalid schematic NBT");
                let cap = self.capped_capacity(len as usize, 4)?;
                let mut vals = Vec::with_capacity(cap);
                for _ in 0..len {
                    vals.push(self.read_i32()?);
                }
                Value::IntArray(vals)
            }
            TAG_LONG_ARRAY => {
                let len = self.read_i32()?;
                ensure!(len >= 0, "Invalid schematic NBT");
                let cap = self.capped_capacity(len as usize, 8)?;
                let mut vals = Vec::with_capacity(cap);
                for _ in 0..len {
                    vals.push(self.read_i64()?);
                }
                Value::LongArray(vals)
            }
            _ => bail!("Invalid schematic NBT"),
        })
    }

    fn read_list(&mut self, depth: usize) -> Result<List> {
        let elem = self.read_u8()?;
        let len = self.read_i32()?;
        if len <= 0 {
            return Ok(List::End);
        }
        let n = len as usize;
        let min_elem_bytes = match elem {
            TAG_END => 0,
            TAG_BYTE | TAG_COMPOUND => 1,
            TAG_SHORT | TAG_STRING => 2,
            TAG_INT | TAG_FLOAT | TAG_BYTE_ARRAY | TAG_INT_ARRAY | TAG_LONG_ARRAY => 4,
            TAG_LIST => 5,
            TAG_LONG | TAG_DOUBLE => 8,
            _ => bail!("Invalid schematic NBT"),
        };
        let cap = self.capped_capacity(n, min_elem_bytes)?;
        Ok(match elem {
            TAG_END => List::End,
            TAG_BYTE => {
                let mut out = Vec::with_capacity(cap);
                for _ in 0..n {
                    out.push(self.read_i8()?);
                }
                List::Byte(out)
            }
            TAG_SHORT => {
                let mut out = Vec::with_capacity(cap);
                for _ in 0..n {
                    out.push(self.read_i16()?);
                }
                List::Short(out)
            }
            TAG_INT => {
                let mut out = Vec::with_capacity(cap);
                for _ in 0..n {
                    out.push(self.read_i32()?);
                }
                List::Int(out)
            }
            TAG_LONG => {
                let mut out = Vec::with_capacity(cap);
                for _ in 0..n {
                    out.push(self.read_i64()?);
                }
                List::Long(out)
            }
            TAG_FLOAT => {
                let mut out = Vec::with_capacity(cap);
                for _ in 0..n {
                    out.push(self.read_f32()?);
                }
                List::Float(out)
            }
            TAG_DOUBLE => {
                let mut out = Vec::with_capacity(cap);
                for _ in 0..n {
                    out.push(self.read_f64()?);
                }
                List::Double(out)
            }
            TAG_BYTE_ARRAY => {
                let mut out = Vec::with_capacity(cap);
                for _ in 0..n {
                    let Value::ByteArray(v) = self.read_value(TAG_BYTE_ARRAY, depth + 1, false)?
                    else {
                        unreachable!()
                    };
                    out.push(v);
                }
                List::ByteArray(out)
            }
            TAG_STRING => {
                let mut out = Vec::with_capacity(cap);
                for _ in 0..n {
                    out.push(self.read_string()?);
                }
                List::String(out)
            }
            TAG_LIST => {
                let mut out = Vec::with_capacity(cap);
                for _ in 0..n {
                    out.push(self.read_list(depth + 1)?);
                }
                List::List(out)
            }
            TAG_COMPOUND => {
                let mut out = Vec::with_capacity(cap);
                for _ in 0..n {
                    out.push(self.read_compound(depth + 1, false)?);
                }
                List::Compound(out)
            }
            TAG_INT_ARRAY => {
                let mut out = Vec::with_capacity(cap);
                for _ in 0..n {
                    let Value::IntArray(v) = self.read_value(TAG_INT_ARRAY, depth + 1, false)?
                    else {
                        unreachable!()
                    };
                    out.push(v);
                }
                List::IntArray(out)
            }
            TAG_LONG_ARRAY => {
                let mut out = Vec::with_capacity(cap);
                for _ in 0..n {
                    let Value::LongArray(v) = self.read_value(TAG_LONG_ARRAY, depth + 1, false)?
                    else {
                        unreachable!()
                    };
                    out.push(v);
                }
                List::LongArray(out)
            }
            _ => bail!("Invalid schematic NBT"),
        })
    }
}

fn decode_java_utf8(bytes: Vec<u8>) -> Result<String> {
    match String::from_utf8(bytes) {
        Ok(s) => Ok(s),
        Err(err) => {
            // Handle Java modified UTF-8 (CESU-8 surrogate pairs and 0xC0 0x80 NUL).
            let raw = err.into_bytes();
            let mut units = Vec::with_capacity(raw.len());
            let mut i = 0;
            while i < raw.len() {
                let b0 = raw[i];
                if b0 < 0x80 {
                    units.push(u16::from(b0));
                    i += 1;
                } else if (b0 & 0xE0) == 0xC0 && i + 1 < raw.len() {
                    let b1 = raw[i + 1];
                    ensure!((b1 & 0xC0) == 0x80, "Invalid NBT string");
                    units.push(((u16::from(b0 & 0x1F)) << 6) | u16::from(b1 & 0x3F));
                    i += 2;
                } else if (b0 & 0xF0) == 0xE0 && i + 2 < raw.len() {
                    let (b1, b2) = (raw[i + 1], raw[i + 2]);
                    ensure!(
                        (b1 & 0xC0) == 0x80 && (b2 & 0xC0) == 0x80,
                        "Invalid NBT string"
                    );
                    units.push(
                        ((u16::from(b0 & 0x0F)) << 12)
                            | ((u16::from(b1 & 0x3F)) << 6)
                            | u16::from(b2 & 0x3F),
                    );
                    i += 3;
                } else {
                    bail!("Invalid NBT string");
                }
            }
            Ok(String::from_utf16_lossy(&units))
        }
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
        for mesh in [
            crate::WorldMesh::from_litematic(&scene).unwrap(),
            crate::WorldMesh::from_owned_litematic(scene).unwrap(),
        ] {
            assert_eq!(mesh.chunks.len(), 1);
            assert_eq!(mesh.chunks[0].quads.len(), 6);
            assert_eq!(mesh.chunks[0].min.to_array(), [-2.5, 4., 8.]);
            assert_eq!(mesh.chunks[0].max.to_array(), [-1.5, 5., 9.]);
        }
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
    fn packed_rows_cross_words_and_negative_chunk_edges_at_every_palette_width() {
        let cancel = LoadCancellation::default();
        let dims = [37, 3, 5];
        let min = [-19, -1, -17];
        for bits in 2..=16 {
            let mut palette: Vec<_> = (1..=1 << bits).map(Some).collect();
            // In some files air isn't at index zero. A run of zeroes is solid here.
            palette[1] = None;
            let mut remaining = MAX_REGION_CELLS;
            let geom = RegionGeometry::new(min, dims, palette.len(), &mut remaining).unwrap();
            let indices = (0..37 * 3 * 5).map(|i| match i {
                0..=31 => 0,
                32..=47 => 1,
                _ => (i * 173) % palette.len(),
            });
            let mut packed = vec![0u64; geom.expected_words];
            for (i, index) in indices.clone().enumerate() {
                let bit = i * bits;
                packed[bit / 64] |= (index as u64) << (bit % 64);
                if bit % 64 + bits > 64 {
                    packed[bit / 64 + 1] |= (index as u64) >> (64 - bit % 64);
                }
            }
            let mut words = SliceWordReader {
                words: &packed,
                pos: 0,
                cancel: &cancel,
            };
            let mut grid = BlockGrid::new();
            unpack_region_words(
                &mut words,
                &geom,
                &palette,
                &mut grid,
                &mut HashMap::new(),
                &mut LayerWriter::new(),
            )
            .unwrap();
            assert_eq!(words.pos, packed.len());
            for (i, index) in indices.enumerate() {
                let i = i as i32;
                let pos = [min[0] + i % 37, min[1] + i / 185, min[2] + (i / 37) % 5];
                assert_eq!(
                    grid.get_raw(pos),
                    palette[index].unwrap_or(0),
                    "{bits} bits at {pos:?}"
                );
            }
        }
    }

    #[test]
    fn row_overlays_count_only_new_blocks_and_clear_only_replaced_tiles() {
        let mut grid = BlockGrid::new();
        let mut writer = LayerWriter::new();
        writer.set_layer(0, &mut grid, 4).unwrap();
        writer
            .write_row(&mut grid, [0, 0], 0, &[1, 1, 0, 1], 4)
            .unwrap();
        writer.flush(&mut grid, 4).unwrap();
        writer.set_layer(0, &mut grid, 4).unwrap();
        let replaced = writer
            .write_row(&mut grid, [0, 0], 0, &[2, 0, 1, 2], 4)
            .unwrap();
        assert_eq!(replaced, 0b1001);
        writer.flush(&mut grid, 4).unwrap();
        assert_eq!(grid.len(), 4);
        assert_eq!(grid.get_raw([1, 0, 0]), 1);
        writer.set_layer(0, &mut grid, 4).unwrap();
        assert!(writer.write_row(&mut grid, [0, 0], 4, &[1], 4).is_err());
    }

    #[test]
    fn cancellation_stops_decoding_and_meshing() {
        let bytes = schematic(compound! { "r" => region([0; 3], [1; 3], vec![1]) });
        let cancel = LoadCancellation::default();
        let result = Litematic::from_reopenable_with_cancel(
            || {
                cancel.cancel();
                Ok(bytes.as_slice())
            },
            &cancel,
        );
        assert!(result.unwrap_err().contains("cancelled"));
        let scene = Litematic::from_bytes(&bytes).unwrap();
        let error = crate::WorldMesh::from_owned_litematic_with_cancel(scene, &cancel)
            .err()
            .unwrap();
        assert!(error.to_string().contains("cancelled"));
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

    #[test]
    fn streams_schematics_larger_than_64_mib_uncompressed() {
        // 400 x 128 x 400 = 20.48M cells at 2 bits = 5.12 MB packed; add a 33-entry
        // palette (6 bits -> 15.36 MB) and 60M empty cells at 10 bits -> >75 MiB uncompressed!
        // Build a raw gzipped NBT stream with 60M cells at 10 bits (~75 MiB) and 4 stone blocks.
        let mut pal = vec![compound! { "Name" => "minecraft:air" }];
        for i in 0..512 {
            pal.push(compound! {
                "Name" => "minecraft:stone",
                "Properties" => compound! { "variant" => i.to_string() },
            });
        }
        // 513 entries -> 10 bits/block. 520 * 240 * 520 = 64,896,000 cells -> 10,140,000 longs = 81.12 MiB!
        let dims = [520_i32, 240, 520];
        let cells = 520usize * 240 * 520;
        let words_len = (cells * 10).div_ceil(64);
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        use std::io::Write;
        fn write_str(w: &mut impl Write, s: &str) {
            w.write_all(&(s.len() as u16).to_be_bytes()).unwrap();
            w.write_all(s.as_bytes()).unwrap();
        }
        // Root compound
        encoder.write_all(&[TAG_COMPOUND]).unwrap();
        write_str(&mut encoder, "");
        // Version = 6
        encoder.write_all(&[TAG_INT]).unwrap();
        write_str(&mut encoder, "Version");
        encoder.write_all(&6_i32.to_be_bytes()).unwrap();
        // Regions compound
        encoder.write_all(&[TAG_COMPOUND]).unwrap();
        write_str(&mut encoder, "Regions");
        // Region "big"
        encoder.write_all(&[TAG_COMPOUND]).unwrap();
        write_str(&mut encoder, "big");
        // Put BlockStates FIRST to also exercise the reopenable two-pass streaming path!
        encoder.write_all(&[TAG_LONG_ARRAY]).unwrap();
        write_str(&mut encoder, "BlockStates");
        encoder.write_all(&(words_len as i32).to_be_bytes()).unwrap();
        // First word sets block 0 = palette[1] (stone), rest are air (0).
        encoder.write_all(&1_i64.to_be_bytes()).unwrap();
        let zeros = [0u8; 8192];
        let mut rem_bytes = (words_len - 1) * 8;
        while rem_bytes > 0 {
            let chunk = rem_bytes.min(zeros.len());
            encoder.write_all(&zeros[..chunk]).unwrap();
            rem_bytes -= chunk;
        }
        // Position & Size & BlockStatePalette
        for (name, vec) in [("Position", [0, 0, 0]), ("Size", dims)] {
            encoder.write_all(&[TAG_COMPOUND]).unwrap();
            write_str(&mut encoder, name);
            for (axis, val) in ["x", "y", "z"].into_iter().zip(vec) {
                encoder.write_all(&[TAG_INT]).unwrap();
                write_str(&mut encoder, axis);
                encoder.write_all(&val.to_be_bytes()).unwrap();
            }
            encoder.write_all(&[TAG_END]).unwrap();
        }
        encoder.write_all(&[TAG_LIST]).unwrap();
        write_str(&mut encoder, "BlockStatePalette");
        encoder.write_all(&[TAG_COMPOUND]).unwrap();
        encoder.write_all(&(pal.len() as i32).to_be_bytes()).unwrap();
        for entry in pal {
            // Write each palette compound's fields directly
            for (k, v) in entry {
                match v {
                    Value::String(s) => {
                        encoder.write_all(&[TAG_STRING]).unwrap();
                        write_str(&mut encoder, &k);
                        write_str(&mut encoder, &s);
                    }
                    Value::Compound(props) => {
                        encoder.write_all(&[TAG_COMPOUND]).unwrap();
                        write_str(&mut encoder, &k);
                        for (pk, pv) in props {
                            if let Value::String(ps) = pv {
                                encoder.write_all(&[TAG_STRING]).unwrap();
                                write_str(&mut encoder, &pk);
                                write_str(&mut encoder, &ps);
                            }
                        }
                        encoder.write_all(&[TAG_END]).unwrap();
                    }
                    _ => {}
                }
            }
            encoder.write_all(&[TAG_END]).unwrap();
        }
        // End region, Regions, Root
        encoder.write_all(&[TAG_END, TAG_END, TAG_END]).unwrap();
        let gz = encoder.finish().unwrap();

        let scene = Litematic::from_reopenable(|| Ok(gz.as_slice())).unwrap();
        assert_eq!(scene.blocks().len(), 1);
        assert_eq!(scene.block([0, 0, 0]).unwrap().name, "minecraft:stone");
        assert_eq!(scene.min, [0, 0, 0]);
        assert_eq!(scene.max, [519, 239, 519]);
    }

    #[test]
    fn rejects_crafted_huge_nbt_lengths_without_oom() {
        use std::io::Write;
        fn write_str(w: &mut impl Write, s: &str) {
            w.write_all(&(s.len() as u16).to_be_bytes()).unwrap();
            w.write_all(s.as_bytes()).unwrap();
        }
        // Tiny gzipped file claiming 0x7FFF_FFFF TileEntities compounds (would OOM-abort if pre-reserved).
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&[TAG_COMPOUND]).unwrap();
        write_str(&mut encoder, "");
        encoder.write_all(&[TAG_INT]).unwrap();
        write_str(&mut encoder, "Version");
        encoder.write_all(&6_i32.to_be_bytes()).unwrap();
        encoder.write_all(&[TAG_COMPOUND]).unwrap();
        write_str(&mut encoder, "Regions");
        encoder.write_all(&[TAG_COMPOUND]).unwrap();
        write_str(&mut encoder, "bad");
        encoder.write_all(&[TAG_LIST]).unwrap();
        write_str(&mut encoder, "TileEntities");
        encoder.write_all(&[TAG_COMPOUND]).unwrap();
        encoder.write_all(&i32::MAX.to_be_bytes()).unwrap();
        encoder.write_all(&[TAG_END, TAG_END, TAG_END]).unwrap();
        let gz = encoder.finish().unwrap();
        assert!(Litematic::from_bytes(&gz).is_err());

        // Tiny gzipped file claiming 250M BlockStates longs before metadata (within MAX_NBT_BYTES, EOF immediately).
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&[TAG_COMPOUND]).unwrap();
        write_str(&mut encoder, "");
        encoder.write_all(&[TAG_INT]).unwrap();
        write_str(&mut encoder, "Version");
        encoder.write_all(&6_i32.to_be_bytes()).unwrap();
        encoder.write_all(&[TAG_COMPOUND]).unwrap();
        write_str(&mut encoder, "Regions");
        encoder.write_all(&[TAG_COMPOUND]).unwrap();
        write_str(&mut encoder, "bad");
        encoder.write_all(&[TAG_LONG_ARRAY]).unwrap();
        write_str(&mut encoder, "BlockStates");
        encoder.write_all(&250_000_000_i32.to_be_bytes()).unwrap();
        encoder.write_all(&[TAG_END, TAG_END, TAG_END]).unwrap();
        let gz = encoder.finish().unwrap();
        assert!(Litematic::from_bytes(&gz).is_err());
    }

    #[test]
    fn wide_sparse_region_merges_across_slab_flushes() {
        // 1200 x 2 x 1200 spans 75*75 = 5625 XZ chunks (> LayerWriter::MAX_ACTIVE_SLABS = 1024),
        // exercising early slab flushes and merging when y=1 revisits flushed chunks.
        let mut grid = BlockGrid::new();
        let mut writer = LayerWriter::new();
        writer.set_layer(0, &mut grid, MAX_SOLID_BLOCKS).unwrap();
        for cz in 0..40 {
            for cx in 0..40 {
                writer
                    .write_row(
                        &mut grid,
                        [cx, cz],
                        local_index(0, 0, 0),
                        &[1],
                        MAX_SOLID_BLOCKS,
                    )
                    .unwrap();
            }
        }
        // Revisit y=1 in chunks that were flushed early during the first pass.
        for cz in 0..40 {
            for cx in 0..40 {
                writer
                    .write_row(
                        &mut grid,
                        [cx, cz],
                        local_index(0, 1, 0),
                        &[2],
                        MAX_SOLID_BLOCKS,
                    )
                    .unwrap();
            }
        }
        writer.flush(&mut grid, MAX_SOLID_BLOCKS).unwrap();
        assert_eq!(grid.len(), 3200);
        assert_eq!(grid.get([0, 0, 0]), Some(0));
        assert_eq!(grid.get([0, 1, 0]), Some(1));
        assert_eq!(grid.get([39 * 16, 0, 39 * 16]), Some(0));
        assert_eq!(grid.get([39 * 16, 1, 39 * 16]), Some(1));
    }
}
