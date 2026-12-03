//! Rasterize the shared viewport geometry without synchronous GPU readback on the browser thread.
use crate::{Scene, scene::Face};
use glam::{Mat4, Vec2, Vec3, Vec4};
use image::RgbaImage;
use std::sync::LazyLock;

static GRASS: LazyLock<RgbaImage> = LazyLock::new(|| {
    image::load_from_memory_with_format(
        include_bytes!("../assets/grass.png"),
        image::ImageFormat::Png,
    )
    .expect("bundled grass texture")
    .into_rgba8()
});

#[derive(Clone, Copy)]
struct Vertex {
    clip: Vec4,
    uv: Vec2,
}

impl Vertex {
    fn intersect_near(self, next: Self) -> Self {
        let t = self.clip.z / (self.clip.z - next.clip.z);
        Self {
            clip: self.clip.lerp(next.clip, t),
            uv: self.uv.lerp(next.uv, t),
        }
    }

    fn project(self, viewport: Vec2) -> ScreenVertex {
        let inv_w = 1. / self.clip.w;
        let ndc = self.clip * inv_w;
        ScreenVertex {
            position: (Vec2::new(ndc.x, ndc.y) * Vec2::new(0.5, -0.5) + Vec2::splat(0.5))
                * viewport,
            depth: ndc.z,
            inv_w,
            uv_over_w: self.uv * inv_w,
        }
    }
}

#[derive(Clone, Copy)]
struct ScreenVertex {
    position: Vec2,
    depth: f32,
    inv_w: f32,
    uv_over_w: Vec2,
}

struct Material<'a> {
    face: &'a Face,
    atlas: &'a RgbaImage,
    light: f32,
}

struct Frame {
    width: usize,
    viewport: Vec2,
    rgba: Vec<u8>,
    depth: Vec<f32>,
}

impl Frame {
    fn face(&mut self, vp: Mat4, material: &Material<'_>, back_faces: bool) {
        let quad = material.face.quad;
        let vertices: [Vertex; 4] = std::array::from_fn(|i| Vertex {
            clip: vp * quad.p[i].extend(1.),
            uv: quad.uv[i],
        });
        if vertices.iter().all(|v| v.clip.z < 0.) || vertices.iter().all(|v| v.clip.z > v.clip.w) {
            return;
        }
        for indices in [[0, 1, 2], [2, 3, 0]] {
            let tri = indices.map(|i| vertices[i]);
            if tri.iter().all(|v| v.clip.z >= 0.) {
                self.triangle(tri, material, back_faces);
            } else {
                // Clip before the perspective divide, e.g. when zooming through a head or the ground.
                let mut clipped = [tri[0]; 4];
                let mut len = 0;
                let mut previous = tri[2];
                for current in tri {
                    if (current.clip.z >= 0.) != (previous.clip.z >= 0.) {
                        clipped[len] = previous.intersect_near(current);
                        len += 1;
                    }
                    if current.clip.z >= 0. {
                        clipped[len] = current;
                        len += 1;
                    }
                    previous = current;
                }
                for i in 2..len {
                    self.triangle(
                        [clipped[0], clipped[i - 1], clipped[i]],
                        material,
                        back_faces,
                    );
                }
            }
        }
    }

    fn triangle(&mut self, vertices: [Vertex; 3], material: &Material<'_>, back_faces: bool) {
        let [a, mut b, mut c] = vertices.map(|v| v.project(self.viewport));
        let area = (b.position - a.position).perp_dot(c.position - a.position);
        // Projection flips the Y axis, so a front-facing triangle has negative area.
        if area.abs() < 0.00001 || (area > 0.) != back_faces {
            return;
        }
        if area < 0. {
            std::mem::swap(&mut b, &mut c);
        }
        let min = a
            .position
            .min(b.position)
            .min(c.position)
            .floor()
            .clamp(Vec2::ZERO, self.viewport)
            .as_uvec2();
        let max = a
            .position
            .max(b.position)
            .max(c.position)
            .ceil()
            .clamp(Vec2::ZERO, self.viewport)
            .as_uvec2();

        // Linear edge functions determine barycentric weights at each pixel center.
        let edges = [
            c.position - b.position,
            a.position - c.position,
            b.position - a.position,
        ];
        let top_left = edges.map(|e| e.y < 0. || (e.y == 0. && e.x > 0.));
        let step_x = Vec3::from_array(edges.map(|e| -e.y));
        let depth = Vec3::new(a.depth, b.depth, c.depth) / area.abs();
        let inv_w = Vec3::new(a.inv_w, b.inv_w, c.inv_w);
        let u = Vec3::new(a.uv_over_w.x, b.uv_over_w.x, c.uv_over_w.x);
        let v = Vec3::new(a.uv_over_w.y, b.uv_over_w.y, c.uv_over_w.y);
        let atlas = material.atlas;
        if atlas.width() == 0 || atlas.height() == 0 {
            return;
        }
        for y in min.y..max.y {
            let center = Vec2::new(min.x as f32 + 0.5, y as f32 + 0.5);
            let mut weights = Vec3::new(
                edges[0].perp_dot(center - b.position),
                edges[1].perp_dot(center - c.position),
                edges[2].perp_dot(center - a.position),
            );
            for x in min.x..max.x {
                let w = weights;
                weights += step_x;
                if w.min_element() < 0.
                    || (w.x == 0. && !top_left[0])
                    || (w.y == 0. && !top_left[1])
                    || (w.z == 0. && !top_left[2])
                {
                    continue;
                }
                let z = w.dot(depth);
                let idx = y as usize * self.width + x as usize;
                if z > self.depth[idx] {
                    continue;
                }
                let mut uv = Vec2::new(w.dot(u), w.dot(v)) / w.dot(inv_w);
                if material.face.texture == 2 {
                    uv -= uv.floor(); // Repeating grass.
                }
                let tx = ((uv.x * atlas.width() as f32) as u32).min(atlas.width() - 1);
                let ty = ((uv.y * atlas.height() as f32) as u32).min(atlas.height() - 1);
                let pixel = atlas.get_pixel(tx, ty).0;
                let mut alpha = if material.face.solid {
                    1.
                } else {
                    pixel[3] as f32 / 255.
                };
                if material.face.ghost {
                    alpha *= 0.25;
                }
                if alpha == 0. || (material.face.masked && alpha < 0.1) {
                    continue;
                }
                let out = &mut self.rgba[idx * 4..idx * 4 + 4];
                if alpha == 1. {
                    for ch in 0..3 {
                        out[ch] = (pixel[ch] as f32 * material.light).round() as u8;
                    }
                    out[3] = 255;
                } else {
                    // Canvas ImageData expects straight alpha, including over a transparent background.
                    let background = (1. - alpha) * (out[3] as f32 / 255.);
                    let combined = alpha + background;
                    for ch in 0..3 {
                        out[ch] = ((pixel[ch] as f32 * material.light * alpha
                            + out[ch] as f32 * background)
                            / combined)
                            .round() as u8;
                    }
                    out[3] = (combined * 255.).round() as u8;
                }
                self.depth[idx] = z;
            }
        }
    }
}

pub struct SoftwareRenderer;

impl SoftwareRenderer {
    pub async fn new() -> anyhow::Result<Self> {
        Ok(Self)
    }

    /// Draw at the selected resolution, then return a display-sized frame as the desktop renderer does.
    pub fn render(&mut self, scene: &Scene<'_>, size: [u32; 2]) -> anyhow::Result<RgbaImage> {
        // Cap working buffers on high-DPI canvases. Display and picking still use the physical aspect ratio.
        anyhow::ensure!(
            size.iter().all(|&d| d > 0 && d <= 8192),
            "Unsupported viewport size"
        );
        let scale = (scene.options.resolution_percent.clamp(50, 200) as f32 / 100.)
            .min(1536. / size[0].max(size[1]) as f32);
        let render_size = size.map(|n| (n as f32 * scale).round().max(1.) as u32);
        let frame = scene.rasterize(render_size);
        Ok(if render_size == size {
            frame
        } else {
            image::imageops::resize(
                &frame,
                size[0],
                size[1],
                image::imageops::FilterType::Triangle,
            )
        })
    }
}

impl Scene<'_> {
    fn rasterize(&self, size: [u32; 2]) -> RgbaImage {
        let [width, height] = size;
        let light = self.lighting();
        let [r, g, b, a] = self.options.background;
        let clear = [
            r * light.background,
            g * light.background,
            b * light.background,
            a,
        ]
        .map(|v| (v * 255.).round() as u8);
        let count = width as usize * height as usize;
        let mut frame = Frame {
            width: width as usize,
            viewport: Vec2::new(width as f32, height as f32),
            rgba: clear.repeat(count),
            depth: vec![1.; count],
        };
        let vp = self.vp(size);
        let mut faces = self.faces();
        faces.retain(|f| !f.pick_only);
        for (mesh, transparent) in self.draw_order(&faces) {
            let atlas = match mesh[0].texture {
                0 => self.image,
                1 => self.accessory.expect("accessory mesh has an atlas").1,
                _ => &GRASS,
            };
            for &back_faces in if transparent {
                &[true, false][..]
            } else {
                &[false][..]
            } {
                for face in mesh {
                    let intensity = if face.texture == 2 {
                        light.background
                    } else if face.shaded {
                        let normal = face.quad.normal() * Vec3::new(1., light.up, 1.);
                        let diffuse: f32 = light
                            .directions
                            .iter()
                            .map(|dir| normal.dot(*dir).max(0.))
                            .sum();
                        (0.4 + 0.6 * diffuse).min(1.) * light.ambient
                    } else {
                        1.
                    };
                    frame.face(
                        vp,
                        &Material {
                            face,
                            atlas,
                            light: intensity,
                        },
                        back_faces,
                    );
                }
            }
        }
        RgbaImage::from_raw(width, height, frame.rgba)
            .expect("software framebuffer dimensions match render size")
    }
}
