//! Per-vertex block AO and smooth lightmap coordinates, following Java 26.3
//! BlockModelLighter and LightCoordsUtil. Light levels retain 1/16 precision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CornerLight {
    pub sky: u8,
    pub block: u8,
    pub ambient: u8,
}

impl CornerLight {
    pub fn flat(sky: u8, block: u8) -> Self {
        Self {
            sky: sky.min(15) * 16,
            block: block.min(15) * 16,
            ambient: 255,
        }
    }

    pub(crate) fn packed(self) -> u32 {
        u32::from(self.sky) | (u32::from(self.block) << 8) | (u32::from(self.ambient) << 16)
    }
}

use super::{
    Cell, DIRECTIONS,
    light::{LightField, SkyCache},
    materials::{Material, ModelFace},
};
use crate::grid::{BlockGrid, cell_local_index};

type Sample = (u8, u8, u8); // sky and block in levels, shade in RGBA8 units
pub(super) type FaceCache = [Option<[CornerLight; 4]>; 12];

pub(super) struct BlockLighter<'a> {
    field: &'a LightField,
    cells: &'a BlockGrid,
    materials: &'a [Material],
    samples: Vec<Option<(Cell, CellLight)>>,
    sky: SkyCache,
}

#[derive(Clone, Copy)]
struct CellLight {
    light: (u8, u8),
    opaque: bool,
    fullbright: bool,
    ambient: u8,
}

fn offset(a: Cell, b: Cell) -> Cell {
    std::array::from_fn(|i| a[i] + b[i])
}

fn blend(center: Sample, adjacent: [Sample; 3]) -> CornerLight {
    let (sky, block, shade) = center;
    let mut total = [u16::from(sky), u16::from(block), u16::from(shade)];
    for (mut s, mut b, ao) in adjacent {
        // LightCoordsUtil.smoothBlend replaces missing neighbour light in a
        // bright cell. In a dark cave, genuine zero-light neighbours survive.
        if (sky > 2 || block > 2) && s == 0 {
            if b == 0 {
                b = block;
            }
            s = sky;
        }
        total[0] += u16::from(s);
        total[1] += u16::from(b);
        total[2] += u16::from(ao);
    }
    CornerLight {
        sky: (total[0] * 4) as u8,
        block: (total[1] * 4) as u8,
        ambient: (total[2] / 4) as u8,
    }
}

impl<'a> BlockLighter<'a> {
    pub fn new(field: &'a LightField, cells: &'a BlockGrid, materials: &'a [Material]) -> Self {
        Self {
            field,
            cells,
            materials,
            samples: vec![None; 4096],
            sky: SkyCache::new(),
        }
    }

    // Adjacent faces sample the same cells over and over. Use one chunk's
    // worth of scratch, checking the full coordinate for cross-chunk samples.
    fn cell(&mut self, p: Cell) -> CellLight {
        let slot = &mut self.samples[cell_local_index(p)];
        if let Some((pos, value)) = *slot
            && pos == p
        {
            return value;
        }
        let mat = self.cells.get(p).map(|i| &self.materials[i]);
        let value = CellLight {
            light: self.field.sample_with_cache(p, Some(&mut self.sky)),
            opaque: mat.is_some_and(|m| m.opaque),
            fullbright: mat.is_some_and(|m| m.fullbright),
            ambient: if mat.is_some_and(|m| m.darkens_ambient) {
                51
            } else {
                255
            },
        };
        *slot = Some((p, value));
        value
    }

    pub fn light_at(&mut self, p: Cell) -> (u8, u8) {
        self.cell(p).light
    }

    fn sample(&mut self, p: Cell) -> Sample {
        let cell = self.cell(p);
        let (sky, block) = if cell.fullbright {
            (15, 15)
        } else {
            cell.light
        };
        (sky, block, cell.ambient)
    }

    // Full block faces sample in their adjacent cell. Recessed faces sample
    // in the block itself, then bilinearly weight these four reference corners
    // at the actual coordinates of the slab, stair, or other partial face.
    fn corners(
        &mut self,
        cell: Cell,
        direction: usize,
        cubic: bool,
        axes: [usize; 2],
    ) -> [CornerLight; 4] {
        let outward = DIRECTIONS[direction];
        let front = offset(cell, outward);
        let base = if cubic { front } else { cell };
        let mut center = self.sample(base);
        if !cubic && !self.cell(front).opaque {
            (center.0, center.1) = self.light_at(front);
        }
        let mut edge = |axis: usize, positive: bool| {
            let mut delta = [0; 3];
            delta[axis] = if positive { 1 } else { -1 };
            let side = offset(base, delta);
            let permeable = !self.cell(offset(side, outward)).opaque;
            (delta, self.sample(side), permeable)
        };
        let sides = [
            edge(axes[0], false),
            edge(axes[0], true),
            edge(axes[1], false),
            edge(axes[1], true),
        ];
        // The reference uses AdjacencyInfo.corners[0] if both routes to a
        // diagonal are blocked on the outward side of the sampling plane.
        let first_direction = [4, 5, 1, 4, 1, 0][direction];
        let first = sides
            .iter()
            .find(|s| s.0 == DIRECTIONS[first_direction])
            .unwrap()
            .1;
        std::array::from_fn(|i| {
            let (du, u, open_u) = sides[i % 2];
            let (dv, v, open_v) = sides[2 + i / 2];
            let diagonal = if open_u || open_v {
                self.sample(offset(offset(base, du), dv))
            } else {
                first
            };
            blend(center, [u, v, diagonal])
        })
    }

    pub fn face(
        &mut self,
        cell: Cell,
        face: &ModelFace,
        cubic: bool,
        cache: &mut FaceCache,
    ) -> [CornerLight; 4] {
        let direction = face.direction;
        let axes = match direction {
            0 | 1 => [0, 2],
            2 | 3 => [0, 1],
            _ => [1, 2],
        };
        let corners = cache[direction + usize::from(cubic) * 6]
            .get_or_insert_with(|| self.corners(cell, direction, cubic, axes));
        face.p.map(|p| {
            let u = p[axes[0]].clamp(0., 1.);
            let v = p[axes[1]].clamp(0., 1.);
            if (u == 0. || u == 1.) && (v == 0. || v == 1.) {
                return corners[u as usize + 2 * v as usize];
            }
            let w = [(1. - u) * (1. - v), u * (1. - v), (1. - u) * v, u * v];
            let mix = |f: fn(CornerLight) -> u8| -> u8 {
                corners
                    .iter()
                    .zip(w)
                    .map(|(&c, w)| f(c) as f32 * w)
                    .sum::<f32>() as u8
            };
            CornerLight {
                sky: mix(|c| c.sky),
                block: mix(|c| c.block),
                ambient: mix(|c| c.ambient),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Camera, Model, Options, Renderer, Scene, WorldMesh, litematic::BlockState};
    use glam::Vec3;
    use std::{collections::HashMap, sync::Arc};

    fn material(name: &str) -> Material {
        Material::new(&BlockState {
            name: format!("minecraft:{name}"),
            properties: Default::default(),
        })
    }

    #[test]
    fn lightmap_blends_keep_real_darkness_and_fractional_light() {
        let dark = (0, 0, 255);
        assert_eq!(blend((0, 2, 255), [dark; 3]).block, 8);
        assert_eq!(blend((0, 3, 255), [dark; 3]).block, 48);
        let mixed = blend((15, 0, 255), [(0, 11, 255), dark, (13, 2, 255)]);
        assert_eq!((mixed.sky, mixed.block), (232, 52));
    }

    #[test]
    fn ambient_corners_follow_block_occupancy_and_emissive_faces_stay_flat() {
        let cells = HashMap::from([
            ([0, 0, 0], 0),
            ([-1, 1, 0], 0),
            ([0, 1, -1], 0),
            ([-1, 1, -1], 0),
            ([2, 0, 0], 1),
        ]);
        let mesh = WorldMesh::build(
            cells,
            &[material("sandstone"), material("glowstone")],
            [0.5, 0.5],
            false,
        )
        .unwrap();
        let top = |x: f32| {
            mesh.chunks
                .iter()
                .flat_map(|c| &c.quads)
                .find(|q| {
                    q.normal == Vec3::Y
                        && (q.p[0] + q.p[2]).distance(Vec3::new(2. * x + 1., 2., 1.)) < 0.001
                })
                .unwrap()
        };
        let floor = top(0.);
        for (p, c) in floor.p.into_iter().zip(floor.smooth) {
            assert_eq!(c.sky, 240);
            if p.x == 0. && p.z == 0. {
                assert_eq!(c.ambient, 102);
            }
            if p.x == 1. && p.z == 1. {
                assert_eq!(c.ambient, 255);
            }
        }
        let lamp = top(2.);
        assert_eq!(lamp.smooth, [CornerLight::flat(lamp.sky_light, 15); 4]);
    }

    #[test]
    fn covered_ground_receives_a_block_light_gradient_without_skylight() {
        let mut cells = HashMap::new();
        for x in -3_i32..=3 {
            for z in -3_i32..=3 {
                for y in 0..=3 {
                    if y == 0 || y == 3 || x.abs() == 3 || z.abs() == 3 {
                        cells.insert([x, y, z], 0);
                    }
                }
            }
        }
        cells.insert([1, 1, 0], 1);
        let mesh = WorldMesh::build(
            cells,
            &[material("stone"), material("torch")],
            [0.5, 0.5],
            false,
        )
        .unwrap();
        let floor = mesh
            .chunks
            .iter()
            .flat_map(|c| &c.quads)
            .find(|q| {
                q.normal == Vec3::Y && (q.p[0] + q.p[2]).distance(Vec3::new(1., 2., 1.)) < 0.001
            })
            .unwrap();
        assert!(floor.smooth.iter().all(|l| l.sky == 0));
        let mut corners = floor.smooth.map(|l| l.block);
        corners.sort();
        assert!(corners[0] < corners[3] && corners[3] > 0);
    }

    #[test]
    fn fence_post_corners_interpolate_their_inset_coordinates() {
        let mut cells = HashMap::from([([0, 0, 0], 0)]);
        for z in -1..=1 {
            cells.insert([-1, 1, z], 1);
        }
        let mesh = WorldMesh::build(
            cells,
            &[material("oak_fence"), material("stone")],
            [0.5, 0.5],
            false,
        )
        .unwrap();
        let post = mesh
            .chunks
            .iter()
            .flat_map(|c| &c.quads)
            .find(|q| q.normal == Vec3::Y && q.p.iter().all(|v| v.x > 0. && v.x < 1.))
            .unwrap();
        for (p, corner) in post.p.iter().zip(post.smooth) {
            // On the reference cube the two west corners are 60% lit, the east
            // ones 100%. Fence vertices sit partway between those boundaries.
            assert!((f32::from(corner.ambient) - (153. + 102. * p.x)).abs() <= 1.);
        }
    }

    #[test]
    fn emitter_state_controls_propagation_separately_from_fullbright_rendering() {
        let copper = |lit: &str| {
            Material::new(&BlockState {
                name: "minecraft:waxed_oxidized_copper_bulb".into(),
                properties: [("lit".into(), lit.into())].into(),
            })
        };
        assert_eq!(copper("false").emission, 0);
        assert_eq!(copper("true").emission, 4);
        let mesh = WorldMesh::build(
            HashMap::from([([0, 0, 0], 0)]),
            &[material("magma_block")],
            [0.5, 0.5],
            false,
        )
        .unwrap();
        assert_eq!(mesh.light_at([1.5, 0.5, 0.5]).1, 2);
        assert!(
            mesh.chunks[0]
                .quads
                .iter()
                .all(|q| q.smooth == [CornerLight::flat(15, 15); 4])
        );
    }

    #[test]
    fn slab_roof_stops_direct_light_at_its_closed_face() {
        let slab = Material::new(&BlockState {
            name: "minecraft:stone_slab".into(),
            properties: [("type".into(), "bottom".into())].into(),
        });
        assert_eq!(slab.barriers, 1); // Only the lower face is completely closed.
        let mut cells = HashMap::new();
        for x in -2..=2 {
            for z in -2..=2 {
                cells.insert([x, 2, z], 0);
            }
        }
        cells.insert([0, 3, 0], 1);
        let mesh = WorldMesh::build(cells, &[slab, material("torch")], [0.5, 0.5], false).unwrap();
        assert_eq!(mesh.light_at([0.5, 2.8, 0.5]), (15, 13)); // open upper half
        assert_eq!(mesh.light_at([0.5, 1.8, 0.5]), (12, 6)); // both go around the roof
        assert_eq!(mesh.light_at([2.5, 1.8, 0.5]).0, 14);
        assert_eq!(mesh.light_at([3.5, 1.8, 0.5]).0, 15);
    }

    fn courtyard() -> WorldMesh {
        let materials = [
            "smooth_sandstone",
            "cut_sandstone",
            "chiseled_sandstone",
            "sandstone_slab",
            "lantern",
        ]
        .map(material);
        let mut cells = HashMap::new();
        for x in -8..=8 {
            for z in -8..=8 {
                cells.insert([x, -1, z], 0);
            }
        }
        // A low sandstone cloister exposes both an outside corner and recessed
        // upper faces. Keep the same camera and lightmap for both settings.
        for x in -5..=5 {
            for y in 0..4 {
                if y == 0 || y == 3 || x % 3 == 0 {
                    cells.insert([x, y, -3], if y == 3 { 1 } else { 0 });
                }
            }
        }
        for z in -3..=2 {
            for y in 0..3 {
                cells.insert([-4, y, z], if y == 2 { 1 } else { 0 });
            }
        }
        for x in [2, 3] {
            for z in -2..=1 {
                for y in 0..(2 - z).min(3) {
                    cells.insert([x, y, z], if y == 0 { 1 } else { 0 });
                }
            }
        }
        for (x, z) in [(-3, -2), (-3, 1), (0, -2), (4, -2)] {
            cells.insert([x, 0, z], 2);
            cells.insert([x, 1, z], 3);
        }
        cells.insert([-2, 0, -2], 4);
        WorldMesh::build(cells, &materials, [0.5, 0.5], false).unwrap()
    }

    #[test]
    #[ignore = "requires a graphics adapter"]
    fn smooth_switch_changes_contact_lighting_in_the_rendered_frame() {
        let mesh = Arc::new(courtyard());
        let model = Model::builtin("Players/Steve").unwrap();
        let texture = model.default_texture().unwrap();
        let mut camera = Camera::default();
        camera.orbit(-25., 24.);
        camera.zoom(-15.);
        let mut renderer = pollster::block_on(Renderer::new()).unwrap();
        let mut frames = Vec::new();
        for smooth_lighting in [false, true] {
            let options = Options {
                smooth_lighting,
                ..Default::default()
            };
            let scene = Scene::new(&model, &texture, &camera, &options).with_world(
                &mesh,
                [0.5, 0., 0.5],
                6000,
                true,
            );
            let frame = renderer.render(&scene, [900, 600]).unwrap();
            frames.push(frame);
        }
        let darkened = frames[0]
            .pixels()
            .zip(frames[1].pixels())
            .filter(|(flat, smooth)| u16::from(flat[0]) > u16::from(smooth[0]) + 12)
            .count();
        assert!(
            darkened > 1000,
            "only {darkened} pixels show contact shading"
        );
    }
}
