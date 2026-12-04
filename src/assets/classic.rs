use crate::ui::ui_size;
use gpui::{App, IntoElement, RenderOnce, Styled, Window, div, img, prelude::*};
use gpui_kit::component::ActiveTheme;
use image::{ImageFormat, Rgba, RgbaImage, imageops};
use std::io::Cursor;

pub(crate) const OUTLINE_WIDTH: u32 = 2;

#[derive(IntoElement)]
pub(super) struct ClassicIcon {
    pub(super) path: &'static str,
    pub(super) size: f32,
}

impl RenderOnce for ClassicIcon {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let size = self.size;
        let bounds = div().relative().flex_shrink_0().size(ui_size(size));
        if cx.theme().is_dark() {
            let pad = OUTLINE_WIDTH as f32;
            bounds.child(
                img(outlined_path(self.path, size.round() as u32))
                    .absolute()
                    .left(ui_size(-pad))
                    .top(ui_size(-pad))
                    .size(ui_size(size + 2. * pad)),
            )
        } else {
            bounds.child(img(self.path).size_full())
        }
    }
}

pub(crate) fn outlined_path(path: &str, size: u32) -> String {
    format!("outlined/{size}/{path}")
}

// GPUI caches each generated asset by path. Include the display size so a
// twelve-pixel menu glyph and a larger explorer glyph both get a two-pixel rim.
pub(super) fn load_outlined(variant: &str) -> anyhow::Result<Option<Vec<u8>>> {
    let Some((size, path)) = variant.split_once('/') else {
        return Ok(None);
    };
    let Some(size) = size.parse::<u32>().ok().filter(|n| (1..=256).contains(n)) else {
        return Ok(None);
    };
    let Some((_, bytes)) = super::ORIGINALS.iter().find(|(name, _)| *name == path) else {
        return Ok(None);
    };
    const SCALE: u32 = 2;
    let side = size * SCALE;
    let glyph = image::load_from_memory(bytes)?
        .resize(side, side, imageops::FilterType::Nearest)
        .into_rgba8();
    let pad = SCALE * OUTLINE_WIDTH;
    let mut bitmap = RgbaImage::new(side + 2 * pad, side + 2 * pad);
    let x_offset = (side - glyph.width()) / 2;
    let y_offset = (side - glyph.height()) / 2;
    for (x, y, pixel) in glyph.enumerate_pixels() {
        let alpha = pixel[3];
        if alpha == 0 {
            continue;
        }
        for dy in 0..=2 * pad {
            for dx in 0..=2 * pad {
                if dx.abs_diff(pad).pow(2) + dy.abs_diff(pad).pow(2) <= pad.pow(2) {
                    let rim = bitmap.get_pixel_mut(x + x_offset + dx, y + y_offset + dy);
                    *rim = Rgba([0xd7, 0xda, 0xe0, rim[3].max(alpha)]);
                }
            }
        }
    }
    imageops::overlay(
        &mut bitmap,
        &glyph,
        (x_offset + pad).into(),
        (y_offset + pad).into(),
    );
    let mut png = Cursor::new(Vec::new());
    bitmap.write_to(&mut png, ImageFormat::Png)?;
    Ok(Some(png.into_inner()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::Assets;
    use gpui::AssetSource;

    #[test]
    fn classic_outline_keeps_the_artwork_and_stays_two_pixels_at_each_size() {
        let path = "original/noise.png";
        let original = image::load_from_memory(&Assets.load(path).unwrap().unwrap()).unwrap();
        for size in [12, 16, 30] {
            let png = Assets.load(&outlined_path(path, size)).unwrap().unwrap();
            let outlined = image::load_from_memory(&png).unwrap().into_rgba8();
            let density = 2;
            let pad = 2 * density;
            assert_eq!(
                outlined.dimensions(),
                ((size + 4) * density, (size + 4) * density)
            );
            let source = original
                .resize(
                    size * density,
                    size * density,
                    imageops::FilterType::Nearest,
                )
                .into_rgba8();
            for (x, y, pixel) in source.enumerate_pixels() {
                assert_eq!(outlined.get_pixel(x + pad, y + pad), pixel);
            }
            assert_eq!(outlined.get_pixel(0, 0)[3], 0);
            for x in 0..pad {
                assert_eq!(
                    outlined.get_pixel(x, outlined.height() / 2),
                    &Rgba([0xd7, 0xda, 0xe0, 255])
                );
            }
        }
    }
}
