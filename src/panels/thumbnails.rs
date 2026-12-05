use gpui_kit::{App, Asset, RenderImage};
use image::{
    DynamicImage, Frame, ImageDecoder, Limits, RgbaImage, codecs::png::PngDecoder, imageops,
};
use std::{fs::File, io::BufReader, path::PathBuf, sync::Arc, time::SystemTime};

#[derive(Clone, Hash)]
pub(super) enum Thumbnail {
    Skin(PathBuf, Option<SystemTime>),
    Cape(usize),
}

fn head(image: &RgbaImage) -> Option<RgbaImage> {
    let unit = image.width() / 8;
    if unit == 0 || unit * 2 > image.height() {
        return None;
    }
    let mut face = imageops::crop_imm(image, unit, unit, unit, unit).to_image();
    let hat = imageops::crop_imm(image, unit * 5, unit, unit, unit);
    imageops::overlay(&mut face, &*hat, 0, 0);
    face.pixels().any(|p| p[3] != 0).then_some(face)
}

impl Asset for Thumbnail {
    type Source = Thumbnail;
    type Output = Option<Arc<RenderImage>>;

    #[allow(clippy::manual_async_fn)]
    fn load(
        source: Self::Source,
        _: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        async move {
            let (pixels, width, height) = match source {
                Thumbnail::Skin(path, _) => {
                    let mut decoder =
                        PngDecoder::new(BufReader::new(File::open(&path).ok()?)).ok()?;
                    decoder.set_limits(Limits::default()).ok()?;
                    let image = DynamicImage::from_decoder(decoder).ok()?.into_rgba8();
                    (head(&image)?, 64, 64)
                }
                Thumbnail::Cape(index) => {
                    let cape = mcskin_library::OFFICIAL_CAPES.get(index)?;
                    let image = mcskin_editor::decode_png(cape.png).ok()?;
                    let scale = image.width() / 64;
                    if scale == 0 || image.height() < scale * 17 {
                        return None;
                    }
                    (
                        imageops::crop_imm(&image, scale, scale, 10 * scale, 16 * scale).to_image(),
                        50,
                        80,
                    )
                }
            };
            let mut thumbnail =
                imageops::resize(&pixels, width, height, imageops::FilterType::Nearest);
            for px in thumbnail.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
            }
            Some(Arc::new(RenderImage::new(vec![Frame::new(thumbnail)])))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    #[test]
    fn thumbnail_composites_the_hat_over_the_front_at_hd_scale() {
        let mut sheet = RgbaImage::new(128, 64);
        sheet.put_pixel(17, 18, Rgba([40, 70, 90, 255]));
        sheet.put_pixel(81, 18, Rgba([210, 10, 20, 255]));
        sheet.put_pixel(18, 19, Rgba([20, 80, 40, 255]));
        let head = head(&sheet).unwrap();
        assert_eq!(head.dimensions(), (16, 16));
        assert_eq!(head.get_pixel(1, 2), &Rgba([210, 10, 20, 255]));
        assert_eq!(head.get_pixel(2, 3), &Rgba([20, 80, 40, 255]));
    }

    #[test]
    fn empty_head_regions_use_the_explorer_placeholder() {
        let mut sheet = RgbaImage::new(64, 32);
        sheet.put_pixel(4, 20, Rgba([255; 4]));
        assert!(head(&sheet).is_none());
    }
}
