use super::{WorldChunk, WorldMesh, WorldQuad, world_atlas};
use glam::{Vec2, Vec3};

pub(crate) fn intersects_box(min: Vec3, max: Vec3, from: Vec3, dir: Vec3, limit: f32) -> bool {
    let mut enter = 0_f32;
    let mut exit = limit;
    for i in 0..3 {
        if dir[i].abs() < 1e-10 {
            if from[i] < min[i] || from[i] > max[i] {
                return false;
            }
        } else {
            let a = (min[i] - from[i]) / dir[i];
            let b = (max[i] - from[i]) / dir[i];
            enter = enter.max(a.min(b));
            exit = exit.min(a.max(b));
            if enter > exit {
                return false;
            }
        }
    }
    true
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RayPurpose {
    Painting,
    Framing,
    Placement,
}

impl WorldMesh {
    pub(crate) fn ray_hits(
        &self,
        from: Vec3,
        segment: Vec3,
        purpose: RayPurpose,
        show_mobs: bool,
    ) -> impl Iterator<Item = (f32, Vec3)> + '_ {
        self.chunks
            .iter()
            .filter(move |c| {
                (purpose != RayPurpose::Placement || !c.is_entity()) && (show_mobs || !c.is_mob())
            })
            .filter(move |c| intersects_box(c.min, c.max, from, segment, 1.))
            .flat_map(move |c| {
                c.quads
                    .chunks(WorldChunk::RAY_GROUP)
                    .enumerate()
                    .filter(move |(i, _)| {
                        c.ray_bounds
                            .get(*i)
                            .is_none_or(|&(min, max)| intersects_box(min, max, from, segment, 1.))
                    })
                    .flat_map(|(_, quads)| quads)
            })
            .filter_map(move |q| face_hit(q, from, segment, purpose).map(|t| (t, q.normal)))
    }
}

fn face_hit(quad: &WorldQuad, from: Vec3, segment: Vec3, purpose: RayPurpose) -> Option<f32> {
    for [a, b, c] in [[0, 1, 2], [2, 3, 0]] {
        let e1 = quad.p[b] - quad.p[a];
        let e2 = quad.p[c] - quad.p[a];
        let cross = segment.cross(e2);
        let det = e1.dot(cross);
        if det.abs() < 1e-7 || (purpose != RayPurpose::Framing && det < 0.) {
            continue;
        }
        let origin = from - quad.p[a];
        let u = origin.dot(cross) / det;
        let v = segment.dot(origin.cross(e1)) / det;
        let t = e2.dot(origin.cross(e1)) / det;
        if !(0.0..=1.0).contains(&t) || u < 0. || v < 0. || u + v > 1. {
            continue;
        }
        let atlas = world_atlas();
        let mut uv = quad.uv[a] * (1. - u - v) + quad.uv[b] * u + quad.uv[c] * v;
        if quad.tiled {
            let corners = [Vec2::ZERO, Vec2::Y, Vec2::ONE, Vec2::X];
            let local = corners[a] * (1. - u - v) + corners[b] * u + corners[c] * v;
            let size = Vec2::new(quad.p[3].distance(quad.p[0]), quad.p[1].distance(quad.p[0]));
            let tile = (local * size).fract();
            uv = quad.uv[0]
                + (quad.uv[3] - quad.uv[0]) * tile.x
                + (quad.uv[1] - quad.uv[0]) * tile.y;
        }
        let px = (uv.x * atlas.width() as f32) as u32;
        let py = (uv.y * atlas.height() as f32) as u32;
        let alpha = atlas.get_pixel(px.min(atlas.width() - 1), py.min(atlas.height() - 1))[3];
        // Glass and water can be placement surfaces. They do not block painting
        // or camera framing through the transparent part of their texture.
        let cutoff = if quad.translucent && purpose != RayPurpose::Placement {
            250
        } else {
            3
        };
        if alpha >= cutoff {
            return Some(t);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::litematic::BlockState;
    use crate::world::materials::Material;
    use std::collections::HashMap;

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
    fn face_group_culling_preserves_rays_through_chunk_edges() {
        let mut cells = HashMap::new();
        for x in -12i32..12 {
            for z in 0..16 {
                let y = (x + z).rem_euclid(3);
                cells.insert([x, y, z], (y % 2) as usize);
            }
        }
        let mesh = WorldMesh::build(
            cells,
            &[material("stone", &[]), material("glass", &[])],
            [0., 8.],
            false,
        )
        .unwrap();
        assert!(mesh.chunks.iter().all(|c| c.ray_bounds.len() > 1));
        for purpose in [
            RayPurpose::Painting,
            RayPurpose::Placement,
            RayPurpose::Framing,
        ] {
            for x in -16..=16 {
                let from = Vec3::new(x as f32 * 0.5, 6., -1.);
                let segment = Vec3::new(-from.x, -9., 17.);
                let expected: Vec<_> = mesh
                    .chunks
                    .iter()
                    .flat_map(|c| &c.quads)
                    .filter_map(|q| face_hit(q, from, segment, purpose).map(|t| (t, q.normal)))
                    .collect();
                let actual: Vec<_> = mesh.ray_hits(from, segment, purpose, true).collect();
                assert_eq!(actual, expected);
            }
        }
    }

    #[test]
    fn sloped_rail_texels_are_hit_at_their_height_and_holes_expose_the_base() {
        let mesh = WorldMesh::build(
            HashMap::from([([0, 0, 0], 0), ([0, -1, 0], 1)]),
            &[
                material("rail", &[("shape", "ascending_east")]),
                material("stone", &[]),
            ],
            [0.5, 0.5],
            false,
        )
        .unwrap();
        let mut rail = Vec::new();
        let mut floor = 0;
        for x in 0..16 {
            for z in 0..16 {
                let from = Vec3::new((x as f32 + 0.5) / 16., 2., (z as f32 + 0.5) / 16.);
                let segment = -Vec3::Y * 4.;
                let (t, n) = mesh
                    .ray_hits(from, segment, RayPurpose::Placement, true)
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .unwrap();
                let y = (from + segment * t).y;
                if y.abs() < 0.001 {
                    floor += 1;
                } else {
                    assert!(n.y > 0.5 && n.y < 0.95);
                    rail.push(y);
                }
            }
        }
        assert!(floor > 0);
        assert!(
            rail.iter().copied().reduce(f32::max).unwrap()
                - rail.iter().copied().reduce(f32::min).unwrap()
                > 0.6
        );
    }

    #[test]
    fn water_is_a_visible_placement_surface_that_allows_painting_through() {
        let mesh = WorldMesh::build(
            HashMap::from([([0, 0, 0], 0), ([0, -1, 0], 1)]),
            &[material("water", &[]), material("stone", &[])],
            [0.5, 0.5],
            false,
        )
        .unwrap();
        let from = Vec3::new(0.5, 2., 0.5);
        let segment = Vec3::NEG_Y * 4.;
        let hit = |mode| {
            mesh.ray_hits(from, segment, mode, true)
                .map(|(t, _)| (from + t * segment).y)
                .reduce(f32::max)
                .unwrap()
        };
        // The source gets a tenfold weight beside two empty neighbors at each corner.
        let source_height = (8. / 9.) * 10. / 12. - 0.001;
        assert!((hit(RayPurpose::Placement) - source_height).abs() < 0.001);
        assert!(hit(RayPurpose::Painting).abs() < 0.001);
    }
}
