use crate::{Model, Part, layers, model::Quad};
use glam::{Mat4, Vec2, Vec3};
use image::RgbaImage;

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
    pub level: u8,
    pub angle: f32,
    pub surroundings: bool,
    pub layers: bool,
    pub fast_layers: bool,
    pub first_person: Option<Hand>,
    pub background: [f32; 4],
    pub resolution_percent: u16,
    pub grass: bool,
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
            level: 15,
            angle: 0.,
            surroundings: true,
            layers: false,
            fast_layers: true,
            first_person: None,
            background: [135. / 255., 206. / 255., 235. / 255., 1.],
            resolution_percent: 100,
            grass: true,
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
    distance: f32,
    offset: Vec2,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            yaw: 0.,
            pitch: 0.,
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

    pub fn reset_scene(&mut self, combined: bool) {
        *self = Self::default();
        if combined {
            self.distance = 100.;
        }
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

pub(crate) struct Lighting {
    pub ambient: f32,
    pub background: f32,
    pub up: f32,
    pub directions: [Vec3; 2],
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
            .filter(|mesh| mesh[0].texture != 2 && !mesh[0].ghost)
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
        let mut enter = 0_f32;
        let mut exit = limit;
        for i in 0..3 {
            if dir[i].abs() < 1e-10 {
                if from[i] < self.min[i] || from[i] > self.max[i] {
                    return false;
                }
            } else {
                let a = (self.min[i] - from[i]) / dir[i];
                let b = (self.max[i] - from[i]) / dir[i];
                enter = enter.max(a.min(b));
                exit = exit.min(a.max(b));
                if enter > exit {
                    return false;
                }
            }
        }
        true
    }
}

pub struct Scene<'a> {
    pub(crate) model: &'a Model,
    pub(crate) image: &'a RgbaImage,
    pub(crate) camera: &'a Camera,
    pub(crate) options: &'a Options,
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

fn hand_pose(hand: Hand) -> Mat4 {
    let s = if hand == Hand::Right { 1. } else { -1. };
    translation(s * 0.64000005 * 16., -0.6 * 16., -0.71999997 * 16.)
        * ry(s * 45.)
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
        }
    }

    pub fn with_accessory(mut self, model: &'a Model, image: &'a RgbaImage, spread: f32) -> Self {
        self.accessory = Some((model, image, spread.clamp(0., 1.)));
        self
    }

    pub(crate) fn hand(&self) -> Option<Hand> {
        self.options.first_person.filter(|_| {
            self.model.is_player()
                && u64::from(self.image.width()) * u64::from(self.model.texture_size[1])
                    == u64::from(self.image.height()) * u64::from(self.model.texture_size[0])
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
        if let Some(s) = spread {
            return Some(accessory_pose(model, part, s));
        }
        if let Some(hand) = self.hand() {
            let enabled = match hand {
                Hand::Left => matches!(part.kind.as_str(), "LeftArm" | "LeftArmArmor"),
                Hand::Right => matches!(part.kind.as_str(), "RightArm" | "RightArmArmor"),
            };
            return enabled.then(|| hand_pose(hand));
        }
        Some(part.pose)
    }

    fn bounds(&self) -> (Vec3, f32) {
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

    pub(crate) fn view(&self) -> Mat4 {
        if self.hand().is_some() {
            return Mat4::IDENTITY;
        }
        let c = self.camera;
        translation(c.offset.x, c.offset.y, -c.distance)
            * Mat4::from_rotation_x(std::f32::consts::PI + c.pitch)
            * Mat4::from_rotation_y(-c.yaw)
            * Mat4::from_translation(-self.bounds().0)
    }

    pub(crate) fn vp(&self, [w, h]: [u32; 2]) -> Mat4 {
        let (fov, near): (f32, f32) = if self.hand().is_some() {
            (70., 0.8)
        } else {
            (45., 8.)
        };
        Mat4::perspective_rh(
            fov.to_radians(),
            w.max(1) as f32 / h.max(1) as f32,
            near,
            512.,
        ) * self.view()
    }

    pub(crate) fn faces(&self) -> Vec<Face> {
        let mut faces = Vec::new();
        let hand = self.hand();
        if hand.is_none() && self.options.grass {
            let y = self.bounds().1 + 0.25;
            faces.push(Face {
                quad: Quad {
                    p: [
                        [-512., y, -512.],
                        [512., y, -512.],
                        [512., y, 512.],
                        [-512., y, 512.],
                    ]
                    .map(Vec3::from_array),
                    uv: [
                        [0., 0.],
                        [63.99995, 0.],
                        [63.99995, 63.99995],
                        [0., 63.99995],
                    ]
                    .map(Vec2::from_array),
                },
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
                    part: index,
                    texture,
                    solid,
                    ghost: !part.visible,
                    shaded: self.options.lighting
                        && aspect_matches
                        && (model.is_player()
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
                    && hand.is_none()
                    && layers::enabled(part, self.options)
                    && image.width() != 0
                    && image.height() != 0;
                if use_layers {
                    layers::append(part, pose, image, self.options, prototype, &mut faces);
                }
                for quad in &part.faces {
                    faces.push(Face {
                        quad: quad.transformed(pose),
                        bounds: quad.bounds(dims),
                        pick_only: use_layers,
                        ..prototype
                    });
                }
            }
        }
        faces
    }

    pub(crate) fn lighting(&self) -> Lighting {
        let ambient = daylight(self.options.level);
        let first_person = self.hand().is_some();
        let angle = if first_person {
            Mat4::from_rotation_y(self.options.angle.to_radians())
        } else {
            Mat4::IDENTITY
        };
        Lighting {
            ambient,
            background: if self.options.lighting && self.options.surroundings {
                ambient
            } else {
                1.
            },
            up: if first_person { 1. } else { -1. },
            directions: [Vec3::new(0.2, 1., -0.7), Vec3::new(-0.2, 1., 0.7)]
                .map(|v| angle.transform_vector3(v.normalize())),
        }
    }

    /// Opaque meshes first, then translucent meshes back-to-front with their back faces first.
    pub(crate) fn draw_order<'b>(
        &self,
        faces: &'b [Face],
    ) -> impl Iterator<Item = (&'b [Face], bool)> {
        let eye = self.view().inverse().transform_point3(Vec3::ZERO);
        let mut meshes: Vec<_> = faces
            .chunk_by(|a, b| a.texture == b.texture && a.part == b.part)
            .map(|mesh| {
                let transparent = self.transparent_mesh(&mesh[0]);
                let distance = if transparent {
                    let center =
                        mesh.iter().flat_map(|f| f.quad.p).sum::<Vec3>() / (4 * mesh.len()) as f32;
                    eye.distance_squared(center)
                } else {
                    0.
                };
                (mesh, transparent, distance)
            })
            .collect();
        meshes.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| b.2.total_cmp(&a.2)));
        meshes
            .into_iter()
            .map(|(mesh, transparent, _)| (mesh, transparent))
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
                    .chunks_exact(4)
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
        let faces = self.faces();
        self.pick_ray(
            size,
            xy,
            self.vp(size).inverse(),
            &PickMesh::prepare(&faces),
            editing_accessory,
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
        let faces = self.faces();
        let meshes = PickMesh::prepare(&faces);
        let from = Vec2::from_array(from);
        let to = Vec2::from_array(to);
        let steps = (to - from).abs().max_element().ceil() as usize;
        let mut hits = Vec::new();
        for i in 0..=steps {
            let xy = from.lerp(to, i as f32 / steps.max(1) as f32);
            let hit = self.pick_ray(size, xy.to_array(), inv, &meshes, editing_accessory);
            if hits.last() != Some(&hit) {
                hits.push(hit);
            }
        }
        hits
    }

    fn pick_ray(
        &self,
        [w, h]: [u32; 2],
        [x, y]: [f32; 2],
        inv: Mat4,
        meshes: &[PickMesh<'_>],
        editing_accessory: bool,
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
            let accessory = mesh.faces[0].texture == 1;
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
                    if (face.masked || accessory != editing_accessory)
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
        selected.filter(|h| h.accessory == editing_accessory)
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
    fn fingertip_positions_and_top_camera_match_reference_frames() {
        for (corner, expected) in [
            (Vec3::new(-2., 10., -2.), Vec3::new(0.667, -0.334, -1.064)),
            (Vec3::new(-3., 10., -2.), Vec3::new(0.688, -0.291, -1.023)),
        ] {
            let world = hand_pose(Hand::Right).transform_point3(corner) / 16.;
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
