use crate::{Color, DocId, color, decode_png};
use image::RgbaImage;
use std::{
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
    sync::Arc,
};

#[derive(Default)]
pub(crate) struct PixelHash(u64);
impl Hasher for PixelHash {
    fn write(&mut self, _: &[u8]) {}
    fn write_u32(&mut self, i: u32) {
        self.0 = (self.0.rotate_left(5) ^ u64::from(i)).wrapping_mul(0x517cc1b727220a95);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}
pub(crate) type PointMap<V> = HashMap<(u32, u32), V, BuildHasherDefault<PixelHash>>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Pencil,
    Eraser,
    Dropper,
    DodgeBurn,
    DarkenLighten,
    Fill,
    Noise,
    Stamp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Brush {
    width: u32,
    height: u32,
    alpha: Arc<[u8]>,
}

impl Default for Brush {
    fn default() -> Self {
        Self::square(1)
    }
}

impl Brush {
    pub fn width(&self) -> u32 {
        self.width
    }
    pub fn height(&self) -> u32 {
        self.height
    }
    pub fn alpha(&self) -> &[u8] {
        &self.alpha
    }
    pub fn square(size: u32) -> Self {
        let size = size.clamp(1, 256);
        Self {
            width: size,
            height: size,
            alpha: vec![255; (size * size) as usize].into(),
        }
    }
    pub fn circle(size: u32) -> Self {
        let size = size.clamp(1, 256);
        let center = (size as f32 - 1.0) / 2.0;
        let radius = (size / 2) as f32;
        let pixels = (0..size * size)
            .map(|i| {
                let x = (i % size) as f32 - center;
                let y = (i / size) as f32 - center;
                if x * x + y * y <= radius * radius {
                    255
                } else {
                    0
                }
            })
            .collect::<Vec<_>>();
        Self {
            width: size,
            height: size,
            alpha: pixels.into(),
        }
    }
    pub fn from_png(data: &[u8]) -> image::ImageResult<Self> {
        let image = decode_png(data)?;
        let (width, height) = image.dimensions();
        Ok(Self {
            width,
            height,
            alpha: image.pixels().map(|p| p[3]).collect::<Vec<_>>().into(),
        })
    }
    pub(crate) fn for_each_texel(
        &self,
        x: u32,
        y: u32,
        (w, h): (u32, u32),
        mut f: impl FnMut(usize, u32, u32, u8),
    ) {
        let (left, top) = (
            x as i64 - (self.width / 2) as i64,
            y as i64 - (self.height / 2) as i64,
        );
        let (x0, y0) = ((-left).max(0) as u32, (-top).max(0) as u32);
        let x1 = (w as i64 - left).min(self.width as i64).max(0) as u32;
        let y1 = (h as i64 - top).min(self.height as i64).max(0) as u32;
        let bw = self.width as usize;
        for by in y0..y1 {
            let (py, row) = ((top + by as i64) as u32, by as usize * bw);
            for bx in x0..x1 {
                let idx = row + bx as usize;
                let alpha = self.alpha[idx];
                if alpha != 0 {
                    f(idx, (left + bx as i64) as u32, py, alpha);
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct PaintOptions {
    pub tool: Tool,
    pub color: Color,
    pub secondary: Color,
    pub shift: bool,
    pub brush: Brush,
    pub incremental: bool,
    pub inverted: bool,
    pub exposure: f32,
    pub noise: f32,
    pub threshold: f32,
    /// Limits a flood fill to the picked UV face (left, top, width, height).
    pub face: Option<[u32; 4]>,
}

impl Default for PaintOptions {
    fn default() -> Self {
        Self {
            tool: Tool::Pencil,
            color: [255; 4],
            secondary: [0, 0, 0, 255],
            shift: false,
            brush: Brush::default(),
            incremental: false,
            inverted: false,
            exposure: 0.70,
            noise: 0.20,
            threshold: 0.0,
            face: None,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Stamp {
    brush: Brush,
    pixels: Vec<Color>,
}
pub(crate) struct Touched {
    pub color: Color,
    alpha: u8,
}
pub(crate) struct UniformFill {
    pub before: Color,
    pub after: Color,
    pub pixels: usize,
    pub spans: Vec<(u32, u32, u32)>,
}
pub(crate) struct Stroke {
    pub tool: Tool,
    pub id: DocId,
    pub before_revision: u64,
    pub after_revision: u64,
    pub points: PointMap<Touched>,
    pub fill_spans: Option<UniformFill>,
    previous: Option<(u32, u32)>,
    random: u64,
    filled: bool,
}

impl Stroke {
    pub fn new(id: DocId, before_revision: u64, after_revision: u64) -> Self {
        Self {
            id,
            tool: Tool::Pencil,
            before_revision,
            after_revision,
            points: PointMap::default(),
            fill_spans: None,
            previous: None,
            random: after_revision,
            filled: false,
        }
    }
    pub fn is_empty(&self) -> bool {
        self.points.is_empty() && self.fill_spans.is_none()
    }
    fn random_signed(&mut self) -> f64 {
        // SplitMix64 gives adjacent stroke seeds distinct first dabs while
        // keeping a hover preview reproducible when the stroke begins.
        self.random = self.random.wrapping_add(0x9e3779b97f4a7c15);
        let mut bits = self.random;
        bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d049bb133111eb);
        bits ^= bits >> 31;
        (bits >> 11) as f64 / ((1u64 << 52) as f64) - 1.
    }

    fn write_pixel(
        &mut self,
        pixels: &mut [[u8; 4]],
        stride: usize,
        xy: (u32, u32),
        new: Color,
        coverage: u8,
    ) {
        let pixel = &mut pixels[xy.1 as usize * stride + xy.0 as usize];
        if *pixel != new {
            let touched = self.points.entry(xy).or_insert(Touched {
                color: *pixel,
                alpha: 0,
            });
            touched.alpha = touched.alpha.saturating_add(coverage);
            *pixel = new;
        }
    }

    pub fn apply(
        &mut self,
        image: &mut RgbaImage,
        x: u32,
        y: u32,
        settings: &PaintOptions,
        stamp: &mut Option<Stamp>,
    ) {
        if self.previous == Some((x, y)) {
            return;
        }
        self.previous = Some((x, y));
        self.tool = settings.tool;
        let ink = if settings.shift {
            settings.secondary
        } else {
            settings.color
        };
        if settings.tool == Tool::Fill {
            if !self.filled {
                self.fill(image, (x, y), ink, settings);
                self.filled = true;
            }
            return;
        }

        let dims = image.dimensions();
        let stride = dims.0 as usize;
        let pixels = image.as_mut().as_chunks_mut::<4>().0;
        let brush = &settings.brush;
        if settings.tool == Tool::Stamp {
            if settings.shift {
                let mut sampled = vec![[0; 4]; brush.alpha.len()];
                brush.for_each_texel(x, y, dims, |index, xx, yy, _| {
                    sampled[index] = pixels[yy as usize * stride + xx as usize];
                });
                *stamp = Some(Stamp {
                    brush: brush.clone(),
                    pixels: sampled,
                });
                return;
            }
            if !stamp.as_ref().is_some_and(|sample| &sample.brush == brush) {
                *stamp = None;
                return;
            }
        }

        let primary_opacity = f32::from(settings.color[3]) / 255.;
        let limit_retrace =
            !settings.incremental || matches!(settings.tool, Tool::Noise | Tool::Eraser);
        let exposure = settings.exposure.clamp(0.0, 1.0);
        let noise = f64::from(settings.noise.clamp(0.0, 1.0));
        let inverted = settings.inverted ^ settings.shift;
        let stamp_pixels = (settings.tool == Tool::Stamp)
            .then(|| stamp.as_ref().expect("matched stamp").pixels.as_slice());

        brush.for_each_texel(x, y, dims, |index, xx, yy, mask| {
            let old = pixels[yy as usize * stride + xx as usize];
            let sampled = stamp_pixels.map_or(ink, |s| s[index]);
            // BrushToolBase always takes the dab opacity from the primary
            // color. Shift changes the ink (or effect) and the retrace limit.
            let mut opacity = primary_opacity;
            if stamp_pixels.is_some() {
                opacity *= f32::from(sampled[3]) / 255.;
            }
            let mut coverage = (f32::from(mask) * opacity) as u8;
            if (settings.tool == Tool::Pencil && coverage == 255 && old == sampled)
                || (settings.tool == Tool::Eraser && old == [0; 4])
            {
                return;
            }
            let xy = (xx, yy);
            if limit_retrace && let Some(touched) = self.points.get(&xy) {
                if touched.alpha >= sampled[3] {
                    return;
                }
                coverage = coverage.min(sampled[3] - touched.alpha);
            }
            let strength = exposure * (f32::from(coverage) / 255.0);
            let new = match settings.tool {
                Tool::Eraser => [0; 4],
                Tool::Pencil | Tool::Stamp => {
                    color::blend([sampled[0], sampled[1], sampled[2], coverage], old)
                }
                Tool::DodgeBurn => {
                    let keep = ((1.0 - strength / 10.0) * 255.0) as u16;
                    let burn = |c: u8| (u16::from(c) * keep / 255) as u8;
                    // ColorBlending inverts normalized Color4 channels and
                    // truncates each conversion to a byte around MultiplyByte.
                    let invert = |c: u8| ((1. - f32::from(c) / 255.) * 255.) as u8;
                    let dodge = |c: u8| invert(burn(invert(c)));
                    let mut color = old;
                    for c in &mut color[..3] {
                        *c = if inverted { burn(*c) } else { dodge(*c) };
                    }
                    // The fork's dodge applies the inverse multiply to alpha
                    // as well. Burn explicitly restores the original alpha.
                    if !inverted {
                        color[3] = dodge(old[3]);
                    }
                    color
                }
                Tool::DarkenLighten => {
                    color::adjust_lightness(old, if inverted { -strength } else { strength } / 5.)
                }
                Tool::Noise => color::adjust_brightness(old, self.random_signed() * noise),
                Tool::Fill | Tool::Dropper => unreachable!(),
            };
            self.write_pixel(pixels, stride, xy, new, coverage);
        });
    }

    fn fill(
        &mut self,
        image: &mut RgbaImage,
        start: (u32, u32),
        replacement: Color,
        settings: &PaintOptions,
    ) {
        let (img_w, img_h) = image.dimensions();
        let stride = img_w as usize;
        let pixels = image.as_mut().as_chunks_mut::<4>().0;
        let target = pixels[start.1 as usize * stride + start.0 as usize];
        let tolerance = (settings.threshold.clamp(0.0, 1.0).powi(2) * 255.0) as u8;
        if tolerance == 0 && target == replacement {
            return;
        }
        let [left, top, width, height] = settings.face.unwrap_or([0, 0, img_w, img_h]);
        let right = left.saturating_add(width).min(img_w);
        let bottom = top.saturating_add(height).min(img_h);
        if !(left..right).contains(&start.0) || !(top..bottom).contains(&start.1) {
            return;
        }
        let rw = (right - left) as usize;
        let mut visited = (tolerance > 0).then(|| vec![false; rw * (bottom - top) as usize]);
        let matches = |x: u32, y: u32, pixels: &[[u8; 4]], vis: &Option<Vec<bool>>| {
            let c = pixels[y as usize * stride + x as usize];
            vis.as_ref()
                .is_none_or(|v| !v[(y - top) as usize * rw + (x - left) as usize])
                && (tolerance == 0 && c == target
                    || tolerance > 0 && (0..4).all(|i| c[i].abs_diff(target[i]) <= tolerance))
        };
        let (mut spans, mut filled, mut stack) = (Vec::new(), 0usize, vec![start]);
        while let Some((sx, y)) = stack.pop() {
            if !matches(sx, y, pixels, &visited) {
                continue;
            }
            let (mut lx, mut rx) = (sx, sx + 1);
            while lx > left && matches(lx - 1, y, pixels, &visited) {
                lx -= 1;
            }
            while rx < right && matches(rx, y, pixels, &visited) {
                rx += 1;
            }
            let (row, vrow) = (y as usize * stride, (y - top) as usize * rw);
            if let Some(vis) = &mut visited {
                vis[vrow + (lx - left) as usize..vrow + (rx - left) as usize].fill(true);
                for x in lx..rx {
                    self.write_pixel(pixels, stride, (x, y), replacement, 255);
                }
            } else {
                pixels[row + lx as usize..row + rx as usize].fill(replacement);
                spans.push((y, lx, rx));
                filled += (rx - lx) as usize;
            }
            for ny in [
                y.checked_sub(1).filter(|&ny| ny >= top),
                (y + 1 < bottom).then_some(y + 1),
            ]
            .into_iter()
            .flatten()
            {
                let mut in_span = false;
                for x in lx..rx {
                    let hit = matches(x, ny, pixels, &visited);
                    if hit && !in_span {
                        stack.push((x, ny));
                    }
                    in_span = hit;
                }
            }
        }
        if filled > 0 {
            self.fill_spans = Some(UniformFill {
                before: target,
                after: replacement,
                pixels: filled,
                spans,
            });
        }
    }
}
