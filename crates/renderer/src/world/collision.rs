//! Player collision against the registered 26.4 block-state shapes.
//! Coordinates use Minecraft blocks and +Y up. Physics uses double precision.
use super::{Cell, WorldMesh};
use crate::{
    grid::BlockGrid,
    litematic::BlockState,
    walk::WalkPose,
};
use flate2::read::GzDecoder;
use glam::DVec3;
use std::{
    collections::{BTreeMap, HashMap},
    sync::LazyLock,
};

const EPS: f64 = 1e-7;
const HALF_WIDTH: f64 = 0.3;

type StateRule = (f64, usize, BTreeMap<String, String>, HashMap<String, usize>);
type Tables = (Vec<Vec<[f64; 6]>>, HashMap<String, StateRule>);

static TABLES: LazyLock<Tables> = LazyLock::new(|| {
    serde_json::from_reader(GzDecoder::new(
        include_bytes!("../../assets/world/collision/collision.json.gz").as_slice(),
    ))
    .expect("bundled Minecraft collision registry")
});

#[derive(Clone, Copy)]
pub(super) struct BlockPhysics {
    shape: usize,
    friction: f64,
}

impl BlockPhysics {
    pub fn from_state(state: &BlockState) -> Self {
        let name = state.name.strip_prefix("minecraft:").unwrap_or(&state.name);
        // An unknown/modded block is drawn as a missing-texture cube.
        let (friction, default, properties, variants) =
            TABLES.1.get(name).unwrap_or(&TABLES.1["stone"]);
        let shape = if properties.is_empty() {
            *default
        } else {
            let key = properties
                .iter()
                .map(|(k, v)| state.properties.get(k).unwrap_or(v).as_str())
                .collect::<Vec<_>>()
                .join(",");
            // Omitted properties use the registered default above. An explicit
            // unrecognized combination falls back to a solid cube.
            variants.get(&key).copied().unwrap_or(TABLES.1["stone"].1)
        };
        Self {
            shape,
            friction: *friction,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerMove {
    pub feet: [f64; 3],
    pub displacement: [f64; 3],
    pub blocked: [bool; 3],
    pub grounded: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Bounds {
    min: DVec3,
    max: DVec3,
}

impl Bounds {
    fn player(feet: DVec3, pose: WalkPose) -> Self {
        Self {
            min: feet - DVec3::new(HALF_WIDTH, 0., HALF_WIDTH),
            max: feet + DVec3::new(HALF_WIDTH, pose.height(), HALF_WIDTH),
        }
    }

    fn swept(self, delta: DVec3) -> Self {
        Self {
            min: self.min + delta.min(DVec3::ZERO),
            max: self.max + delta.max(DVec3::ZERO),
        }
    }

    fn intersects(self, other: Self) -> bool {
        (self.max - other.min).min_element() > EPS && (other.max - self.min).min_element() > EPS
    }

    fn overlaps_axis(self, other: Self, axis: usize) -> bool {
        self.max[axis] > other.min[axis] + EPS && self.min[axis] < other.max[axis] - EPS
    }
}

pub(super) enum CollisionSpace {
    Blocks {
        cells: BlockGrid,
        palette: Vec<BlockPhysics>,
    },
    Solid(Bounds),
}

impl CollisionSpace {
    pub fn superflat(radius: f64, bottom: f64) -> Self {
        Self::Solid(Bounds {
            min: DVec3::new(-radius, bottom, -radius),
            max: DVec3::new(radius, 0., radius),
        })
    }

    pub fn blocks(mut cells: BlockGrid, palette: Vec<BlockPhysics>) -> Self {
        cells.retain_ids(|id| !TABLES.0[palette[id].shape].is_empty());
        Self::Blocks { cells, palette }
    }

    fn visit(&self, area: Bounds, mut visit: impl FnMut(Bounds)) {
        let Self::Blocks { cells, palette } = self else {
            if let Self::Solid(bounds) = self {
                visit(*bounds)
            }
            return;
        };
        // The source registry extends up to half a block outside a cell
        // (fences, piston heads, etc.). Include a one-cell halo on all sides.
        let low = area
            .min
            .floor()
            .as_ivec3()
            .to_array()
            .map(|a| a.saturating_sub(1));
        let high = area
            .max
            .floor()
            .as_ivec3()
            .to_array()
            .map(|a| a.saturating_add(1));
        let volume = (0..3)
            .map(|i| i64::from(high[i]) - i64::from(low[i]) + 1)
            .fold(1_i64, i64::saturating_mul);
        let mut block = |p: Cell, id: usize| {
            let origin = DVec3::new(f64::from(p[0]), f64::from(p[1]), f64::from(p[2]));
            for &[x, y, z, x1, y1, z1] in &TABLES.0[palette[id].shape] {
                visit(Bounds {
                    min: origin + DVec3::new(x, y, z),
                    max: origin + DVec3::new(x1, y1, z1),
                });
            }
        };
        // Normal 20 Hz movement is a handful of spatial lookups. An unusually
        // long segment scans only overlapping 16×16×16 chunks instead of all cells.
        if volume <= 4096 {
            for y in low[1]..=high[1] {
                for x in low[0]..=high[0] {
                    for z in low[2]..=high[2] {
                        let p = [x, y, z];
                        if let Some(id) = cells.get(p) {
                            block(p, id)
                        }
                    }
                }
            }
        } else {
            let chunk_lo = low.map(|v| v.div_euclid(16));
            let chunk_hi = high.map(|v| v.div_euclid(16));
            for (coord, chunk) in cells.chunks() {
                if !(0..3).all(|a| (chunk_lo[a]..=chunk_hi[a]).contains(&coord[a])) {
                    continue;
                }
                let base = coord.map(|c| c * 16);
                let lx0 = (low[0] - base[0]).clamp(0, 15) as usize;
                let lx1 = (high[0] - base[0]).clamp(0, 15) as usize;
                let ly0 = (low[1] - base[1]).clamp(0, 15) as usize;
                let ly1 = (high[1] - base[1]).clamp(0, 15) as usize;
                let lz0 = (low[2] - base[2]).clamp(0, 15) as usize;
                let lz1 = (high[2] - base[2]).clamp(0, 15) as usize;
                if let Some(raw) = chunk.uniform_raw() {
                    if raw != 0 {
                        let id = (raw - 1) as usize;
                        for ly in ly0..=ly1 {
                            for lz in lz0..=lz1 {
                                for lx in lx0..=lx1 {
                                    block(
                                        [base[0] + lx as i32, base[1] + ly as i32, base[2] + lz as i32],
                                        id,
                                    );
                                }
                            }
                        }
                    }
                    continue;
                }
                for ly in ly0..=ly1 {
                    for lz in lz0..=lz1 {
                        let row = (ly << 8) | (lz << 4);
                        for lx in lx0..=lx1 {
                            let raw = chunk.get_raw(row | lx);
                            if raw != 0 {
                                block(
                                    [base[0] + lx as i32, base[1] + ly as i32, base[2] + lz as i32],
                                    (raw - 1) as usize,
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    fn clip_axis(&self, body: Bounds, axis: usize, delta: f64) -> f64 {
        if delta == 0. {
            return 0.;
        }
        let mut sweep = DVec3::ZERO;
        sweep[axis] = delta;
        let mut limit = delta;
        self.visit(body.swept(sweep), |obstacle| {
            if !body.overlaps_axis(obstacle, (axis + 1) % 3)
                || !body.overlaps_axis(obstacle, (axis + 2) % 3)
            {
                return;
            }
            if delta > 0. {
                let gap = obstacle.min[axis] - body.max[axis];
                if gap >= -EPS {
                    limit = limit.min(gap.max(0.));
                }
            } else {
                let gap = obstacle.max[axis] - body.min[axis];
                if gap <= EPS {
                    limit = limit.max(gap.min(0.));
                }
            }
        });
        limit
    }

    fn resolve(&self, feet: DVec3, delta: DVec3, pose: WalkPose) -> DVec3 {
        let order = if delta.x.abs() < delta.z.abs() {
            [1, 2, 0]
        } else {
            [1, 0, 2]
        };
        let mut result = DVec3::ZERO;
        for axis in order {
            result[axis] = self.clip_axis(Bounds::player(feet + result, pose), axis, delta[axis]);
        }
        result
    }

    fn valid_position(feet: DVec3) -> bool {
        feet.is_finite() && feet.abs().max_element() <= f64::from(i32::MAX) - 4.
    }

    fn clear(&self, feet: DVec3, pose: WalkPose) -> bool {
        let body = Bounds::player(feet, pose);
        let mut clear = true;
        self.visit(body, |b| clear &= !body.intersects(b));
        clear
    }
}

impl WorldMesh {
    /// Whether the player's 0.6 by 1.8 standing box fits at the supplied feet.
    /// The position can be airborne.
    pub fn can_stand_at(&self, feet: [f64; 3]) -> bool {
        let feet = DVec3::from(feet);
        CollisionSpace::valid_position(feet) && self.collision.clear(feet, WalkPose::Standing)
    }

    /// Preserve the requested spawn when possible. If embedded in blocks,
    /// ascend the overlapping shapes, preferring a nearby exit over a distant
    /// roof. A deep solid column costs one sparse scan instead of a vertical loop.
    pub fn walk_spawn(&self, feet: [f64; 3]) -> Option<[f64; 3]> {
        let start = DVec3::from(feet);
        if !CollisionSpace::valid_position(start) {
            return None;
        }
        // A player inside a 1.5-block passage can enter at the saved feet and
        // automatically crouch, just as when releasing Shift beneath a slab.
        if self.collision.clear(start, WalkPose::Crouching) {
            return Some(feet);
        }
        let ascend = |mut p: DVec3| {
            for _ in 0..8 {
                let body = Bounds::player(p, WalkPose::Standing);
                let mut next = p.y;
                self.collision.visit(body, |b| {
                    if body.intersects(b) {
                        next = next.max(b.max.y)
                    }
                });
                if next == p.y {
                    return Some(p);
                }
                p.y = next;
            }
            None
        };
        if let Some(p) = ascend(start) {
            return Some(p.to_array());
        }
        for [x, z] in [
            [1., 0.],
            [-1., 0.],
            [0., 1.],
            [0., -1.],
            [1., 1.],
            [-1., 1.],
            [1., -1.],
            [-1., -1.],
        ] {
            if let Some(p) = ascend(start + DVec3::new(x, 0., z)) {
                return Some(p.to_array());
            }
        }
        let body = Bounds::player(start, WalkPose::Standing);
        let mut top = start.y;
        self.collision
            .visit(body.swept(DVec3::Y * (i32::MAX as f64 - start.y)), |b| {
                if body.overlaps_axis(b, 0) && body.overlaps_axis(b, 2) {
                    top = top.max(b.max.y);
                }
            });
        let final_feet = [start.x, top, start.z];
        self.can_stand_at(final_feet).then_some(final_feet)
    }

    /// Java's movement friction samples the supporting block half a block
    /// below the feet, including the raised tops of fences and walls.
    pub fn player_friction(&self, feet: [f64; 3]) -> f64 {
        let Self {
            collision: CollisionSpace::Blocks { cells, palette },
            ..
        } = self
        else {
            return 0.6;
        };
        let block = (DVec3::from(feet) - DVec3::Y * 0.500001)
            .floor()
            .as_ivec3()
            .to_array();
        cells.get(block).map_or(0.6, |id| palette[id].friction)
    }

    pub fn move_player(
        &self,
        feet: [f64; 3],
        delta: [f64; 3],
        grounded: bool,
        step_height: f64,
    ) -> PlayerMove {
        self.move_player_in_pose(feet, delta, grounded, step_height, WalkPose::Standing)
    }

    /// Player.maybeBackOffFromEdge limits horizontal movement in 0.05-block
    /// increments while sneaking. Probe the slab below the feet so a lower
    /// step still counts as support and a nearby wall does not.
    pub(crate) fn sneak_delta(
        &self,
        feet: DVec3,
        mut delta: DVec3,
        grounded: bool,
        fall_distance: f64,
        step: f64,
    ) -> DVec3 {
        let supported = |x, z, depth| {
            let center = feet + DVec3::new(x, 0., z);
            let slab = Bounds {
                min: center - DVec3::new(HALF_WIDTH - EPS, depth + EPS, HALF_WIDTH - EPS),
                max: center + DVec3::new(HALF_WIDTH - EPS, 0., HALF_WIDTH - EPS),
            };
            let mut found = false;
            self.collision.visit(slab, |b| found |= slab.intersects(b));
            found
        };
        if delta.y > 0.
            || (!grounded && (fall_distance >= step || !supported(0., 0., step - fall_distance)))
        {
            return delta;
        }
        let reduce = |v: f64| v.signum() * (v.abs() - 0.05).max(0.);
        while delta.x != 0. && !supported(delta.x, 0., step) {
            delta.x = reduce(delta.x);
        }
        while delta.z != 0. && !supported(0., delta.z, step) {
            delta.z = reduce(delta.z);
        }
        while delta.x != 0. && delta.z != 0. && !supported(delta.x, delta.z, step) {
            delta.x = reduce(delta.x);
            delta.z = reduce(delta.z);
        }
        delta
    }

    pub(crate) fn move_player_in_pose(
        &self,
        feet: [f64; 3],
        delta: [f64; 3],
        grounded: bool,
        step_height: f64,
        pose: WalkPose,
    ) -> PlayerMove {
        let start = DVec3::from(feet);
        let wish = DVec3::from(delta);
        if !CollisionSpace::valid_position(start) || !CollisionSpace::valid_position(start + wish) {
            return PlayerMove {
                feet,
                displacement: [0.; 3],
                blocked: [true; 3],
                grounded: false,
            };
        }
        let mut moved = self.collision.resolve(start, wish, pose);
        let landed = wish.y < 0. && (moved.y - wish.y).abs() > EPS;
        let step = step_height.clamp(0., 1.);
        if step > 0.
            && (grounded || landed)
            && ((moved.x - wish.x).abs() > EPS || (moved.z - wish.z).abs() > EPS)
        {
            let ground = start + DVec3::Y * if landed { moved.y } else { 0. };
            let sweep = Bounds::player(ground, pose).swept(DVec3::new(wish.x, step, wish.z));
            let mut heights = Vec::new();
            self.collision.visit(sweep, |obstacle| {
                for level in [obstacle.min.y, obstacle.max.y] {
                    let h = level - ground.y;
                    if h > EPS
                        && h <= step + EPS
                        && (h - moved.y).abs() > EPS
                        && !heights.contains(&h)
                    {
                        heights.push(h);
                    }
                }
            });
            heights.sort_unstable_by(f64::total_cmp);
            for h in heights {
                let attempt = self
                    .collision
                    .resolve(ground, DVec3::new(wish.x, h, wish.z), pose);
                if attempt.x * attempt.x + attempt.z * attempt.z
                    > moved.x * moved.x + moved.z * moved.z + EPS * EPS
                {
                    moved = attempt + (ground - start);
                    break;
                }
            }
        }
        let end = start + moved;
        let on_floor = wish.y <= EPS
            && self
                .collision
                .clip_axis(Bounds::player(end, pose), 1, -1e-5)
                > -1e-5 + EPS;
        PlayerMove {
            feet: end.to_array(),
            displacement: moved.to_array(),
            blocked: std::array::from_fn(|i| (moved[i] - wish[i]).abs() > EPS),
            grounded: on_floor,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::materials::Material;

    fn state(name: &str, props: &[(&str, &str)]) -> BlockState {
        BlockState {
            name: format!("minecraft:{name}"),
            properties: props.iter().map(|&(k, v)| (k.into(), v.into())).collect(),
        }
    }

    fn world(cells: HashMap<Cell, usize>, states: &[BlockState]) -> WorldMesh {
        let palette = states.iter().map(Material::new).collect::<Vec<_>>();
        WorldMesh::build(cells, &palette, [0.5, 0.5], false).unwrap()
    }

    fn floor() -> HashMap<Cell, usize> {
        (-2..=4)
            .flat_map(|x| (-2..=4).map(move |z| ([x, 0, z], 0)))
            .collect()
    }

    fn near(actual: [f64; 3], expected: [f64; 3]) {
        assert!(
            DVec3::from(actual).distance(expected.into()) < 1e-6,
            "{actual:?} vs {expected:?}"
        );
    }

    #[test]
    fn player_sweeps_resolve_floor_ceiling_and_slide_along_the_wall() {
        let mut cells = floor();
        for z in -2..=4 {
            for y in 1..4 {
                cells.insert([2, y, z], 1);
            }
        }
        cells.insert([0, 4, 0], 1);
        let mesh = world(cells, &[state("ice", &[]), state("stone", &[])]);
        let moved = mesh.move_player([0.5, 1., 0.5], [12., -0.075, 1.2], true, 0.6);
        near(moved.feet, [1.7, 1., 1.7]);
        assert_eq!(moved.blocked, [true, true, false]);
        assert!(moved.grounded);
        assert!((mesh.player_friction(moved.feet) - 0.98).abs() < 1e-6);
        let jump = mesh.move_player([0.5, 1., 0.5], [0., 20., 0.], true, 0.6);
        near(jump.feet, [0.5, 2.2, 0.5]);
        assert!(!jump.grounded && jump.blocked[1]);
        let landed = mesh.move_player(jump.feet, [0., -50., 0.], false, 0.6);
        near(landed.feet, [0.5, 1., 0.5]);
        assert!(landed.grounded);
    }

    #[test]
    fn stairs_and_slabs_step_only_with_headroom_and_ground_contact() {
        let mut cells = floor();
        cells.insert([1, 1, 0], 1);
        let materials = [
            state("stone", &[]),
            state("stone_slab", &[("type", "bottom")]),
        ];
        let mesh = world(cells.clone(), &materials);
        let p = [0.5, 1., 0.5];
        let moved = mesh.move_player(p, [1., -0.08, 0.], true, 0.6);
        near(moved.feet, [1.5, 1.5, 0.5]);
        assert!(moved.grounded);
        near(
            mesh.move_player(p, [1., 0., 0.], false, 0.6).feet,
            [0.7, 1., 0.5],
        );
        near(
            mesh.move_player(p, [1., -0.08, 0.], true, 0.).feet,
            [0.7, 1., 0.5],
        );
        cells.insert([1, 3, 0], 0);
        let low = world(cells.clone(), &materials);
        near(
            low.move_player(p, [1., -0.08, 0.], true, 0.6).feet,
            [0.7, 1., 0.5],
        );
        cells.remove(&[1, 3, 0]);
        let stair = world(
            cells,
            &[
                state("stone", &[]),
                state("oak_stairs", &[("facing", "east")]),
            ],
        );
        let first = stair.move_player(p, [0.55, -0.08, 0.], true, 0.6);
        near(first.feet, [1.05, 1.5, 0.5]);
        let second = stair.move_player(first.feet, [0.5, -0.08, 0.], true, 0.6);
        near(second.feet, [1.55, 2., 0.5]);
    }

    #[test]
    fn crouching_moves_under_a_top_slab_and_cannot_stand_until_clear() {
        use crate::{WalkController, WalkInput};
        use std::time::Duration;
        let mut cells = floor();
        cells.insert([1, 2, 0], 1);
        let mesh = world(
            cells,
            &[state("stone", &[]), state("stone_slab", &[("type", "top")])],
        );
        let p = [0.5, 1., 0.5];
        near(
            mesh.move_player(p, [1., -0.08, 0.], true, 0.6).feet,
            [0.7, 1., 0.5],
        );
        near(
            mesh.move_player_in_pose(p, [1., -0.08, 0.], true, 0.6, WalkPose::Crouching)
                .feet,
            [1.5, 1., 0.5],
        );

        let tick = Duration::from_millis(50);
        let under = [1.5, 1., 0.5];
        assert_eq!(mesh.walk_spawn(under), Some(under));
        let mut under_roof = WalkController::new(under, 0., 0.);
        under_roof.advance(tick, WalkInput::default(), &mesh);
        assert_eq!(under_roof.view().feet, under);
        assert_eq!(under_roof.view().eye_height, 1.27);

        let mut player = WalkController::new(p, -std::f32::consts::FRAC_PI_2, 0.);
        let sneak = WalkInput {
            forward: true,
            crouch: true,
            ..Default::default()
        };
        for _ in 0..15 {
            player.advance(tick, sneak, &mesh);
        }
        for _ in 0..5 {
            player.advance(tick, WalkInput::default(), &mesh);
        }
        assert!(!mesh.can_stand_at(player.view().feet));
        assert!((player.view().eye_height - 1.27).abs() < 1e-5);
        for _ in 0..22 {
            player.advance(
                tick,
                WalkInput {
                    crouch: false,
                    ..sneak
                },
                &mesh,
            );
        }
        assert!(player.view().feet[0] > 2.3);
        assert!(player.view().eye_height > 1.60);
    }

    #[test]
    fn registered_partial_shapes_and_non_solid_decorations_match_their_states() {
        let mut cells = floor();
        for (x, i) in [(0, 1), (1, 2), (2, 3), (3, 4)] {
            cells.insert([x, 1, 0], i);
        }
        let mesh = world(
            cells,
            &[
                state("stone", &[]),
                state("torch", &[]),
                state("water", &[]),
                state("oak_fence_gate", &[("open", "true")]),
                state("oak_fence", &[]),
            ],
        );
        let moved = mesh.move_player([-0.5, 1., 0.5], [8., 0., 0.], true, 0.6);
        near(moved.feet, [3.075, 1., 0.5]);
        assert!(mesh.can_stand_at([3.5, 2.5, 0.5]));
        assert!(!mesh.can_stand_at([3.5, 2.4, 0.5]));
        let closed = world(HashMap::from([([0, 0, 0], 0)]), &[state("glass", &[])]);
        assert!(!closed.can_stand_at([0.5, 0., 0.5]));
        let fallback = BlockPhysics::from_state(&state("odd_mod:unknown", &[]));
        assert_eq!(
            fallback.shape,
            BlockPhysics::from_state(&state("stone", &[])).shape
        );
        let invalid = BlockPhysics::from_state(&state("stone_slab", &[("type", "invalid")]));
        assert_eq!(
            invalid.shape,
            BlockPhysics::from_state(&state("stone", &[])).shape
        );
    }

    #[test]
    fn handles_embedded_spawns_and_long_sparse_movements() {
        let mut cells: HashMap<_, _> = (0..50).map(|y| ([0, y, 0], 0)).collect();
        cells.insert([100_000, 0, 0], 0);
        let mesh = world(cells, &[state("stone", &[])]);
        let restored = mesh.walk_spawn([0.5, 0., 0.5]).unwrap();
        assert!(mesh.can_stand_at(restored) && restored[1] < 8.);
        assert_eq!(mesh.walk_spawn([0.5, 51., 0.5]), Some([0.5, 51., 0.5]));
        assert_eq!(mesh.walk_spawn([f64::NAN, 0., 0.]), None);
        let moved = mesh.move_player([2.5, 0., 0.5], [1_000_000., 0., 0.], false, 0.);
        near(moved.feet, [99_999.7, 0., 0.5]);
        assert!(moved.blocked[0]);
    }
}
