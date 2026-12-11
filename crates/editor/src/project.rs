//! A project is a stack of full UV maps, bottom first. Overlays live in sheet
//! coordinates (one unit = the width of the texture) and never enter a skin.
use super::*;
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, sync::Arc};

#[derive(Clone, Serialize, Deserialize)]
pub struct Layer {
    pub id: u64,
    pub name: String,
    pub visible: bool,
    #[serde(skip)]
    pub pixels: Arc<RgbaImage>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub visible: Vec<u64>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Overlay {
    pub visible: bool,
    pub position: [f32; 2],
    pub scale: f32,
    pub content: Content,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Content {
    Ink {
        points: Arc<Vec<[f32; 2]>>,
        color: Color,
    },
    Text {
        text: String,
        color: Color,
    },
    Reference {
        id: u64,
        name: String,
        #[serde(skip)]
        image: Arc<RgbaImage>,
    },
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Project {
    pub layers: Vec<Layer>,
    pub active: usize,
    pub presets: Vec<Preset>,
    pub show_overlays: bool,
    pub overlays: Vec<Overlay>,
}

impl Project {
    pub fn new(name: String, pixels: RgbaImage) -> Self {
        Self {
            layers: vec![Layer {
                id: 1,
                name,
                visible: true,
                pixels: Arc::new(pixels),
            }],
            active: 0,
            presets: vec![],
            show_overlays: true,
            overlays: vec![],
        }
    }

    pub fn validate(&self) -> io::Result<()> {
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Invalid project data");
        if self.active >= self.layers.len() {
            return Err(invalid());
        }
        let dims = self.layers[0].pixels.dimensions();
        let mut ids = HashSet::new();
        for layer in &self.layers {
            if layer.pixels.dimensions() != dims || dims.0 == 0 || dims.1 == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "Layer “{}” must be {} × {} pixels",
                        layer.name, dims.0, dims.1
                    ),
                ));
            }
            if !ids.insert(layer.id) || layer.id == u64::MAX {
                return Err(invalid());
            }
        }
        if self
            .presets
            .iter()
            .any(|p| p.visible.iter().any(|id| !ids.contains(id)))
        {
            return Err(invalid());
        }
        let valid_point = |p: &[f32; 2]| p.iter().all(|v| v.abs() < 1e5);
        for item in &self.overlays {
            if !valid_point(&item.position) || !(0.1..=10.).contains(&item.scale) {
                return Err(invalid());
            }
            match &item.content {
                Content::Reference { id, image, .. }
                    if !ids.insert(*id)
                        || *id == u64::MAX
                        || image.width() == 0
                        || image.height() == 0 =>
                {
                    return Err(invalid());
                }
                Content::Ink { points, .. } if !points.iter().all(valid_point) => {
                    return Err(invalid());
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub fn next_id(&self) -> u64 {
        self.layers
            .iter()
            .map(|l| l.id)
            .chain(self.overlays.iter().filter_map(|item| match item.content {
                Content::Reference { id, .. } => Some(id),
                _ => None,
            }))
            .max()
            .unwrap_or_default()
            .saturating_add(1)
    }

    pub fn add_layer(&mut self, name: String, pixels: RgbaImage) {
        let layer = Layer {
            id: self.next_id(),
            name,
            visible: true,
            pixels: Arc::new(pixels),
        };
        self.active += 1;
        self.layers.insert(self.active, layer);
    }

    pub fn move_layer(&mut self, from: usize, to: usize) {
        let layer = self.layers.remove(from);
        self.layers.insert(to, layer);
        self.active = to;
    }

    pub fn remove_layer(&mut self, index: usize) {
        if self.layers.len() <= 1 {
            return;
        }
        let id = self.layers.remove(index).id;
        for preset in &mut self.presets {
            preset.visible.retain(|&v| v != id);
        }
        if self.active > index || self.active == self.layers.len() {
            self.active -= 1;
        }
        self.select_visible();
    }

    fn select_visible(&mut self) {
        if !self.layers[self.active].visible
            && let Some(index) = self.layers.iter().rposition(|l| l.visible)
        {
            self.active = index;
        }
    }

    pub fn toggle(&mut self, index: usize) {
        // Hiding the painting target must not silently redirect a stroke
        // onto a different layer, especially the base.
        self.layers[index].visible ^= true;
    }

    pub fn visible_ids(&self) -> Vec<u64> {
        self.layers
            .iter()
            .filter(|l| l.visible)
            .map(|l| l.id)
            .collect()
    }

    pub fn apply_preset(&mut self, index: usize) {
        for layer in &mut self.layers {
            layer.visible = self.presets[index].visible.contains(&layer.id);
        }
        self.select_visible();
    }

    pub fn composite(&self, preview: Option<&RgbaImage>) -> RgbaImage {
        self.composite_layers(preview, |layer| layer.visible)
    }

    /// Render a saved visibility set in the current stacking order without
    /// selecting the preset or changing the active painting layer.
    pub fn composite_preset(&self, preset: &Preset) -> RgbaImage {
        self.composite_layers(None, |layer| preset.visible.contains(&layer.id))
    }

    fn composite_layers(
        &self,
        preview: Option<&RgbaImage>,
        visible: impl Fn(&Layer) -> bool,
    ) -> RgbaImage {
        let (w, h) = self.layers[0].pixels.dimensions();
        let mut textures = self
            .layers
            .iter()
            .enumerate()
            .filter(|(_, l)| visible(l))
            .map(|(i, l)| preview.filter(|_| i == self.active).unwrap_or(&l.pixels));
        let Some(first) = textures.next() else {
            return RgbaImage::new(w, h);
        };
        let mut result = first.clone();
        for texture in textures {
            for (dst, src) in result.pixels_mut().zip(texture.pixels()) {
                // Straight-alpha source-over. Round once, so painting a
                // translucent layer over an opaque one always leaves alpha 255.
                let a = u32::from(src[3]);
                if a == 0 {
                    continue;
                }
                if a == 255 || dst[3] == 0 {
                    *dst = *src;
                    continue;
                }
                let front = a * 255;
                let back = u32::from(dst[3]) * (255 - a);
                let alpha = front + back;
                for channel in 0..3 {
                    dst[channel] = ((u32::from(src[channel]) * front
                        + u32::from(dst[channel]) * back
                        + alpha / 2)
                        / alpha) as u8;
                }
                dst[3] = ((alpha + 127) / 255) as u8;
            }
        }
        result
    }
}

impl Editor {
    pub fn insert_project(&mut self, project: Project) -> io::Result<DocId> {
        project.validate()?;
        let id = self.insert(RgbaImage::default(), false);
        self.docs.get_mut(&id).unwrap().project = Some(Box::new(project));
        Ok(id)
    }

    pub fn select_layer(&mut self, id: DocId, index: usize) {
        self.end();
        if let Some(project) = self.docs.get_mut(&id).and_then(|d| d.project.as_mut())
            && index < project.layers.len()
        {
            project.active = index;
        }
    }

    /// Structural edits keep a cheap snapshot. Layer and reference images and
    /// ink paths are shared until changed, brush history still uses pixel deltas.
    pub fn edit_project(&mut self, id: DocId, edit: impl FnOnce(&mut Project)) -> io::Result<()> {
        self.change_project(id, None, edit)
    }

    pub fn resize_project(
        &mut self,
        id: DocId,
        w: u32,
        h: u32,
        mode: ResizeMode,
        model: Option<(String, String)>,
    ) -> io::Result<()> {
        let count = self
            .document(id)
            .and_then(Document::project)
            .ok_or(io::ErrorKind::NotFound)?
            .layers
            .len();
        if w == 0 || h == 0 || u64::from(w) * u64::from(h) > (128 * 1024 * 1024) / count as u64 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid project size",
            ));
        }
        self.change_project(id, model, |project| {
            for layer in &mut project.layers {
                layer.pixels = Arc::new(resized(&layer.pixels, w, h, mode));
            }
        })
    }

    fn change_project(
        &mut self,
        id: DocId,
        model: Option<(String, String)>,
        edit: impl FnOnce(&mut Project),
    ) -> io::Result<()> {
        self.end();
        let doc = self.docs.get_mut(&id).ok_or(io::ErrorKind::NotFound)?;
        let project = doc.project.as_mut().ok_or(io::ErrorKind::InvalidInput)?;
        let mut next = project.clone();
        edit(&mut next);
        next.validate()?;
        let other = std::mem::replace(project, next);
        doc.composite.take();
        self.next_revision += 1;
        self.redo.clear();
        self.undo.push(Change {
            id,
            layer: None,
            before_revision: doc.revision,
            after_revision: self.next_revision,
            edit: Edit::Project { other, model },
        });
        doc.revision = self.next_revision;
        doc.edited_since_open = true;
        Ok(())
    }
}
