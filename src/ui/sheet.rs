use image::{Rgba, RgbaImage};
use mcskin_editor::DocId;
use std::sync::OnceLock;

#[derive(Clone, Copy)]
pub(super) struct Sheet {
    pub id: DocId,
    pub dims: [u32; 2],
    pub rect: [f32; 4],
}

impl Sheet {
    pub fn pixel(self, position: [f32; 2]) -> Option<[u32; 2]> {
        let [x, y, w, h] = self.rect;
        let u = (position[0] - x) / w;
        let v = (position[1] - y) / h;
        if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
            return None;
        }
        Some([
            (u * self.dims[0] as f32) as u32,
            (v * self.dims[1] as f32) as u32,
        ])
    }
    pub fn project(self, rect: [u32; 4]) -> [i32; 4] {
        let [x, y, w, h] = self.rect;
        [
            x + w * rect[0] as f32 / self.dims[0] as f32,
            y + h * rect[1] as f32 / self.dims[1] as f32,
            x + w * rect[2] as f32 / self.dims[0] as f32,
            y + h * rect[3] as f32 / self.dims[1] as f32,
        ]
        .map(|n| n.round() as i32)
    }
}

pub(super) fn background(
    [w, h]: [u32; 2],
    color: [u8; 4],
    checker: Option<[[u8; 4]; 2]>,
) -> RgbaImage {
    match checker {
        Some(colors) => RgbaImage::from_fn(w, h, |x, y| {
            Rgba(colors[(((x / 8) ^ (y / 8)) & 1) as usize])
        }),
        None => RgbaImage::from_pixel(w, h, Rgba(color)),
    }
}

pub(super) fn composite(
    target: &mut RgbaImage,
    sheet: Sheet,
    image: &RgbaImage,
    grid: Option<[u8; 4]>,
) {
    let [x, y, w, h] = sheet.rect;
    let [dx, dy] = [sheet.dims[0] as f32 / w, sheet.dims[1] as f32 / h];
    let right = ((x + w).ceil() as u32).min(target.width());
    let bottom = ((y + h).ceil() as u32).min(target.height());
    for py in (y.floor() as u32)..bottom {
        for px in (x.floor() as u32)..right {
            let pos = [px as f32 + 0.5, py as f32 + 0.5];
            let Some([u, v]) = sheet.pixel(pos) else {
                continue;
            };
            let c = image.get_pixel(u, v);
            let out = target.get_pixel_mut(px, py);
            let alpha = c[3] as u32;
            if alpha == 255 {
                *out = *c;
            } else if alpha > 0 {
                for i in 0..3 {
                    out[i] = ((c[i] as u32 * alpha + out[i] as u32 * (255 - alpha)) / 255) as u8;
                }
                out[3] = 255;
            }
            if let Some(color) = grid
                && (((pos[0] - x) * dx).fract() < dx || ((pos[1] - y) * dy).fract() < dy)
            {
                blend(out, color);
            }
        }
    }
}

fn blend(pixel: &mut Rgba<u8>, color: [u8; 4]) {
    let alpha = u32::from(color[3]);
    for channel in 0..3 {
        pixel[channel] =
            ((u32::from(color[channel]) * alpha + u32::from(pixel[channel]) * (255 - alpha) + 127)
                / 255) as u8;
    }
}

pub(super) fn line_rect(image: &mut RgbaImage, [x, y, r, b]: [i32; 4], color: [u8; 4], width: u8) {
    let right = r.min(image.width() as i32 - 1);
    let bottom = b.min(image.height() as i32 - 1);
    let width = i32::from(width);
    for row in y.max(0)..=bottom {
        let left = x.max(0);
        if row < y + width || row > b - width {
            for col in left..=right {
                blend(image.get_pixel_mut(col as u32, row as u32), color);
            }
        } else {
            for col in left..=(x + width - 1).min(right) {
                blend(image.get_pixel_mut(col as u32, row as u32), color);
            }
            for col in (r - width + 1).max(x + width).max(left)..=right {
                blend(image.get_pixel_mut(col as u32, row as u32), color);
            }
        }
    }
}

pub(super) fn label(
    image: &mut RgbaImage,
    text: &str,
    [l, t, r, b]: [i32; 4],
    color: [u8; 4],
    scale: u8,
) {
    static FONT: OnceLock<RgbaImage> = OnceLock::new();
    let font = FONT.get_or_init(|| {
        image::load_from_memory(include_bytes!("../../assets/tinyfont.png"))
            .expect("embedded UV font")
            .into_rgba8()
    });
    let scale = i32::from(scale);
    let start = l + 2 * scale;
    let mut x = start;
    let mut y = t;
    for ch in text.bytes().filter(|c| c.is_ascii_graphic() || *c == b' ') {
        if x + 6 * scale >= r {
            x = start;
            y += 6 * scale;
        }
        if y + 6 * scale >= b {
            break;
        }
        let cell = u32::from(ch - 32);
        let mut width = if ch == b' ' { 4 } else { 0 };
        for yy in 0..8 {
            for xx in 0..8 {
                let alpha = font.get_pixel(cell % 16 * 8 + xx, cell / 16 * 8 + yy)[3];
                if alpha < 100 {
                    continue;
                }
                width = width.max(xx + 1);
                let left = x + xx as i32 * scale;
                let top = y + yy as i32 * scale;
                for (offset, ink) in [(scale, [0, 0, 0, color[3]]), (0, color)] {
                    for py in
                        (top + offset).max(0)..(top + offset + scale).min(image.height() as i32)
                    {
                        for px in (left + offset).max(0)
                            ..(left + offset + scale).min(image.width() as i32)
                        {
                            blend(image.get_pixel_mut(px as u32, py as u32), ink);
                        }
                    }
                }
            }
        }
        x += (width as i32 + 1) * scale;
    }
}

pub(super) const OVERLAYS: &[(&str, &[u8])] = &[
    (
        "Default white.png",
        include_bytes!("../../assets/Overlays/Default white.png"),
    ),
    (
        "Default.png",
        include_bytes!("../../assets/Overlays/Default.png"),
    ),
    (
        "No text white.png",
        include_bytes!("../../assets/Overlays/No text white.png"),
    ),
    (
        "No text.png",
        include_bytes!("../../assets/Overlays/No text.png"),
    ),
    (
        "Ponyblacktransparent.png",
        include_bytes!("../../assets/Overlays/Ponyblacktransparent.png"),
    ),
    (
        "Ponyoverlay.png",
        include_bytes!("../../assets/Overlays/Ponyoverlay.png"),
    ),
    (
        "Ponywhitetransparent.png",
        include_bytes!("../../assets/Overlays/Ponywhitetransparent.png"),
    ),
    (
        "ponysolidblack.png",
        include_bytes!("../../assets/Overlays/ponysolidblack.png"),
    ),
    (
        "ponysolidwhite.png",
        include_bytes!("../../assets/Overlays/ponysolidwhite.png"),
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkerboard_repeats_the_two_configured_colors() {
        let colors = [[240, 190, 40, 255], [35, 65, 90, 255]];
        let target = background([17, 16], [0; 4], Some(colors));
        for (x, y, color) in [
            (0, 0, 0),
            (7, 7, 0),
            (8, 0, 1),
            (0, 8, 1),
            (15, 15, 0),
            (16, 8, 1),
        ] {
            assert_eq!(target.get_pixel(x, y).0, colors[color]);
        }
    }

    #[test]
    fn translucent_grid_and_guide_colors_leave_interior_pixels_intact() {
        let mut target = background([8, 8], [0, 0, 0, 255], None);
        let texture = RgbaImage::from_pixel(2, 2, Rgba([50, 120, 200, 255]));
        let sheet = Sheet {
            id: 1,
            dims: [2, 2],
            rect: [0., 0., 8., 8.],
        };
        composite(&mut target, sheet, &texture, Some([250, 120, 0, 128]));
        assert_eq!(target.get_pixel(4, 2).0, [150, 120, 100, 255]);
        assert_eq!(target.get_pixel(1, 1), texture.get_pixel(0, 0));

        line_rect(&mut target, [-1, 1, 6, 6], [0, 200, 40, 255], 2);
        assert_eq!(target.get_pixel(0, 3).0, [0, 200, 40, 255]);
        assert_eq!(target.get_pixel(5, 3).0, [0, 200, 40, 255]);
        assert_eq!(target.get_pixel(3, 3), texture.get_pixel(0, 0));
    }
}
