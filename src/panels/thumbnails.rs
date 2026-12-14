use crate::session::Session;
use gpui_kit::{App, Asset, Global, RenderImage, Window};
use image::{Frame, RgbaImage, imageops};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Weak},
    time::SystemTime,
};

#[derive(Clone, Hash, PartialEq, Eq)]
pub(crate) enum Thumbnail {
    Skin(PathBuf, Option<SystemTime>),
    SkinBody(PathBuf, Option<SystemTime>, Option<bool>),
    SkinMap(PathBuf, Option<SystemTime>),
    Cape(usize),
}

// A file thumbnail can have several sizes, models and successive timestamps.
// Retain only those actually used by the editor in the last frame.
#[derive(Default)]
struct Requested {
    files: HashMap<Thumbnail, bool>,
    projects: HashMap<PathBuf, OpenIcon>,
}

struct OpenIcon {
    id: mcskin_editor::DocId,
    pixels: Weak<RgbaImage>,
    image: Arc<RenderImage>,
}
impl Global for Requested {}

impl Thumbnail {
    pub(crate) fn image(self, window: &mut Window, cx: &mut App) -> Option<Arc<RenderImage>> {
        if let Self::Skin(path, _) = &self
            && let Some(image) = Self::open_icon(path, cx)
        {
            return Some(image);
        }
        let image = window.use_asset::<Self>(&self, cx).flatten();
        cx.default_global::<Requested>().files.insert(self, true);
        image
    }

    pub(crate) fn open_icon(path: &Path, cx: &App) -> Option<Arc<RenderImage>> {
        Some(
            cx.try_global::<Requested>()?
                .projects
                .get(path)?
                .image
                .clone(),
        )
    }

    pub(crate) fn begin_frame(session: &Session, window: &mut Window, cx: &mut App) {
        let cache = cx.default_global::<Requested>();
        // Share live, unsaved base layers between tabs and library rows.
        // A weak pointer also detects edits made through Arc::make_mut.
        cache.projects.retain(|path, icon| {
            let current = session
                .documents
                .get(&icon.id)
                .is_some_and(|file| file.path == *path)
                && session
                    .editor
                    .document(icon.id)
                    .and_then(|doc| doc.project())
                    .is_some_and(|p| icon.pixels.ptr_eq(&Arc::downgrade(&p.layers[0].pixels)));
            if !current {
                let _ = window.drop_image(icon.image.clone());
            }
            current
        });
        for (&id, file) in &session.documents {
            if !cache.projects.contains_key(&file.path)
                && let Some(project) = session.editor.document(id).and_then(|doc| doc.project())
            {
                let pixels = &project.layers[0].pixels;
                cache.projects.insert(
                    file.path.clone(),
                    OpenIcon {
                        id,
                        pixels: Arc::downgrade(pixels),
                        image: project_icon(pixels),
                    },
                );
            }
        }
        let stale: Vec<_> = cache
            .files
            .extract_if(|_, seen| !std::mem::take(seen))
            .collect();
        // GPUI caches the asset and the uploaded atlas tile separately.
        for (source, _) in stale {
            if let Some(Some(image)) = cx.fetch_asset::<Self>(&source) {
                cx.drop_image(image, Some(window));
            }
            cx.remove_asset::<Self>(&source);
        }
    }
}

fn load_skin(path: PathBuf) -> Option<RgbaImage> {
    if path.is_dir() {
        return crate::session::projects::thumbnail(&path).ok();
    }
    Some(
        image::ImageReader::open(path)
            .ok()?
            .with_guessed_format()
            .ok()?
            .decode()
            .ok()?
            .into_rgba8(),
    )
}

fn detect_slim_arm(image: &RgbaImage) -> bool {
    let (w, h) = image.dimensions();
    if w < 64 || w != h {
        return false;
    }
    let uv = |n: u32| (u64::from(n) * u64::from(w) / 64) as u32;
    let is_clear = |x: u32, y: u32, rw: u32, rh: u32| {
        (uv(y)..uv(y + rh))
            .all(|py| (uv(x)..uv(x + rw)).all(|px| image.get_pixel(px, py).0[3] == 0))
    };
    is_clear(54, 20, 2, 12) && is_clear(46, 52, 2, 12)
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

fn project_icon(layer: &RgbaImage) -> Arc<RenderImage> {
    let face = head(layer);
    render_thumbnail(face.as_ref().unwrap_or(layer), 64, 64)
}

fn render_thumbnail(pixels: &RgbaImage, width: u32, height: u32) -> Arc<RenderImage> {
    let mut thumbnail = imageops::resize(pixels, width, height, imageops::FilterType::Nearest);
    for px in thumbnail.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![Frame::new(thumbnail)]))
}

fn full_body(image: &RgbaImage, slim: bool) -> Option<RgbaImage> {
    let (w, h) = image.dimensions();
    let legacy = u64::from(w) == 2 * u64::from(h);
    let modern = w == h;
    if w < 64 || (!modern && !legacy) {
        return head(image);
    }
    let s = w / 64;
    if s == 0 {
        return head(image);
    }
    let slim = slim && modern;
    let arm_w = if slim { 3 } else { 4 };
    let arm_l_x = 4 - arm_w;
    let mut canvas = RgbaImage::new(16 * s, 32 * s);

    let blit = |dst: &mut RgbaImage, sx: u32, sy: u32, sw: u32, sh: u32, dx: u32, dy: u32| {
        let crop = imageops::crop_imm(image, sx * s, sy * s, sw * s, sh * s);
        imageops::overlay(dst, &*crop, i64::from(dx * s), i64::from(dy * s));
    };
    let blit_flipped =
        |dst: &mut RgbaImage, sx: u32, sy: u32, sw: u32, sh: u32, dx: u32, dy: u32| {
            let crop = imageops::flip_horizontal(
                &imageops::crop_imm(image, sx * s, sy * s, sw * s, sh * s).to_image(),
            );
            imageops::overlay(dst, &crop, i64::from(dx * s), i64::from(dy * s));
        };

    // Base body parts (front faces)
    blit(&mut canvas, 8, 8, 8, 8, 4, 0); // Head
    blit(&mut canvas, 20, 20, 8, 12, 4, 8); // Torso
    blit(&mut canvas, 44, 20, arm_w, 12, arm_l_x, 8); // Right arm (viewer's left)
    blit(&mut canvas, 4, 20, 4, 12, 4, 20); // Right leg (viewer's left)
    if modern {
        blit(&mut canvas, 36, 52, arm_w, 12, 12, 8); // Left arm (viewer's right)
        blit(&mut canvas, 20, 52, 4, 12, 8, 20); // Left leg (viewer's right)
    } else {
        blit_flipped(&mut canvas, 44, 20, 4, 12, 12, 8);
        blit_flipped(&mut canvas, 4, 20, 4, 12, 8, 20);
    }

    // Outer layer overlays
    blit(&mut canvas, 40, 8, 8, 8, 4, 0); // Hat
    if modern {
        blit(&mut canvas, 20, 36, 8, 12, 4, 8); // Jacket
        blit(&mut canvas, 44, 36, arm_w, 12, arm_l_x, 8); // Right sleeve
        blit(&mut canvas, 52, 52, arm_w, 12, 12, 8); // Left sleeve
        blit(&mut canvas, 4, 36, 4, 12, 4, 20); // Right trouser
        blit(&mut canvas, 4, 52, 4, 12, 8, 20); // Left trouser
    }

    canvas.pixels().any(|p| p[3] != 0).then_some(canvas)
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
                    if path.is_dir() {
                        let layer = crate::session::projects::icon_layer(&path).ok()?;
                        return Some(project_icon(&layer));
                    }
                    let image = load_skin(path)?;
                    (head(&image)?, 64, 64)
                }
                Thumbnail::SkinBody(path, _, slim) => {
                    let image = load_skin(path)?;
                    let slim = slim.unwrap_or_else(|| detect_slim_arm(&image));
                    let body = full_body(&image, slim)?;
                    let (tw, th) = if body.width() == body.height() {
                        (96, 96)
                    } else {
                        (96, 192)
                    };
                    (body, tw, th)
                }
                Thumbnail::SkinMap(path, _) => {
                    let image = load_skin(path)?;
                    let (width, height) = image.dimensions();
                    let longest = u64::from(width.max(height)).max(1);
                    let scale = |n| (u64::from(n) * 256 / longest).max(1) as u32;
                    (image, scale(width), scale(height))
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
            Some(render_thumbnail(&pixels, width, height))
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

    #[test]
    fn full_body_composites_slim_and_classic_outer_layers() {
        let mut sheet = RgbaImage::new(64, 64);
        sheet.put_pixel(8, 8, Rgba([10, 20, 30, 255])); // Head base
        sheet.put_pixel(40, 8, Rgba([200, 10, 20, 255])); // Hat overlay
        sheet.put_pixel(20, 20, Rgba([40, 50, 60, 255])); // Torso base
        sheet.put_pixel(44, 20, Rgba([70, 80, 90, 255])); // Right arm
        sheet.put_pixel(36, 52, Rgba([100, 110, 120, 255])); // Left arm
        sheet.put_pixel(4, 20, Rgba([130, 140, 150, 255])); // Right leg
        sheet.put_pixel(20, 52, Rgba([160, 170, 180, 255])); // Left leg

        let slim = full_body(&sheet, true).unwrap();
        assert_eq!(slim.dimensions(), (16, 32));
        assert_eq!(slim.get_pixel(4, 0), &Rgba([200, 10, 20, 255]));
        assert_eq!(slim.get_pixel(4, 8), &Rgba([40, 50, 60, 255]));
        // Slim arms sit at x=1..4 (left) and x=12..15 (right), leaving x=0 transparent.
        assert_eq!(slim.get_pixel(0, 8)[3], 0);
        assert_eq!(slim.get_pixel(1, 8), &Rgba([70, 80, 90, 255]));
        assert_eq!(slim.get_pixel(12, 8), &Rgba([100, 110, 120, 255]));
        assert_eq!(slim.get_pixel(4, 20), &Rgba([130, 140, 150, 255]));
        assert_eq!(slim.get_pixel(8, 20), &Rgba([160, 170, 180, 255]));

        let classic = full_body(&sheet, false).unwrap();
        assert_eq!(classic.get_pixel(0, 8), &Rgba([70, 80, 90, 255]));
    }

    #[test]
    fn full_body_mirrors_limbs_for_legacy_64x32_skins() {
        let mut sheet = RgbaImage::new(64, 32);
        sheet.put_pixel(44, 20, Rgba([90, 100, 110, 255])); // Right arm left edge
        sheet.put_pixel(4, 20, Rgba([120, 130, 140, 255])); // Right leg left edge
        let body = full_body(&sheet, true).unwrap();
        assert_eq!(body.get_pixel(0, 8), &Rgba([90, 100, 110, 255]));
        // Flipped right arm places its left-edge pixel on the far right edge (x=15) of left arm.
        assert_eq!(body.get_pixel(15, 8), &Rgba([90, 100, 110, 255]));
        assert_eq!(body.get_pixel(4, 20), &Rgba([120, 130, 140, 255]));
        assert_eq!(body.get_pixel(11, 20), &Rgba([120, 130, 140, 255]));
    }
}
