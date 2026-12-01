//! Orthographic orientation control. The pointer ray and atlas lookup use the
//! same face basis, including the narrow edge and corner snap regions.
use image::RgbaImage;
use mcskin_renderer::Camera;
use std::sync::OnceLock;
type V = [f32; 3];
const FACES: [(V, V, V, u32, u32); 6] = [
    ([0., 0., -1.], [1., 0., 0.], [0., -1., 0.], 0, 0),
    ([0., 0., 1.], [-1., 0., 0.], [0., -1., 0.], 1, 0),
    ([0., -1., 0.], [1., 0., 0.], [0., 0., 1.], 2, 0),
    ([0., 1., 0.], [1., 0., 0.], [0., 0., -1.], 3, 0),
    ([-1., 0., 0.], [0., 0., -1.], [0., -1., 0.], 0, 1),
    ([1., 0., 0.], [0., 0., 1.], [0., -1., 0.], 1, 1),
];
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unrotate([x, y, z]: V, [yaw, pitch]: [f32; 2]) -> V {
    let (sp, cp) = legacy_pitch(pitch);
    let (sy, cy) = yaw.sin_cos();
    let (y, z) = (cp * y + sp * z, -sp * y + cp * z);
    [cy * x + sy * z, y, -sy * x + cy * z]
}
struct Surface {
    target: V,
    uv: [f32; 2],
}
fn hit([w, h]: [u32; 2], xy: [f32; 2], angles: [f32; 2], extent: u32) -> Option<Surface> {
    let size = w.min(h).min(extent) as f32;
    if size < 1. || xy[0] < w as f32 - size || xy[1] > size {
        return None;
    }
    let r = size / 4.;
    let origin = unrotate(
        [
            (xy[0] - w as f32 + size / 2.) / r,
            (xy[1] - size / 2.) / r,
            0.,
        ],
        angles,
    );
    let dir = unrotate([0., 0., -1.], angles);
    for (normal, across, up, col, row) in FACES {
        let facing = dot(normal, dir);
        if facing <= 1e-5 {
            continue;
        }
        let t = (1. - dot(normal, origin)) / facing;
        let point = std::array::from_fn(|i| origin[i] + dir[i] * t);
        let (u, v) = (dot(point, across), dot(point, up));
        if u.abs() > 1.00001 || v.abs() > 1.00001 {
            continue;
        }
        let axis = |x: f32| if x.abs() < 0.58 { 0. } else { x.signum() };
        let target = std::array::from_fn(|i| normal[i] + axis(u) * across[i] + axis(v) * up[i]);
        let flip = if normal[1] != 0. && angles[0].cos() < 0. {
            -1.
        } else {
            1.
        };
        let uv = [
            col as f32 * 64. + (1. + u * flip) * 32. - 0.5,
            row as f32 * 64. + (1. - v * flip) * 32. - 0.5,
        ];
        return Some(Surface { target, uv });
    }
    None
}
pub(super) fn target(size: [u32; 2], xy: [f32; 2], camera: &Camera, extent: u32) -> Option<V> {
    hit(size, xy, camera.angles(), extent).map(|h| h.target)
}
pub(super) fn snap(camera: &mut Camera, target: V) {
    let [x, y, z] = target;
    let horizontal = x.hypot(z);
    let pitch = (-y).atan2(horizontal);
    let yaw = if horizontal < 0.001 {
        0.
    } else {
        (-x).atan2(-z)
    };
    camera.snap("Front");
    camera.orbit(yaw * 100., pitch * 100.);
}
// The WinForms camera starts at 180 degrees of X rotation. Keeping that
// convention also agrees on which edge-on pole passes back-face culling.
fn legacy_pitch(pitch: f32) -> (f32, f32) {
    let (sin, cos) = (std::f32::consts::PI + pitch).sin_cos();
    (-sin, -cos)
}

fn sample(atlas: &RgbaImage, [x, y]: [f32; 2]) -> [u8; 4] {
    let (u, v) = (x.floor() as i32, y.floor() as i32);
    let weight = |f: f32| ((f - f.floor()) * 256.).round() as u32;
    let lerp =
        |lo: u8, hi: u8, t: u32| ((u32::from(lo) * (256 - t) + u32::from(hi) * t + 128) >> 8) as u8;
    let (a, b) = (weight(x), weight(y));
    let texel = |x: i32, y: i32| {
        atlas
            .get_pixel(
                x.rem_euclid(atlas.width() as i32) as u32,
                y.rem_euclid(atlas.height() as i32) as u32,
            )
            .0
    };
    let [tl, tr, bl, br] = [
        texel(u, v),
        texel(u + 1, v),
        texel(u, v + 1),
        texel(u + 1, v + 1),
    ];
    std::array::from_fn(|i| lerp(lerp(tl[i], tr[i], a), lerp(bl[i], br[i], a), b))
}

fn blend(dst: &mut image::Rgba<u8>, color: [u8; 4]) {
    let alpha = u32::from(color[3]);
    for (d, s) in dst.0.iter_mut().zip(color) {
        let source = (u32::from(s) * alpha + 127) / 255;
        let dest = (u32::from(*d) * (255 - alpha) + 127) / 255;
        *d = (source + dest).min(255) as u8;
    }
}

// Orthographic inverse of the pointer-ray transform. OpenGL's one-pixel
// wireframe pass includes shared edges from both adjacent front-facing faces.
pub(super) struct Coverage {
    size: u32,
    alpha: Vec<u8>,
}
impl Coverage {
    fn set(&mut self, width: u32, x: u32, y: u32, alpha: u8) {
        self.alpha[(y * self.size + x - (width - self.size)) as usize] = alpha;
    }

    fn apply(&self, image: &mut RgbaImage, opaque: bool) {
        let left = image.width() - self.size;
        for (i, &alpha) in self.alpha.iter().enumerate().filter(|(_, a)| **a != 0) {
            image.get_pixel_mut(left + i as u32 % self.size, i as u32 / self.size)[3] =
                if opaque { 255 } else { alpha };
        }
    }

    pub(super) fn restore_capture_alpha(&self, image: &mut RgbaImage) {
        self.apply(image, false);
    }
}

fn outline(image: &mut RgbaImage, angles: [f32; 2], extent: u32, coverage: &mut Coverage) {
    let size = extent.min(image.width()).min(image.height()) as f32;
    let r = size / 4.;
    let (sp, cp) = legacy_pitch(angles[1]);
    let (sy, cy) = angles[0].sin_cos();
    let center = [image.width() as f32 - size / 2., size / 2.];
    let project = |[x, y, z]: V| {
        let z1 = sy * x + cy * z;
        [
            center[0] + r * (cy * x - sy * z),
            center[1] + r * (cp * y - sp * z1),
        ]
    };
    let dir = unrotate([0., 0., -1.], angles);
    for (n, u, v, _, _) in FACES {
        if dot(n, dir) <= 0. {
            continue;
        }
        let corners = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]]
            .map(|[a, b]| project(std::array::from_fn(|i| n[i] + a * u[i] + b * v[i])));
        for i in 0..4 {
            line(image, corners[i], corners[(i + 1) % 4], coverage);
        }
    }
}

fn line(image: &mut RgbaImage, mut start: [f32; 2], mut end: [f32; 2], coverage: &mut Coverage) {
    let horizontal = (end[0] - start[0]).abs() >= (end[1] - start[1]).abs();
    let major = if horizontal { 0 } else { 1 };
    if start[major] > end[major] {
        std::mem::swap(&mut start, &mut end);
    }
    let length = end[major] - start[major];
    if length < 1e-4 {
        return;
    }
    for i in (start[major] - 0.5).ceil() as i32..(end[major] - 0.5).ceil() as i32 {
        let t = (i as f32 + 0.5 - start[major]) / length;
        let minor = start[1 - major] + (end[1 - major] - start[1 - major]) * t;
        let (x, y) = if horizontal {
            (i, (minor + 1e-4).floor() as i32)
        } else {
            ((minor - 1e-4).floor() as i32, i)
        };
        if x >= 0 && y >= 0 && (x as u32) < image.width() && (y as u32) < image.height() {
            let (x, y) = (x as u32, y as u32);
            let width = image.width();
            let pixel = image.get_pixel_mut(x, y);
            blend(pixel, [72, 72, 72, 190]);
            coverage.set(width, x, y, pixel[3]);
        }
    }
}

pub(super) fn draw(
    image: &mut RgbaImage,
    camera: &Camera,
    hover: Option<V>,
    extent: u32,
) -> Coverage {
    static ATLAS: OnceLock<RgbaImage> = OnceLock::new();
    let atlas = ATLAS.get_or_init(|| {
        image::load_from_memory(include_bytes!("../../assets/icons/original/cube_sides.png"))
            .expect("embedded orientation atlas")
            .into_rgba8()
    });
    let [w, h] = [image.width(), image.height()];
    let size = w.min(h).min(extent);
    let mut coverage = Coverage {
        size,
        alpha: vec![0; (size as usize).pow(2)],
    };
    for y in 0..size {
        for x in w - size..w {
            if let Some(s) = hit(
                [w, h],
                [x as f32 + 0.5, y as f32 + 0.5],
                camera.angles(),
                extent,
            ) {
                let mut fg = sample(atlas, s.uv);
                fg[3] = ((u32::from(fg[3]) * 190 + 127) / 255) as u8;
                let bg = image.get_pixel_mut(x, y);
                blend(bg, fg);
                if hover == Some(s.target) {
                    blend(bg, [60, 156, 245, 150]);
                }
                coverage.set(w, x, y, bg[3]);
            }
        }
    }
    outline(image, camera.angles(), extent, &mut coverage);
    // The original window displays its opaque framebuffer directly, while its
    // PNG capture preserves GL's blend result in the alpha channel.
    coverage.apply(image, true);
    coverage
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn front_cube_matches_the_legacy_capture() {
        // Top-right 120 logical pixels cropped from the fork's 930×575
        // front-facing v2.1.0.0 GL capture with the default sky.
        let expected = image::load_from_memory(include_bytes!(
            "../../tests/fixtures/orientation-front-v2.1.0.0.png"
        ))
        .unwrap()
        .into_rgba8();
        let mut output = RgbaImage::from_pixel(930, 575, image::Rgba([135, 206, 235, 255]));
        let coverage = draw(&mut output, &Camera::default(), None, 120);
        assert_eq!(output.get_pixel(845, 35)[3], 255);
        coverage.restore_capture_alpha(&mut output);
        assert_eq!(
            image::imageops::crop_imm(&output, 810, 0, 120, 120).to_image(),
            expected
        );
    }

    #[test]
    fn front_hover_uses_disjoint_center_edge_and_corner_regions() {
        let camera = Camera::default();
        let blank = RgbaImage::from_pixel(120, 120, image::Rgba([135, 206, 235, 255]));
        let mut baseline = blank.clone();
        draw(&mut baseline, &camera, None, 120);
        let centers = [(60, 60), (87, 60), (87, 33)];
        for (i, (x, y)) in centers.iter().copied().enumerate() {
            let target = target([120, 120], [x as f32, y as f32], &camera, 120).unwrap();
            let mut hovered = blank.clone();
            draw(&mut hovered, &camera, Some(target), 120);
            for (j, (px, py)) in centers.iter().copied().enumerate() {
                assert_eq!(
                    hovered.get_pixel(px, py) != baseline.get_pixel(px, py),
                    i == j
                );
            }
        }
    }

    #[test]
    fn snapped_faces_edges_and_corners_remain_under_the_pointer() {
        let mut camera = Camera::default();
        for x in [-1., 0., 1.] {
            for y in [-1., 0., 1.] {
                for z in [-1., 0., 1.] {
                    let direction = [x, y, z];
                    if direction == [0.; 3] {
                        continue;
                    }
                    snap(&mut camera, direction);
                    let hit = hit([240, 180], [180., 60.], camera.angles(), 120).unwrap();
                    assert_eq!(hit.target, direction);
                }
            }
        }
        for (face, column) in [("Top", 2), ("Bottom", 3)] {
            camera.snap(face);
            let hit = hit([240, 180], [180., 60.], camera.angles(), 120).unwrap();
            assert_eq!((hit.uv[0] as u32) / 64, column);
        }
    }
}
