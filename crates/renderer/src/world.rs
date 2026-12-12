//! Block geometry and lighting in Minecraft coordinates (X east, Y up, Z south).
mod banners;
mod collision;
pub use collision::PlayerMove;
mod entities;
mod fluid;
mod light;
mod materials;
mod objects;
mod pistons;
mod pots;
mod raycast;
mod signs;
pub(crate) use raycast::{RayPurpose, intersects_box};
mod smooth;
mod superflat;
use crate::grid::{BlockChunk, BlockGrid, chunk_coord, index_to_local, local_index};
use crate::litematic::{BlockState, Litematic, LoadCancellation};
use anyhow::{Result, ensure};
use glam::{Vec2, Vec3};
use image::RgbaImage;
use light::LightField;
use materials::{LIBRARY, Material};
use rayon::{ThreadPool, ThreadPoolBuilder, prelude::*};
pub use smooth::CornerLight;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};

const MAX_FACES: usize = 4_000_000;
const MAX_BLOCK_LIGHT_CELLS: usize = 64_000_000;
const MAX_LIGHT_SOURCES: usize = 2_000_000;

// Reuse the same workers across loads. Creating new threads for each selection
// can leave large free heaps behind, particularly after repeated cancellations.
// Leave capacity for the editor and fall back to the caller on small machines.
static MESH_POOL: LazyLock<Option<ThreadPool>> = LazyLock::new(|| {
    let threads = std::thread::available_parallelism()
        .ok()?
        .get()
        .saturating_sub(1);
    if threads < 2 {
        return None;
    }
    ThreadPoolBuilder::new()
        .num_threads(threads.min(4))
        .thread_name(|i| format!("scene-mesh-{i}"))
        .build()
        .ok()
});

type Cell = [i32; 3];
const DIRECTIONS: [Cell; 6] = [
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];

pub struct WorldQuad {
    pub p: [Vec3; 4],
    pub uv: [Vec2; 4],
    pub normal: Vec3,
    pub tint: [f32; 3],
    pub shade: f32,
    pub smooth: [CornerLight; 4],
    pub sky_light: u8,
    pub block_light: u8,
    pub translucent: bool,
    /// Tile this face once per world block when several flat surfaces are merged.
    pub tiled: bool,
}

impl WorldQuad {
    pub fn directional_shade(normal: Vec3) -> f32 {
        let n = normal.abs();
        if n.y >= n.z && n.y >= n.x {
            if normal.y < 0. { 0.5 } else { 1.0 }
        } else if n.z >= n.x {
            0.8
        } else {
            0.6
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ChunkKind {
    Blocks,
    Entity,
    Mob,
}

pub struct WorldChunk {
    pub(crate) kind: ChunkKind,
    pub min: Vec3,
    pub max: Vec3,
    pub quads: Vec<WorldQuad>,
    ray_bounds: Box<[(Vec3, Vec3)]>,
}

impl WorldChunk {
    const RAY_GROUP: usize = 32;

    fn new(kind: ChunkKind, mut quads: Vec<WorldQuad>) -> Self {
        // Spare capacity can add hundreds of MiB across a large build.
        quads.shrink_to_fit();
        // Consecutive faces usually come from neighboring blocks. Compute
        // their bounds alongside the chunk bounds for picking and framing.
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        let groups = quads.len().div_ceil(Self::RAY_GROUP);
        let mut ray_bounds = Vec::with_capacity(if groups > 1 { groups } else { 0 });
        for group in quads.chunks(Self::RAY_GROUP) {
            let mut low = Vec3::splat(f32::INFINITY);
            let mut high = Vec3::splat(f32::NEG_INFINITY);
            for quad in group {
                for p in quad.p {
                    low = low.min(p);
                    high = high.max(p);
                }
            }
            min = min.min(low);
            max = max.max(high);
            if groups > 1 {
                ray_bounds.push((low, high));
            }
        }
        Self {
            kind,
            min,
            max,
            quads,
            ray_bounds: ray_bounds.into_boxed_slice(),
        }
    }

    pub(crate) fn is_entity(&self) -> bool {
        self.kind != ChunkKind::Blocks
    }

    pub(crate) fn is_mob(&self) -> bool {
        self.kind == ChunkKind::Mob
    }
}

pub struct WorldMesh {
    pub chunks: Vec<WorldChunk>,
    light: SceneLight,
    collision: collision::CollisionSpace,
    spawn: [f32; 3],
}

enum SceneLight {
    Blocks(Box<LightField>),
    Superflat,
}

pub fn world_atlas() -> &'static RgbaImage {
    &materials::ATLAS.image
}

impl WorldMesh {
    pub fn from_litematic(schematic: &Litematic) -> Result<Self> {
        let cells = schematic.grid().clone();
        Self::build_from_litematic(schematic, cells, &LoadCancellation::default())
    }

    /// Build a world mesh by consuming a `Litematic`, moving its voxel grid without cloning.
    pub fn from_owned_litematic(schematic: Litematic) -> Result<Self> {
        Self::from_owned_litematic_with_cancel(schematic, &LoadCancellation::default())
    }

    /// Like `from_owned_litematic`, checking for cancellation between chunks
    /// and during lighting and object generation.
    pub fn from_owned_litematic_with_cancel(
        mut schematic: Litematic,
        cancel: &LoadCancellation,
    ) -> Result<Self> {
        let cells = schematic.take_grid();
        Self::build_from_litematic(&schematic, cells, cancel)
    }

    fn build_from_litematic(
        schematic: &Litematic,
        mut cells: BlockGrid,
        cancel: &LoadCancellation,
    ) -> Result<Self> {
        cancel.check()?;
        let states = schematic.states();
        let mut materials = Vec::with_capacity(states.len());
        for state in states {
            cancel.check()?;
            materials.push(Material::new(state));
        }

        // Decorated pots with custom sherds override their cell's material ID.
        let mut pot_ids: HashMap<(usize, [&str; 4]), usize> = HashMap::new();
        for (pos, base_id, data) in schematic.block_entities_with_ids() {
            cancel.check()?;
            let state = &states[base_id];
            if state.name != "minecraft:decorated_pot" {
                continue;
            }
            let patterns = pots::patterns(Some(data));
            let mat_id = *pot_ids.entry((base_id, patterns)).or_insert_with(|| {
                materials.push(Material::new(&pots::render_state(state, patterns)));
                materials.len() - 1
            });
            cells.set(pos, mat_id);
        }

        // Use the midpoint of the declared region bounds even with signed offsets.
        let midpoint = |axis: usize| {
            0.5 * (f64::from(schematic.min[axis]) + f64::from(schematic.max[axis]) + 1.)
        };
        let moving = pistons::collect(schematic, &mut materials, cancel)?;
        let mut mesh = Self::build_blocks(
            cells,
            &materials,
            [midpoint(0), midpoint(2)],
            false,
            &moving,
            cancel,
        )?;
        banners::append(&mut mesh, schematic, cancel)?;
        signs::append(&mut mesh, schematic, cancel)?;
        entities::append(&mut mesh, schematic, cancel)?;
        cancel.check()?;
        ensure!(
            !mesh.chunks.is_empty(),
            "The schematic contains no visible blocks or supported entities"
        );
        if let SceneLight::Blocks(field) = &mut mesh.light {
            field.clear_sky_cache();
        }
        Ok(mesh)
    }

    pub fn plains() -> Self {
        let (cells, materials) = plains_blocks();
        Self::build(cells, &materials, [0.5, 0.5], true).expect("built-in plains fit scene limits")
    }

    pub fn spawn(&self) -> [f32; 3] {
        self.spawn
    }

    pub fn light_at(&self, p: [f32; 3]) -> (u8, u8) {
        // A schematic is limited to Minecraft’s ±30,000,000 world coordinates.
        // Beyond the light propagation halo, a farther sample is identical.
        match &self.light {
            SceneLight::Blocks(field) => {
                field.sample(p.map(|v| v.floor().clamp(-30_000_032., 30_000_032.) as i32))
            }
            SceneLight::Superflat => superflat::light_at(p),
        }
    }

    fn build(
        cells: HashMap<Cell, usize>,
        materials: &[Material],
        center: [f64; 2],
        plains: bool,
    ) -> Result<Self> {
        Self::build_blocks(
            BlockGrid::from_map(cells),
            materials,
            center,
            plains,
            &[],
            &LoadCancellation::default(),
        )
    }

    fn build_blocks(
        cells: BlockGrid,
        materials: &[Material],
        center: [f64; 2],
        plains: bool,
        moving: &[pistons::Part],
        cancel: &LoadCancellation,
    ) -> Result<Self> {
        let mut light = LightField::default();
        let mut sources = Vec::new();
        let mut visually_opaque_chunks: HashSet<Cell> = HashSet::new();
        for (coord, chunk) in cells.chunks() {
            cancel.check()?;
            if let Some(raw) = chunk.uniform_raw() {
                if raw == 0 {
                    continue;
                }
                let m = &materials[(raw - 1) as usize];
                if m.opaque || m.occluder_full == 0b11_1111 {
                    visually_opaque_chunks.insert(coord);
                }
                if m.dampening == 15 && m.barriers == 0 && m.emission == 0 {
                    light.add_opaque_chunk_full(coord);
                    continue;
                }
            }
            let base = coord.map(|c| c * 16);
            let mut visual_opaque_count = 0u16;
            for idx in 0..4096 {
                let raw = chunk.get_raw(idx);
                if raw == 0 {
                    continue;
                }
                let m = &materials[(raw - 1) as usize];
                if m.opaque || m.occluder_full == 0b11_1111 {
                    visual_opaque_count += 1;
                }
                let [lx, ly, lz] = index_to_local(idx);
                let p = [base[0] + lx as i32, base[1] + ly as i32, base[2] + lz as i32];
                if m.dampening == 15 {
                    light.add_opaque(p);
                } else if m.dampening != 0 {
                    light.filter_skylight(p);
                }
                if m.barriers != 0 {
                    light.add_barriers(p, m.barriers);
                }
                if m.emission > 0 {
                    let enclosed = m.opaque
                        && DIRECTIONS.iter().all(|d| {
                            cells
                                .get([p[0] + d[0], p[1] + d[1], p[2] + d[2]])
                                .is_some_and(|nid| materials[nid].opaque)
                        });
                    if !enclosed {
                        ensure!(
                            sources.len() < MAX_LIGHT_SOURCES,
                            "Schematic exceeds the limit of {MAX_LIGHT_SOURCES} block-light sources"
                        );
                        sources.push((p, m.emission));
                    }
                }
            }
            if visual_opaque_count == 4096 {
                visually_opaque_chunks.insert(coord);
            }
        }
        light.propagate(sources, MAX_BLOCK_LIGHT_CELLS, cancel)?;

        cancel.check()?;
        let builder = BlockMesher {
            cells: &cells,
            materials,
            center,
            plains,
            light: &light,
            visually_opaque_chunks: &visually_opaque_chunks,
            cancel,
            faces: AtomicUsize::new(0),
        };
        let coords = cells.sorted_chunk_coords();
        let pool = if coords.len() >= 64 && cells.len() >= 64 * 1024 {
            MESH_POOL.as_ref()
        } else {
            None
        };
        let (mut chunks_out, mut spawn) = builder.build(&coords, pool)?;
        let mut moving_chunks: HashMap<Cell, Vec<WorldQuad>> = HashMap::new();
        let mut moving_lighter = None;

        // Moving piston cargo (fractional coordinates, never culled or merged).
        for part in moving {
            cancel.check()?;
            let lighter = moving_lighter
                .get_or_insert_with(|| smooth::BlockLighter::new(&light, &cells, materials));
            let cell = part.sample;
            let origin = part.origin;
            let m = &materials[part.material];
            let neighbor_cells =
                DIRECTIONS.map(|d| [cell[0] + d[0], cell[1] + d[1], cell[2] + d[2]]);
            let mut random = position_seed(cell);
            let mut face_cache: smooth::FaceCache = [None; 12];
            let mut ambient = None;
            for variants in &m.choices {
                let weight = variants.iter().map(|pair| pair.1).sum::<u32>().max(1);
                let mut selection = random % weight;
                let model_id = variants
                    .iter()
                    .find_map(|&(id, weight)| {
                        if selection < weight {
                            Some(id)
                        } else {
                            selection -= weight;
                            None
                        }
                    })
                    .expect("nonempty weighted model list");
                random = random.rotate_left(13) ^ 0x9e3779b9;
                let model = &LIBRARY.models[model_id];
                let use_ao = *ambient.get_or_insert(m.emission == 0 && model.ambient_occlusion);
                for face in &model.faces {
                    let p = face.p.map(|v| v + origin);
                    let cubic = face.boundary || (face.planar && m.full_shape);
                    let surface = face.cull.map_or(
                        if cubic {
                            neighbor_cells[face.direction]
                        } else {
                            cell
                        },
                        |d| neighbor_cells[d],
                    );
                    let (sky_light, local_block) = if m.fullbright {
                        (15, 15)
                    } else {
                        lighter.light_at(surface)
                    };
                    let block_light = local_block
                        .max(m.emission)
                        .saturating_add(face.emission)
                        .min(15);
                    let smooth = if use_ao {
                        lighter
                            .face(cell, face, cubic, &mut face_cache)
                            .map(|mut c| {
                                c.block = c.block.saturating_add(face.emission * 16).min(240);
                                c
                            })
                    } else {
                        [CornerLight::flat(sky_light, block_light); 4]
                    };
                    let quad = WorldQuad {
                        p,
                        uv: face.uv,
                        normal: face.normal,
                        tint: if face.tinted { m.tint } else { [1.; 3] },
                        shade: face.shade,
                        smooth,
                        sky_light,
                        block_light,
                        translucent: face.translucent,
                        tiled: false,
                    };
                    spawn.consider(&quad, center);
                    builder.count_faces(1)?;
                    moving_chunks
                        .entry(chunk_coord(cell))
                        .or_default()
                        .push(quad);
                }
            }
        }
        if !moving_chunks.is_empty() {
            let mut extra: Vec<_> = moving_chunks.into_iter().collect();
            extra.sort_unstable_by_key(|(key, _)| *key);
            chunks_out.extend(
                extra
                    .into_iter()
                    .map(|(_, quads)| WorldChunk::new(ChunkKind::Blocks, quads)),
            );
        }

        Ok(Self {
            chunks: chunks_out,
            collision: collision::CollisionSpace::blocks(
                cells,
                materials.iter().map(|m| m.physics).collect(),
            ),
            light: SceneLight::Blocks(Box::new(light)),
            spawn: spawn.position,
        })
    }
}

/// Closest upward-facing opaque surface before greedy face merging.
struct Spawn {
    distance: f64,
    position: [f32; 3],
}

impl Spawn {
    fn new(center: [f64; 2]) -> Self {
        Self {
            distance: f64::INFINITY,
            position: [center[0] as f32, 0., center[1] as f32],
        }
    }

    fn consider(&mut self, quad: &WorldQuad, center: [f64; 2]) {
        if quad.normal.y > 0.99 && !quad.translucent {
            let midpoint = (quad.p[0] + quad.p[2]) * 0.5;
            let distance = (f64::from(midpoint.x) - center[0]).powi(2)
                + (f64::from(midpoint.z) - center[1]).powi(2);
            self.merge(Self {
                distance,
                position: midpoint.to_array(),
            });
        }
    }

    fn merge(&mut self, other: Self) {
        if other.distance < self.distance
            || (other.distance == self.distance && other.position[1] > self.position[1])
        {
            *self = other;
        }
    }
}

/// Workers share the finished world data, keeping only scratch and output local.
struct BlockMesher<'a> {
    cells: &'a BlockGrid,
    materials: &'a [Material],
    center: [f64; 2],
    plains: bool,
    light: &'a LightField,
    visually_opaque_chunks: &'a HashSet<Cell>,
    cancel: &'a LoadCancellation,
    faces: AtomicUsize,
}

impl BlockMesher<'_> {
    fn count_faces(&self, count: usize) -> Result<()> {
        // Enforce one budget across all workers before retaining the chunk.
        let previous = self.faces.fetch_add(count, Ordering::Relaxed);
        ensure!(
            previous + count <= MAX_FACES,
            "Schematic exceeds the limit of {MAX_FACES} visible block faces"
        );
        Ok(())
    }

    fn build(
        &self,
        coords: &[Cell],
        pool: Option<&ThreadPool>,
    ) -> Result<(Vec<WorldChunk>, Spawn)> {
        let Some(pool) = pool else {
            return self.build_range(coords);
        };
        // Join contiguous ranges in mesh order. Tied spawn points, transparency
        // and picking must be identical regardless of worker scheduling.
        let width = coords.len().div_ceil(pool.current_num_threads()).max(1);
        let ranges = pool.install(|| {
            coords
                .par_chunks(width)
                .map(|range| self.build_range(range))
                .collect::<Vec<_>>()
        });
        let mut chunks = Vec::new();
        let mut spawn = Spawn::new(self.center);
        for result in ranges {
            let (range, candidate) = result?;
            chunks.extend(range);
            spawn.merge(candidate);
        }
        Ok((chunks, spawn))
    }

    fn build_range(&self, coords: &[Cell]) -> Result<(Vec<WorldChunk>, Spawn)> {
        let Self {
            cells,
            materials,
            center,
            plains,
            light,
            visually_opaque_chunks,
            cancel,
            ..
        } = *self;
        let mut chunks_out = Vec::new();
        let mut spawn = Spawn::new(center);
        let mut lighter = smooth::BlockLighter::new(light, cells, materials);
        let mut merger = ChunkGreedyMerger::new();
        let mut scratch = Box::new([0u32; 4096]);

        for &coord in coords {
            cancel.check()?;
            let chunk = cells.chunk(coord).expect("sorted coord present");
            // A solid chunk can only have faces on its outer shell.
            let solid = chunk
                .uniform_raw()
                .filter(|&raw| raw != 0)
                .is_some_and(|raw| {
                    let m = &materials[(raw - 1) as usize];
                    m.opaque && m.fluid.is_none()
                });
            if solid
                && DIRECTIONS.iter().all(|d| {
                    visually_opaque_chunks.contains(&[
                        coord[0] + d[0],
                        coord[1] + d[1],
                        coord[2] + d[2],
                    ])
                })
            {
                continue;
            }

            let base = coord.map(|c| c * 16);
            let neighbor_chunks: [Option<&BlockChunk>; 6] = DIRECTIONS.map(|d| {
                cells.chunk([coord[0] + d[0], coord[1] + d[1], coord[2] + d[2]])
            });
            chunk.unpack(&mut scratch);

            merger.clear();
            let mut raw_quads: Vec<WorldQuad> = Vec::new();

            for idx in 0..4096 {
                let raw = scratch[idx];
                if raw == 0 {
                    continue;
                }
                let id = (raw - 1) as usize;
                let m = &materials[id];
                let [lx, ly, lz] = index_to_local(idx);
                if solid && [lx, ly, lz].into_iter().all(|v| v > 0 && v < 15) {
                    continue;
                }
                let cell = [base[0] + lx as i32, base[1] + ly as i32, base[2] + lz as i32];

                // Fast local/adjacent chunk lookup for the 6 cardinal neighbors.
                let neighbor_mats: [Option<&Material>; 6] = [
                    if ly > 0 {
                        let r = scratch[idx - 256];
                        (r != 0).then(|| &materials[(r - 1) as usize])
                    } else {
                        neighbor_chunks[0]
                            .map(|c| c.get_raw(local_index(lx, 15, lz)))
                            .filter(|&r| r != 0)
                            .map(|r| &materials[(r - 1) as usize])
                    },
                    if ly < 15 {
                        let r = scratch[idx + 256];
                        (r != 0).then(|| &materials[(r - 1) as usize])
                    } else {
                        neighbor_chunks[1]
                            .map(|c| c.get_raw(local_index(lx, 0, lz)))
                            .filter(|&r| r != 0)
                            .map(|r| &materials[(r - 1) as usize])
                    },
                    if lz > 0 {
                        let r = scratch[idx - 16];
                        (r != 0).then(|| &materials[(r - 1) as usize])
                    } else {
                        neighbor_chunks[2]
                            .map(|c| c.get_raw(local_index(lx, ly, 15)))
                            .filter(|&r| r != 0)
                            .map(|r| &materials[(r - 1) as usize])
                    },
                    if lz < 15 {
                        let r = scratch[idx + 16];
                        (r != 0).then(|| &materials[(r - 1) as usize])
                    } else {
                        neighbor_chunks[3]
                            .map(|c| c.get_raw(local_index(lx, ly, 0)))
                            .filter(|&r| r != 0)
                            .map(|r| &materials[(r - 1) as usize])
                    },
                    if lx > 0 {
                        let r = scratch[idx - 1];
                        (r != 0).then(|| &materials[(r - 1) as usize])
                    } else {
                        neighbor_chunks[4]
                            .map(|c| c.get_raw(local_index(15, ly, lz)))
                            .filter(|&r| r != 0)
                            .map(|r| &materials[(r - 1) as usize])
                    },
                    if lx < 15 {
                        let r = scratch[idx + 1];
                        (r != 0).then(|| &materials[(r - 1) as usize])
                    } else {
                        neighbor_chunks[5]
                            .map(|c| c.get_raw(local_index(0, ly, lz)))
                            .filter(|&r| r != 0)
                            .map(|r| &materials[(r - 1) as usize])
                    },
                ];

                let hidden_full = std::array::from_fn::<_, 6, _>(|d| {
                    neighbor_mats[d].is_some_and(|other| {
                        other.opaque
                            || other.occluder_full & (1 << (d ^ 1)) != 0
                            || (m.merge.is_some() && other.merge == m.merge)
                    })
                });
                if m.opaque && hidden_full.into_iter().all(|v| v) {
                    continue;
                }

                if let Some(fluid) = m.fluid {
                    fluid.draw(cell, cells, materials, light, |quad| {
                        spawn.consider(&quad, center);
                        raw_quads.push(quad);
                        Ok(())
                    })?;
                }

                let origin = Vec3::from_array(cell.map(|v| v as f32));
                let neighbor_cells = DIRECTIONS.map(|d| [cell[0] + d[0], cell[1] + d[1], cell[2] + d[2]]);
                let mut random = position_seed(cell);
                let mut face_cache: smooth::FaceCache = [None; 12];
                let mut ambient = None;

                for variants in &m.choices {
                    let weight = variants.iter().map(|pair| pair.1).sum::<u32>().max(1);
                    let mut selection = random % weight;
                    let model_id = variants
                        .iter()
                        .find_map(|&(id, weight)| {
                            if selection < weight {
                                Some(id)
                            } else {
                                selection -= weight;
                                None
                            }
                        })
                        .expect("nonempty weighted model list");
                    random = random.rotate_left(13) ^ 0x9e3779b9;
                    let model = &LIBRARY.models[model_id];
                    let use_ao = *ambient.get_or_insert(m.emission == 0 && model.ambient_occlusion);
                    for face in &model.faces {
                        if face.cull.is_some_and(|d| hidden_full[d]) {
                            continue;
                        }
                        if let Some(rect) = face.footprint
                            && neighbor_mats[face.direction]
                                .is_some_and(|other| other.occludes(face.direction ^ 1, rect))
                        {
                            continue;
                        }
                        // The plains continue below the visible surface, without
                        // drawing a floating platform underside around the horizon.
                        if plains && cell[1] <= -3 && face.cull != Some(1) {
                            continue;
                        }
                        let p = face.p.map(|v| v + origin);
                        let cubic = face.boundary || (face.planar && m.full_shape);
                        let surface = face.cull.map_or(
                            if cubic {
                                neighbor_cells[face.direction]
                            } else {
                                cell
                            },
                            |d| neighbor_cells[d],
                        );
                        let (sky_light, local_block) = if m.fullbright {
                            (15, 15)
                        } else {
                            lighter.light_at(surface)
                        };
                        let block_light = local_block
                            .max(m.emission)
                            .saturating_add(face.emission)
                            .min(15);
                        let smooth = if use_ao {
                            lighter
                                .face(cell, face, cubic, &mut face_cache)
                                .map(|mut c| {
                                    c.block = c.block.saturating_add(face.emission * 16).min(240);
                                    c
                                })
                        } else {
                            [CornerLight::flat(sky_light, block_light); 4]
                        };
                        let quad = WorldQuad {
                            p,
                            uv: face.uv,
                            normal: face.normal,
                            tint: if face.tinted { m.tint } else { [1.; 3] },
                            shade: face.shade,
                            smooth,
                            sky_light,
                            block_light,
                            translucent: face.translucent,
                            tiled: false,
                        };
                        spawn.consider(&quad, center);
                        if !merger.try_insert(base, &quad) {
                            raw_quads.push(quad);
                        }
                    }
                }
            }

            merger.finish(base, &mut raw_quads);
            if !raw_quads.is_empty() {
                self.count_faces(raw_quads.len())?;
                chunks_out.push(WorldChunk::new(ChunkKind::Blocks, raw_quads));
            }
        }

        Ok((chunks_out, spawn))
    }
}

/// Identifies a coplanar, identically shaded opaque unit-square face family inside a 16×16×16 chunk.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct MergeKey {
    u_dir: u8,
    v_dir: u8,
    plane_q: i32,
    uv: [[u32; 2]; 4],
    tint: [u32; 3],
    shade: u32,
    sky_light: u8,
    block_light: u8,
    smooth: [u8; 3],
}

struct MergeSlice {
    u_dir: u8,
    v_dir: u8,
    plane_world: f32,
    template: WorldQuad,
    rows: [u16; 16],
}

/// Greedy-merges coplanar flat-lit opaque unit quads per 16×16×16 chunk using `tiled = true`.
struct ChunkGreedyMerger {
    index: HashMap<MergeKey, usize>,
    slices: Vec<MergeSlice>,
}

impl ChunkGreedyMerger {
    fn new() -> Self {
        Self {
            index: HashMap::new(),
            slices: Vec::new(),
        }
    }

    fn clear(&mut self) {
        self.index.clear();
        self.slices.clear();
    }

    fn try_insert(&mut self, base: Cell, q: &WorldQuad) -> bool {
        if q.translucent
            || q.smooth[0] != q.smooth[1]
            || q.smooth[0] != q.smooth[2]
            || q.smooth[0] != q.smooth[3]
        {
            return false;
        }
        let du = q.p[3] - q.p[0];
        let dv = q.p[1] - q.p[0];
        if (q.p[2] - (q.p[0] + du + dv)).length_squared() > 1e-6 {
            return false;
        }
        let (Some(u_dir), Some(v_dir)) = (cardinal_unit(du), cardinal_unit(dv)) else {
            return false;
        };
        let u_axis = (u_dir / 2) as usize;
        let v_axis = (v_dir / 2) as usize;
        if u_axis == v_axis {
            return false;
        }
        // Tiled shader reconstructs UV2 from UV0 + (UV3 - UV0) + (UV1 - UV0).
        if ((q.uv[0] + q.uv[2]) - (q.uv[1] + q.uv[3])).length_squared() > 1e-8 {
            return false;
        }
        let n_axis = 3 - u_axis - v_axis;
        let u_lo = q.p[0][u_axis].min(q.p[3][u_axis]) - base[u_axis] as f32;
        let v_lo = q.p[0][v_axis].min(q.p[1][v_axis]) - base[v_axis] as f32;
        let lu = u_lo.round();
        let lv = v_lo.round();
        if (u_lo - lu).abs() > 1e-4 || (v_lo - lv).abs() > 1e-4 {
            return false;
        }
        let (lu, lv) = (lu as i32, lv as i32);
        if !(0..16).contains(&lu) || !(0..16).contains(&lv) {
            return false;
        }
        let plane_q = ((q.p[0][n_axis] - base[n_axis] as f32) * 4096.0).round() as i32;
        let key = MergeKey {
            u_dir,
            v_dir,
            plane_q,
            uv: q.uv.map(|v| [v.x.to_bits(), v.y.to_bits()]),
            tint: q.tint.map(f32::to_bits),
            shade: q.shade.to_bits(),
            sky_light: q.sky_light,
            block_light: q.block_light,
            smooth: [q.smooth[0].sky, q.smooth[0].block, q.smooth[0].ambient],
        };
        let bit = 1u16 << (lu as u32);
        if let Some(&slot) = self.index.get(&key) {
            let slice = &mut self.slices[slot];
            if slice.rows[lv as usize] & bit != 0 {
                return false;
            }
            slice.rows[lv as usize] |= bit;
            return true;
        }
        let mut rows = [0u16; 16];
        rows[lv as usize] = bit;
        let slot = self.slices.len();
        self.slices.push(MergeSlice {
            u_dir,
            v_dir,
            plane_world: q.p[0][n_axis],
            template: WorldQuad {
                p: q.p,
                uv: q.uv,
                normal: q.normal,
                tint: q.tint,
                shade: q.shade,
                smooth: q.smooth,
                sky_light: q.sky_light,
                block_light: q.block_light,
                translucent: false,
                tiled: false,
            },
            rows,
        });
        self.index.insert(key, slot);
        true
    }

    fn finish(&mut self, base: Cell, out: &mut Vec<WorldQuad>) {
        for slice in self.slices.drain(..) {
            let mut rows = slice.rows;
            let u_axis = (slice.u_dir / 2) as usize;
            let u_neg = slice.u_dir & 1 != 0;
            let v_axis = (slice.v_dir / 2) as usize;
            let v_neg = slice.v_dir & 1 != 0;
            let n_axis = 3 - u_axis - v_axis;
            let du = cardinal_vec(slice.u_dir);
            let dv = cardinal_vec(slice.v_dir);
            let t = &slice.template;

            for v in 0..16usize {
                while rows[v] != 0 {
                    let u0 = rows[v].trailing_zeros() as usize;
                    let shifted = rows[v] >> u0;
                    let w = (!shifted).trailing_zeros().min((16 - u0) as u32) as usize;
                    let run_mask = (((1u32 << w) - 1) << u0) as u16;
                    let mut h = 1usize;
                    while v + h < 16 && (rows[v + h] & run_mask) == run_mask {
                        h += 1;
                    }
                    for row in &mut rows[v..v + h] {
                        *row &= !run_mask;
                    }
                    let mut p0 = Vec3::ZERO;
                    p0[n_axis] = slice.plane_world;
                    p0[u_axis] = (base[u_axis] + u0 as i32 + if u_neg { w as i32 } else { 0 }) as f32;
                    p0[v_axis] = (base[v_axis] + v as i32 + if v_neg { h as i32 } else { 0 }) as f32;
                    let eu = du * w as f32;
                    let ev = dv * h as f32;
                    out.push(WorldQuad {
                        p: [p0, p0 + ev, p0 + eu + ev, p0 + eu],
                        uv: t.uv,
                        normal: t.normal,
                        tint: t.tint,
                        shade: t.shade,
                        smooth: t.smooth,
                        sky_light: t.sky_light,
                        block_light: t.block_light,
                        translucent: false,
                        tiled: w > 1 || h > 1,
                    });
                }
            }
        }
        self.index.clear();
    }
}

#[inline]
fn cardinal_unit(v: Vec3) -> Option<u8> {
    let a = v.abs();
    if (a.x - 1.).abs() < 1e-4 && a.y < 1e-4 && a.z < 1e-4 {
        Some(if v.x > 0. { 0 } else { 1 })
    } else if (a.y - 1.).abs() < 1e-4 && a.x < 1e-4 && a.z < 1e-4 {
        Some(if v.y > 0. { 2 } else { 3 })
    } else if (a.z - 1.).abs() < 1e-4 && a.x < 1e-4 && a.y < 1e-4 {
        Some(if v.z > 0. { 4 } else { 5 })
    } else {
        None
    }
}

#[inline]
fn cardinal_vec(dir: u8) -> Vec3 {
    match dir {
        0 => Vec3::X,
        1 => Vec3::NEG_X,
        2 => Vec3::Y,
        3 => Vec3::NEG_Y,
        4 => Vec3::Z,
        _ => Vec3::NEG_Z,
    }
}

fn position_seed([x, y, z]: Cell) -> u32 {
    let n = (x as u32).wrapping_mul(0x1f1f1f1f)
        ^ (z as u32).wrapping_mul(0x4b1d5b39)
        ^ (y as u32).wrapping_mul(0x632be5ab);
    let n = (n ^ (n >> 16)).wrapping_mul(0x85ebca6b);
    n ^ (n >> 13)
}

fn plains_blocks() -> (HashMap<Cell, usize>, Vec<Material>) {
    let palette = [
        "grass_block",
        "dirt",
        "oak_log",
        "oak_leaves",
        "short_grass",
        "dandelion",
        "poppy",
        "cornflower",
        "oxeye_daisy",
    ];
    let materials = palette
        .into_iter()
        .map(|name| {
            let properties = match name {
                "grass_block" => [("snowy", "false")].as_slice(),
                "oak_log" => [("axis", "y")].as_slice(),
                _ => &[],
            }
            .iter()
            .map(|&(k, v)| (k.into(), v.into()))
            .collect();
            Material::new(&BlockState {
                name: format!("minecraft:{name}"),
                properties,
            })
        })
        .collect();
    let mut cells = HashMap::new();
    let height = |x: i32, z: i32| {
        let (x, z) = (x as f32, z as f32);
        let edge = ((x.hypot(z) - 5.) / 17.).clamp(0., 1.);
        let hill = (1.9 * (x * 0.12 + z * 0.09).sin()
            + 1.4 * (x * 0.06 - z * 0.16).sin()
            + 0.8 * (x * 0.23).cos()
            + 1.35)
            * edge;
        hill.round() as i32
    };
    for z in -48..=48 {
        for x in -48..=48 {
            let top = height(x, z) - 1;
            for y in -4..=top {
                cells.insert([x, y, z], if y == top { 0 } else { 1 });
            }
            let seed = position_seed([x, 0, z]);
            if x * x + z * z > 49 && seed.is_multiple_of(8) {
                let plant = if (seed / 8).is_multiple_of(7) {
                    5 + (seed / 56 % 4) as usize
                } else {
                    4
                };
                cells.insert([x, top + 1, z], plant);
            }
        }
    }
    // Oaks frame the clearing without concealing the model in the default view.
    for (x, z) in [
        (-8, 12),
        (13, 18),
        (17, -10),
        (-17, -14),
        (5, -23),
        (-27, 6),
        (31, 4),
        (-22, 26),
        (8, 32),
        (28, -24),
    ] {
        let y = height(x, z);
        let trunk = 4 + (position_seed([x, y, z]) % 3) as i32;
        for h in 0..trunk {
            cells.insert([x, y + h, z], 2);
        }
        for h in trunk - 2..=trunk + 1 {
            let r: i32 = if h >= trunk { 1 } else { 2 };
            for dx in -r..=r {
                for dz in -r..=r {
                    let p = [x + dx, y + h, z + dz];
                    if dx.abs() == r
                        && dz.abs() == r
                        && (h == trunk + 1 || position_seed(p).is_multiple_of(3))
                    {
                        continue;
                    }
                    cells.entry(p).or_insert(3);
                }
            }
        }
    }
    (cells, materials)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn material(name: &str, properties: &[(&str, &str)]) -> Material {
        Material::new(&BlockState {
            name: format!("minecraft:{name}"),
            properties: properties
                .iter()
                .map(|(k, v)| ((*k).into(), (*v).into()))
                .collect(),
        })
    }

    fn quad_area(q: &WorldQuad) -> f32 {
        (q.p[1] - q.p[0]).cross(q.p[3] - q.p[0]).length()
    }

    #[test]
    fn parallel_mesh_ranges_preserve_order_spawn_lighting_and_one_face_limit() {
        let mut blocks = HashMap::new();
        let mut light = LightField::default();
        for x in -64..64 {
            let floor = [x, i32::from(x >= 0), 0];
            blocks.insert(floor, 0);
            light.add_opaque(floor);
            blocks.insert([x, 3, 1], 1);
        }
        let grid = BlockGrid::from_map(blocks);
        let coords = grid.sorted_chunk_coords();
        let builder = BlockMesher {
            cells: &grid,
            materials: &[material("stone", &[]), material("glass", &[])],
            center: [0., 0.5],
            plains: false,
            light: &light,
            visually_opaque_chunks: &HashSet::new(),
            cancel: &LoadCancellation::default(),
            faces: AtomicUsize::new(0),
        };
        let pool = ThreadPoolBuilder::new().num_threads(4).build().unwrap();
        let (serial, expected) = builder.build(&coords, None).unwrap();
        let count = builder.faces.swap(0, Ordering::Relaxed);
        let (parallel, actual) = builder.build(&coords, Some(&pool)).unwrap();
        assert_eq!(actual.position, expected.position);
        assert_eq!(actual.position, [0.5, 2., 0.5]);
        assert_eq!(serial.len(), parallel.len());
        assert_eq!(builder.faces.load(Ordering::Relaxed), count);
        for (a, b) in serial.iter().zip(&parallel) {
            assert_eq!(a.quads.len(), b.quads.len());
            for (left, right) in a.quads.iter().zip(&b.quads) {
                assert_eq!(left.p, right.p);
                assert_eq!(left.uv, right.uv);
                assert_eq!(left.smooth, right.smooth);
            }
        }
        // Each range fits separately, but together they exceed the budget by one face.
        builder
            .faces
            .store(MAX_FACES - count + 1, Ordering::Relaxed);
        let error = builder.build(&coords, Some(&pool)).err().unwrap();
        assert!(error.to_string().contains("visible block faces"));
    }

    #[test]
    fn omitted_properties_use_registered_defaults_without_adding_multipart_geometry() {
        let partial = material("oak_stairs", &[("facing", "south")]);
        let complete = material(
            "oak_stairs",
            &[
                ("facing", "south"),
                ("half", "bottom"),
                ("shape", "straight"),
            ],
        );
        assert_eq!(partial.choices.len(), 1);
        assert_eq!(partial.choices, complete.choices);
        assert_ne!(partial.choices, material("oak_stairs", &[]).choices);
        assert_eq!(material("cobblestone_wall", &[]).choices.len(), 1);
        assert!(
            material("cobblestone_wall", &[("up", "false")])
                .choices
                .is_empty()
        );
        assert_eq!(material("light", &[]).emission, 15);
    }

    #[test]
    fn placement_frames_the_player_inside_walls_and_keeps_open_views() {
        use crate::{Camera, Model, Options, Scene};
        use std::sync::Arc;

        let model = Model::builtin("Players/Steve").unwrap();
        let texture = model.default_texture().unwrap();
        let camera = Camera::default();
        let options = Options::default();
        let mut cells = HashMap::new();
        for x in -2..=2 {
            for y in 0..4 {
                cells.insert([x, y, 2], 0);
            }
        }
        let world = Arc::new(
            WorldMesh::build(cells.clone(), &[material("stone", &[])], [0.5, 0.5], false).unwrap(),
        );
        let feet = [0.5, 0., 0.5];
        let scene =
            Scene::new(&model, &texture, &camera, &options).with_world(&world, feet, 6000, true);
        assert!(scene.pick([200, 200], [100., 100.]).is_none());
        let fitted = scene.placement_camera(false);
        assert_ne!(fitted.angles(), camera.angles()); // A side view fits at the original zoom.
        let visible =
            Scene::new(&model, &texture, &fitted, &options).with_world(&world, feet, 6000, true);
        assert!(visible.pick([200, 200], [100., 100.]).is_some());
        // A wall farther ahead allows a direct, closer frontal view.
        let distant_wall = Scene::new(&model, &texture, &camera, &options).with_world(
            &world,
            [0.5, 0., -1.5],
            6000,
            true,
        );
        let closer = distant_wall.placement_camera(false);
        assert_eq!(closer.angles(), camera.angles());
        assert_ne!(closer, camera);

        let open = Scene::new(&model, &texture, &camera, &options).with_world(
            &world,
            [20., 0., 20.],
            6000,
            true,
        );
        assert_eq!(open.placement_camera(false), camera);

        // Enclose all eight directions, forcing the camera closer than normal.
        for i in -2..=2 {
            for y in 0..4 {
                for cell in [[i, y, -2], [-2, y, i], [2, y, i]] {
                    cells.insert(cell, 0);
                }
            }
        }
        let room = Arc::new(
            WorldMesh::build(cells, &[material("stone", &[])], [0.5, 0.5], false).unwrap(),
        );
        let scene =
            Scene::new(&model, &texture, &camera, &options).with_world(&room, feet, 6000, true);
        let fitted = scene.placement_camera(false);
        let visible =
            Scene::new(&model, &texture, &fitted, &options).with_world(&room, feet, 6000, true);
        assert!(visible.pick([200, 200], [100., 100.]).is_some());
    }

    #[test]
    fn adjacent_cubes_share_no_hidden_geometry_and_spawn_at_surface() {
        let mesh = WorldMesh::build(
            HashMap::from([([-2, 3, -1], 0), ([-1, 3, -1], 0)]),
            &[material("stone", &[])],
            [-1.5, -0.5],
            false,
        )
        .unwrap();
        let quads: Vec<_> = mesh.chunks.iter().flat_map(|c| &c.quads).collect();
        let total_area: f32 = quads.iter().map(|q| quad_area(q)).sum();
        assert!((total_area - 10.).abs() < 1e-4, "area={total_area}");
        assert!(quads.len() <= 10);
        assert_eq!(mesh.spawn(), [-1.5, 4., -0.5]);
        assert_eq!(mesh.light_at([-1.5, 3.5, -0.5]), (0, 0));
        assert_eq!(mesh.light_at(mesh.spawn()), (15, 0));
        assert_eq!(mesh.light_at([-1.5, f32::MIN, -0.5]), (14, 0));
    }

    #[test]
    fn adjacent_slabs_and_stairs_cull_hidden_touching_faces() {
        // Two adjacent bottom oak slabs must not emit their shared internal seam at x=1.
        let slabs = WorldMesh::build(
            HashMap::from([([0, 0, 0], 0), ([1, 0, 0], 0)]),
            &[material("oak_slab", &[("type", "bottom")])],
            [1., 0.5],
            false,
        )
        .unwrap();
        let has_internal_x1 = slabs
            .chunks
            .iter()
            .flat_map(|c| &c.quads)
            .any(|q| q.normal.x.abs() > 0.99 && q.p.iter().all(|p| (p.x - 1.).abs() < 1e-4));
        assert!(!has_internal_x1, "touching slab edges should be culled");

        // A bottom slab next to a top slab does NOT share an edge; both stay visible.
        let mismatched = WorldMesh::build(
            HashMap::from([([0, 0, 0], 0), ([1, 0, 0], 1)]),
            &[
                material("oak_slab", &[("type", "bottom")]),
                material("oak_slab", &[("type", "top")]),
            ],
            [1., 0.5],
            false,
        )
        .unwrap();
        let internal_x1_count = mismatched
            .chunks
            .iter()
            .flat_map(|c| &c.quads)
            .filter(|q| q.normal.x.abs() > 0.99 && q.p.iter().all(|p| (p.x - 1.).abs() < 1e-4))
            .count();
        assert_eq!(internal_x1_count, 2);

        // A bottom slab directly on top of a top slab culls both touching horizontal faces at y=1.
        let stacked = WorldMesh::build(
            HashMap::from([([0, 0, 0], 0), ([0, 1, 0], 1)]),
            &[
                material("oak_slab", &[("type", "top")]),
                material("oak_slab", &[("type", "bottom")]),
            ],
            [0.5, 0.5],
            false,
        )
        .unwrap();
        let has_internal_y1 = stacked
            .chunks
            .iter()
            .flat_map(|c| &c.quads)
            .any(|q| q.normal.y.abs() > 0.99 && q.p.iter().all(|p| (p.y - 1.).abs() < 1e-4));
        assert!(!has_internal_y1, "stacked top+bottom slab seam should be culled");

        // Adjacent matching stairs cull their shared L-shaped side faces.
        let stairs = WorldMesh::build(
            HashMap::from([([0, 0, 0], 0), ([0, 0, 1], 0)]),
            &[material(
                "oak_stairs",
                &[("facing", "east"), ("half", "bottom"), ("shape", "straight")],
            )],
            [0.5, 1.0],
            false,
        )
        .unwrap();
        let has_internal_z1 = stairs
            .chunks
            .iter()
            .flat_map(|c| &c.quads)
            .any(|q| q.normal.z.abs() > 0.99 && q.p.iter().all(|p| (p.z - 1.).abs() < 1e-4));
        assert!(!has_internal_z1, "touching stair side faces should be culled");

        // Cutout/transparent blocks (oak leaves, glass) must NOT cull opaque faces behind them.
        let behind_cutout = WorldMesh::build(
            HashMap::from([([0, 0, 0], 0), ([1, 0, 0], 1), ([0, 0, 1], 2)]),
            &[
                material("oak_slab", &[("type", "bottom")]),
                material("oak_leaves", &[]),
                material("glass", &[]),
            ],
            [0.5, 0.5],
            false,
        )
        .unwrap();
        let slab_east = behind_cutout
            .chunks
            .iter()
            .flat_map(|c| &c.quads)
            .any(|q| q.normal.x > 0.99 && q.p.iter().all(|p| (p.x - 1.).abs() < 1e-4));
        let slab_south = behind_cutout
            .chunks
            .iter()
            .flat_map(|c| &c.quads)
            .any(|q| q.normal.z > 0.99 && q.p.iter().all(|p| (p.z - 1.).abs() < 1e-4));
        assert!(slab_east && slab_south);
    }

    #[test]
    fn flat_slab_floor_merges_into_single_tiled_quad_per_chunk() {
        let mut cells = HashMap::new();
        for x in 0..16 {
            for z in 0..16 {
                cells.insert([x, 0, z], 0);
            }
        }
        let mesh = WorldMesh::build(
            cells,
            &[material("smooth_stone_slab", &[("type", "bottom")])],
            [8., 8.],
            false,
        )
        .unwrap();
        let tops: Vec<_> = mesh
            .chunks
            .iter()
            .flat_map(|c| &c.quads)
            .filter(|q| q.normal.y > 0.99)
            .collect();
        assert_eq!(tops.len(), 1);
        assert!(tops[0].tiled);
        assert!((quad_area(tops[0]) - 256.).abs() < 1e-3);
        // Only the 64 perimeter side edges remain (0 internal seams between the 256 slabs).
        let sides = mesh
            .chunks
            .iter()
            .flat_map(|c| &c.quads)
            .filter(|q| q.normal.y.abs() < 0.5)
            .count();
        assert_eq!(sides, 64);
    }

    #[test]
    fn materials_respect_half_slabs_and_torch_light() {
        let mesh = WorldMesh::build(
            HashMap::from([([0, 0, 0], 0), ([1, 0, 0], 1)]),
            &[
                material("oak_slab", &[("type", "bottom")]),
                material("torch", &[]),
            ],
            [0.5, 0.5],
            false,
        )
        .unwrap();
        assert_eq!(mesh.spawn(), [0.5, 0.5, 0.5]);
        assert_eq!(mesh.light_at([2.5, 0., 0.5]), (15, 13));
        assert_eq!(mesh.light_at([1.5, 0., 0.5]), (15, 14));
    }

    #[test]
    fn fully_enclosed_air_has_no_skylight_until_wall_is_opened() {
        let chamber_light = |open: bool| {
            let mut field = LightField::default();
            for wall in DIRECTIONS {
                if !open || wall != [1, 0, 0] {
                    field.add_opaque(wall);
                }
            }
            field.sample([0, 0, 0])
        };
        assert_eq!(chamber_light(false), (0, 0));
        assert_eq!(chamber_light(true), (14, 0));
    }

    #[test]
    fn light_propagation_stops_at_the_budget() {
        let mut field = LightField::default();
        assert!(
            field
                .propagate(vec![([0; 3], 15)], 16, &Default::default())
                .is_err()
        );
    }

    #[test]
    fn stone_chunk_enclosed_by_tinted_glass_is_not_skipped() {
        // Tinted glass blocks skylight (dampening = 15) but is visually translucent,
        // so a uniform stone chunk surrounded by tinted-glass chunks must still render.
        let mut grid = BlockGrid::new();
        let full_stone = [1u32; 4096];
        let full_tinted = [2u32; 4096];
        grid.put_chunk([0, 0, 0], &full_stone);
        for d in DIRECTIONS {
            grid.put_chunk(d, &full_tinted);
        }
        let mats = [material("stone", &[]), material("tinted_glass", &[])];
        let mesh = WorldMesh::build_blocks(grid, &mats, [8., 8.], false, &[], &Default::default())
            .unwrap();
        let opaque_quads: usize = mesh
            .chunks
            .iter()
            .flat_map(|c| &c.quads)
            .filter(|q| !q.translucent)
            .count();
        assert!(
            opaque_quads >= 6,
            "stone faces visible through tinted glass were falsely culled ({opaque_quads})"
        );
    }
}
