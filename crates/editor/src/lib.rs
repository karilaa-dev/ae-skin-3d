//! Skin editing is independent of viewport or file path. A 3D hit and a texture
//! sheet click both address a texel on the same editable document.
pub mod color;
mod paint;
mod palette;

pub use image::RgbaImage;
use image::{ImageFormat, ImageReader, Rgba, imageops};
pub use paint::{Brush, PaintOptions, Tool};
use paint::{Stamp, Stroke};
pub use palette::{Palette, Swatch};
use std::{
    collections::HashMap,
    io::{self, Cursor},
};

pub type DocId = u64;
pub type Color = [u8; 4];

pub fn decode_png(data: &[u8]) -> image::ImageResult<RgbaImage> {
    let reader = ImageReader::with_format(Cursor::new(data), ImageFormat::Png);
    Ok(reader.decode()?.into_rgba8())
}

pub fn encode_png(image: &RgbaImage) -> image::ImageResult<Vec<u8>> {
    let mut encoded = Cursor::new(Vec::new());
    image.write_to(&mut encoded, ImageFormat::Png)?;
    Ok(encoded.into_inner())
}

pub struct Document {
    pixels: RgbaImage,
    read_only: bool,
    revision: u64,
    saved_revision: u64,
}

impl Document {
    pub fn image(&self) -> &RgbaImage {
        &self.pixels
    }
    pub fn is_dirty(&self) -> bool {
        self.revision != self.saved_revision
    }
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeMode {
    Scale,
    Canvas,
}

struct Change {
    tool: Tool,
    id: DocId,
    before_revision: u64,
    after_revision: u64,
    points: Vec<((u32, u32), Color, Color)>,
}

#[derive(Default)]
pub struct Editor {
    docs: HashMap<DocId, Document>,
    next_id: DocId,
    next_revision: u64,
    stroke: Option<Stroke>,
    undo: Vec<Change>,
    redo: Vec<Change>,
    stamp: Option<Stamp>,
}

impl Editor {
    pub fn insert(&mut self, image: RgbaImage, read_only: bool) -> DocId {
        self.next_id += 1;
        self.docs.insert(
            self.next_id,
            Document {
                pixels: image,
                read_only,
                revision: 0,
                saved_revision: 0,
            },
        );
        self.next_id
    }

    pub fn document(&self, id: DocId) -> Option<&Document> {
        self.docs.get(&id)
    }

    pub fn begin(&mut self, id: DocId) {
        self.end();
        if let Some(document) = self.docs.get(&id) {
            self.next_revision += 1;
            self.stroke = Some(Stroke::new(id, document.revision, self.next_revision));
        }
    }

    /// Paint a single picked point. Holding Shift samples a stamp or uses the
    /// alternate color. A dropper sample is returned to the color picker.
    pub fn paint(&mut self, x: u32, y: u32, options: &PaintOptions) -> Option<Color> {
        let stroke = self.stroke.as_mut()?;
        let document = self.docs.get_mut(&stroke.id)?;
        if x >= document.pixels.width() || y >= document.pixels.height() {
            return None;
        }
        if options.tool == Tool::Dropper {
            return Some(document.pixels.get_pixel(x, y).0);
        }
        if document.read_only {
            return None;
        }
        stroke.apply(&mut document.pixels, x, y, options, &mut self.stamp);
        if !stroke.points.is_empty() {
            document.revision = stroke.after_revision;
        }
        None
    }

    /// A transient cursor preview; its opacity, brush mask and noise sequence
    /// match the next stroke, and the document and timeline are untouched.
    pub fn preview_image(
        &self,
        id: DocId,
        x: u32,
        y: u32,
        options: &PaintOptions,
    ) -> Option<RgbaImage> {
        let doc = self.document(id)?;
        if doc.read_only
            || self.stroke.is_some()
            || options.tool == Tool::Dropper
            || x >= doc.pixels.width()
            || y >= doc.pixels.height()
        {
            return None;
        }
        let mut image = doc.pixels.clone();
        match options.tool {
            Tool::Fill => {
                if let Some([left, top, w, h]) = options.face {
                    for yy in top..top.saturating_add(h).min(image.height()) {
                        for xx in left..left.saturating_add(w).min(image.width()) {
                            let pixel = image.get_pixel_mut(xx, yy);
                            pixel.0 = color::blend([0, 128, 0, 64], pixel.0);
                        }
                    }
                }
                image.put_pixel(
                    x,
                    y,
                    Rgba(if options.shift {
                        options.secondary
                    } else {
                        options.color
                    }),
                );
            }
            Tool::Stamp if options.shift => {
                for (_, xx, yy, _) in options.brush.texels(x, y, image.dimensions()) {
                    let pixel = image.get_pixel_mut(xx, yy);
                    pixel.0 = [255, 255, 255, pixel[3]];
                }
            }
            _ => {
                let mut stroke = Stroke::new(id, doc.revision, self.next_revision + 1);
                stroke.apply(&mut image, x, y, options, &mut self.stamp.clone());
                if stroke.points.is_empty() {
                    return None;
                }
            }
        }
        Some(image)
    }

    /// Interpolate sheet input. 3D input should sample the projected mesh
    /// along the mouse path and call paint per hit, since UVs have seams.
    pub fn paint_line(
        &mut self,
        from: (u32, u32),
        to: (u32, u32),
        options: &PaintOptions,
    ) -> Option<Color> {
        let doc = self.docs.get(&self.stroke.as_ref()?.id)?;
        let (w, h) = doc.pixels.dimensions();
        if [from, to].iter().any(|&(x, y)| x >= w || y >= h) {
            return None;
        }
        let (mut x, mut y) = (from.0 as i64, from.1 as i64);
        let (ex, ey) = (to.0 as i64, to.1 as i64);
        let dx = (ex - x).abs();
        let dy = -(ey - y).abs();
        let sx = (ex - x).signum();
        let sy = (ey - y).signum();
        let mut error = dx + dy;
        loop {
            let picked = self.paint(x as u32, y as u32, options);
            if (x, y) == (ex, ey) {
                return picked;
            }
            let twice = 2 * error;
            if twice >= dy {
                error += dy;
                x += sx;
            }
            if twice <= dx {
                error += dx;
                y += sy;
            }
        }
    }

    pub fn end(&mut self) {
        let Some(stroke) = self.stroke.take() else {
            return;
        };
        let doc = self
            .docs
            .get_mut(&stroke.id)
            .expect("active document exists");
        let points: Vec<_> = stroke
            .points
            .into_iter()
            .filter_map(|((x, y), previous)| {
                let after = doc.pixels.get_pixel(x, y).0;
                (after != previous.color).then_some(((x, y), previous.color, after))
            })
            .collect();
        if points.is_empty() {
            doc.revision = stroke.before_revision;
            return;
        }
        self.redo.clear();
        self.undo.push(Change {
            tool: stroke.tool,
            id: stroke.id,
            before_revision: stroke.before_revision,
            after_revision: stroke.after_revision,
            points,
        });
    }

    pub fn undo(&mut self) -> Option<DocId> {
        self.end();
        let change = self.undo.pop()?;
        let doc = self.docs.get_mut(&change.id)?;
        for &((x, y), before, _) in &change.points {
            doc.pixels.put_pixel(x, y, Rgba(before));
        }
        doc.revision = change.before_revision;
        let id = change.id;
        self.redo.push(change);
        Some(id)
    }

    pub fn redo(&mut self) -> Option<DocId> {
        self.end();
        let change = self.redo.pop()?;
        let doc = self.docs.get_mut(&change.id)?;
        for &((x, y), _, after) in &change.points {
            doc.pixels.put_pixel(x, y, Rgba(after));
        }
        doc.revision = change.after_revision;
        let id = change.id;
        self.undo.push(change);
        Some(id)
    }

    /// Completed strokes, starting with the next action the command would replay.
    pub fn history(&self, redo: bool) -> impl Iterator<Item = (DocId, Tool, usize)> + '_ {
        let stack = if redo { &self.redo } else { &self.undo };
        stack.iter().rev().map(|c| (c.id, c.tool, c.points.len()))
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty() || self.stroke.as_ref().is_some_and(|s| !s.points.is_empty())
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Call only after the PNG write succeeds.
    pub fn mark_saved(&mut self, id: DocId) {
        self.end();
        if let Some(doc) = self.docs.get_mut(&id) {
            doc.saved_revision = doc.revision;
        }
    }

    pub fn remove(&mut self, id: DocId) {
        self.end();
        self.docs.remove(&id);
        self.forget_history(id);
    }

    fn forget_history(&mut self, id: DocId) {
        self.undo.retain(|c| c.id != id);
        self.redo.retain(|c| c.id != id);
    }

    pub fn resize(
        &mut self,
        id: DocId,
        width: u32,
        height: u32,
        mode: ResizeMode,
    ) -> io::Result<()> {
        if let Some(image) = self.prepare_resize(id, width, height, mode)? {
            self.commit_resize(id, image)?;
        }
        Ok(())
    }

    /// Prepare pixels before an irreversible resize is committed to storage.
    pub fn prepare_resize(
        &self,
        id: DocId,
        width: u32,
        height: u32,
        mode: ResizeMode,
    ) -> io::Result<Option<RgbaImage>> {
        let doc = self.docs.get(&id).ok_or(io::ErrorKind::NotFound)?;
        if doc.read_only {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 128 * 1024 * 1024 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid texture dimensions",
            ));
        }
        if doc.pixels.dimensions() == (width, height) {
            return Ok(None);
        }
        let image = match mode {
            ResizeMode::Scale => {
                imageops::resize(&doc.pixels, width, height, imageops::FilterType::Nearest)
            }
            ResizeMode::Canvas => {
                let mut new = RgbaImage::new(width, height);
                imageops::replace(&mut new, &doc.pixels, 0, 0);
                new
            }
        };
        Ok(Some(image))
    }

    pub fn commit_resize(&mut self, id: DocId, image: RgbaImage) -> io::Result<()> {
        self.end();
        let doc = self.docs.get_mut(&id).ok_or(io::ErrorKind::NotFound)?;
        if doc.read_only {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        doc.pixels = image;
        self.next_revision += 1;
        doc.revision = self.next_revision;
        self.forget_history(id);
        Ok(())
    }
}
