//! Orthographic orientation control. The pointer ray and atlas lookup use the
//! same face basis, including the narrow edge and corner snap regions.
use super::KitTheme;
use gpui_kit::Hsla;
use image::{Pixel, Rgba, RgbaImage};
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
fn basis([yaw, pitch]: [f32; 2]) -> (V, V, V, f32) {
    let (sp, cp) = legacy_pitch(pitch);
    let (sy, cy) = yaw.sin_cos();
    let rot = |[x, y, z]: V| {
        let (y, z) = (cp * y + sp * z, -sp * y + cp * z);
        [cy * x + sy * z, y, -sy * x + cy * z]
    };
    (rot([1., 0., 0.]), rot([0., 1., 0.]), rot([0., 0., -1.]), cy)
}
struct Surface {
    target: V,
    /// Face-local coordinates in the 64-pixel label tile.
    uv: [f32; 2],
    tile: [u32; 2],
    /// Distance inside the rounded edge, in tile pixels.
    inset: f32,
}
fn hit_with_basis(
    [w, h]: [u32; 2],
    xy: [f32; 2],
    (bx, by, dir, cy): (V, V, V, f32),
    extent: u32,
) -> Option<Surface> {
    let size = w.min(h).min(extent) as f32;
    if size < 1. || xy[0] < w as f32 - size || xy[1] > size {
        return None;
    }
    let r = size / 4.;
    let ox = (xy[0] - w as f32 + size / 2.) / r;
    let oy = (xy[1] - size / 2.) / r;
    let origin = std::array::from_fn(|i| ox * bx[i] + oy * by[i]);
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
        let flip = if normal[1] != 0. && cy < 0. { -1. } else { 1. };
        let uv = [(1. + u * flip) * 32., (1. - v * flip) * 32.];
        let [dx, dy] = uv.map(|p| (p - 32.).abs() - 26.);
        let inset = 6. - dx.max(0.).hypot(dy.max(0.)) - dx.max(dy).min(0.);
        // Adjacent visible faces meet at a solid seam; only round the outside silhouette.
        let shared = (u.abs() > 0.8 && dot(across, dir) * u.signum() > 1e-5)
            || (v.abs() > 0.8 && dot(up, dir) * v.signum() > 1e-5);
        let inset = if shared { inset.max(1.) } else { inset };
        if inset > 0. {
            return Some(Surface {
                target,
                uv,
                tile: [col, row],
                inset,
            });
        }
    }
    None
}
pub(super) fn target(size: [u32; 2], xy: [f32; 2], camera: &Camera, extent: u32) -> Option<V> {
    hit_with_basis(size, xy, basis(camera.angles()), extent).map(|h| h.target)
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

type Rgb = [u8; 3];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Palette {
    front: Rgb,
    side: Rgb,
    cap: Rgb,
    border: Rgb,
    text: Rgb,
    active: Rgb,
    active_text: Rgb,
}

impl Palette {
    pub(super) fn from_theme(theme: &KitTheme) -> Self {
        let rgb = |color: Hsla| {
            let color = color.to_rgb();
            [color.r, color.g, color.b].map(|v| (v * 255.).round() as u8)
        };
        Self {
            front: rgb(theme.button),
            side: rgb(theme.button_active),
            cap: rgb(theme.background),
            border: rgb(theme.input),
            text: rgb(theme.foreground),
            active: rgb(theme.primary),
            active_text: rgb(theme.primary_foreground),
        }
    }
}

fn mix(a: Rgb, b: Rgb, amount: f32) -> Rgb {
    let t = amount.clamp(0., 1.);
    std::array::from_fn(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8)
}

impl Surface {
    fn color(&self, labels: &RgbaImage, hover: Option<V>, palette: &Palette) -> Rgba<u8> {
        let active = hover == Some(self.target);
        let fill = match (active, self.tile) {
            (true, _) => palette.active,
            (_, [_, 1]) => palette.side,
            (_, [2 | 3, _]) => palette.cap,
            _ => palette.front,
        };
        let ink = if active {
            palette.active_text
        } else {
            palette.text
        };
        // Subtle ticks near each edge distinguish the edge snap areas from the face center.
        let [dx, dy] = self.uv.map(|pos| (pos - 32.).abs());
        let tick = (5. - dx.min(dy)).clamp(0., 1.) * (1.2 - (dx.max(dy) - 26.).abs()).clamp(0., 1.);
        let face = mix(fill, ink, 0.28 * tick);
        let face = mix(palette.border, face, self.inset - 1.);
        let [r, g, b] = mix(face, ink, self.label_ink(labels));
        Rgba([r, g, b, (self.inset.clamp(0., 1.) * 255.).round() as u8])
    }

    fn label_ink(&self, atlas: &RgbaImage) -> f32 {
        // Reuse the original face labels as a mask so the lettering follows the theme.
        let [x, y] = self.uv.map(|v| (v - 0.5).clamp(0., 62.999));
        let (u, v) = (self.tile[0] * 64 + x as u32, self.tile[1] * 64 + y as u32);
        let lum = |x, y| atlas.get_pixel(x, y)[0] as f32;
        let interpolate = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let top = interpolate(lum(u, v), lum(u + 1, v), x.fract());
        let bottom = interpolate(lum(u, v + 1), lum(u + 1, v + 1), x.fract());
        (232. - interpolate(top, bottom, y.fract())) / (232. - 88.)
    }
}

fn for_each_cube_pixel(
    [w, h]: [u32; 2],
    camera: &Camera,
    hover: Option<V>,
    extent: u32,
    palette: &Palette,
    mut put: impl FnMut(u32, u32, Rgba<u8>),
) {
    static LABELS: OnceLock<RgbaImage> = OnceLock::new();
    let labels = LABELS.get_or_init(|| {
        mcskin_editor::decode_png(include_bytes!("../../assets/icons/original/cube_sides.png"))
            .expect("embedded orientation labels")
    });
    let size = w.min(h).min(extent);
    let b = basis(camera.angles());
    for y in 0..size {
        for x in w - size..w {
            if let Some(surface) =
                hit_with_basis([w, h], [x as f32 + 0.5, y as f32 + 0.5], b, extent)
            {
                put(x, y, surface.color(labels, hover, palette));
            }
        }
    }
}

pub(super) fn render_bgra(
    camera: &Camera,
    hover: Option<V>,
    size: u32,
    palette: &Palette,
) -> RgbaImage {
    let mut img = RgbaImage::new(size, size);
    let pixels = img.as_chunks_mut::<4>().0;
    for_each_cube_pixel(
        [size, size],
        camera,
        hover,
        size,
        palette,
        |x, y, Rgba([r, g, b, a])| {
            pixels[(y * size + x) as usize] = [b, g, r, a];
        },
    );
    img
}

pub(super) fn draw(
    image: &mut RgbaImage,
    camera: &Camera,
    hover: Option<V>,
    extent: u32,
    palette: &Palette,
) {
    let dims = [image.width(), image.height()];
    for_each_cube_pixel(dims, camera, hover, extent, palette, |x, y, color| {
        image.get_pixel_mut(x, y).blend(&color);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const PALETTE: Palette = Palette {
        front: [236; 3],
        side: [203; 3],
        cap: [255; 3],
        border: [140; 3],
        text: [20; 3],
        active: [30, 100, 180],
        active_text: [255; 3],
    };

    #[test]
    fn face_uses_the_theme_surface_and_keeps_rounded_corners_clear() {
        let sky = Rgba([135, 206, 235, 255]);
        let mut frame = RgbaImage::from_pixel(120, 120, sky);
        let camera = Camera::default();
        draw(&mut frame, &camera, None, 120, &PALETTE);
        assert_eq!(&frame.get_pixel(60, 46).0[..3], &PALETTE.front);
        assert_eq!(*frame.get_pixel(30, 30), sky);
        assert_eq!(target([120, 120], [30.5, 30.5], &camera, 120), None);
    }

    #[test]
    fn front_hover_uses_disjoint_center_edge_and_corner_regions() {
        let camera = Camera::default();
        let blank = RgbaImage::from_pixel(120, 120, image::Rgba([135, 206, 235, 255]));
        let mut baseline = blank.clone();
        draw(&mut baseline, &camera, None, 120, &PALETTE);
        let centers = [(60, 60), (87, 60), (87, 33)];
        for (i, (x, y)) in centers.iter().copied().enumerate() {
            let target = target([120, 120], [x as f32, y as f32], &camera, 120).unwrap();
            let mut hovered = blank.clone();
            draw(&mut hovered, &camera, Some(target), 120, &PALETTE);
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
                    let hit = hit_with_basis([240, 180], [180., 60.], basis(camera.angles()), 120)
                        .unwrap();
                    assert_eq!(hit.target, direction);
                }
            }
        }
        for (face, column) in [("Top", 2), ("Bottom", 3)] {
            camera.snap(face);
            let hit = hit_with_basis([240, 180], [180., 60.], basis(camera.angles()), 120).unwrap();
            assert_eq!(hit.tile[0], column);
        }
    }
}
