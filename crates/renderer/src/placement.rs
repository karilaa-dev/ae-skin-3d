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

#[derive(Debug, Clone)]
pub struct PlacementGizmo {
    pub arrows: [Option<[[f32; 2]; 2]>; 3],
    pub rings: [Vec<[f32; 2]>; 3],
}

impl PlacementGizmo {
    /// Find the nearest visible shaft or ring segment within a logical 8px,
    /// using the same polylines and dimensions the viewport draws.
    pub fn hit(&self, pixel: [f32; 2], scale: f32, rotation: bool) -> Option<PlacementHandle> {
        let cursor = Vec2::from(pixel);
        let distance = |a: [f32; 2], b: [f32; 2]| {
            let a = Vec2::from(a);
            let ab = Vec2::from(b) - a;
            let t = ((cursor - a).dot(ab) / ab.length_squared().max(1e-8)).clamp(0., 1.);
            cursor.distance(a + t * ab)
        };
        (0..3)
            .filter_map(|i| {
                let d = if rotation {
                    self.rings[i]
                        .windows(2)
                        .map(|s| distance(s[0], s[1]))
                        .reduce(f32::min)?
                } else {
                    let [a, b] = self.arrows[i]?;
                    let shaft = Vec2::from(b) - Vec2::from(a);
                    // The common center is a pivot, not three overlapping buttons.
                    let from = Vec2::from(a) + shaft.normalize_or_zero() * 8. * scale;
                    distance(from.to_array(), b)
                };
                (d <= 8. * scale).then_some((
                    d,
                    if rotation {
                        PlacementHandle::Rotate(i)
                    } else {
                        PlacementHandle::Translate(i)
                    },
                ))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, h)| h)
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
                .ray_hits(from, segment, RayPurpose::Placement)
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

    fn short_axis_direction(axis: usize) -> Vec2 {
        // When looking directly along an axis, its real projection collapses
        // to a dot. A short diagonal grip remains visible and draggable.
        [Vec2::new(-1., -1.), Vec2::new(-1., 1.), Vec2::new(1., 1.)][axis].normalize()
    }

    pub fn gizmo(&self, feet: [f32; 3], scale: f32) -> PlacementGizmo {
        let p = Vec3::from(feet);
        let mut gizmo = PlacementGizmo {
            arrows: [None; 3],
            rings: Default::default(),
        };
        let Some(origin) = self.project_point(p) else {
            return gizmo;
        };
        let unit = self.pixel_size(p) * scale;
        if !unit.is_finite() || unit <= 0. {
            return gizmo;
        }
        for (axis, direction) in AXES.iter().enumerate() {
            if let Some(mut end) = self.project_point(p + *direction * (85. * unit)) {
                if end.distance(origin) < 17. * scale {
                    end = origin + Self::short_axis_direction(axis) * 24. * scale;
                }
                gizmo.arrows[axis] = Some([origin.to_array(), end.to_array()]);
            }
            let u = AXES[(axis + 1) % 3];
            let v = AXES[(axis + 2) % 3];
            let ring = (0..=64)
                .map(|i| {
                    let (sin, cos) = (TAU * (i % 64) as f32 / 64.).sin_cos();
                    self.project((p + (u * cos + v * sin) * (58. * unit)).to_array())
                })
                .collect::<Option<Vec<_>>>();
            gizmo.rings[axis] = ring.unwrap_or_default();
        }
        gizmo
    }

    /// Calculate the new transform from the initial pointer and transform. The
    /// caller can retain this view for the gesture so dragging never moves its
    /// own constraint frame.
    pub fn drag_transform(
        &self,
        handle: PlacementHandle,
        feet: [f32; 3],
        rotation: [f32; 3],
        start_pixel: [f32; 2],
        at_pixel: [f32; 2],
    ) -> Option<([f32; 3], [f32; 3])> {
        let (PlacementHandle::Translate(i) | PlacementHandle::Rotate(i)) = handle;
        let axis = *AXES.get(i)?;
        let p = Vec3::from(feet);
        let origin = self.project_point(p)?;
        let (start, d0) = self.ray(start_pixel)?.line();
        let (at, d1) = self.ray(at_pixel)?.line();
        let start_dir = d0.normalize();
        let motion = Vec2::from(at_pixel) - Vec2::from(start_pixel);
        if motion == Vec2::ZERO {
            return Some((feet, rotation));
        }
        let unit = self.pixel_size(p);
        let intersect = |o: Vec3, d: Vec3, n: Vec3| {
            let denom = d.dot(n);
            if denom.abs() < 1e-7 * d.length() {
                return None;
            }
            let t = (p - o).dot(n) / denom;
            (t >= 0. && t.is_finite()).then_some(o + t * d)
        };
        match handle {
            PlacementHandle::Translate(_) => {
                // Use the most camera-facing plane containing the axis. It is
                // fixed at mouse-down; plane intersections give world units.
                let normal = start_dir - axis * axis.dot(start_dir);
                let delta = if normal.length_squared() < 0.04 {
                    motion.dot(Self::short_axis_direction(i)) * unit
                } else {
                    (intersect(at, d1, normal)? - intersect(start, d0, normal)?).dot(axis)
                };
                let translated = p + axis * delta;
                translated
                    .is_finite()
                    .then_some((translated.to_array(), rotation))
            }
            PlacementHandle::Rotate(_) => {
                let angle = if start_dir.dot(axis).abs() > 0.16 {
                    let a = (intersect(start, d0, axis)? - p).normalize_or_zero();
                    let b = (intersect(at, d1, axis)? - p).normalize_or_zero();
                    if a == Vec3::ZERO || b == Vec3::ZERO {
                        return None;
                    }
                    axis.dot(a.cross(b)).atan2(a.dot(b))
                } else {
                    // An edge-on circle has two world points at the same pixel.
                    // Follow the tangent on its camera-facing half.
                    let tangent = axis.cross(-start_dir).normalize();
                    let projected = (self.project_point(p + tangent * (unit * 20.))? - origin)
                        .normalize_or_zero();
                    motion.dot(projected) / (Vec2::from(start_pixel) - origin).length().max(48.)
                };
                angle
                    .is_finite()
                    .then(|| (feet, rotate_world_axis(rotation, i, angle.to_degrees())))
            }
        }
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
    fn face_on_rotation_and_end_on_translation_remain_distinct() {
        let view = view(Vec3::Z * 5.);
        let gizmo = view.gizmo([0.; 3], 2.);
        let [pivot, tip] = gizmo.arrows[2].unwrap();
        assert!((Vec2::from(pivot).distance(tip.into()) - 48.).abs() < 0.01);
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
