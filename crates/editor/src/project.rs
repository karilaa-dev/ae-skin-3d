//! A project is a stack of full UV maps, bottom first. Overlays live in sheet
//! coordinates (one unit = the width of the texture) and never enter a skin.
use super::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::Arc,
};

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
    /// Visible IDs in compositing order. Older projects saved only this list.
    pub visible: Vec<u64>,
    #[serde(default)]
    pub order: Vec<u64>,
}

impl Preset {
    fn order(&self) -> &[u64] {
        if self.order.is_empty() {
            &self.visible
        } else {
            &self.order
        }
    }

    /// Fill only slots belonging to this preset. Later additions and layers
    /// hidden in old projects keep their positions.
    fn resolved_order(&self, layers: &[Layer]) -> Vec<u64> {
        let order = self.order();
        if order.len() == layers.len() {
            return order.to_vec();
        }
        let known: HashSet<_> = order.iter().copied().collect();
        let mut saved = order.iter().copied();
        layers
            .iter()
            .map(|l| {
                if known.contains(&l.id) {
                    saved.next().unwrap()
                } else {
                    l.id
                }
            })
            .collect()
    }

    pub fn matches(&self, project: &Project) -> bool {
        project
            .layers
            .iter()
            .filter(|l| l.visible)
            .map(|l| l.id)
            .eq(self.visible.iter().copied())
            && project
                .layers
                .iter()
                .map(|l| l.id)
                .eq(self.resolved_order(&project.layers))
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Overlay {
    pub visible: bool,
    pub position: [f32; 2],
    pub scale: f32,
    pub content: Content,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Stroke {
    pub points: Arc<Vec<[f32; 2]>>,
    pub color: Color,
    pub width: f32,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Content {
    /// A pending stroke or a single path from a version 1 or 2 project.
    Ink {
        points: Arc<Vec<[f32; 2]>>,
        color: Color,
    },
    Drawing {
        name: String,
        strokes: Arc<Vec<Stroke>>,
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

impl Overlay {
    pub fn drawing(name: String) -> Self {
        Self {
            visible: true,
            position: [0., 0.],
            scale: 1.,
            content: Content::Drawing {
                name,
                strokes: Arc::default(),
            },
        }
    }

    /// Store paths in layer coordinates so a stroke added after moving or
    /// scaling the drawing still lands under the pointer.
    pub fn append_ink(&mut self, ink: Self) {
        let Content::Drawing { strokes, .. } = &mut self.content else {
            return;
        };
        let Content::Ink { mut points, color } = ink.content else {
            return;
        };
        if strokes.is_empty() {
            self.position = ink.position;
        }
        for point in Arc::make_mut(&mut points) {
            for (axis, value) in point.iter_mut().enumerate() {
                *value =
                    (ink.position[axis] - self.position[axis] + *value * ink.scale) / self.scale;
            }
        }
        Arc::make_mut(strokes).push(Stroke {
            points,
            color,
            width: ink.scale / self.scale,
        });
    }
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
        for preset in &self.presets {
            let visible: HashSet<_> = preset.visible.iter().copied().collect();
            let mut seen = HashSet::new();
            if preset
                .order()
                .iter()
                .any(|id| !ids.contains(id) || !seen.insert(id))
                || !preset
                    .order()
                    .iter()
                    .filter(|id| visible.contains(id))
                    .eq(&preset.visible)
            {
                return Err(invalid());
            }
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
                Content::Drawing { strokes, .. }
                    if strokes.iter().any(|s| {
                        !(0.01..=100.).contains(&s.width) || !s.points.iter().all(valid_point)
                    }) =>
                {
                    return Err(invalid());
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Versions 1 and 2 saved only the visible IDs (in drawing order) and
    /// one overlay per stroke. Keep hidden ink separate during conversion.
    pub fn upgrade_legacy(&mut self) {
        for preset in &mut self.presets {
            preset.order = preset.resolved_order(&self.layers);
        }
        let mut groups: [Option<usize>; 2] = [None, None];
        for item in std::mem::take(&mut self.overlays) {
            if matches!(item.content, Content::Ink { .. }) {
                let index = groups[item.visible as usize].get_or_insert_with(|| {
                    let mut drawing = Overlay::drawing(String::new());
                    drawing.visible = item.visible;
                    self.overlays.push(drawing);
                    self.overlays.len() - 1
                });
                self.overlays[*index].append_ink(item);
            } else {
                self.overlays.push(item);
            }
        }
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

    pub fn duplicate_layer(&mut self, index: usize, name: String) {
        let layer = Layer {
            id: self.next_id(),
            name,
            ..self.layers[index].clone()
        };
        self.active = index + 1;
        self.layers.insert(self.active, layer);
    }

    pub fn can_merge(&self, selected: &BTreeSet<u64>) -> bool {
        selected.len() >= 2
            && self
                .layers
                .iter()
                .filter(|l| l.visible && selected.contains(&l.id))
                .count()
                == selected.len()
    }

    /// A preset can use the replacement only when it draws all the selected
    /// layers consecutively in stack order, or none of them.
    pub fn merge_needs_sources(&self, selected: &BTreeSet<u64>) -> bool {
        let order: Vec<_> = self
            .layers
            .iter()
            .map(|l| l.id)
            .filter(|id| selected.contains(id))
            .collect();
        self.presets.iter().any(|p| {
            p.visible
                .iter()
                .position(|id| selected.contains(id))
                .is_some_and(|start| !p.visible[start..].starts_with(&order))
        })
    }

    pub fn merge_layers(&mut self, selected: &BTreeSet<u64>) {
        if !self.can_merge(selected) {
            return;
        }
        let bottom = self
            .layers
            .iter()
            .position(|l| selected.contains(&l.id))
            .unwrap();
        let sources = self.layers.iter().filter(|l| selected.contains(&l.id));
        let pixels = self.composite_layers(sources.clone().map(|l| l.pixels.as_ref()));
        self.active = bottom;
        if self.merge_needs_sources(selected) {
            let name = sources
                .map(|l| l.name.as_str())
                .collect::<Vec<_>>()
                .join(" + ");
            for layer in &mut self.layers {
                if selected.contains(&layer.id) {
                    layer.visible = false;
                }
            }
            self.add_layer(name, pixels);
        } else {
            // Reuse the lowest selected ID so compatible presets still
            // reference the result. Leave every unselected layer in order.
            self.layers[bottom].pixels = Arc::new(pixels);
            let keep = self.layers[bottom].id;
            let retain = |id: &u64| *id == keep || !selected.contains(id);
            self.layers.retain(|l| retain(&l.id));
            for preset in &mut self.presets {
                preset.visible.retain(retain);
                preset.order.retain(retain);
            }
        }
    }

    pub fn remove_layer(&mut self, index: usize) {
        if self.layers.len() <= 1 {
            return;
        }
        let id = self.layers.remove(index).id;
        for preset in &mut self.presets {
            preset.visible.retain(|&v| v != id);
            preset.order.retain(|&v| v != id);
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

    pub fn preset(&self, name: String) -> Preset {
        Preset {
            name,
            visible: self.visible_ids(),
            order: self.layers.iter().map(|l| l.id).collect(),
        }
    }

    pub fn apply_preset(&mut self, index: usize) {
        let preset = &self.presets[index];
        let active = self.layers[self.active].id;
        let visible: HashSet<_> = preset.visible.iter().copied().collect();
        let order = preset.resolved_order(&self.layers);
        let mut layers: HashMap<_, _> = self.layers.drain(..).map(|l| (l.id, l)).collect();
        self.layers.extend(order.into_iter().map(|id| {
            let mut layer = layers.remove(&id).unwrap();
            layer.visible = visible.contains(&id);
            layer
        }));
        self.active = self.layers.iter().position(|l| l.id == active).unwrap();
        self.select_visible();
    }

    pub fn composite(&self, preview: Option<&RgbaImage>) -> RgbaImage {
        self.composite_layers(
            self.layers
                .iter()
                .enumerate()
                .filter(|(_, layer)| layer.visible)
                .map(|(i, l)| preview.filter(|_| i == self.active).unwrap_or(&l.pixels)),
        )
    }

    /// Render the saved stack without changing the editing selection.
    pub fn composite_preset(&self, preset: &Preset) -> RgbaImage {
        let images: HashMap<_, _> = self
            .layers
            .iter()
            .map(|l| (l.id, l.pixels.as_ref()))
            .collect();
        self.composite_layers(preset.visible.iter().map(|id| images[id]))
    }

    fn composite_layers<'a>(&self, mut textures: impl Iterator<Item = &'a RgbaImage>) -> RgbaImage {
        let (w, h) = self.layers[0].pixels.dimensions();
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
