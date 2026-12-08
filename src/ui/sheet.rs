use image::RgbaImage;
use mcskin_editor::DocId;
use std::sync::OnceLock;

#[derive(Clone, Copy)]
pub(super) struct SheetView {
    pub zoom: f32,
    pub pan: [f32; 2],
}

impl Default for SheetView {
    fn default() -> Self {
        Self {
            zoom: 1.,
            pan: [0.; 2],
        }
    }
}

impl SheetView {
    /// Keep the same texel under the pointer. The anchor is relative to the viewport center.
    pub fn zoom_at(&mut self, steps: f32, anchor: [f32; 2]) {
        let old = self.zoom;
        self.zoom = (old * 1.15_f32.powf(steps)).clamp(0.05, 150.);
        let factor = self.zoom / old;
        self.pan = std::array::from_fn(|i| anchor[i] - (anchor[i] - self.pan[i]) * factor);
    }

    pub fn pan_by(&mut self, delta: [f32; 2]) {
        self.pan = std::array::from_fn(|i| self.pan[i] + delta[i]);
    }

    pub fn atlas_rect(self, size: [u32; 2], image: [u32; 2]) -> [f32; 4] {
        let [sw, sh] = size.map(|v| v as f32);
        let [iw, ih] = image.map(|v| v as f32);
        let fit = (sw / iw).min(sh / ih) * 0.9 * self.zoom;
        let (width, height) = (iw * fit, ih * fit);
        [
            (sw - width) * 0.5 + self.pan[0],
            (sh - height) * 0.5 + self.pan[1],
            width,
            height,
        ]
    }
}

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
}

pub(super) fn project([x, y, w, h]: [f32; 4], dims: [u32; 2], rect: [u32; 4]) -> [i32; 4] {
    [
        x + w * rect[0] as f32 / dims[0] as f32,
        y + h * rect[1] as f32 / dims[1] as f32,
        x + w * rect[2] as f32 / dims[0] as f32,
        y + h * rect[3] as f32 / dims[1] as f32,
    ]
    .map(|n| n.round() as i32)
}

pub(super) fn to_bgra([r, g, b, a]: [u8; 4]) -> [u8; 4] {
    [b, g, r, a]
}

pub(super) fn background(
    [w, h]: [u32; 2],
    color: [u8; 4],
    checker: Option<[[u8; 4]; 2]>,
) -> RgbaImage {
    let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
    if let Some(colors) = checker {
        let row_bytes = w as usize * 4;
        let rows = [0usize, 1].map(|parity| {
            let mut row = vec![0u8; row_bytes];
            for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                *px = colors[((x >> 3) ^ parity) & 1];
            }
            row
        });
        for (y, dst) in buf.chunks_exact_mut(row_bytes).enumerate() {
            dst.copy_from_slice(&rows[(y >> 3) & 1]);
        }
    } else {
        buf.as_chunks_mut::<4>().0.fill(color);
    }
    RgbaImage::from_raw(w, h, buf).expect("background size")
}

pub(super) fn composite_bgra(
    target: &mut RgbaImage,
    [x, y, w, h]: [f32; 4],
    image: &RgbaImage,
    grid: Option<[u8; 4]>,
) {
    let (iw, ih) = (image.width() as f32, image.height() as f32);
    let [dx, dy] = [iw / w, ih / h];
    let grid = grid.map(to_bgra);
    let (tw, th) = target.dimensions();
    let (src_w, src) = (image.width() as usize, image.as_raw().as_chunks::<4>().0);
    let dst = target.as_chunks_mut::<4>().0;
    let (x0, y0) = (x.floor().max(0.) as u32, y.floor().max(0.) as u32);
    let (right, bottom) = (
        ((x + w).ceil() as u32).min(tw),
        ((y + h).ceil() as u32).min(th),
    );
    for py in y0..bottom {
        let vf = (py as f32 + 0.5 - y) * dy;
        if !(0.0..ih).contains(&vf) {
            continue;
        }
        let grid_y = grid.is_some() && vf.fract() < dy;
        let (src_row, dst_row) = (vf as usize * src_w, py as usize * tw as usize);
        for px in x0..right {
            let uf = (px as f32 + 0.5 - x) * dx;
            if !(0.0..iw).contains(&uf) {
                continue;
            }
            let c = to_bgra(src[src_row + uf as usize]);
            let out = &mut dst[dst_row + px as usize];
            let a = u32::from(c[3]);
            if a == 255 {
                *out = c;
            } else if a > 0 {
                for i in 0..3 {
                    out[i] = ((u32::from(c[i]) * a + u32::from(out[i]) * (255 - a)) / 255) as u8;
                }
                out[3] = 255;
            }
            if let Some(color) = grid
                && (grid_y || uf.fract() < dx)
            {
                blend(out, color);
            }
        }
    }
}

fn blend(pixel: &mut [u8; 4], color: [u8; 4]) {
    let alpha = u32::from(color[3]);
    let inv = 255 - alpha;
    for channel in 0..3 {
        pixel[channel] =
            ((u32::from(color[channel]) * alpha + u32::from(pixel[channel]) * inv + 127) / 255)
                as u8;
    }
}

pub(super) fn line_rect(image: &mut RgbaImage, [x, y, r, b]: [i32; 4], color: [u8; 4], width: u8) {
    let right = r.min(image.width() as i32 - 1);
    let bottom = b.min(image.height() as i32 - 1);
    let width = i32::from(width);
    for row in y.max(0)..=bottom {
        let left = x.max(0);
        let spans = if row < y + width || row > b - width {
            [left..right + 1, 0..0]
        } else {
            [
                left..(x + width).min(right + 1),
                (r - width + 1).max(x + width).max(left)..right + 1,
            ]
        };
        for col in spans.into_iter().flatten() {
            blend(&mut image.get_pixel_mut(col as u32, row as u32).0, color);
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
        mcskin_editor::decode_png(include_bytes!("../../assets/tinyfont.png"))
            .expect("embedded UV font")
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
                            blend(&mut image.get_pixel_mut(px as u32, py as u32).0, ink);
                        }
                    }
                }
            }
        }
        x += (width as i32 + 1) * scale;
    }
}

macro_rules! overlays {
    ($($name:literal),* $(,)?) => {
        pub(super) const OVERLAYS: &[(&str, &[u8])] = &[$(
            ($name, include_bytes!(concat!("../../assets/Overlays/", $name))),
        )*];
    };
}

overlays!(
    "Default white.png",
    "Default.png",
    "No text white.png",
    "No text.png",
    "Ponyblacktransparent.png",
    "Ponyoverlay.png",
    "Ponywhitetransparent.png",
    "ponysolidblack.png",
    "ponysolidwhite.png",
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_zoom_keeps_the_panned_texel_under_the_pointer() {
        let mut view = SheetView::default();
        let size = [640, 320];
        let image = [128, 64];
        let [x, y, width, height] = view.atlas_rect(size, image);
        assert_eq!(width / height, 2.);
        view.pan_by([12., -7.]);
        let [mx, my, ..] = view.atlas_rect(size, image);
        assert_eq!([mx - x, my - y], [12., -7.]);
        let pointer = [size[0] as f32 * 0.75, size[1] as f32 * 0.25];
        let uv = [(pointer[0] - mx) / width, (pointer[1] - my) / height];
        let anchor = std::array::from_fn(|i| pointer[i] - size[i] as f32 * 0.5);
        view.zoom_at(6., anchor);
        let [nx, ny, nw, nh] = view.atlas_rect(size, image);
        assert!(nw > width && nh > height);
        assert!((nx + uv[0] * nw - pointer[0]).abs() < 0.001);
        assert!((ny + uv[1] * nh - pointer[1]).abs() < 0.001);
        view.zoom_at(1000., anchor);
        assert_eq!(view.zoom, 150.);
        view.zoom_at(-1000., anchor);
        assert_eq!(view.zoom, 0.05);
    }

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
        let texture = RgbaImage::from_pixel(2, 2, image::Rgba([50, 120, 200, 255]));
        composite_bgra(
            &mut target,
            [0., 0., 8., 8.],
            &texture,
            Some([250, 120, 0, 128]),
        );
        assert_eq!(target.get_pixel(4, 2).0, to_bgra([150, 120, 100, 255]));
        assert_eq!(target.get_pixel(1, 1).0, to_bgra(texture.get_pixel(0, 0).0));

        line_rect(&mut target, [-1, 1, 6, 6], [0, 200, 40, 255], 2);
        assert_eq!(target.get_pixel(0, 3).0, [0, 200, 40, 255]);
        assert_eq!(target.get_pixel(5, 3).0, [0, 200, 40, 255]);
        assert_eq!(target.get_pixel(3, 3).0, to_bgra(texture.get_pixel(0, 0).0));
    }
}
