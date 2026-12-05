//! Raised overlay geometry. At corners, two or three independently textured
//! surface pixels occupy the same voxel. Their exposed walls are clipped along
//! the diagonal so picking each triangle recovers the pixel that colored it.
use crate::{Options, Part, model::Quad, scene::Face};
use glam::{IVec3, Mat4, Vec2, Vec3};
use image::RgbaImage;
use std::collections::HashMap;

const DIR: [IVec3; 6] = [
    IVec3::NEG_Y,
    IVec3::Y,
    IVec3::NEG_Z,
    IVec3::Z,
    IVec3::NEG_X,
    IVec3::X,
];

pub(crate) fn enabled(part: &Part, opt: &Options) -> bool {
    let bit = match part.kind.as_str() {
        "Helmet" => 0,
        "ChestArmor" => 1,
        "LeftArmArmor" => 2,
        "RightArmArmor" => 3,
        "LeftLegArmor" => 4,
        "RightLegArmor" => 5,
        _ => return false,
    };
    !part.solid && opt.layer_parts & (1 << bit) != 0
}

#[derive(Clone, Copy)]
struct Sample {
    normal: IVec3,
    pixel: [u32; 2],
    bounds: [u32; 4],
    alpha: u8,
}

/// Kept by the model so camera motion and RGB-only strokes can reuse the
/// expensive voxel adjacency calculation. The alpha comparison is exact.
#[derive(Default, Debug)]
pub(crate) struct Cache {
    size: [u32; 2],
    pose: Mat4,
    scales: [u32; 3],
    fast: bool,
    pub(crate) mixed_alpha: bool,
    alpha: Vec<u8>,
    faces: Vec<Face>,
}

pub(crate) fn append(
    part: &Part,
    pose: Mat4,
    img: &RgbaImage,
    opts: &Options,
    base: Face,
    out: &mut Vec<Face>,
) {
    let size = [img.width(), img.height()];
    // 3D Skin Layers uses firstPersonPixelScaling for the hand's sleeve.
    let pixel_scale = if opts.first_person.is_some() {
        1.1
    } else {
        opts.pixel_scale
    };
    let scales = [opts.head_scale, opts.body_width, pixel_scale].map(f32::to_bits);
    let alphas = || {
        part.faces.iter().flat_map(|f| {
            let [x0, y0, x1, y1] = f.bounds(size);
            (y0..y1).flat_map(move |y| {
                let row = y as usize * img.width() as usize;
                img.as_raw()[(row + x0 as usize) * 4..(row + x1 as usize) * 4]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|pixel| pixel[3])
            })
        })
    };
    let mut cache = part
        .layer_cache
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    if cache.size != size
        || cache.pose != pose
        || cache.scales != scales
        || cache.fast != opts.fast_layers
        || !alphas().eq(cache.alpha.iter().copied())
    {
        cache.size = size;
        cache.pose = pose;
        cache.fast = opts.fast_layers;
        cache.scales = scales;
        cache.alpha.clear();
        cache.alpha.extend(alphas());
        cache.mixed_alpha = cache.alpha.iter().any(|a| *a != 0 && *a != 255);
        cache.faces.clear();
        build(part, img, opts, pixel_scale, base, &mut cache.faces);
        for face in &mut cache.faces {
            face.quad = face.quad.transformed(pose);
            face.normal = pose.transform_vector3(face.normal);
        }
    }
    out.extend(cache.faces.iter().map(|f| Face {
        quad: f.quad,
        normal: f.normal,
        source_pixel: f.source_pixel,
        bounds: f.bounds,
        solid: false,
        masked: true,
        ..base
    }));
}

fn build(
    part: &Part,
    img: &RgbaImage,
    opts: &Options,
    pixel_scale: f32,
    base: Face,
    out: &mut Vec<Face>,
) {
    let head = part.kind == "Helmet";
    let arm = part.kind.ends_with("ArmArmor");
    let padding = if head { 0.5 } else { 0.25 };
    let size = Vec2::new(img.width() as f32, img.height() as f32);
    let center = part.min + part.size * 0.5;
    let step = 64. / size.x;
    let grid_size = (part.size / step).round().as_ivec3();
    let uninflate = |p: Vec3| p - (p - center).signum() * padding;
    let scale = if head {
        Vec3::splat(opts.head_scale.clamp(1.001, 1.25))
    } else {
        Vec3::new(
            if part.kind == "ChestArmor" {
                opts.body_width
            } else {
                pixel_scale
            },
            1.035,
            pixel_scale,
        )
        .clamp(Vec3::splat(1.001), Vec3::splat(1.4))
    };
    let transform = |mut p: Vec3| {
        if head {
            p.y = part.min.y + 0.6 + (p.y - part.min.y);
            p *= scale;
            p.y += (-0.25 + 0.25 * scale.y - 0.04 * scale.y) * 16.;
        } else {
            if arm {
                p.x = p.x - center.x + center.x * 0.998;
            }
            p.y -= if arm { 0.1 } else { 0.2 };
            p *= scale;
        }
        p
    };

    let mut cells: HashMap<IVec3, Vec<Sample>> = HashMap::new();
    let mut exterior = Vec::new();
    for f in &part.faces {
        let points = f.p.map(uninflate);
        let eu = f.uv[1] - f.uv[0];
        let ev = f.uv[3] - f.uv[0];
        let det = eu.perp_dot(ev);
        if det.abs() < 1e-10 {
            continue;
        }
        let normal = f.normal().round().as_ivec3();
        let bounds = f.bounds([img.width(), img.height()]);
        let [x0, y0, x1, y1] = bounds;
        for y in y0..y1 {
            for x in x0..x1 {
                let alpha = img.get_pixel(x, y)[3];
                if alpha == 0 {
                    continue;
                }
                let uv = (Vec2::new(x as f32 + 0.5, y as f32 + 0.5) / size) - f.uv[0];
                let surface = points[0]
                    + (points[1] - points[0]) * uv.perp_dot(ev) / det
                    + (points[3] - points[0]) * eu.perp_dot(uv) / det;
                let center = surface - normal.as_vec3() * (step * 0.5);
                let key = ((center - part.min) / step - Vec3::splat(0.5))
                    .round()
                    .as_ivec3();
                cells.entry(key).or_default().push(Sample {
                    normal,
                    pixel: [x, y],
                    bounds,
                    alpha,
                });
            }
        }
        // The exterior can be submitted as one UV-mapped face; alpha testing
        // leaves its empty cells open. Only exposed side walls need subdivision.
        exterior.push(Face {
            quad: Quad {
                p: points.map(transform),
                uv: f.uv,
            },
            normal: normal.as_vec3(),
            bounds,
            masked: true,
            solid: false,
            ..base
        });
    }
    let outside = |k: IVec3| k.min_element() < 0 || k.cmpge(grid_size).any();
    let alpha = |k: IVec3, n: IVec3| {
        cells
            .get(&k)
            .and_then(|v| v.iter().find(|p| p.normal == n))
            .map_or(0, |p| p.alpha)
    };
    let mut walls = Vec::new();
    for (&key, samples) in &cells {
        let center = part.min + (key.as_vec3() + Vec3::splat(0.5)) * step;
        for s in samples {
            for (face_order, &n) in DIR.iter().enumerate() {
                let alignment = s.normal.dot(n);
                if alignment > 0 && opts.fast_layers {
                    continue;
                }
                if alignment < 0 {
                    let mut border = false;
                    let mut covered = false;
                    for edge in DIR {
                        if edge.dot(s.normal) == 0 && outside(key + edge) {
                            border = true;
                            covered |= alpha(key, edge) != 0 || alpha(key - s.normal, edge) != 0;
                        }
                    }
                    if !border || covered {
                        continue;
                    }
                } else if alignment == 0 && outside(key + n) {
                    if alpha(key, n) > 0 {
                        continue;
                    }
                } else if alignment == 0 {
                    let mut adjacent = alpha(key + n, s.normal);
                    if adjacent == 0 && outside(key + 2 * n) {
                        adjacent = alpha(key + n, n);
                    }
                    if adjacent > 0 && (s.alpha != 255 || adjacent == 255) {
                        continue;
                    }
                }
                let normal = n.as_vec3();
                let u = if n.x != 0 {
                    Vec3::Z * -normal.x
                } else if n.y != 0 {
                    -Vec3::X
                } else {
                    Vec3::X * normal.z
                };
                let v = normal.cross(u);
                let p = center + normal * (step * 0.5);
                let mut points = [Vec3::ZERO; 4];
                let mut len = 0;
                for d in [-u - v, u - v, u + v, v - u] {
                    let point = p + d * (step * 0.5);
                    if alignment == 0
                        && samples.iter().any(|other| {
                            other.normal != s.normal
                                && other.normal.dot(n) == 0
                                && (point - center).dot((s.normal - other.normal).as_vec3()) < -1e-6
                        })
                    {
                        continue;
                    }
                    points[len] = transform(point);
                    len += 1;
                }
                if len < 3 {
                    continue;
                }
                let p = [points[0], points[1], points[2], points[len - 1]];
                let [x, y] = s.pixel;
                let uv = [[x + 1, y], [x, y], [x, y + 1], [x + 1, y + 1]]
                    .map(|[u, v]| Vec2::new(u as f32, v as f32) / size);
                let sort = (
                    DIR.iter().position(|dir| dir == &s.normal).unwrap(),
                    x,
                    y,
                    face_order,
                );
                walls.push((
                    sort,
                    Face {
                        quad: Quad { p, uv },
                        // The mod submits the original face normal through PoseStack.normal().
                        // Uniform scaling preserves it. Its nonuniform body scale uses the
                        // inverse scale without the normalization used by vanilla cube faces.
                        normal: if scale.x == scale.y && scale.y == scale.z {
                            normal
                        } else {
                            normal / scale
                        },
                        source_pixel: Some([x, y]),
                        bounds: s.bounds,
                        solid: false,
                        masked: true,
                        ..base
                    },
                ));
            }
        }
    }
    walls.sort_unstable_by_key(|(order, _)| *order);
    out.extend(walls.into_iter().map(|(_, face)| face));
    if opts.fast_layers && !cells.is_empty() {
        out.extend(exterior);
    }
}
