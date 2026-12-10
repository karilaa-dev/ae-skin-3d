//! Placement coordinates use Minecraft blocks. Screen coordinates use physical
//! viewport pixels with the origin at the top left, like the skin picker.
use crate::{Scene, rotate_world_axis, world::RayPurpose};
use glam::{DMat4, DVec3, Mat4, Vec2, Vec3};
use std::f32::consts::TAU;

#[derive(Debug, Clone, Copy)]
pub struct SurfaceHit {
    pub position: [f32; 3],
    pub normal: [f32; 3],
}

#[derive(Debug, Clone, Copy)]
pub struct PlacementRay {
    pub origin: [f32; 3],
    pub end: [f32; 3],
}

impl PlacementRay {
    fn line(self) -> (Vec3, Vec3) {
        let from = Vec3::from(self.origin);
        (from, Vec3::from(self.end) - from)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementHandle {
    Translate(usize),
    Rotate(usize),
}

impl PlacementHandle {
    /// Translation distances are in blocks. Right-handed world-axis rotations are in degrees.
    pub fn apply(
        self,
        mut feet: [f32; 3],
        rotation: [f32; 3],
        amount: f32,
    ) -> ([f32; 3], [f32; 3]) {
        match self {
            Self::Translate(i) => {
                if let Some(component) = feet.get_mut(i) {
                    *component += amount;
                }
                (feet, rotation)
            }
            Self::Rotate(i) if i < 3 => (feet, rotate_world_axis(rotation, i, amount)),
            _ => (feet, rotation),
        }
    }
}

#[derive(Clone, Copy)]
pub struct PlacementMotion {
    amount: f32,
    wraps: bool,
}

impl PlacementMotion {
    /// Integrate just the new cursor travel. Switching precision mid-drag keeps
    /// the value continuous, including across a face-on ring's angle seam.
    pub fn accumulated(self, previous: (f32, f32), fine: bool) -> (f32, f32) {
        let mut delta = self.amount - previous.0;
        if self.wraps {
            delta = (delta + 180.).rem_euclid(360.) - 180.;
        }
        (
            self.amount,
            previous.1 + delta * if fine { 0.1 } else { 1. },
        )
    }
}

#[derive(Debug, Clone, Default)]
pub struct PlacementGizmo {
    pub arrows: [Option<[[f32; 2]; 2]>; 3],
    pub rings: [Vec<[f32; 2]>; 3],
    /// Camera-facing flag for each successive segment. An almost face-on ring is entirely visible.
    pub front: [Vec<bool>; 3],
    pub grips: [Option<[f32; 2]>; 3],
    pub arrow_order: [usize; 3],
}

fn segment_distance(cursor: Vec2, a: [f32; 2], b: [f32; 2]) -> f32 {
    let a = Vec2::from(a);
    let ab = Vec2::from(b) - a;
    let t = ((cursor - a).dot(ab) / ab.length_squared().max(1e-8)).clamp(0., 1.);
    cursor.distance(a + t * ab)
}

impl PlacementGizmo {
    pub fn hit(&self, pixel: [f32; 2], scale: f32, rotation: bool) -> Option<PlacementHandle> {
        let cursor = Vec2::from(pixel);
        let mut closest = None;
        let mut best = f32::INFINITY;
        // Drawn in depth order. A nearer handle wins when shaft or arc geometry coincides.
        for &i in &self.arrow_order {
            let (handle, score) = if rotation {
                let grip_distance =
                    self.grips[i].map_or(f32::INFINITY, |p| cursor.distance(p.into()));
                if grip_distance <= 11. * scale {
                    (PlacementHandle::Rotate(i), grip_distance / scale - 20.)
                } else {
                    let score = self.rings[i]
                        .windows(2)
                        .zip(&self.front[i])
                        .filter_map(|(s, front)| {
                            let d = segment_distance(cursor, s[0], s[1]) / scale;
                            (d <= 8.).then_some(d + if *front { 0. } else { 3. })
                        })
                        .reduce(f32::min)
                        .unwrap_or(f32::INFINITY);
                    (PlacementHandle::Rotate(i), score)
                }
            } else if let Some([a, b]) = self.arrows[i] {
                let a = Vec2::from(a);
                let b = Vec2::from(b);
                if cursor.distance(a) < 9. * scale {
                    continue;
                }
                let shaft = (b - a).normalize_or_zero();
                let head = segment_distance(
                    cursor,
                    (b - shaft * (14. * scale)).to_array(),
                    (b + shaft * (8. * scale)).to_array(),
                ) / scale;
                let stem =
                    segment_distance(cursor, (a + shaft * (9. * scale)).to_array(), b.to_array())
                        / scale;
                let score = if head <= 10. {
                    head - 14.
                } else if stem <= 8. {
                    stem
                } else {
                    continue;
                };
                (PlacementHandle::Translate(i), score)
            } else {
                continue;
            };
            if score.is_finite() && score <= best {
                best = score;
                closest = Some(handle);
            }
        }
        closest
    }
}

#[derive(Debug, Clone, Copy)]
pub struct PlacementView {
    clip: DMat4,
    inverse: DMat4,
    size: [u32; 2],
}

impl Scene<'_> {
    pub fn placement_view(&self, size: [u32; 2]) -> PlacementView {
        PlacementView::new(self.world_to_clip(size), size)
    }

    pub fn project_world(&self, size: [u32; 2], position: [f32; 3]) -> Option<[f32; 2]> {
        self.placement_view(size).project(position)
    }

    pub fn pick_surface(&self, size: [u32; 2], xy: [f32; 2]) -> Option<SurfaceHit> {
        if xy
            .iter()
            .zip(size)
            .any(|(&coord, n)| !(0.0..n as f32).contains(&coord))
        {
            return None;
        }
        let (from, segment) = self.placement_view(size).ray(xy)?.line();
        let (t, normal) = if let Some(world) = &self.world {
            world
                .mesh
                .ray_hits(from, segment, RayPurpose::Placement, false)
                .min_by(|a, b| a.0.total_cmp(&b.0))?
        } else {
            // The classic editor has a virtual standing plane even when its
            // decorative grass is hidden. The skin's feet are at world Y=0.
            if segment.y.abs() < 1e-7 {
                return None;
            }
            let t = -from.y / segment.y;
            if !(0.0..=1.).contains(&t) {
                return None;
            }
            (t, Vec3::Y)
        };
        Some(SurfaceHit {
            position: (from + segment * t).to_array(),
            normal: normal.to_array(),
        })
    }
}

const AXES: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];

impl PlacementView {
    fn new(clip: Mat4, size: [u32; 2]) -> Self {
        let clip = clip.as_dmat4();
        Self {
            clip,
            inverse: clip.inverse(),
            size,
        }
    }

    fn project_point(&self, p: Vec3) -> Option<Vec2> {
        if self.size.contains(&0) || !p.is_finite() {
            return None;
        }
        let h = self.clip * p.as_dvec3().extend(1.);
        if !h.is_finite() || h.w <= 0. || h.z < 0. || h.z > h.w {
            return None;
        }
        let ndc = h.truncate() / h.w;
        Some(Vec2::new(
            ((1. + ndc.x) * 0.5 * f64::from(self.size[0])) as f32,
            ((1. - ndc.y) * 0.5 * f64::from(self.size[1])) as f32,
        ))
    }

    pub fn project(&self, position: [f32; 3]) -> Option<[f32; 2]> {
        self.project_point(position.into()).map(|v| v.to_array())
    }

    pub fn ray(&self, pixel: [f32; 2]) -> Option<PlacementRay> {
        if self.size.contains(&0) || !pixel.iter().all(|x| x.is_finite()) {
            return None;
        }
        let x = 2. * f64::from(pixel[0]) / f64::from(self.size[0]) - 1.;
        let y = 1. - 2. * f64::from(pixel[1]) / f64::from(self.size[1]);
        let point = |z| self.inverse.project_point3(DVec3::new(x, y, z)).as_vec3();
        let (a, b) = (point(0.), point(1.));
        (a.is_finite() && b.is_finite() && a != b).then_some(PlacementRay {
            origin: a.to_array(),
            end: b.to_array(),
        })
    }

    // Unproject a single pixel at the pivot's depth. This keeps handle sizes
    // independent of perspective, viewport resolution and orbit distance.
    fn pixel_size(&self, p: Vec3) -> f32 {
        let ndc = self.clip.project_point3(p.as_dvec3());
        let next = ndc + DVec3::Y * (2. / f64::from(self.size[1]));
        self.inverse.project_point3(next).distance(p.as_dvec3()) as f32
    }

    /// Differential of world-to-screen projection at the pivot, in physical pixels/block.
    /// Using this tangent frame keeps the widget a fixed on-screen size even when its
    /// schematic is at the near plane or its origin is far from world zero.
    fn screen_basis(&self, pivot: Vec3) -> [Vec2; 3] {
        let p = self.clip * pivot.as_dvec3().extend(1.);
        AXES.map(|axis| {
            let dir = self.clip * axis.as_dvec3().extend(0.);
            let ndc = (dir - p * (dir.w / p.w)) / p.w;
            Vec2::new(
                (ndc.x * f64::from(self.size[0]) * 0.5) as f32,
                (-ndc.y * f64::from(self.size[1]) * 0.5) as f32,
            )
        })
    }

    fn arrow_direction(axis: usize, projected: Vec2, unit: f32) -> Vec2 {
        if projected.length() * unit >= 0.18 {
            projected.normalize()
        } else {
            // Orthographic end-on movement has no natural screen direction.
            [Vec2::new(-1., -1.), Vec2::new(-1., 1.), Vec2::new(1., 1.)][axis].normalize()
        }
    }

    pub fn gizmo(&self, feet: [f32; 3], scale: f32) -> PlacementGizmo {
        self.make_gizmo(feet, scale, true)
    }

    /// Translation picking and painting need only the three shafts and heads.
    pub fn move_gizmo(&self, feet: [f32; 3], scale: f32) -> PlacementGizmo {
        self.make_gizmo(feet, scale, false)
    }

    fn make_gizmo(&self, feet: [f32; 3], scale: f32, rings: bool) -> PlacementGizmo {
        let pivot = Vec3::from(feet);
        let mut gizmo = PlacementGizmo {
            arrow_order: [0, 1, 2],
            ..Default::default()
        };
        let Some(origin) = self.project_point(pivot) else {
            return gizmo;
        };
        let unit = self.pixel_size(pivot);
        let Some(ray) = self.ray(origin.to_array()) else {
            return gizmo;
        };
        if !unit.is_finite() || unit <= 0. || scale <= 0. {
            return gizmo;
        }
        let camera = -ray.line().1.normalize();
        let basis = self.screen_basis(pivot);
        gizmo
            .arrow_order
            .sort_by(|&a, &b| camera[a].total_cmp(&camera[b]));
        let directions =
            std::array::from_fn::<_, 3, _>(|i| Self::arrow_direction(i, basis[i], unit));
        let mut lengths = basis.map(|axis| (100. * axis.length() * unit).clamp(44., 103.));
        // Two axes can project onto the same positive ray. Stagger their heads so
        // both retain a unique grip; keep the shafts on their actual projected axes.
        for i in 0..3 {
            for j in i + 1..3 {
                if directions[i].dot(directions[j]) > 0.93 && (lengths[i] - lengths[j]).abs() < 30.
                {
                    let nearer = if camera[i].abs() > camera[j].abs() {
                        i
                    } else {
                        j
                    };
                    lengths[nearer] = lengths[i].max(lengths[j]) - 32.;
                }
            }
        }
        for i in 0..3 {
            gizmo.arrows[i] = Some([
                origin.to_array(),
                (origin + directions[i] * lengths[i] * scale).to_array(),
            ]);
            if !rings {
                continue;
            }
            let j = (i + 1) % 3;
            let k = (i + 2) % 3;
            let radius = 69. * unit * scale;
            for n in 0..=72 {
                let angle = (n % 72) as f32 * TAU / 72.;
                let (sin, cos) = angle.sin_cos();
                gizmo.rings[i]
                    .push((origin + (basis[j] * cos + basis[k] * sin) * radius).to_array());
                if n < 72 {
                    let (s, c) = (angle + TAU / 144.).sin_cos();
                    gizmo.front[i]
                        .push(camera[i].abs() > 0.99 || camera[j] * c + camera[k] * s >= 0.);
                }
            }
        }
        if !rings {
            return gizmo;
        }
        // Put each labeled grip on an unobscured portion of the front semicircle.
        // These remain distinct even when a ring projects to a straight line.
        for i in 0..3 {
            let preferred = [
                Vec2::new(-0.85, -0.5),
                Vec2::new(0., -1.),
                Vec2::new(0.85, 0.5),
            ][i];
            let mut best = f32::NEG_INFINITY;
            for n in (0..72).step_by(3) {
                if !gizmo.front[i][n] {
                    continue;
                }
                let p = Vec2::from(gizmo.rings[i][n]);
                let clearance = (0..3)
                    .filter(|&j| i != j)
                    .flat_map(|j| gizmo.rings[j].windows(2))
                    .map(|seg| segment_distance(p, seg[0], seg[1]) / scale)
                    .fold(22., f32::min);
                let others = gizmo.grips[..i]
                    .iter()
                    .flatten()
                    .map(|&g| p.distance(g.into()) / scale)
                    .fold(34., f32::min);
                let offset = (p - origin) / scale;
                let score =
                    clearance + others + 0.16 * offset.dot(preferred) + 0.1 * offset.length();
                if score > best {
                    best = score;
                    gizmo.grips[i] = Some(p.to_array());
                }
            }
        }
        gizmo
    }

    /// Distance (blocks) or angle (degrees) relative to the pointer-down position.
    pub fn drag_motion(
        &self,
        handle: PlacementHandle,
        feet: [f32; 3],
        start_pixel: [f32; 2],
        at_pixel: [f32; 2],
        scale: f32,
    ) -> Option<PlacementMotion> {
        let (PlacementHandle::Translate(i) | PlacementHandle::Rotate(i)) = handle;
        let axis = *AXES.get(i)?;
        let p = Vec3::from(feet);
        let center = self.project_point(p)?;
        let basis = self.screen_basis(p);
        let unit = self.pixel_size(p);
        let start = Vec2::from(start_pixel);
        let at = Vec2::from(at_pixel);
        let mut wraps = false;
        let amount = match handle {
            PlacementHandle::Translate(_) if basis[i].length() * unit < 0.38 => {
                // Avoid enormous depth jumps when two eye rays nearly coincide
                // with the axis. Positive motion follows the visible arrow.
                (at - start).dot(Self::arrow_direction(i, basis[i], unit)) * unit / 0.65
            }
            PlacementHandle::Translate(_) => {
                let (from, dir) = self.ray(start_pixel)?.line();
                let (other, ray) = self.ray(at_pixel)?.line();
                let normal = dir - axis * axis.dot(dir);
                let intersect = |o: Vec3, d: Vec3| {
                    let t = (p - o).dot(normal) / d.dot(normal);
                    (t.is_finite() && t >= 0.).then_some(o + t * d)
                };
                (intersect(other, ray)? - intersect(from, dir)?).dot(axis)
            }
            PlacementHandle::Rotate(_) => {
                let u = basis[(i + 1) % 3] * unit;
                let v = basis[(i + 2) % 3] * unit;
                let det = u.perp_dot(v);
                if det.abs() >= 0.22 {
                    wraps = true;
                    // Invert the actual drawn ellipse. The signed difference
                    // follows world rotation orientation on both sides of it.
                    let angle = |point: Vec2| {
                        let d = point - center;
                        (d.length() > 2. * scale)
                            .then_some((u.perp_dot(d) / det).atan2(d.perp_dot(v) / det))
                    };
                    let delta = angle(at)? - angle(start)?;
                    delta.sin().atan2(delta.cos()).to_degrees()
                } else {
                    // For an edge-on ring the forward arc is a linear slider in the
                    // projected tangent direction. Use the same logical radius at all DPIs.
                    let toward_eye = -self.ray(center.to_array())?.line().1.normalize();
                    let t = axis.cross(toward_eye);
                    let tangent =
                        (basis[0] * t.x + basis[1] * t.y + basis[2] * t.z).normalize_or_zero();
                    ((at - start).dot(tangent) / (69. * scale)).to_degrees()
                }
            }
        };
        amount
            .is_finite()
            .then_some(PlacementMotion { amount, wraps })
    }

    pub fn drag_transform(
        &self,
        handle: PlacementHandle,
        feet: [f32; 3],
        rotation: [f32; 3],
        start: [f32; 2],
        at: [f32; 2],
    ) -> Option<([f32; 3], [f32; 3])> {
        Some(handle.apply(
            feet,
            rotation,
            self.drag_motion(handle, feet, start, at, 1.)?.amount,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Camera, Model, Options};
    use image::RgbaImage;

    fn view(eye: Vec3) -> PlacementView {
        let camera = Mat4::look_at_rh(eye, Vec3::ZERO, Vec3::Y);
        let projection = Mat4::perspective_rh(45_f32.to_radians(), 1., 0.1, 100.);
        PlacementView::new(projection * camera, [400, 400])
    }

    #[test]
    fn projection_and_floor_pick_share_the_fixed_camera_after_moving_skin() {
        let model = Model::builtin("Players/Steve").unwrap();
        let texture = RgbaImage::new(64, 64);
        let camera = Camera::default();
        let options = Options {
            grass: false,
            ..Default::default()
        };
        let scene = Scene::new(&model, &texture, &camera, &options).with_player_transform(
            [5., 8., -2.],
            [5., 0., 20.],
            Some([0.; 3]),
        );
        let target = [0.75, 0., 0.25];
        let size = [500, 300];
        let pixel = scene.project_world(size, target).unwrap();
        let hit = scene.pick_surface(size, pixel).unwrap();
        assert_eq!(hit.normal, [0., 1., 0.]);
        assert!(Vec3::from(hit.position).distance(target.into()) < 0.0001);
        assert!(scene.pick_surface(size, [-1., 0.]).is_none());
        assert!(scene.pick_surface([0, 0], [0., 0.]).is_none());
    }

    #[test]
    fn handles_hit_their_drawn_geometry_and_translation_stays_on_world_axis() {
        let view = view(Vec3::new(3., 2., 5.));
        let gizmo = view.gizmo([0.; 3], 1.);
        for i in 0..3 {
            let [_, end] = gizmo.arrows[i].unwrap();
            assert_eq!(
                gizmo.hit(end, 1., false),
                Some(PlacementHandle::Translate(i))
            );
            let ring_pixel = gizmo.rings[i]
                .iter()
                .find(|&&p| gizmo.hit(p, 1., true) == Some(PlacementHandle::Rotate(i)));
            assert!(ring_pixel.is_some(), "each drawn ring has a selectable arc");
            let from = view.project((AXES[i] * 0.4).to_array()).unwrap();
            let to = view.project((AXES[i] * 1.1).to_array()).unwrap();
            let (feet, rot) = view
                .drag_transform(PlacementHandle::Translate(i), [0.; 3], [22.; 3], from, to)
                .unwrap();
            assert!(Vec3::from(feet).distance(AXES[i] * 0.7) < 1e-4);
            assert_eq!(rot, [22.; 3]);
        }
        assert_eq!(gizmo.hit([0., 0.], 1., true), None);
    }

    #[test]
    fn all_three_grips_stay_distinct_in_front_side_and_diagonal_views() {
        for eye in [
            Vec3::Z,
            -Vec3::Z,
            Vec3::X,
            Vec3::new(1., 0., -1.),
            Vec3::new(0.01, 2., 0.01),
        ] {
            let view = view(eye.normalize() * 5.);
            for scale in [0.5, 1., 2.] {
                let widget = view.gizmo([0.; 3], scale);
                for (axis, arrow) in widget.arrows.iter().enumerate() {
                    let [origin, tip] = arrow.unwrap();
                    assert_eq!(widget.hit(origin, scale, false), None);
                    let label = Vec2::from(tip)
                        + (Vec2::from(tip) - Vec2::from(origin)).normalize() * 8. * scale;
                    assert_eq!(
                        widget.hit(label.to_array(), scale, false),
                        Some(PlacementHandle::Translate(axis)),
                        "axis {axis}, eye {eye:?}"
                    );
                    let grip = widget.grips[axis].unwrap();
                    assert_eq!(
                        widget.hit(grip, scale, true),
                        Some(PlacementHandle::Rotate(axis))
                    );
                    for other in widget.grips[..axis].iter().flatten() {
                        assert!(Vec2::from(grip).distance((*other).into()) > 17. * scale);
                    }
                }
            }
        }
    }

    #[test]
    fn rings_keep_screen_radius_and_signed_angle_as_zoom_and_resolution_change() {
        for distance in [2., 12., 40.] {
            for scale in [0.5, 1., 2.] {
                for eye in [Vec3::new(2., 2., 4.), Vec3::new(-2., -2., -4.)] {
                    let view = view(eye.normalize() * distance);
                    let widget = view.gizmo([0.; 3], scale);
                    let center = Vec2::from(view.project([0.; 3]).unwrap());
                    for (axis, ring) in widget.rings.iter().enumerate() {
                        let radius = ring
                            .iter()
                            .map(|p| Vec2::from(*p).distance(center) / scale)
                            .fold(0., f32::max);
                        assert!((radius - 69.).abs() < 0.1);
                        let theta = view
                            .drag_motion(
                                PlacementHandle::Rotate(axis),
                                [0.; 3],
                                ring[5],
                                ring[23],
                                scale,
                            )
                            .unwrap();
                        assert!(
                            (theta.amount - 90.).abs() < 0.05,
                            "axis {axis}: {}",
                            theta.amount
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn changing_precision_is_continuous_across_the_rotation_seam() {
        let mut state = (0., 0.);
        for (raw, fine, expected) in [
            (170., false, 170.),
            (-170., true, 172.),
            (-70., true, 182.),
            (-60., false, 192.),
        ] {
            state = PlacementMotion {
                amount: raw,
                wraps: true,
            }
            .accumulated(state, fine);
            assert!((state.1 - expected).abs() < 0.001);
        }
        let straight = PlacementMotion {
            amount: 310.,
            wraps: false,
        }
        .accumulated((0., 0.), true);
        assert_eq!(straight, (310., 31.));
    }

    #[test]
    fn edge_on_ring_motion_uses_logical_pixels() {
        let view = view(Vec3::Z * 6.);
        for scale in [0.5, 1., 2.] {
            let widget = view.gizmo([0.; 3], scale);
            let start = Vec2::from(widget.grips[0].unwrap());
            let end = start + Vec2::Y * 69. * scale;
            let angle = view
                .drag_motion(
                    PlacementHandle::Rotate(0),
                    [0.; 3],
                    start.to_array(),
                    end.to_array(),
                    scale,
                )
                .unwrap();
            assert!((angle.amount - 1_f32.to_degrees()).abs() < 0.01);
        }
    }

    #[test]
    fn face_on_rotation_and_end_on_translation_remain_distinct() {
        let view = view(Vec3::Z * 5.);
        let gizmo = view.gizmo([0.; 3], 2.);
        let [pivot, tip] = gizmo.arrows[2].unwrap();
        assert!((Vec2::from(pivot).distance(tip.into()) - 88.).abs() < 0.01);
        assert_eq!(
            gizmo.hit(tip, 2., false),
            Some(PlacementHandle::Translate(2))
        );
        let delta = (Vec2::from(tip) - Vec2::from(pivot)).normalize() * 16.;
        let (feet, _) = view
            .drag_transform(
                PlacementHandle::Translate(2),
                [0.; 3],
                [0.; 3],
                tip,
                (Vec2::from(tip) + delta).to_array(),
            )
            .unwrap();
        assert!(feet[2] > 0. && feet[0] == 0. && feet[1] == 0.);
        let x = view.project([0.4, 0., 0.]).unwrap();
        let y = view.project([0., 0.4, 0.]).unwrap();
        let (feet, rot) = view
            .drag_transform(PlacementHandle::Rotate(2), [0.; 3], [0.; 3], x, y)
            .unwrap();
        assert_eq!(feet, [0.; 3]);
        assert!(Vec3::from(rot).distance(Vec3::new(0., 0., 90.)) < 0.001);
    }
}
