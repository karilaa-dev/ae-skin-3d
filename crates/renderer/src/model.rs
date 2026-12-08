//! The Techne box layout, mirroring and UV orientation used by MCSkin3D.
#[path = "catalog.rs"]
mod catalog;

use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use glam::{Mat4, Vec2, Vec3};
use image::RgbaImage;
use roxmltree::Node;
use std::{fs::File, io::Read, path::Path, sync::Arc};

#[derive(Clone, Debug)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub parts: Vec<Part>,
    pub texture_size: [u32; 2],
    png: Arc<[u8]>,
}

#[derive(Clone, Debug)]
pub struct Part {
    pub name: String,
    pub kind: String,
    pub visible: bool,
    pub overlay: bool,
    pub(crate) solid: bool,
    pub(crate) pose: Mat4,
    pub(crate) min: Vec3,
    pub(crate) size: Vec3,
    pub(crate) faces: [Quad; 6],
    pub(crate) layer_cache: Arc<std::sync::Mutex<crate::layers::Cache>>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Quad {
    pub p: [Vec3; 4],
    pub uv: [Vec2; 4],
}

impl Quad {
    pub fn bounds(&self, [w, h]: [u32; 2]) -> [u32; 4] {
        let lo = self.uv.iter().copied().fold(Vec2::ONE, Vec2::min);
        let hi = self.uv.iter().copied().fold(Vec2::ZERO, Vec2::max);
        let size = Vec2::new(w as f32, h as f32);
        let lo = (lo.clamp(Vec2::ZERO, Vec2::ONE) * size).round().as_uvec2();
        let hi = (hi.clamp(Vec2::ZERO, Vec2::ONE) * size).round().as_uvec2();
        [lo.x, lo.y, hi.x, hi.y]
    }

    pub fn normal(&self) -> Vec3 {
        (self.p[1] - self.p[0])
            .cross(self.p[3] - self.p[0])
            .normalize_or_zero()
    }

    pub fn transformed(&self, pose: Mat4) -> Self {
        Self {
            p: self.p.map(|v| pose.transform_point3(v)),
            uv: self.uv,
        }
    }
}

impl Model {
    pub fn ids() -> Vec<&'static str> {
        catalog::MODELS.iter().map(|&(id, _)| id).collect()
    }

    pub fn builtin(id: &str) -> Option<Self> {
        let (_, xml) = catalog::MODELS.iter().find(|(key, _)| *key == id)?;
        Self::from_xml(id, xml).ok()
    }

    pub fn load(path: &Path, id: &str) -> Result<Self> {
        const MAX_XML_BYTES: u64 = 32 * 1024 * 1024;
        let mut file = File::open(path)?;
        let mut xml = String::new();
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("tcn"))
        {
            let mut archive = zip::ZipArchive::new(file)?;
            let index = archive
                .file_names()
                .position(|name| name.is_ok_and(|name| name.to_ascii_lowercase().ends_with(".xml")))
                .context("Techne archive has no XML model")?;
            archive
                .by_index(index)?
                .take(MAX_XML_BYTES + 1)
                .read_to_string(&mut xml)?;
        } else {
            (&mut file)
                .take(MAX_XML_BYTES + 1)
                .read_to_string(&mut xml)?;
        }
        ensure!(
            xml.len() as u64 <= MAX_XML_BYTES,
            "Techne XML exceeds 32 MiB"
        );
        Self::from_xml(id, &xml)
    }

    pub fn from_xml(id: &str, xml: &str) -> Result<Self> {
        let doc = roxmltree::Document::parse(xml.trim_start_matches('\u{feff}'))?;
        ensure!(
            doc.root_element().has_tag_name("Techne"),
            "Expected a Techne model"
        );
        let mut parts = Vec::new();
        let mut texture_size = None;
        let mut png = Vec::new();
        for model in doc.descendants().filter(|n| n.has_tag_name("Model")) {
            let dims = numbers::<2>(field(model, "TextureSize").context("Missing texture size")?)?;
            ensure!(
                dims.iter().all(|x| (1.0..=16384.0).contains(x)),
                "Invalid texture size"
            );
            if texture_size.is_none() {
                texture_size = Some([dims[0] as u32, dims[1] as u32]);
                if let Some(raw) = field(model, "DefaultTexture") {
                    let data: String = raw.split_whitespace().collect();
                    png = STANDARD.decode(data)?;
                }
            }
            for shape in model.descendants().filter(|n| n.has_tag_name("Shape")) {
                let kind = shape.attribute("Type").or_else(|| shape.attribute("type"));
                if kind.is_some_and(|kind| {
                    !kind.eq_ignore_ascii_case("d9e621f7-957f-4b77-b1ae-20dcd0da7751")
                }) {
                    continue;
                }
                parts.push(Part::parse(shape, Vec2::from_array(dims))?);
            }
        }
        ensure!(!parts.is_empty(), "Techne model has no boxes");
        Ok(Self {
            id: id.into(),
            name: field(doc.root_element(), "Name")
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| id.rsplit('/').next().unwrap_or(id))
                .into(),
            parts,
            texture_size: texture_size.context("Missing model")?,
            png: png.into(),
        })
    }

    pub fn default_texture(&self) -> Result<RgbaImage> {
        let [width, height] = self.texture_size;
        let mut atlas = RgbaImage::from_pixel(width, height, image::Rgba([255, 255, 255, 0]));
        if !self.png.is_empty() {
            let texture = image::load_from_memory_with_format(&self.png, image::ImageFormat::Png)?
                .into_rgba8();
            // The legacy templates are drawn at (0,0) at their original dimensions.
            // The cape is 22x17 on a 64x32 sheet; the crystal is larger than its sheet.
            image::imageops::overlay(&mut atlas, &texture, 0, 0);
        }
        Ok(atlas)
    }

    pub fn base_image(&self, use_texture_base: bool) -> Result<RgbaImage> {
        if use_texture_base && !self.png.is_empty() {
            return self.default_texture();
        }
        let [width, height] = self.texture_size;
        let mut sheet = RgbaImage::from_pixel(width, height, image::Rgba([255, 255, 255, 0]));
        for part in &self.parts {
            for face in &part.faces {
                let rgb = part.pose.transform_vector3(face.normal()) * 0.5 + Vec3::splat(0.5);
                // Increasing HSL lightness preserves hue and saturation. Scale
                // the RGB deviations about their common HSL lightness midpoint.
                let l = (rgb.max_element() + rgb.min_element()) * 0.5;
                let bright = (l + 0.1).min(1.);
                let ratio = if l == 0. || l == 1. {
                    0.
                } else {
                    bright.min(1. - bright) / l.min(1. - l)
                };
                let highlight = Vec3::splat(bright) + (rgb - Vec3::splat(l)) * ratio;
                let color = |rgb: Vec3| {
                    image::Rgba([
                        (255. * rgb.x) as u8,
                        (255. * rgb.y) as u8,
                        (255. * rgb.z) as u8,
                        if part.overlay { 127 } else { 255 },
                    ])
                };
                let base = color(rgb);
                let alternate = if part.overlay { base } else { color(highlight) };
                let [x0, y0, x1, y1] = face.bounds([width, height]);
                for y in y0..y1 {
                    for x in x0..x1 {
                        sheet.put_pixel(x, y, if (x + y) % 2 == 0 { base } else { alternate });
                    }
                }
            }
        }
        Ok(sheet)
    }

    pub fn is_player(&self) -> bool {
        matches!(
            self.id.as_str(),
            "Players/Steve" | "Players/Alex" | "Players/Steve (Minimal)" | "Players/Alex (Minimal)"
        )
    }

    /// Apply one frame of a walk cycle to a fresh copy of the player model.
    /// Each Techne part rotates about its own attachment point, including its outer layer.
    pub fn pose_walk(&mut self, phase: f32, strength: f32) {
        let strength = strength.clamp(0., 1.);
        let swing = 0.65 * strength * phase.sin();
        let nod = 0.12 * strength * (phase * 0.5).sin();
        for part in &mut self.parts {
            let rotation = match part.kind.as_str() {
                "RightArm" | "RightArmArmor" | "LeftLeg" | "LeftLegArmor" => {
                    Mat4::from_rotation_x(swing)
                }
                "LeftArm" | "LeftArmArmor" | "RightLeg" | "RightLegArmor" => {
                    Mat4::from_rotation_x(-swing)
                }
                "Head" | "Helmet" => Mat4::from_rotation_y(nod),
                _ => continue,
            };
            part.pose *= rotation;
        }
    }

    pub fn supports_first_person(&self, [width, height]: [u32; 2]) -> bool {
        self.is_player()
            && width > 0
            && height > 0
            && u64::from(width) * u64::from(self.texture_size[1])
                == u64::from(height) * u64::from(self.texture_size[0])
    }

    /// Texture-sheet labels use the model-space directions from the original editor.
    pub fn uv_faces(&self, size: [u32; 2]) -> Vec<(String, [u32; 4])> {
        let mut faces = Vec::new();
        for part in &self.parts {
            for face in &part.faces {
                let bounds = face.bounds(size);
                if bounds[0] >= bounds[2] || bounds[1] >= bounds[3] {
                    continue;
                }
                let n = part.pose.transform_vector3(face.normal());
                let abs = n.abs();
                let side = if abs.y >= abs.x && abs.y >= abs.z {
                    if n.y > 0. { "Bottom" } else { "Top" }
                } else if abs.x >= abs.z {
                    if n.x > 0. { "Right" } else { "Left" }
                } else if n.z > 0. {
                    "Back"
                } else {
                    "Front"
                };
                faces.push((format!("{} {side}", part.name), bounds));
            }
        }
        faces
    }

    pub fn face_bounds(&self, [x, y]: [u32; 2], size: [u32; 2]) -> Option<[u32; 4]> {
        self.parts
            .iter()
            .flat_map(|p| &p.faces)
            .map(|f| f.bounds(size))
            .find(|&[a, b, c, d]| x >= a && y >= b && x < c && y < d)
    }
}

fn field<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.children()
        .find(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case(name))?
        .text()
        .map(str::trim)
}

fn numbers<const N: usize>(text: &str) -> Result<[f32; N]> {
    let mut out = [0.0_f32; N];
    let mut items = text.split(',');
    for value in &mut out {
        *value = items.next().context("Missing coordinate")?.trim().parse()?;
        ensure!(value.is_finite(), "Invalid coordinate");
    }
    if items.next().is_some() {
        bail!("Too many coordinates");
    }
    Ok(out)
}

impl Part {
    fn parse(node: Node<'_, '_>, tex: Vec2) -> Result<Self> {
        let xyz = |name: &str| -> Result<Vec3> {
            Ok(Vec3::from_array(numbers(
                field(node, name).unwrap_or("0,0,0"),
            )?))
        };
        let flag = |name: &str| field(node, name).is_some_and(|v| v.eq_ignore_ascii_case("true"));
        let min = xyz("Offset")?;
        let size = xyz("Size")?;
        let position = xyz("Position")?;
        let [rx, ry, rz] = xyz("Rotation")?.to_array().map(f32::to_radians);
        let scale: f32 = field(node, "Scale").unwrap_or("0").parse()?;
        ensure!(
            size.min_element() >= 0.0 && scale.is_finite(),
            "Invalid box dimensions"
        );
        let mirrored = flag("IsMirrored");
        let mut lo = min - Vec3::splat(scale);
        let mut hi = min + size + Vec3::splat(scale);
        if mirrored {
            std::mem::swap(&mut lo.x, &mut hi.x);
        }
        let corners = [
            [lo.x, lo.y, lo.z],
            [hi.x, lo.y, lo.z],
            [hi.x, hi.y, lo.z],
            [lo.x, hi.y, lo.z],
            [lo.x, lo.y, hi.z],
            [hi.x, lo.y, hi.z],
            [hi.x, hi.y, hi.z],
            [lo.x, hi.y, hi.z],
        ]
        .map(Vec3::from_array);
        let off = Vec2::from_array(numbers(field(node, "TextureOffset").unwrap_or("0,0"))?);
        let [w, h, d] = size.to_array();
        let side = |idx: [usize; 4], u: f32, v: f32, u2: f32, v2: f32| {
            let mut p = idx.map(|i| corners[i]);
            let mut uv =
                [[u2, v], [u, v], [u, v2], [u2, v2]].map(|x| (Vec2::from_array(x) + off) / tex);
            if mirrored {
                p.reverse();
                uv.reverse();
            }
            Quad { p, uv }
        };
        let faces = [
            side([5, 1, 2, 6], d + w, d, 2. * d + w, d + h),
            side([0, 4, 7, 3], 0., d, d, d + h),
            side([5, 4, 0, 1], d, 0., d + w, d),
            side([2, 3, 7, 6], d + w, d, d + 2. * w, 0.),
            side([1, 0, 3, 2], d, d, d + w, d + h),
            side([4, 5, 6, 7], 2. * d + w, d, 2. * d + 2. * w, d + h),
        ];
        Ok(Part {
            name: node
                .attribute("Name")
                .or_else(|| node.attribute("name"))
                .unwrap_or("Box")
                .into(),
            kind: field(node, "Part").unwrap_or("None").into(),
            visible: true,
            overlay: flag("IsArmor"),
            solid: flag("IsSolid"),
            min,
            size,
            faces,
            layer_cache: Default::default(),
            pose: Mat4::from_translation(position)
                * Mat4::from_rotation_z(rz)
                * Mat4::from_rotation_y(ry)
                * Mat4::from_rotation_x(rx),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_walk_rotates_limbs_and_clothing_together_around_their_joints() {
        for id in ["Players/Steve", "Players/Alex"] {
            let neutral = Model::builtin(id).unwrap();
            let mut walking = neutral.clone();
            walking.pose_walk(std::f32::consts::FRAC_PI_2, 1.);
            for (rest, posed) in neutral.parts.iter().zip(&walking.parts) {
                assert_eq!(rest.pose.w_axis, posed.pose.w_axis, "{}", rest.name);
            }
            let pose = |kind: &str| walking.parts.iter().find(|p| p.kind == kind).unwrap().pose;
            for (limb, armor) in [
                ("LeftArm", "LeftArmArmor"),
                ("RightArm", "RightArmArmor"),
                ("RightLeg", "RightLegArmor"),
                ("LeftLeg", "LeftLegArmor"),
            ] {
                assert_eq!(pose(limb), pose(armor));
            }
            assert!(pose("LeftArm").y_axis.z * pose("LeftLeg").y_axis.z < 0.);
            assert!(pose("RightArm").y_axis.z * pose("LeftArm").y_axis.z < 0.);
        }
    }
}
