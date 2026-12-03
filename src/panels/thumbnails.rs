use gpui_kit::{App, Asset, RenderImage};
use image::{Frame, RgbaImage, imageops};
#[cfg(target_family = "wasm")]
use std::hash::{Hash, Hasher};
#[cfg(not(target_family = "wasm"))]
use std::time::SystemTime;
use std::{path::PathBuf, sync::Arc};

#[derive(Clone)]
#[cfg_attr(not(target_family = "wasm"), derive(Hash))]
pub(super) enum Thumbnail {
    #[cfg(not(target_family = "wasm"))]
    Skin(PathBuf, Option<SystemTime>),
    #[cfg(target_family = "wasm")]
    BrowserSkin(PathBuf, u64, Arc<[u8]>),
    Cape(usize),
}

// A path and its library revision identify the PNG without hashing it on each redraw.
#[cfg(target_family = "wasm")]
impl Hash for Thumbnail {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::BrowserSkin(path, revision, _) => (path, revision).hash(state),
            Self::Cape(index) => index.hash(state),
        }
    }
}

impl Asset for Thumbnail {
    type Source = Thumbnail;
    type Output = Option<Arc<RenderImage>>;

    fn load(
        source: Self::Source,
        _: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        async move {
            let (pixels, width, height) = match source {
                #[cfg(target_family = "wasm")]
                Thumbnail::BrowserSkin(_, _, png) => {
                    let image = mcskin_editor::decode_png(&png).ok()?;
                    (head(&image)?, 64, 64)
                }
                #[cfg(not(target_family = "wasm"))]
                Thumbnail::Skin(path, _) => {
                    let image = image::ImageReader::open(path)
                        .ok()?
                        .with_guessed_format()
                        .ok()?
                        .decode()
                        .ok()?
                        .into_rgba8();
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
            for px in thumbnail.pixels_mut() {
                px.0.swap(0, 2);
            }
            Some(Arc::new(RenderImage::new(vec![Frame::new(thumbnail)])))
        }
    }
}

fn head(image: &RgbaImage) -> Option<RgbaImage> {
    let unit = image.width() / 8;
    if unit == 0 || unit * 2 > image.height() {
        return None;
    }
    let mut front = imageops::crop_imm(image, unit, unit, unit, unit).to_image();
    let hat = imageops::crop_imm(image, unit * 5, unit, unit, unit).to_image();
    imageops::overlay(&mut front, &hat, 0, 0);
    Some(front)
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
}
