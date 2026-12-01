use crate::{Color, DocId, color, decode_png};
use image::{Rgba, RgbaImage};
use std::{collections::HashMap, sync::Arc};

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
    pub(crate) fn texels(
        &self,
        x: u32,
        y: u32,
        size: (u32, u32),
    ) -> impl Iterator<Item = (usize, u32, u32, u8)> + '_ {
        let left = x as i64 - (self.width / 2) as i64;
        let top = y as i64 - (self.height / 2) as i64;
        self.alpha
            .iter()
            .enumerate()
            .filter_map(move |(index, &alpha)| {
                let px = left + (index % self.width as usize) as i64;
                let py = top + (index / self.width as usize) as i64;
                (alpha != 0 && (0..size.0 as i64).contains(&px) && (0..size.1 as i64).contains(&py))
                    .then_some((index, px as u32, py as u32, alpha))
            })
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
pub(crate) struct Stroke {
    pub tool: Tool,
    pub id: DocId,
    pub before_revision: u64,
    pub after_revision: u64,
    pub points: HashMap<(u32, u32), Touched>,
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
            points: HashMap::new(),
            previous: None,
            random: after_revision.wrapping_add(0x9e3779b97f4a7c15),
            filled: false,
        }
    }
    fn random_signed(&mut self) -> f32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        (self.random >> 40) as f32 / 8_388_608.0 - 1.0
    }

    fn write(&mut self, image: &mut RgbaImage, xy: (u32, u32), new: Color, coverage: u8) {
        let pixel = image.get_pixel_mut(xy.0, xy.1);
        if pixel.0 != new {
            let touched = self.points.entry(xy).or_insert(Touched {
                color: pixel.0,
                alpha: 0,
            });
            touched.alpha = touched.alpha.saturating_add(coverage);
            *pixel = Rgba(new);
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

        let brush = &settings.brush;
        if settings.tool == Tool::Stamp {
            if settings.shift {
                let mut pixels = vec![[0; 4]; brush.alpha.len()];
                for (index, xx, yy, _) in brush.texels(x, y, image.dimensions()) {
                    pixels[index] = image.get_pixel(xx, yy).0;
                }
                *stamp = Some(Stamp {
                    brush: brush.clone(),
                    pixels,
                });
                return;
            }
            if !stamp.as_ref().is_some_and(|sample| &sample.brush == brush) {
                *stamp = None;
                return;
            }
        }

        for (index, xx, yy, mask) in brush.texels(x, y, image.dimensions()) {
            let old = image.get_pixel(xx, yy).0;
            let sampled = match settings.tool {
                Tool::Stamp => stamp.as_ref().expect("matched stamp").pixels[index],
                _ => ink,
            };
            let mut coverage = (u16::from(mask) * u16::from(ink[3]) / 255) as u8;
            if settings.tool == Tool::Stamp {
                coverage = (u16::from(coverage) * u16::from(sampled[3]) / 255) as u8;
            }
            let xy = (xx, yy);
            if !settings.incremental || matches!(settings.tool, Tool::Noise | Tool::Eraser) {
                let used = self.points.get(&xy).map_or(0, |p| p.alpha);
                coverage = coverage.min(sampled[3].saturating_sub(used));
            }
            if coverage == 0 && settings.tool != Tool::Eraser {
                continue;
            }
            let strength = settings.exposure.clamp(0.0, 1.0) * coverage as f32 / 255.0;
            let inverted = settings.inverted ^ settings.shift;
            let new = match settings.tool {
                Tool::Eraser => [0; 4],
                Tool::Pencil | Tool::Stamp => {
                    let mut source = sampled;
                    source[3] = coverage;
                    color::blend(source, old)
                }
                Tool::DodgeBurn => {
                    let keep = ((1.0 - strength / 10.0) * 255.0) as u16;
                    let burn = |c: u8| (u16::from(c) * keep / 255) as u8;
                    let mut color = old;
                    for c in &mut color[..3] {
                        *c = if inverted {
                            burn(*c)
                        } else {
                            255 - burn(255 - *c)
                        };
                    }
                    // The fork's dodge applies the inverse multiply to alpha
                    // as well. Burn explicitly restores the original alpha.
                    if !inverted {
                        color[3] = 255 - burn(255 - old[3]);
                    }
                    color
                }
                Tool::DarkenLighten => {
                    color::adjust_lightness(old, strength * if inverted { -0.2 } else { 0.2 })
                }
                Tool::Noise => {
                    let mut hsv = color::to_hsv(old);
                    hsv[2] += self.random_signed() * settings.noise.clamp(0.0, 1.0);
                    color::from_hsv(hsv, old[3])
                }
                Tool::Fill | Tool::Dropper => unreachable!(),
            };
            self.write(image, xy, new, coverage);
        }
    }

    fn fill(
        &mut self,
        image: &mut RgbaImage,
        start: (u32, u32),
        replacement: Color,
        settings: &PaintOptions,
    ) {
        let target = image.get_pixel(start.0, start.1).0;
        let tolerance = (settings.threshold.clamp(0.0, 1.0).powi(2) * 255.0) as u8;
        if tolerance == 0 && target == replacement {
            return;
        }
        let [left, top, width, height] =
            settings
                .face
                .unwrap_or([0, 0, image.width(), image.height()]);
        let right = left.saturating_add(width).min(image.width());
        let bottom = top.saturating_add(height).min(image.height());
        if !(left..right).contains(&start.0) || !(top..bottom).contains(&start.1) {
            return;
        }
        let region_width = (right - left) as usize;
        let mut visited = vec![false; region_width * (bottom - top) as usize];
        let mut pending = vec![start];
        while let Some((x, y)) = pending.pop() {
            let pos = (y - top) as usize * region_width + (x - left) as usize;
            if std::mem::replace(&mut visited[pos], true) {
                continue;
            }
            let color = image.get_pixel(x, y).0;
            if (0..4).any(|c| color[c].abs_diff(target[c]) > tolerance) {
                continue;
            }
            self.write(image, (x, y), replacement, 255);
            if x > left {
                pending.push((x - 1, y));
            }
            if x + 1 < right {
                pending.push((x + 1, y));
            }
            if y > top {
                pending.push((x, y - 1));
            }
            if y + 1 < bottom {
                pending.push((x, y + 1));
            }
        }
    }
}
