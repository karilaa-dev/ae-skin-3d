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
use crate::litematic::{BlockState, Litematic};
use anyhow::{Result, ensure};
use glam::{Vec2, Vec3};
use image::RgbaImage;
use light::LightField;
use materials::{LIBRARY, Material};
pub use smooth::CornerLight;
use std::collections::HashMap;

const MAX_FACES: usize = 320_000;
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

pub struct WorldChunk {
    pub(super) is_entity: bool,
    pub min: Vec3,
    pub max: Vec3,
    pub quads: Vec<WorldQuad>,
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
        let mut materials = Vec::new();
        let mut palette_ids = HashMap::new();
        let cells = schematic
            .blocks()
            .map(|(p, state)| {
                let pot = (state.name == "minecraft:decorated_pot")
                    .then(|| pots::patterns(schematic.block_entity(p)));
                let id = *palette_ids
                    .entry((std::ptr::from_ref(state), pot))
                    .or_insert_with(|| {
                        let material = match pot {
                            Some(patterns) => Material::new(&pots::render_state(state, patterns)),
                            None => Material::new(state),
                        };
                        materials.push(material);
                        materials.len() - 1
                    });
                (p, id)
            })
            .collect();
        // Use the midpoint of the declared region bounds even with signed offsets.
        let midpoint = |axis: usize| {
            0.5 * (f64::from(schematic.min[axis]) + f64::from(schematic.max[axis]) + 1.)
        };
        let moving = pistons::collect(schematic, &mut materials);
        let mut mesh = Self::build_blocks(
            cells,
            &materials,
            [midpoint(0), midpoint(2)],
            false,
            &moving,
        )?;
        banners::append(&mut mesh, schematic)?;
        signs::append(&mut mesh, schematic)?;
        entities::append(&mut mesh, schematic)?;
        ensure!(
            !mesh.chunks.is_empty(),
            "The schematic contains no visible blocks or supported entities"
        );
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
        Self::build_blocks(cells, materials, center, plains, &[])
    }

    fn build_blocks(
        cells: HashMap<Cell, usize>,
        materials: &[Material],
        center: [f64; 2],
        plains: bool,
        moving: &[pistons::Part],
    ) -> Result<Self> {
        let mut light = LightField::default();
        let mut sources = Vec::new();
        for (&p, &id) in &cells {
            let m = &materials[id];
            if m.dampening == 15 {
                light.add_opaque(p)
            } else if m.dampening != 0 {
                light.filter_skylight(p)
            }
            if m.barriers != 0 {
                light.add_barriers(p, m.barriers);
            }
            if m.emission > 0 {
                sources.push((p, m.emission))
            }
        }
        light.propagate(sources, 2_000_000)?;
        let lighter = smooth::BlockLighter {
            field: &light,
            cells: &cells,
            materials,
        };
        let mut chunks: HashMap<Cell, WorldChunk> = HashMap::new();
        let mut count = 0;
        let mut best = f64::INFINITY;
        let mut spawn = [center[0] as f32, 0., center[1] as f32];
        let mut push = |cell: Cell, quad: WorldQuad| -> Result<()> {
            count += 1;
            ensure!(
                count <= MAX_FACES,
                "Schematic exceeds the limit of 320,000 visible block faces"
            );
            let chunk = chunks
                .entry(cell.map(|v| v.div_euclid(16)))
                .or_insert_with(|| WorldChunk {
                    is_entity: false,
                    min: Vec3::splat(f32::INFINITY),
                    max: Vec3::splat(f32::NEG_INFINITY),
                    quads: Vec::new(),
                });
            for point in quad.p {
                chunk.min = chunk.min.min(point);
                chunk.max = chunk.max.max(point)
            }
            if quad.normal.y > 0.99 && !quad.translucent {
                let midpoint = (quad.p[0] + quad.p[2]) * 0.5;
                let distance = (f64::from(midpoint.x) - center[0]).powi(2)
                    + (f64::from(midpoint.z) - center[1]).powi(2);
                if distance < best || (distance == best && midpoint.y > spawn[1]) {
                    best = distance;
                    spawn = midpoint.to_array();
                }
            }
            chunk.quads.push(quad);
            Ok(())
        };
        let stationary = cells
            .iter()
            .map(|(&cell, &id)| (cell, Vec3::from_array(cell.map(|v| v as f32)), id, false));
        let moving = moving
            .iter()
            .map(|part| (part.sample, part.origin, part.material, true));
        for (cell, origin, id, is_moving) in stationary.chain(moving) {
            let mut random = position_seed(cell);
            let m = &materials[id];
            let neighbor = DIRECTIONS.map(|d| std::array::from_fn(|i| cell[i] + d[i]));
            let hidden = neighbor.map(|n| {
                !is_moving
                    && cells.get(&n).is_some_and(|&other| {
                        materials[other].opaque
                            || (m.merge.is_some() && materials[other].merge == m.merge)
                    })
            });
            if m.opaque && hidden.into_iter().all(|v| v) {
                continue;
            }
            if !is_moving && let Some(fluid) = m.fluid {
                fluid.draw(cell, &cells, materials, &light, |quad| push(cell, quad))?;
            }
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
                    if face.cull.is_some_and(|d| hidden[d]) {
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
                            neighbor[face.direction]
                        } else {
                            cell
                        },
                        |d| neighbor[d],
                    );
                    let (sky_light, local_block) = if m.fullbright {
                        (15, 15)
                    } else {
                        light.sample(surface)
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
                    push(
                        cell,
                        WorldQuad {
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
                        },
                    )?;
                }
            }
        }
        // Stable draw order matters for coplanar cutouts and repeatable previews.
        let mut chunks: Vec<_> = chunks.into_iter().collect();
        chunks.sort_unstable_by_key(|(key, _)| *key);
        Ok(Self {
            chunks: chunks.into_iter().map(|(_, chunk)| chunk).collect(),
            collision: collision::CollisionSpace::blocks(
                cells,
                materials.iter().map(|m| m.physics).collect(),
            ),
            light: SceneLight::Blocks(Box::new(light)),
            spawn,
        })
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
        assert_eq!(mesh.chunks.iter().map(|c| c.quads.len()).sum::<usize>(), 10);
        assert_eq!(mesh.spawn(), [-1.5, 4., -0.5]);
        assert_eq!(mesh.light_at([-1.5, 3.5, -0.5]), (0, 0));
        assert_eq!(mesh.light_at(mesh.spawn()), (15, 0));
        assert_eq!(mesh.light_at([-1.5, f32::MIN, -0.5]), (14, 0));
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
        assert!(field.propagate(vec![([0; 3], 15)], 16).is_err());
    }
}
