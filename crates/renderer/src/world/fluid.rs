//! Source and flowing fluid surfaces use neighboring fluid heights and separate
//! still, flowing and overlay sprites, as in Java's FluidRenderer.
use super::{BlockState, Cell, CornerLight, DIRECTIONS, LIBRARY, LightField, Material, WorldQuad};
use crate::grid::BlockGrid;
use anyhow::Result;
use glam::{Vec2, Vec3};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Water,
    Lava,
}

#[derive(Clone, Copy)]
pub(super) struct Fluid {
    kind: Kind,
    amount: u8,
}

impl Fluid {
    pub(super) fn from_state(name: &str, state: &BlockState) -> Option<Self> {
        let kind = match name {
            "lava" => Kind::Lava,
            "water" | "bubble_column" | "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass" => {
                Kind::Water
            }
            _ if state
                .properties
                .get("waterlogged")
                .is_some_and(|s| s == "true") =>
            {
                Kind::Water
            }
            _ => return None,
        };
        let level = state
            .properties
            .get("level")
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or(0);
        // Falling fluid (level >= 8) has eight units, like a source block.
        Some(Self {
            kind,
            amount: if level < 8 { 8 - level } else { 8 },
        })
    }

    pub(super) fn draw(
        self,
        cell: Cell,
        cells: &BlockGrid,
        materials: &[Material],
        light: &LightField,
        mut push: impl FnMut(WorldQuad) -> Result<()>,
    ) -> Result<()> {
        let at = |p: Cell| cells.get(p).map(|i| &materials[i]);
        let fluid = |p| at(p).and_then(|m| m.fluid).filter(|f| self.kind == f.kind);
        let offset = |p: Cell, d: Cell| std::array::from_fn(|i| p[i] + d[i]);
        let neighbors = DIRECTIONS.map(|d| offset(cell, d));
        let m = &materials[cells.get(cell).expect("fluid cell present")];
        let visible = std::array::from_fn::<_, 6, _>(|d| {
            let neighbor = neighbors[d];
            fluid(neighbor).is_none()
                && m.barriers & (1 << d) == 0
                && !m.opaque
                && !at(neighbor).is_some_and(|other| {
                    d != 1 && (other.opaque || other.barriers & (1 << (d ^ 1)) != 0)
                })
        });
        if !visible.contains(&true) {
            return Ok(());
        }
        let height = |p: Cell| {
            if let Some(f) = fluid(p) {
                if fluid(offset(p, [0, 1, 0])).is_some() {
                    1.
                } else {
                    f.amount as f32 / 9.
                }
            } else if at(p).is_some_and(|m| m.full_shape) {
                -1.
            } else {
                0.
            }
        };
        let own = height(cell);
        let corner = |dx, dz| {
            let x = height(offset(cell, [dx, 0, 0]));
            let z = height(offset(cell, [0, 0, dz]));
            let diagonal = if x > 0. || z > 0. {
                height(offset(cell, [dx, 0, dz]))
            } else {
                -1.
            };
            let heights = [own, x, z, diagonal];
            if heights.contains(&1.) {
                return 1.;
            }
            let mut sum = 0.;
            let mut weights = 0.;
            for h in heights.into_iter().filter(|&h| h >= 0.) {
                let w = if h >= 0.8 { 10. } else { 1. };
                sum += h * w;
                weights += w;
            }
            sum / weights
        };
        let origin = Vec3::from_array(cell.map(|v| v as f32));
        let top = [(-1, -1), (-1, 1), (1, 1), (1, -1)].map(|(dx, dz)| {
            Vec3::new(
                (dx + 1) as f32 * 0.5,
                corner(dx, dz) - if visible[1] { 0.001 } else { 0. },
                (dz + 1) as f32 * 0.5,
            )
        });
        let water = self.kind == Kind::Water;
        let still = if water { 0 } else { 3 };
        let flowing = still + 1;
        let tint = if water {
            [63. / 255., 118. / 255., 228. / 255.]
        } else {
            [1.; 3]
        };
        let light_here = light.sample(cell);
        let above = light.sample(neighbors[1]);
        let face_light = (light_here.0.max(above.0), light_here.1.max(above.1));
        let mut emit =
            |dir: usize, p: [Vec3; 4], uv: [Vec2; 4], sprite: usize, both: bool| -> Result<()> {
                let (sky_light, block_light) = if dir == 0 {
                    light.sample(neighbors[0])
                } else {
                    face_light
                };
                let normal = (p[1] - p[0]).cross(p[3] - p[0]).normalize_or_zero();
                let shade = [0.5, 1., 0.8, 0.8, 0.6, 0.6][dir];
                for order in [[0, 1, 2, 3], [0, 3, 2, 1]]
                    .into_iter()
                    .take(if both { 2 } else { 1 })
                {
                    push(WorldQuad {
                        p: order.map(|i| p[i] + origin),
                        uv: order.map(|i| LIBRARY.fluids[sprite].uv(uv[i])),
                        normal: if order[1] == 1 { normal } else { -normal },
                        tint,
                        shade,
                        sky_light,
                        block_light,
                        smooth: [CornerLight::flat(sky_light, block_light); 4],
                        translucent: water,
                        tiled: false,
                    })?;
                }
                Ok(())
            };
        let unit = [Vec2::ZERO, Vec2::Y, Vec2::ONE, Vec2::X];
        if visible[1] {
            let mut flow = Vec2::ZERO;
            for d in DIRECTIONS.iter().skip(2) {
                let p = offset(cell, *d);
                let neighboring_amount = fluid(p).map(|f| f.amount as f32).or_else(|| {
                    if at(p).is_some_and(|m| m.full_shape) {
                        return None;
                    }
                    fluid(offset(p, [0, -1, 0])).map(|f| f.amount as f32 - 8.)
                });
                if let Some(amount) = neighboring_amount {
                    flow += Vec2::new(d[0] as f32, d[2] as f32) * (self.amount as f32 - amount);
                }
            }
            let (sprite, uv) = if flow == Vec2::ZERO {
                (still, unit)
            } else {
                let flow = flow.normalize();
                let c = flow.y * 0.25;
                let s = -flow.x * 0.25;
                (
                    flowing,
                    [
                        (-c - s, -c + s),
                        (-c + s, c + s),
                        (c + s, c - s),
                        (c - s, -c - s),
                    ]
                    .map(|(u, v)| Vec2::new(u + 0.5, v + 0.5)),
                )
            };
            emit(1, top, uv, sprite, true)?;
        }
        let bottom = if visible[0] { 0.001 } else { 0. };
        let base = top.map(|p| Vec3::new(p.x, bottom, p.z));
        if visible[0] {
            emit(
                0,
                [base[0], base[3], base[2], base[1]],
                [unit[0], unit[3], unit[2], unit[1]],
                still,
                false,
            )?;
        }
        for (d, (a, b)) in [(2, (3, 0)), (3, (1, 2)), (4, (0, 1)), (5, (2, 3))] {
            if !visible[d] {
                continue;
            }
            let overlay = water && at(neighbors[d]).is_some_and(|m| m.water_overlay);
            let n = Vec3::from_array(DIRECTIONS[d].map(|v| v as f32));
            let p = [top[a], base[a], base[b], top[b]].map(|p| p - n * 0.001);
            // Vanilla starts the side strip at the opposite upper corner from our winding.
            let uv = [
                Vec2::new(0.5, (1. - top[a].y) * 0.5),
                Vec2::splat(0.5),
                Vec2::new(0., 0.5),
                Vec2::new(0., (1. - top[b].y) * 0.5),
            ];
            emit(d, p, uv, if overlay { 2 } else { flowing }, !overlay)?;
        }
        Ok(())
    }
}
