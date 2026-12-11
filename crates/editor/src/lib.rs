//! Skin editing is independent of viewport or file path. A 3D hit and a texture
//! sheet click both address a texel on the same editable document.
pub mod color;
mod paint;
mod palette;
pub mod project;
use project::Project;
use std::sync::{Arc, OnceLock};

pub use image::RgbaImage;
use image::{
    ExtendedColorType, ImageEncoder, ImageFormat, ImageReader, Rgba, codecs::png::PngEncoder,
    imageops,
};
pub use paint::{Brush, PaintOptions, Tool};
use paint::{Stamp, Stroke, UniformFill};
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
    let mut encoded = Vec::with_capacity(image.len() / 2);
    PngEncoder::new(&mut encoded).write_image(
        image.as_raw(),
        image.width(),
        image.height(),
        ExtendedColorType::Rgba8,
    )?;
    Ok(encoded)
}

pub struct Document {
    pixels: RgbaImage,
    project: Option<Box<Project>>,
    composite: OnceLock<RgbaImage>,
    read_only: bool,
    revision: u64,
    saved_revision: u64,
    edited_since_open: bool,
}

impl Document {
    pub fn image(&self) -> &RgbaImage {
        match self.project() {
            Some(p) => self.composite.get_or_init(|| p.composite(None)),
            None => &self.pixels,
        }
    }
    pub fn project(&self) -> Option<&Project> {
        self.project.as_deref()
    }
    fn target(&self) -> &RgbaImage {
        self.project()
            .map_or(&self.pixels, |p| &p.layers[p.active].pixels)
    }
    fn target_mut(&mut self) -> &mut RgbaImage {
        if let Some(p) = &mut self.project {
            self.composite.take();
            Arc::make_mut(&mut p.layers[p.active].pixels)
        } else {
            &mut self.pixels
        }
    }
    pub fn hidden_layer(&self) -> bool {
        self.project().is_some_and(|p| !p.layers[p.active].visible)
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn is_dirty(&self) -> bool {
        self.revision != self.saved_revision
    }
    /// Includes edits that have since been saved or undone.
    pub fn edited_since_open(&self) -> bool {
        self.edited_since_open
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryAction<'a> {
    Project,
    Paint { tool: Tool, pixels: usize },
    Resize { from: (u32, u32), to: (u32, u32) },
    Model { from: &'a str, to: &'a str },
}

enum Edit {
    Project {
        other: Box<Project>,
        model: Option<(String, String)>,
    },
    Paint {
        tool: Tool,
        points: Vec<((u32, u32), Color, Color)>,
    },
    FillSpans(UniformFill),
    Resize {
        from: (u32, u32),
        to: (u32, u32),
        // The other state stays in history, including texels lost to cropping or scaling.
        other: RgbaImage,
        model: Option<(String, String)>,
    },
    Model {
        from: String,
        to: String,
    },
}

struct Change {
    layer: Option<usize>,
    id: DocId,
    before_revision: u64,
    after_revision: u64,
    edit: Edit,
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
                project: None,
                composite: OnceLock::new(),
                read_only,
                revision: 0,
                saved_revision: 0,
                edited_since_open: false,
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
        if x >= document.target().width() || y >= document.target().height() {
            return None;
        }
        if options.tool == Tool::Dropper {
            return Some(document.image().get_pixel(x, y).0);
        }
        if document.read_only || document.hidden_layer() {
            return None;
        }
        stroke.apply(document.target_mut(), x, y, options, &mut self.stamp);
        if !stroke.is_empty() {
            document.revision = stroke.after_revision;
            document.edited_since_open = true;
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
            || doc.hidden_layer()
            || self.stroke.is_some()
            || options.tool == Tool::Dropper
            || x >= doc.target().width()
            || y >= doc.target().height()
        {
            return None;
        }
        let mut image = doc.target().clone();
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
                options
                    .brush
                    .for_each_texel(x, y, image.dimensions(), |_, xx, yy, _| {
                        let pixel = image.get_pixel_mut(xx, yy);
                        pixel.0 = [255, 255, 255, pixel[3]];
                    });
            }
            _ => {
                let mut stroke = Stroke::new(id, doc.revision, self.next_revision + 1);
                let mut stamp = (options.tool == Tool::Stamp)
                    .then(|| self.stamp.clone())
                    .flatten();
                stroke.apply(&mut image, x, y, options, &mut stamp);
                if stroke.is_empty() {
                    return None;
                }
            }
        }
        Some(match doc.project() {
            Some(p) => p.composite(Some(&image)),
            None => image,
        })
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
        let (w, h) = doc.target().dimensions();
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
        let edit = if let Some(fill) = stroke.fill_spans {
            Edit::FillSpans(fill)
        } else {
            let points: Vec<_> = stroke
                .points
                .into_iter()
                .filter_map(|((x, y), previous)| {
                    let after = doc.target().get_pixel(x, y).0;
                    (after != previous.color).then_some(((x, y), previous.color, after))
                })
                .collect();
            if points.is_empty() {
                doc.revision = stroke.before_revision;
                return;
            }
            Edit::Paint {
                tool: stroke.tool,
                points,
            }
        };
        self.redo.clear();
        self.undo.push(Change {
            layer: doc.project().map(|p| p.active),
            id: stroke.id,
            before_revision: stroke.before_revision,
            after_revision: stroke.after_revision,
            edit,
        });
    }

    pub fn undo(&mut self) -> Option<DocId> {
        self.replay(false).map(|(id, _)| id)
    }

    pub fn redo(&mut self) -> Option<DocId> {
        self.replay(true).map(|(id, _)| id)
    }

    /// Returns the affected document and any model assignment to restore with its pixels.
    pub fn replay(&mut self, redo: bool) -> Option<(DocId, Option<String>)> {
        self.end();
        let (source, destination) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        let mut change = source.pop()?;
        let id = change.id;
        let doc = self.docs.get_mut(&id).expect("history document is open");
        if let Some(index) = change.layer {
            doc.project
                .as_mut()
                .expect("stroke belongs to a project")
                .active = index;
        }
        match &mut change.edit {
            Edit::Project { other, .. } => {
                std::mem::swap(doc.project.as_mut().unwrap(), other);
                doc.composite.take();
            }
            Edit::Paint { points, .. } => {
                let pixels = doc.target_mut();
                for &((x, y), before, after) in points.iter() {
                    pixels.put_pixel(x, y, Rgba(if redo { after } else { before }));
                }
            }
            Edit::FillSpans(fill) => {
                let stride = doc.target().width() as usize;
                let pixels = doc.target_mut().as_mut().as_chunks_mut::<4>().0;
                let color = if redo { fill.after } else { fill.before };
                for &(y, lx, rx) in &fill.spans {
                    let row = y as usize * stride;
                    pixels[row + lx as usize..row + rx as usize].fill(color);
                }
            }
            Edit::Resize { other, .. } => std::mem::swap(&mut doc.pixels, other),
            Edit::Model { .. } => {}
        }
        doc.revision = if redo {
            change.after_revision
        } else {
            change.before_revision
        };
        let model = match &change.edit {
            Edit::Project {
                model: Some((from, to)),
                ..
            }
            | Edit::Resize {
                model: Some((from, to)),
                ..
            }
            | Edit::Model { from, to } => Some(if redo { to.clone() } else { from.clone() }),
            _ => None,
        };
        destination.push(change);
        Some((id, model))
    }

    /// Completed edits, starting with the next action the command would replay.
    pub fn history(&self, redo: bool) -> impl Iterator<Item = (DocId, HistoryAction<'_>)> + '_ {
        let stack = if redo { &self.redo } else { &self.undo };
        stack.iter().rev().map(|change| {
            let action = match &change.edit {
                Edit::Project { .. } => HistoryAction::Project,
                Edit::Paint { tool, points } => HistoryAction::Paint {
                    tool: *tool,
                    pixels: points.len(),
                },
                Edit::FillSpans(fill) => HistoryAction::Paint {
                    tool: Tool::Fill,
                    pixels: fill.pixels,
                },
                Edit::Resize { from, to, .. } => HistoryAction::Resize {
                    from: *from,
                    to: *to,
                },
                Edit::Model { from, to } => HistoryAction::Model { from, to },
            };
            (change.id, action)
        })
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty() || self.stroke.as_ref().is_some_and(|s| !s.is_empty())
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
        if self.document(id).is_some_and(|doc| doc.project.is_some()) {
            return self.resize_project(id, width, height, mode, None);
        }
        if let Some(image) = self.prepare_resize(id, width, height, mode)? {
            self.commit_resize(id, image)?;
        }
        Ok(())
    }

    /// Prepare pixels so a caller can publish the resized PNG before changing history.
    pub fn prepare_resize(
        &self,
        id: DocId,
        width: u32,
        height: u32,
        mode: ResizeMode,
    ) -> io::Result<Option<RgbaImage>> {
        let doc = self.docs.get(&id).ok_or(io::ErrorKind::NotFound)?;
        if doc.read_only || doc.project.is_some() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 128 * 1024 * 1024 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid texture dimensions",
            ));
        }
        if doc.target().dimensions() == (width, height) {
            return Ok(None);
        }
        let image = resized(&doc.pixels, width, height, mode);
        Ok(Some(image))
    }

    pub fn commit_resize(&mut self, id: DocId, image: RgbaImage) -> io::Result<()> {
        self.commit_resize_with_model(id, image, None)
    }

    pub fn commit_resize_with_model(
        &mut self,
        id: DocId,
        image: RgbaImage,
        model: Option<(&str, &str)>,
    ) -> io::Result<()> {
        self.end();
        let doc = self.docs.get_mut(&id).ok_or(io::ErrorKind::NotFound)?;
        if doc.read_only || doc.project.is_some() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let from = doc.target().dimensions();
        let to = image.dimensions();
        let other = std::mem::replace(&mut doc.pixels, image);
        self.next_revision += 1;
        self.redo.clear();
        self.undo.push(Change {
            layer: None,
            id,
            before_revision: doc.revision,
            after_revision: self.next_revision,
            edit: Edit::Resize {
                from,
                to,
                other,
                model: model
                    .filter(|(from, to)| from != to)
                    .map(|(from, to)| (from.to_owned(), to.to_owned())),
            },
        });
        doc.revision = self.next_revision;
        doc.edited_since_open = true;
        Ok(())
    }

    pub fn record_model_change(&mut self, id: DocId, from: &str, to: &str) -> io::Result<()> {
        self.end();
        let doc = self.docs.get_mut(&id).ok_or(io::ErrorKind::NotFound)?;
        if doc.read_only {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if from != to {
            doc.edited_since_open = true;
            self.redo.clear();
            self.undo.push(Change {
                layer: None,
                id,
                before_revision: doc.revision,
                after_revision: doc.revision,
                edit: Edit::Model {
                    from: from.to_owned(),
                    to: to.to_owned(),
                },
            });
        }
        Ok(())
    }
}

fn resized(pixels: &RgbaImage, width: u32, height: u32, mode: ResizeMode) -> RgbaImage {
    match mode {
        ResizeMode::Scale => imageops::resize(pixels, width, height, imageops::FilterType::Nearest),
        ResizeMode::Canvas => {
            let mut new = RgbaImage::new(width, height);
            imageops::replace(&mut new, pixels, 0, 0);
            new
        }
    }
}
