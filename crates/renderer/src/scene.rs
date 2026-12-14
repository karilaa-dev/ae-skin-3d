use crate::{
    Model, Part, WalkPerspective, layers,
    model::Quad,
    world::{RayPurpose, WorldMesh, intersects_box},
};
use glam::{EulerRot, Mat3, Mat4, Quat, Vec2, Vec3};
use image::RgbaImage;
use std::sync::{Arc, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hand {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transparency {
    Off,
    Helmet,
    All,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub lighting: bool,
    pub smooth_lighting: bool,
    pub level: u8,
    pub surroundings: bool,
    pub layers: bool,
    pub fast_layers: bool,
    pub first_person: Option<Hand>,
    /// Interpolated empty-hand attack animation, from zero to one.
    pub hand_swing: f32,
    /// Vertical world FOV in degrees. The first-person hand has a separate HUD projection.
    pub first_person_fov: u8,
    pub background: [f32; 4],
    pub resolution_percent: u16,
    pub grass: bool,
    pub show_mobs: bool,
    pub ghost: bool,
    pub transparency: Transparency,
    pub pixel_scale: f32,
    pub head_scale: f32,
    pub body_width: f32,
    pub layer_parts: u8,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            lighting: true,
            smooth_lighting: true,
            level: 15,
            surroundings: true,
            layers: false,
            fast_layers: true,
            first_person: None,
            hand_swing: 0.,
            first_person_fov: 70,
            background: [135. / 255., 206. / 255., 235. / 255., 1.],
            resolution_percent: 100,
            grass: true,
            show_mobs: true,
            ghost: false,
            transparency: Transparency::Helmet,
            pixel_scale: 1.15,
            head_scale: 1.18,
            body_width: 1.05,
            layer_parts: 63,
        }
    }
}

pub(crate) fn daylight(level: u8) -> f32 {
    let n = level.min(15) as f32 / 15.;
    let c = (n / (4. - 3. * n) + 10. / 255.).min(1.);
    ((1. - (1. - c).powi(4)) * 255.).round() / 255.
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    yaw: f32,
    pitch: f32,
    look: Vec2,
    walk: Option<crate::WalkView>,
    distance: f32,
    offset: Vec2,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            yaw: 0.,
            pitch: 0.,
            look: Vec2::ZERO,
            walk: None,
            distance: 80.,
            offset: Vec2::ZERO,
        }
    }
}

impl Camera {
    pub fn angles(&self) -> [f32; 2] {
        [self.yaw, self.pitch]
    }
    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw = (self.yaw + dx * 0.01) % std::f32::consts::TAU;
        self.pitch = (self.pitch + dy * 0.01) % std::f32::consts::TAU;
    }
    pub fn orbit_drag(&mut self, viewport_width: f32, dx: f32, dy: f32) {
        let radians = (200. / viewport_width.max(1.)).to_radians();
        self.orbit(dx * radians * 100., dy * radians * 100.);
    }

    /// Java Edition's default mouse sensitivity turns 0.15 degrees per mouse count.
    pub fn look_drag(&mut self, dx: f32, dy: f32) {
        turn_head(&mut self.look, dx, dy);
    }

    /// Resolve the saved player's facing and editor mouselook into an upright
    /// Java camera heading for entering a walkthrough.
    pub fn first_person_heading(&self, player_rotation: [f32; 3]) -> [f32; 2] {
        let (sin_yaw, cos_yaw) = self.look.x.sin_cos();
        let (sin_pitch, cos_pitch) = self.look.y.sin_cos();
        let body = orientation(player_rotation);
        let dir = body * Vec3::new(-sin_yaw * cos_pitch, -sin_pitch, cos_yaw * cos_pitch);
        let yaw = if dir.x.hypot(dir.z) < 1e-5 {
            let left = body * Vec3::new(cos_yaw, 0., sin_yaw);
            left.z.atan2(left.x)
        } else {
            (-dir.x).atan2(dir.z)
        };
        [yaw, -dir.y.clamp(-1., 1.).asin()]
    }

    /// Attach the temporary walkthrough pose to a copy of the edit camera.
    pub fn with_walk_view(mut self, view: crate::WalkView) -> Self {
        self.walk = Some(view);
        self
    }

    pub fn set_look(&mut self, yaw: f32, pitch: f32) {
        self.look = Vec2::new(yaw, pitch);
    }

    pub fn reset_look(&mut self) {
        self.look = Vec2::ZERO;
    }

    pub fn reset_scene(&mut self, combined: bool) {
        *self = Self::default();
        if combined {
            self.distance = 100.;
        }
    }

    /// Aim from a world-space direction while keeping the horizon level. At a
    /// vertical pole the player's right axis still gives the view a stable yaw.
    fn face_from(&mut self, direction: Vec3, right: Vec3) {
        let horizontal = direction.x.hypot(direction.z);
        self.pitch = direction.y.atan2(horizontal);
        self.yaw = if horizontal < 1e-5 {
            right.z.atan2(right.x)
        } else {
            (-direction.x).atan2(direction.z)
        };
    }
    pub fn zoom(&mut self, steps: f32) {
        self.distance = (self.distance - 2. * steps).clamp(2., 504.);
    }
    pub fn pan(&mut self, dx: f32, dy: f32) {
        self.offset += Vec2::new(dx, -dy) * (self.distance * 0.0015);
    }
    pub fn snap(&mut self, face: &str) {
        let (yaw, pitch): (f32, f32) = match face.to_ascii_lowercase().as_str() {
            "front" => (0., 0.),
            "back" => (180., 0.),
            "right" => (-90., 0.),
            "left" => (90., 0.),
            "top" => (0., 90.),
            "bottom" => (0., -90.),
            _ => return,
        };
        self.yaw = yaw.to_radians();
        self.pitch = pitch.to_radians();
    }
}

pub(crate) fn turn_head(look: &mut Vec2, dx: f32, dy: f32) {
    let radians = 0.15_f32.to_radians();
    look.x = (look.x + dx * radians) % std::f32::consts::TAU;
    let vertical = std::f32::consts::FRAC_PI_2;
    look.y = (look.y + dy * radians).clamp(-vertical, vertical);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub pixel: [u32; 2],
    pub bounds: [u32; 4],
    pub part: usize,
    pub accessory: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Face {
    pub quad: Quad,
    pub normal: Vec3,
    pub part: usize,
    // Main atlas, accessory atlas, or repeating grass texture.
    pub texture: usize,
    pub solid: bool,
    pub ghost: bool,
    pub shaded: bool,
    pub pick_only: bool,
    pub source_pixel: Option<[u32; 2]>,
    pub masked: bool,
    pub bounds: [u32; 4],
}

#[derive(Clone, Copy)]
enum PickMode {
    Paint { accessory: bool },
    Sample,
}

struct PickMesh<'a> {
    faces: &'a [Face],
    min: Vec3,
    max: Vec3,
}

impl<'a> PickMesh<'a> {
    fn prepare(faces: &'a [Face]) -> Vec<Self> {
        faces
            .chunk_by(|a, b| a.texture == b.texture && a.part == b.part)
            .filter(|mesh| !mesh[0].ghost)
            .map(|faces| {
                let mut min = Vec3::splat(f32::INFINITY);
                let mut max = Vec3::splat(f32::NEG_INFINITY);
                for p in faces.iter().flat_map(|f| f.quad.p) {
                    min = min.min(p);
                    max = max.max(p);
                }
                Self { faces, min, max }
            })
            .collect()
    }
    fn intersects(&self, from: Vec3, dir: Vec3, limit: f32) -> bool {
        intersects_box(self.min, self.max, from, dir, limit)
    }
}

pub(crate) struct PlacedWorld<'a> {
    pub mesh: &'a Arc<WorldMesh>,
    pub ticks: u16,
    pub locked: bool,
}

impl PlacedWorld<'_> {
    fn intersections(
        &self,
        from: Vec3,
        segment: Vec3,
        both_sides: bool,
        show_mobs: bool,
    ) -> impl Iterator<Item = f32> + '_ {
        self.mesh
            .ray_hits(
                from,
                segment,
                if both_sides {
                    RayPurpose::Framing
                } else {
                    RayPurpose::Painting
                },
                show_mobs,
            )
            .map(|(t, _)| t)
    }
}

// A Minecraft block is 16 model pixels. Techne's model Y and Z axes point
// opposite their corresponding Minecraft world axes.
const MODEL_AXES: Vec3 = Vec3::new(1., -1., -1.);
const PIXELS_PER_BLOCK: f32 = 16.;

fn orientation([x, y, z]: [f32; 3]) -> Quat {
    Quat::from_euler(
        EulerRot::ZYX,
        z.to_radians(),
        y.to_radians(),
        x.to_radians(),
    )
}

/// Compose a world-space gizmo rotation with XYZ Euler angles, in degrees.
pub fn rotate_world_axis(rotation: [f32; 3], axis: usize, degrees: f32) -> [f32; 3] {
    if degrees == 0. {
        return rotation;
    }
    let direction = match axis {
        0 => Vec3::X,
        1 => Vec3::Y,
        2 => Vec3::Z,
        _ => return rotation,
    };
    if rotation[axis + 1..].iter().all(|angle| angle % 360. == 0.) {
        // For an aligned world ring keep the other two displayed angles and
        // allow a continuous turn past ±90° in the middle Euler component.
        let mut result = rotation;
        result[axis] += degrees;
        return result;
    }
    let rotated = Quat::from_axis_angle(direction, degrees.to_radians()) * orientation(rotation);
    let (z, y, x) = rotated.to_euler(EulerRot::ZYX);
    [x, y, z].map(f32::to_degrees)
}

pub struct Scene<'a> {
    pub(crate) model: &'a Model,
    pub(crate) image: &'a RgbaImage,
    pub(crate) camera: &'a Camera,
    pub(crate) options: &'a Options,
    pub(crate) world: Option<PlacedWorld<'a>>,
    feet: Vec3,
    rotation: Quat,
    bounds: OnceLock<(Vec3, f32)>,
    fixed_anchor: Option<Vec3>,
    walk_camera_distance: OnceLock<f32>,
    avatar_pose: OnceLock<crate::avatar::AvatarPose>,
    pub(crate) accessory: Option<(&'a Model, &'a RgbaImage, f32)>,
}

fn translation(x: f32, y: f32, z: f32) -> Mat4 {
    Mat4::from_translation(Vec3::new(x, y, z))
}
fn rx(degrees: f32) -> Mat4 {
    Mat4::from_rotation_x(degrees.to_radians())
}
fn ry(degrees: f32) -> Mat4 {
    Mat4::from_rotation_y(degrees.to_radians())
}
fn rz(degrees: f32) -> Mat4 {
    Mat4::from_rotation_z(degrees.to_radians())
}

fn hand_pose(hand: Hand, attack: f32) -> Mat4 {
    let s = if hand == Hand::Right { 1. } else { -1. };
    // FirstPersonHandsAndItemsRenderer.renderPlayerArm, with an empty hand.
    let attack = attack.clamp(0., 1.);
    let phase = attack * std::f32::consts::PI;
    let root_phase = attack.sqrt() * std::f32::consts::PI;
    let arc = root_phase.sin();
    translation(
        s * (0.64000005 - 0.3 * arc) * 16.,
        (-0.6 + 0.4 * (root_phase * 2.).sin()) * 16.,
        (-0.71999997 - 0.4 * phase.sin()) * 16.,
    ) * ry(s * 45.)
        * ry(s * arc * 70.)
        * rz(s * (phase * attack).sin() * -20.)
        * translation(-16. * s, 3.6 * 16., 3.5 * 16.)
        * rz(s * 120.)
        * rx(200.)
        * ry(s * -135.)
        * translation(s * 5.6 * 16., 0., 0.)
        * translation(s * -5., 2., 0.)
        * Mat4::from_rotation_z(s * 0.1)
}

fn accessory_pose(model: &Model, part: &Part, spread: f32) -> Mat4 {
    if model.id == "Items/Elytra" {
        let right = part.kind == "RightArm";
        let roll = 15. + 75. * spread;
        translation(if right { 5. } else { -5. }, 0., 2.)
            * rz(if right { -roll } else { roll })
            * rx(15. + 5. * spread)
            * translation(if right { 4. } else { 0. }, 0., 0.)
    } else {
        translation(0., 0., 2.) * rx(6.) * ry(180.)
    }
}

impl<'a> Scene<'a> {
    pub fn new(
        model: &'a Model,
        image: &'a RgbaImage,
        camera: &'a Camera,
        options: &'a Options,
    ) -> Self {
        Self {
            model,
            image,
            camera,
            options,
            accessory: None,
            world: None,
            feet: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            bounds: OnceLock::new(),
            fixed_anchor: None,
            walk_camera_distance: OnceLock::new(),
            avatar_pose: OnceLock::new(),
        }
    }

    /// Place the model's feet at a Minecraft block coordinate. The editor's
    /// orbit target follows the model so painting and camera controls stay local.
    pub fn with_world(
        mut self,
        mesh: &'a Arc<WorldMesh>,
        feet: [f32; 3],
        ticks: u16,
        locked: bool,
    ) -> Self {
        self.feet = Vec3::from_array(feet);
        self.walk_camera_distance.take();
        self.world = Some(PlacedWorld {
            mesh,
            ticks,
            locked,
        });
        self
    }

    /// Set absolute block coordinates and right-handed Euler angles in degrees.
    /// Rotate X, then Y, then Z about the feet. During placement, retain the
    /// anchor captured from the starting scene so only the player moves.
    pub fn with_player_transform(
        mut self,
        feet: [f32; 3],
        rotation: [f32; 3],
        camera_anchor: Option<[f32; 3]>,
    ) -> Self {
        self.feet = Vec3::from_array(feet);
        self.rotation = orientation(rotation);
        self.fixed_anchor = camera_anchor.map(Vec3::from_array);
        self
    }

    pub fn with_camera(mut self, camera: &'a Camera) -> Self {
        self.camera = camera;
        self.avatar_pose.take();
        self.walk_camera_distance.take();
        self.bounds.take();
        self
    }

    /// The orbit anchor to preserve while manipulating the player in the viewport.
    pub fn camera_anchor(&self) -> [f32; 3] {
        if let Some(walk) = self.camera.walk {
            return walk.feet.map(|v| v as f32);
        }
        if let Some(anchor) = self.fixed_anchor {
            return anchor.to_array();
        }
        if self.rotation == Quat::IDENTITY || self.hand().is_some() {
            return self.feet.to_array();
        }
        let (center, ground) = self.bounds();
        let upright = (center - Vec3::Y * ground) * MODEL_AXES / PIXELS_PER_BLOCK;
        (self.feet + (self.rotation * upright - upright)).to_array()
    }

    pub(crate) fn player_eye(&self) -> Vec3 {
        if let Some(walk) = self.camera.walk {
            return Vec3::from_array(walk.feet.map(|n| n as f32)) + Vec3::Y * walk.eye_height;
        }
        self.feet + self.rotation * (Vec3::Y * 1.62)
    }

    pub fn with_accessory(mut self, model: &'a Model, image: &'a RgbaImage, spread: f32) -> Self {
        self.accessory = Some((model, image, spread.clamp(0., 1.)));
        self.bounds.take();
        self
    }

    pub(crate) fn hand(&self) -> Option<Hand> {
        if self
            .camera
            .walk
            .is_some_and(|walk| walk.perspective != WalkPerspective::FirstPerson)
        {
            return None;
        }
        self.options.first_person.filter(|_| {
            self.model
                .supports_first_person(self.image.dimensions().into())
        })
    }

    fn objects(&self) -> impl Iterator<Item = (&Model, &RgbaImage, Option<f32>)> {
        std::iter::once((self.model, self.image, None)).chain(
            self.accessory
                .filter(|_| self.hand().is_none())
                .map(|(m, i, s)| (m, i, Some(s))),
        )
    }

    fn pose(&self, model: &Model, part: &Part, spread: Option<f32>) -> Option<Mat4> {
        if let Some(walk) = self.camera.walk
            && walk.perspective != WalkPerspective::FirstPerson
        {
            let avatar = self.avatar_pose.get_or_init(|| {
                crate::avatar::AvatarPose::new(
                    walk,
                    self.options.first_person.unwrap_or(Hand::Right),
                    self.options.hand_swing,
                )
            });
            return Some(match spread {
                Some(s) => avatar.accessory(accessory_pose(model, part, s)),
                None => avatar.part(part),
            });
        }
        if let Some(s) = spread {
            return Some(accessory_pose(model, part, s));
        }
        if let Some(hand) = self.hand() {
            let enabled = match hand {
                Hand::Left => matches!(part.kind.as_str(), "LeftArm" | "LeftArmArmor"),
                Hand::Right => matches!(part.kind.as_str(), "RightArm" | "RightArmArmor"),
            };
            return enabled.then(|| hand_pose(hand, self.options.hand_swing));
        }
        Some(part.pose)
    }

    fn bounds(&self) -> (Vec3, f32) {
        *self.bounds.get_or_init(|| self.compute_bounds())
    }

    fn compute_bounds(&self) -> (Vec3, f32) {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        let mut ground = f32::NEG_INFINITY;
        for (model, _, spread) in self.objects() {
            for part in &model.parts {
                if let Some(pose) = self.pose(model, part, spread) {
                    for v in part.faces.iter().flat_map(|f| f.p) {
                        let p = pose.transform_point3(v);
                        ground = ground.max(p.y);
                        if part.visible {
                            min = min.min(p);
                            max = max.max(p);
                        }
                    }
                }
            }
        }
        (
            if min.is_finite() {
                (min + max) * 0.5
            } else {
                Vec3::ZERO
            },
            if min.is_finite() { ground } else { 0. },
        )
    }

    /// Frame a newly placed player once, leaving subsequent orbit and zoom free.
    pub fn placement_camera(&self, combined: bool) -> Camera {
        let mut camera = Camera::default();
        camera.reset_scene(combined);
        if self.hand().is_some() {
            return camera;
        }
        camera.face_from(self.rotation * Vec3::Z, self.rotation * Vec3::X);
        let Some(world) = &self.world else {
            return camera;
        };

        let (center, ground) = self.bounds();
        let target = self.feet
            + self.rotation * ((center - Vec3::Y * ground) * MODEL_AXES / PIXELS_PER_BLOCK);
        let desired = camera.distance / 16.;
        let margin = 0.2;
        let reach = desired + margin;
        let half_height = (ground - center.y).max(0.) / PIXELS_PER_BLOCK;
        // At 45° vertical FOV this leaves room for the model and its depth.
        // Prefer moving closer on the front axis when the full player still fits.
        let full_view = (half_height / 22.5_f32.to_radians().tan() + 0.6).min(desired);
        let sample = self.rotation * Vec3::new(0.24, 0.6, 0.) * half_height.min(1.);
        let front = self.rotation * Vec3::Z;
        let horizontal = Vec3::Y.cross(front);
        let right = if horizontal.length() < 1e-5 {
            self.rotation * Vec3::X
        } else {
            horizontal.normalize()
        };
        let up = front.cross(right);
        let mut best = -1.;
        // Search outward from the face normal. A rolled skin may face into
        // the ground or a wall, so try directions around the full front cone.
        let diag = std::f32::consts::FRAC_1_SQRT_2;
        for angle in [0.0_f32, 15., 30., 45., 55., 65.] {
            let (sin, cos) = angle.to_radians().sin_cos();
            for (x, y) in [
                (0., 1.),
                (-1., 0.),
                (1., 0.),
                (0., -1.),
                (-diag, diag),
                (diag, diag),
                (-diag, -diag),
                (diag, -diag),
            ] {
                let direction = front * cos + (right * x + up * y) * sin;
                let eye = target + direction * reach;
                let view_right = Vec3::Y.cross(direction).try_normalize().unwrap_or(right);
                let side = view_right * 0.4;
                let top = direction.cross(view_right) * 0.3;
                let mut clearance = desired;
                // Check the torso and the space around the camera's near plane.
                // A clear center ray alone can put the lower viewport underground.
                for (from, to) in [
                    (target, eye),
                    (target + sample, eye),
                    (target - sample, eye),
                    (target, eye + side + top),
                    (target, eye + side - top),
                    (target, eye - side + top),
                    (target, eye - side - top),
                ] {
                    if let Some(t) = world
                        .intersections(from, to - from, true, self.options.show_mobs)
                        .reduce(f32::min)
                    {
                        clearance = clearance.min((reach * t - margin).max(0.));
                        if clearance <= best {
                            break;
                        }
                    }
                }
                if clearance > best {
                    best = clearance;
                    camera.face_from(direction, right);
                    camera.distance = (best * PIXELS_PER_BLOCK).max(2.);
                    if best >= full_view {
                        return camera;
                    }
                }
                if angle == 0. {
                    break;
                }
            }
        }
        camera
    }

    pub(crate) fn view(&self) -> Mat4 {
        if self.hand().is_some() {
            return Mat4::IDENTITY;
        }
        if let Some(walk) = self.camera.walk {
            let (yaw, pitch) = if walk.perspective == WalkPerspective::InFront {
                (walk.yaw + std::f32::consts::PI, -walk.pitch)
            } else {
                (walk.yaw, walk.pitch)
            };
            let distance = *self.walk_camera_distance.get_or_init(|| {
                // Camera.getMaxZoom probes the eight corners of a 0.2-block box.
                let Some(world) = &self.world else { return 4. };
                let (sy, cy) = yaw.sin_cos();
                let (sp, cp) = pitch.sin_cos();
                let behind = Vec3::new(sy * cp, sp, -cy * cp);
                let eye = self.player_eye();
                let mut distance = 4.;
                for i in 0..8 {
                    let offset =
                        Vec3::new((i & 1) as f32, ((i >> 1) & 1) as f32, ((i >> 2) & 1) as f32)
                            * 0.2
                            - Vec3::splat(0.1);
                    let segment = behind * distance;
                    if let Some(t) = world
                        .intersections(eye + offset, segment, true, self.options.show_mobs)
                        .reduce(f32::min)
                    {
                        distance = distance.min((segment * t + offset).length());
                    }
                }
                distance
            });
            return translation(0., 0., -distance * PIXELS_PER_BLOCK)
                * Mat4::from_rotation_x(pitch)
                * Mat4::from_rotation_y(std::f32::consts::PI + yaw)
                * translation(0., -walk.eye_height * PIXELS_PER_BLOCK, 0.)
                * Mat4::from_scale(MODEL_AXES)
                * translation(0., -self.bounds().1, 0.);
        }
        let c = self.camera;
        translation(c.offset.x, c.offset.y, -c.distance)
            * Mat4::from_rotation_x(std::f32::consts::PI + c.pitch)
            * Mat4::from_rotation_y(-c.yaw)
            * Mat4::from_translation(-self.bounds().0)
    }

    pub(crate) fn model_from_world(&self) -> Mat4 {
        if self.hand().is_some() {
            let (look, body) = self
                .camera
                .walk
                .map_or((self.camera.look, self.rotation), |walk| {
                    (Vec2::new(walk.yaw, walk.pitch), Quat::IDENTITY)
                });
            return Mat4::from_scale(Vec3::splat(16.))
                * Mat4::from_rotation_x(look.y)
                * Mat4::from_rotation_y(std::f32::consts::PI + look.x)
                * Mat4::from_quat(body.conjugate())
                * Mat4::from_translation(-self.player_eye());
        }
        let (_, ground) = self.bounds();
        translation(0., ground, 0.)
            * Mat4::from_scale(MODEL_AXES * PIXELS_PER_BLOCK)
            * Mat4::from_translation(-Vec3::from_array(self.camera_anchor()))
    }

    /// Entity shaders receive world-space normals independently of the view
    /// matrix. The hand is authored in eye space, so undo the current look.
    pub(crate) fn normal_to_world(&self) -> Mat3 {
        (Mat3::from_mat4(self.model_from_world()) / PIXELS_PER_BLOCK).transpose()
    }

    pub(crate) fn world_to_clip(&self, size: [u32; 2]) -> Mat4 {
        self.world_projection(size) * self.view() * self.model_from_world()
    }

    pub(crate) fn world_projection(&self, size: [u32; 2]) -> Mat4 {
        self.sky_projection(size) * self.view_bob()
    }

    pub(crate) fn sky_projection(&self, size: [u32; 2]) -> Mat4 {
        let fov = f32::from(self.options.first_person_fov.clamp(30, 110));
        self.projection(
            size,
            fov * self.camera.walk.map_or(1., |walk| walk.fov_multiplier),
        )
    }

    fn projection(&self, [w, h]: [u32; 2], first_person_fov: f32) -> Mat4 {
        let (fov, near): (f32, f32) = if self.camera.walk.is_some() || self.hand().is_some() {
            (first_person_fov, 0.8)
        } else {
            (45., 8.)
        };
        Mat4::perspective_rh(
            fov.to_radians(),
            w.max(1) as f32 / h.max(1) as f32,
            near,
            if self.world.is_some() {
                16. * 160.
            } else {
                512.
            },
        )
    }

    fn view_bob(&self) -> Mat4 {
        let Some(walk) = self.camera.walk else {
            return Mat4::IDENTITY;
        };
        // GameRenderer.bobView translates in blocks before rotating the view.
        let (sin, cos) = walk.bob_phase.sin_cos();
        let bob = walk.bob_amplitude;
        translation(
            sin * bob * 0.5 * PIXELS_PER_BLOCK,
            -(cos * bob).abs() * PIXELS_PER_BLOCK,
            0.,
        ) * rz(sin * bob * 3.)
            * rx(((walk.bob_phase - 0.2).cos() * bob).abs() * 5.)
    }

    pub(crate) fn vp(&self, size: [u32; 2]) -> Mat4 {
        // Camera.calculateHudFov and GameRenderer use 70 degrees for the idle hand.
        // Skin rendering and picking share this projection at every world FOV.
        if self.camera.walk.is_some() && self.hand().is_none() {
            self.world_projection(size) * self.view()
        } else {
            self.projection(size, 70.) * self.view_bob() * self.view()
        }
    }

    pub(crate) fn faces(&self) -> Vec<Face> {
        let mut faces = Vec::new();
        let hand = self.hand();
        let anchor = Vec3::from_array(self.camera_anchor());
        if self.world.is_none() && self.options.grass {
            // Keep the classic grass at world Y=0 and its texture aligned when
            // orbiting a player who moved away from the original origin.
            let y = if hand.is_some() {
                -0.25 / PIXELS_PER_BLOCK
            } else {
                self.bounds().1 + anchor.y * PIXELS_PER_BLOCK + 0.25
            };
            let grass_uv = Vec2::new(anchor.x, -anchor.z).fract();
            faces.push(Face {
                quad: Quad {
                    p: [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]].map(|[x, z]| {
                        if hand.is_some() {
                            // First-person grass uses block coordinates and the world's FOV.
                            Vec3::new(anchor.x + 32. * x, y, anchor.z - 32. * z)
                        } else {
                            Vec3::new(512. * x, y, 512. * z)
                        }
                    }),
                    uv: [
                        [0., 0.],
                        [63.99995, 0.],
                        [63.99995, 63.99995],
                        [0., 63.99995],
                    ]
                    .map(|uv| Vec2::from_array(uv) + grass_uv),
                },
                normal: Vec3::NEG_Y,
                part: 0,
                texture: 2,
                solid: true,
                ghost: false,
                shaded: false,
                pick_only: false,
                source_pixel: None,
                masked: false,
                bounds: [0; 4],
            });
        }
        let player_start = faces.len();
        for (texture, (model, image, spread)) in self.objects().enumerate() {
            let dims = [image.width(), image.height()];
            for (index, part) in model.parts.iter().enumerate() {
                if !part.visible && !self.options.ghost {
                    continue;
                }
                let Some(pose) = self.pose(model, part, spread) else {
                    continue;
                };
                let solid = match self.options.transparency {
                    Transparency::Off => true,
                    Transparency::Helmet => part.solid,
                    Transparency::All => false,
                };
                let aspect_matches = dims[0] as u64 * model.texture_size[1] as u64
                    == dims[1] as u64 * model.texture_size[0] as u64;
                let prototype = Face {
                    quad: part.faces[0],
                    normal: Vec3::ZERO,
                    part: index,
                    texture,
                    solid,
                    ghost: !part.visible,
                    shaded: self.options.lighting
                        && aspect_matches
                        && (self.world.is_some()
                            || model.is_player()
                            || model.id == "Players/Cape"
                            || model.id == "Items/Elytra"),
                    pick_only: false,
                    source_pixel: None,
                    masked: false,
                    bounds: [0; 4],
                };
                let use_layers = texture == 0
                    && model.is_player()
                    && aspect_matches
                    && self.options.layers
                    && layers::enabled(part, self.options)
                    && image.width() != 0
                    && image.height() != 0;
                if use_layers {
                    // Keep the voxel mesh in its rest pose while the limbs animate.
                    // Rebuilding pixel adjacency on each frame is expensive on HD skins.
                    let animated = self.avatar_pose.get().is_some();
                    let start = faces.len();
                    layers::append(
                        part,
                        if animated { part.pose } else { pose },
                        image,
                        self.options,
                        hand.is_some(),
                        prototype,
                        &mut faces,
                    );
                    if animated {
                        let transform = pose * part.pose.inverse();
                        for face in &mut faces[start..] {
                            face.quad = face.quad.transformed(transform);
                            face.normal = transform.transform_vector3(face.normal);
                        }
                    }
                }
                for quad in &part.faces {
                    faces.push(Face {
                        quad: quad.transformed(pose),
                        normal: pose.transform_vector3(quad.normal()),
                        bounds: quad.bounds(dims),
                        pick_only: use_layers,
                        ..prototype
                    });
                }
            }
        }
        let (feet, rotation) = self.camera.walk.map_or((self.feet, self.rotation), |walk| {
            (
                Vec3::from_array(walk.feet.map(|v| v as f32)),
                Quat::from_rotation_y(-walk.body_yaw),
            )
        });
        let shift = (feet - anchor) * MODEL_AXES * PIXELS_PER_BLOCK;
        if hand.is_none()
            && (self.camera.walk.is_some() || shift != Vec3::ZERO || rotation != Quat::IDENTITY)
        {
            let ground = self.bounds().1;
            // LivingEntityRenderer places the animated model at a fixed root.
            // Using the lowest moving foot as the anchor would lift the torso on each step.
            let (rest_ground, scale, crouch_drop) =
                self.camera.walk.map_or((ground, 1., 0.), |walk| {
                    (
                        1.501 * PIXELS_PER_BLOCK,
                        0.9375,
                        if walk.crouching { 2. } else { 0. },
                    )
                });
            let axes = Mat4::from_scale(MODEL_AXES);
            let rotate = axes * Mat4::from_quat(rotation) * axes;
            let transform = Mat4::from_translation(Vec3::Y * (ground + crouch_drop) + shift)
                * rotate
                * Mat4::from_scale(Vec3::splat(scale))
                * Mat4::from_translation(Vec3::NEG_Y * rest_ground);
            // Part-local layer geometry is cached; apply the placement to the
            // emitted geometry so editing a transform also moves cached voxels.
            for face in &mut faces[player_start..] {
                face.quad = face.quad.transformed(transform);
                face.normal = rotate.transform_vector3(face.normal);
            }
        }
        faces
    }

    pub(crate) fn transparent_mesh(&self, face: &Face) -> bool {
        if face.ghost {
            return true;
        }
        if face.solid || face.texture == 2 {
            return false;
        }
        let (model, image) = if face.texture == 0 {
            (self.model, self.image)
        } else {
            let (model, image, _) = self
                .accessory
                .expect("Accessory geometry requires an atlas");
            (model, image)
        };
        let part = &model.parts[face.part];
        if face.masked {
            return part
                .layer_cache
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .mixed_alpha;
        }
        let size = [image.width(), image.height()];
        part.faces.iter().any(|f| {
            let [x0, y0, x1, y1] = f.bounds(size);
            (y0..y1).any(|y| {
                let offset = y as usize * image.width() as usize;
                image.as_raw()[(offset + x0 as usize) * 4..(offset + x1 as usize) * 4]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[3] != 255)
            })
        })
    }

    pub fn pick(&self, size: [u32; 2], xy: [f32; 2]) -> Option<Hit> {
        self.pick_target(size, xy, false)
    }

    pub fn pick_target(
        &self,
        size: [u32; 2],
        xy: [f32; 2],
        editing_accessory: bool,
    ) -> Option<Hit> {
        self.pick_at(
            size,
            xy,
            PickMode::Paint {
                accessory: editing_accessory,
            },
        )
    }

    /// Sample the top visible skin or accessory texel before lighting. Empty
    /// painting surfaces (e.g. the sleeve above a bare arm) do not block it.
    pub fn sample_color(&self, size: [u32; 2], xy: [f32; 2]) -> Option<[u8; 4]> {
        let hit = self.pick_at(size, xy, PickMode::Sample)?;
        let image = if hit.accessory {
            self.accessory?.1
        } else {
            self.image
        };
        let [x, y] = hit.pixel;
        let pixel = image.get_pixel(x, y);
        (pixel[3] != 0).then_some(pixel.0)
    }

    fn pick_at(&self, size: [u32; 2], xy: [f32; 2], mode: PickMode) -> Option<Hit> {
        let faces = self.faces();
        self.pick_ray(
            size,
            xy,
            self.vp(size).inverse(),
            &PickMesh::prepare(&faces),
            self.pick_transform(),
            mode,
        )
    }

    /// Samples the entire screen-space stroke using the same posed geometry.
    pub fn pick_path(
        &self,
        size: [u32; 2],
        from: [f32; 2],
        to: [f32; 2],
        editing_accessory: bool,
    ) -> Vec<Option<Hit>> {
        let inv = self.vp(size).inverse();
        let transform = self.pick_transform();
        let faces = self.faces();
        let meshes = PickMesh::prepare(&faces);
        let from = Vec2::from_array(from);
        let to = Vec2::from_array(to);
        let steps = (to - from).abs().max_element().ceil() as usize;
        let mut hits = Vec::new();
        for i in 0..=steps {
            let xy = from.lerp(to, i as f32 / steps.max(1) as f32);
            let hit = self.pick_ray(
                size,
                xy.to_array(),
                inv,
                &meshes,
                transform,
                PickMode::Paint {
                    accessory: editing_accessory,
                },
            );
            if hits.last() != Some(&hit) {
                hits.push(hit);
            }
        }
        hits
    }

    fn pick_transform(&self) -> Option<Mat4> {
        self.world
            .as_ref()
            .filter(|_| self.hand().is_none())
            .map(|_| self.model_from_world().inverse())
    }

    fn pick_ray(
        &self,
        [w, h]: [u32; 2],
        [x, y]: [f32; 2],
        inv: Mat4,
        meshes: &[PickMesh<'_>],
        world_transform: Option<Mat4>,
        mode: PickMode,
    ) -> Option<Hit> {
        if w == 0 || h == 0 || x < 0. || y < 0. || x >= w as f32 || y >= h as f32 {
            return None;
        }
        let ndc = Vec2::new(2. * x / w as f32 - 1., 1. - 2. * y / h as f32);
        let start = inv.project_point3(ndc.extend(0.));
        let ray = inv.project_point3(ndc.extend(1.)) - start;
        let mut nearest = ray.length();
        let dir = ray / nearest;
        let mut selected = None;
        for mesh in meshes {
            if !mesh.intersects(start, dir, nearest) {
                continue;
            }
            if mesh.faces[0].texture == 2 {
                // The classic ground is a top-facing rectangle; its box
                // intersection already restricts the hit to the finite quad.
                if self.hand().is_none() && dir.y > 0. {
                    nearest = (mesh.min.y - start.y) / dir.y;
                    selected = None;
                }
                continue;
            }
            let accessory = mesh.faces[0].texture == 1;
            let editable =
                matches!(mode, PickMode::Paint { accessory: target } if target == accessory);
            let img = if accessory {
                self.accessory?.1
            } else {
                self.image
            };
            if img.width() == 0 || img.height() == 0 {
                continue;
            }
            let mut surface = None;
            let mut fallback = None;
            let mut surface_t = nearest;
            let mut fallback_t = nearest;
            for face in mesh.faces {
                if face.pick_only && matches!(mode, PickMode::Sample) {
                    continue;
                }
                for [a, b, c] in [[0, 1, 2], [2, 3, 0]] {
                    let q = &face.quad;
                    let e1 = q.p[b] - q.p[a];
                    let e2 = q.p[c] - q.p[a];
                    let p = dir.cross(e2);
                    let det = e1.dot(p);
                    if det.abs() < 1e-7 || (face.masked && det < 0.) {
                        continue;
                    }
                    let from = start - q.p[a];
                    let u = from.dot(p) / det;
                    let cross = from.cross(e1);
                    let v = dir.dot(cross) / det;
                    let t = e2.dot(cross) / det;
                    let cutoff = if face.pick_only {
                        &mut fallback_t
                    } else {
                        &mut surface_t
                    };
                    if t < 0. || t >= *cutoff || u < 0. || v < 0. || u + v > 1. {
                        continue;
                    }
                    let pixel = face.source_pixel.unwrap_or_else(|| {
                        let uv = (1. - u - v) * q.uv[a] + u * q.uv[b] + v * q.uv[c];
                        [
                            (uv.x * img.width() as f32) as u32,
                            (uv.y * img.height() as f32) as u32,
                        ]
                    });
                    let pixel = [
                        pixel[0].min(img.width() - 1),
                        pixel[1].min(img.height() - 1),
                    ];
                    if (face.masked || !editable)
                        && !face.solid
                        && img.get_pixel(pixel[0], pixel[1])[3] == 0
                    {
                        continue;
                    }
                    let hit = Hit {
                        pixel,
                        bounds: face.bounds,
                        part: face.part,
                        accessory,
                    };
                    *cutoff = t;
                    if face.pick_only {
                        fallback = Some(hit);
                    } else {
                        surface = Some(hit);
                    }
                }
            }
            // Raised walls win over this same part's flat editing surface.
            // The latter lets a user paint a new voxel on a currently empty layer.
            if let Some(hit) = surface {
                nearest = surface_t;
                selected = Some(hit);
            } else if let Some(hit) = fallback {
                nearest = fallback_t;
                selected = Some(hit);
            }
        }
        let hit = selected?;
        if let PickMode::Paint { accessory } = mode
            && accessory != hit.accessory
        {
            return None;
        }
        if let (Some(world), Some(transform)) = (&self.world, world_transform)
            && world
                .intersections(
                    transform.transform_point3(start),
                    transform.transform_vector3(dir * nearest),
                    false,
                    self.options.show_mobs,
                )
                .next()
                .is_some()
        {
            return None;
        }
        Some(hit)
    }
}

#[cfg(test)]
mod tests {
    use super::daylight;
    use super::{Camera, Hand, Options, Scene, hand_pose};
    use crate::Model;
    use glam::Vec3;
    use image::{Rgba, RgbaImage};

    #[test]
    fn first_person_requires_the_players_texture_aspect_after_a_resize() {
        let camera = Camera::default();
        let options = Options {
            first_person: Some(Hand::Right),
            ..Default::default()
        };
        for (model, size, supported) in [
            ("Players/Steve", [64, 48], false),
            ("Players/Steve", [128, 128], true),
            ("Players/Steve (Minimal)", [128, 64], true),
            ("Mobs/Pig", [64, 32], false),
        ] {
            let model = Model::builtin(model).unwrap();
            let image = RgbaImage::new(size[0], size[1]);
            assert_eq!(model.supports_first_person(size), supported);
            assert_eq!(
                Scene::new(&model, &image, &camera, &options)
                    .hand()
                    .is_some(),
                supported
            );
        }
    }

    #[test]
    fn sampling_looks_through_empty_outer_layers_without_changing_paint_hits() {
        let model = Model::builtin("Players/Steve").unwrap();
        let camera = Camera::default();
        let size = [400, 400];
        let at = [200., 200.];
        let mut image = RgbaImage::new(64, 64);
        let color = [38, 82, 190, 255];
        for y in 20..32 {
            for x in 20..28 {
                image.put_pixel(x, y, Rgba(color));
            }
        }
        for layers in [false, true] {
            let options = Options {
                layers,
                ..Default::default()
            };
            let scene = Scene::new(&model, &image, &camera, &options);
            let paint = scene.pick(size, at).unwrap();
            assert_eq!(model.parts[paint.part].kind, "ChestArmor");
            assert_eq!(scene.sample_color(size, at), Some(color));
            assert_eq!(scene.sample_color(size, [2., 2.]), None);
            assert_eq!(scene.sample_color(size, [10., 395.]), None);
            let mut jacket = image.clone();
            let outer = [215, 17, 19, 128];
            for y in 36..48 {
                for x in 20..28 {
                    jacket.put_pixel(x, y, Rgba(outer));
                }
            }
            assert_eq!(
                Scene::new(&model, &jacket, &camera, &options).sample_color(size, at),
                Some(outer)
            );
        }
    }

    #[test]
    fn first_person_look_and_world_fov_leave_hand_picking_and_orbit_independent() {
        let model = Model::builtin("Players/Steve").unwrap();
        let texture = model.default_texture().unwrap();
        let mut camera = Camera::default();
        camera.snap("back");
        let orbit = camera.angles();
        let mut options = Options {
            first_person: Some(Hand::Right),
            ..Default::default()
        };
        let size = [400, 400];
        let initial = Scene::new(&model, &texture, &camera, &options);
        let hand = initial.vp(size);
        let hits = initial.pick_path(size, [100., 385.], [380., 385.], false);
        assert!(hits.iter().any(Option::is_some));
        let eye = initial.player_eye();
        assert!(
            initial
                .world_to_clip(size)
                .project_point3(eye + Vec3::Z * 2.)
                .truncate()
                .length()
                < 1e-5
        );
        let normal_scale = initial.world_projection(size).y_axis.y;

        camera.look_drag(-600., 0.);
        options.first_person_fov = 110;
        let turned = Scene::new(&model, &texture, &camera, &options);
        assert!(
            turned
                .world_to_clip(size)
                .project_point3(eye + Vec3::X * 2.)
                .truncate()
                .length()
                < 1e-5
        );
        assert!(turned.world_projection(size).y_axis.y < normal_scale);
        assert_eq!(turned.vp(size), hand);
        assert_eq!(
            turned.pick_path(size, [100., 385.], [380., 385.], false),
            hits
        );

        camera.look_drag(0., 100_000.);
        let down = Scene::new(&model, &texture, &camera, &options);
        assert!(
            down.world_to_clip(size)
                .project_point3(eye - Vec3::Y)
                .truncate()
                .length()
                < 1e-5
        );
        camera.reset_look();
        assert_eq!(camera.angles(), orbit);
        options.first_person_fov = 30;
        let reset = Scene::new(&model, &texture, &camera, &options);
        assert!(
            reset
                .world_to_clip(size)
                .project_point3(eye + Vec3::Z * 2.)
                .truncate()
                .length()
                < 1e-5
        );
        assert!(reset.world_projection(size).y_axis.y > normal_scale);
    }

    #[test]
    fn default_framing_faces_the_rotated_skin_including_at_vertical_poles() {
        let model = Model::builtin("Players/Steve").unwrap();
        let image = model.default_texture().unwrap();
        let mut manual = Camera::default();
        manual.orbit(127., -64.);
        manual.pan(100., -52.);
        let options = Options::default();
        let world = std::sync::Arc::new(crate::WorldMesh::superflat());
        let feet = [8.5, 40., -3.];
        for angles in [
            [0., 0., 0.],
            [0., 180., 0.],
            [0., 90., 0.],
            [65., 0., 0.],
            [0., 0., 75.],
            [90., 32., 0.],
            [-90., -66., 0.],
            [31., -24., 72.],
        ] {
            let pose = super::orientation(angles);
            let scene = Scene::new(&model, &image, &manual, &options)
                .with_world(&world, feet, 6000, true)
                .with_player_transform(feet, angles, None);
            let front_camera = scene.placement_camera(false);
            let (center, ground) = scene.bounds();
            let model_center =
                (center - Vec3::Y * ground) * super::MODEL_AXES / super::PIXELS_PER_BLOCK;
            let scene = scene.with_camera(&front_camera);
            let view = scene.view() * scene.model_from_world();
            let viewed_front = view.transform_vector3(pose * Vec3::Z).normalize();
            assert!(
                viewed_front.distance(Vec3::Z) < 1e-5,
                "{angles:?}: {viewed_front:?}"
            );
            let target = view.transform_point3(Vec3::from_array(feet) + pose * model_center);
            assert!(target.truncate().length() < 0.001, "{angles:?}: {target:?}");
            let up = view.transform_vector3(Vec3::Y).normalize();
            assert!(up.x.abs() < 1e-5 && up.y >= -1e-5, "{angles:?}: {up:?}");
        }
        assert_ne!(manual, Camera::default());
    }

    #[test]
    fn downward_facing_grounded_player_uses_the_nearest_open_front_angle() {
        let model = Model::builtin("Players/Steve").unwrap();
        let image = model.default_texture().unwrap();
        let camera = Camera::default();
        let options = Options::default();
        let world = std::sync::Arc::new(crate::WorldMesh::superflat());
        let angles = [22., -90., 30.];
        let scene = Scene::new(&model, &image, &camera, &options)
            .with_world(&world, world.spawn(), 6000, true)
            .with_player_transform(world.spawn(), angles, None);
        let front_camera = scene.placement_camera(false);
        let scene = scene.with_camera(&front_camera);
        let view = scene.view() * scene.model_from_world();
        let front = view
            .transform_vector3(super::orientation(angles) * Vec3::Z)
            .normalize();
        assert!(front.z > 0.55, "{front:?}");
        assert!(scene.pick([300, 300], [150., 150.]).is_some());
        let world_from_clip = scene.world_to_clip([600, 300]).inverse();
        for x in [-1., 1.] {
            let lower_corner = world_from_clip.project_point3(Vec3::new(x, -1., 0.));
            assert!(lower_corner.y >= world.spawn()[1], "{lower_corner:?}");
        }
    }

    #[test]
    fn placement_moves_cached_layers_and_cape_together_around_the_feet() {
        let model = Model::builtin("Players/Steve").unwrap();
        let cape = Model::builtin("Players/Cape").unwrap();
        let texture = RgbaImage::from_pixel(64, 64, Rgba([255; 4]));
        let cape_texture = cape.default_texture().unwrap();
        let camera = Camera::default();
        let options = Options {
            layers: true,
            ..Options::default()
        };
        let original = || {
            Scene::new(&model, &texture, &camera, &options).with_accessory(&cape, &cape_texture, 0.)
        };
        let base = original();
        let feet = Vec3::new(2., 0.5, -1.);
        let angles = [23., 90., -12.];
        let changed =
            original().with_player_transform(feet.to_array(), angles, Some(base.camera_anchor()));
        let base_faces = base.faces();
        let moved_faces = changed.faces();
        let world_from_model = base.model_from_world().inverse();
        assert!(base_faces.iter().any(|f| f.masked));
        assert!(base_faces.iter().any(|f| f.texture == 1));
        assert_eq!(base_faces.len(), moved_faces.len());
        assert_eq!(
            base.world_to_clip([320, 240]),
            changed.world_to_clip([320, 240])
        );
        let rotation = super::orientation(angles);
        for (source, result) in base_faces.iter().zip(&moved_faces) {
            if source.texture != 2 {
                let original = base.normal_to_world() * source.normal;
                let placed = changed.normal_to_world() * result.normal;
                assert!(placed.distance(rotation * original) < 1e-4);
            }
            for (p, q) in source.quad.p.iter().zip(result.quad.p) {
                let original = world_from_model.transform_point3(*p);
                let expected = if source.texture == 2 {
                    original
                } else {
                    feet + rotation * original
                };
                assert!(world_from_model.transform_point3(q).distance(expected) < 1e-4);
            }
        }

        // Reopening a rotated player for placement preserves the orbit target.
        let free = original().with_player_transform(feet.to_array(), angles, None);
        let fixed =
            original().with_player_transform(feet.to_array(), angles, Some(free.camera_anchor()));
        assert_eq!(
            free.world_to_clip([320, 240]),
            fixed.world_to_clip([320, 240])
        );
        assert_eq!(free.player_eye(), feet + rotation * (Vec3::Y * 1.62));
    }

    #[test]
    fn classic_grass_blocks_painting_a_skin_placed_underneath_it() {
        let model = Model::builtin("Players/Steve").unwrap();
        let texture = model.default_texture().unwrap();
        let mut camera = Camera::default();
        camera.snap("top");
        let pick = |grass| {
            let options = Options {
                grass,
                ..Options::default()
            };
            Scene::new(&model, &texture, &camera, &options)
                .with_player_transform([0., -3., 0.], [0.; 3], Some([0.; 3]))
                .pick([200, 200], [100., 100.])
        };
        assert!(pick(true).is_none());
        assert!(pick(false).is_some());
    }

    #[test]
    fn ring_rotation_composes_around_the_world_axis() {
        let start = [25., -65., 32.];
        let delta = 48.0_f32;
        for (axis, normal) in [Vec3::X, Vec3::Y, Vec3::Z].into_iter().enumerate() {
            let result = super::orientation(super::rotate_world_axis(start, axis, delta));
            let expected =
                glam::Quat::from_axis_angle(normal, delta.to_radians()) * super::orientation(start);
            assert!((result * Vec3::Y).distance(expected * Vec3::Y) < 1e-5);
            assert!((result * Vec3::X).distance(expected * Vec3::X) < 1e-5);
        }
        assert_eq!(
            super::rotate_world_axis([0., 80., 0.], 1, 30.),
            [0., 110., 0.]
        );
    }

    #[test]
    fn fingertip_positions_and_top_camera_match_reference_frames() {
        for (corner, expected) in [
            (Vec3::new(-2., 10., -2.), Vec3::new(0.667, -0.334, -1.064)),
            (Vec3::new(-3., 10., -2.), Vec3::new(0.688, -0.291, -1.023)),
        ] {
            let world = hand_pose(Hand::Right, 0.).transform_point3(corner) / 16.;
            assert!(world.distance(expected) < 0.002);
        }
        let mut model = Model::builtin("Players/Steve").unwrap();
        for part in &mut model.parts {
            part.visible = !part.overlay;
        }
        let image = RgbaImage::new(64, 64);
        let mut camera = Camera::default();
        camera.snap("Top");
        let opts = Options::default();
        let hit = Scene::new(&model, &image, &camera, &opts)
            .pick([400, 400], [200., 200.])
            .unwrap();
        assert_eq!(model.parts[hit.part].kind, "Head");
        assert_eq!(hit.bounds, [8, 0, 16, 8]);
    }

    #[test]
    fn empty_hand_punch_follows_the_mirrored_vanilla_arc() {
        for (hand, sign) in [(Hand::Right, 1.), (Hand::Left, -1.)] {
            let fingertip = Vec3::new(-2. * sign, 10., -2.);
            for (attack, [x, y, z]) in [
                (1. / 3., [0.02912, -0.55383, -1.24835]),
                (0.5, [0.12240, -0.79158, -1.39238]),
                (5. / 6., [0.50181, -0.62686, -1.31173]),
            ] {
                let actual = hand_pose(hand, attack).transform_point3(fingertip) / 16.;
                assert!(actual.distance(Vec3::new(sign * x, y, z)) < 1e-4);
            }
        }
    }

    #[test]
    fn mirrored_and_hd_overlays_build_exposed_pixel_faces() {
        let camera = Camera::default();
        let opts = Options {
            layers: true,
            fast_layers: false,
            grass: false,
            ..Options::default()
        };
        for id in [
            "Players/Steve",
            "Players/Alex",
            "Players/Steve (Minimal)",
            "Players/Alex (Minimal)",
        ] {
            let model = Model::builtin(id).unwrap();
            for scale in [1, 2] {
                let size = model.texture_size.map(|n| n * scale);
                let mut image = RgbaImage::new(size[0], size[1]);
                for (index, part) in model.parts.iter().enumerate().filter(|(_, p)| p.overlay) {
                    for face in &part.faces {
                        let [a, b, c, d] = face.bounds(size);
                        let x = (a + c) / 2;
                        let y = (b + d) / 2;
                        image.put_pixel(x, y, Rgba([255; 4]));
                        let scene = Scene::new(&model, &image, &camera, &opts);
                        let count = |scene: Scene<'_>| {
                            scene
                                .faces()
                                .into_iter()
                                .filter(|f| f.masked && f.part == index)
                                .count()
                        };
                        assert_eq!(count(scene), 5, "{id} {}", part.name);
                        image.put_pixel(x + 1, y, Rgba([255; 4]));
                        assert_eq!(
                            count(Scene::new(&model, &image, &camera, &opts)),
                            8 + usize::from(x + 2 == c)
                        );
                        image.put_pixel(x + 1, y, Rgba([0; 4]));
                        image.put_pixel(x, y, Rgba([0; 4]));
                    }
                }
            }
        }
    }

    #[test]
    fn custom_voxel_walls_and_fast_exterior_use_the_mods_normal_transforms() {
        let model = Model::builtin("Players/Steve").unwrap();
        let camera = Camera::default();
        let mut image = RgbaImage::new(64, 64);
        let index = model
            .parts
            .iter()
            .position(|part| part.kind == "ChestArmor")
            .unwrap();
        let part = &model.parts[index];
        for quad in &part.faces {
            let [x0, y0, x1, y1] = quad.bounds([64, 64]);
            image.put_pixel((x0 + x1) / 2, (y0 + y1) / 2, Rgba([255; 4]));
        }
        for fast_layers in [false, true] {
            let options = Options {
                layers: true,
                fast_layers,
                body_width: 1.08,
                pixel_scale: 1.17,
                ..Options::default()
            };
            let faces = Scene::new(&model, &image, &camera, &options).faces();
            let mut exterior_count = 0;
            let mut wall_count = 0;
            for face in faces.iter().filter(|f| f.part == index && f.masked) {
                let n = face.quad.normal();
                let expected = if face.source_pixel.is_some() {
                    wall_count += 1;
                    n / Vec3::new(options.body_width, 1.035, options.pixel_scale)
                } else {
                    exterior_count += 1;
                    n
                };
                assert!(face.normal.distance(expected) < 1e-4);
            }
            assert_eq!(exterior_count, if fast_layers { 6 } else { 0 });
            assert_eq!(wall_count, if fast_layers { 24 } else { 30 });
        }
    }

    #[test]
    fn raised_skin_pixels_keep_their_geometry_at_maximum_zoom_out() {
        let model = Model::builtin("Players/Steve").unwrap();
        let mut image = RgbaImage::new(64, 64);
        image.put_pixel(44, 12, Rgba([255; 4]));
        let options = Options {
            layers: true,
            ..Options::default()
        };
        let mut camera = Camera::default();
        let raised_faces = |camera: &Camera| {
            Scene::new(&model, &image, camera, &options)
                .faces()
                .into_iter()
                .filter(|f| f.masked)
                .count()
        };
        let initial = raised_faces(&camera);
        assert!(initial > 0);
        camera.zoom(-1000.);
        assert_eq!(raised_faces(&camera), initial);
    }

    #[test]
    fn hat_seam_has_one_voxel_and_no_duplicate_side_triangles() {
        let model = Model::builtin("Players/Alex").unwrap();
        let mut image = RgbaImage::new(64, 64);
        image.put_pixel(39, 12, Rgba([255; 4]));
        image.put_pixel(40, 12, Rgba([255; 4]));
        let options = Options {
            layers: true,
            fast_layers: false,
            grass: false,
            ..Options::default()
        };
        let camera = Camera::default();
        let faces = Scene::new(&model, &image, &camera, &options).faces();
        let mut area = 0.;
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for face in faces.iter().filter(|f| f.masked) {
            let [a, b, c, d] = face.quad.p;
            area += ((b - a).cross(c - a).length() + (c - a).cross(d - a).length()) * 0.5;
            for point in face.quad.p {
                min = min.min(point);
                max = max.max(point);
            }
            assert!(matches!(face.source_pixel, Some([39 | 40, 12])));
        }
        assert!((max - min).distance(Vec3::splat(1.18)) < 0.0001);
        assert!((area - 6. * 1.18 * 1.18).abs() < 0.0001);
        image.fill(255);
        for fast in [false, true] {
            let opts = Options {
                fast_layers: fast,
                ..options.clone()
            };
            let faces = Scene::new(&model, &image, &camera, &opts).faces();
            let helmet = faces
                .iter()
                .filter(|f| f.masked && model.parts[f.part].kind == "Helmet");
            assert_eq!(helmet.clone().count(), if fast { 6 } else { 384 });
            let min_y = helmet
                .flat_map(|f| f.quad.p)
                .map(|p| p.y)
                .fold(f32::INFINITY, f32::min);
            assert!((min_y + 8.7672).abs() < 0.0001);
        }
    }

    #[test]
    fn daylight_matches_vanilla_rgba8_lightmap() {
        assert_eq!(
            (0..16)
                .map(|l| (daylight(l) * 255.) as u8)
                .collect::<Vec<_>>(),
            [
                38, 53, 69, 86, 104, 122, 141, 160, 179, 198, 215, 231, 244, 252, 255, 255
            ]
        );
    }
}
