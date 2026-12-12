mod notes;
mod placement;
mod preview;
use mcskin_renderer::PlacementHandle;
use placement::{Handles, PlacementDrag};

use super::{
    cube,
    gallery::PreviewMode,
    sheet::{self, Sheet},
    *,
};
use anyhow::{Context as _, ensure};
use image::{Frame, RgbaImage};
use mcskin_editor::{DocId, encode_png};
use mcskin_renderer::{Camera, Hand, Model, Options, Renderer, Scene};
use std::{cell::RefCell, collections::BTreeMap, sync::Arc, time::Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Pane {
    Model,
    Sheet,
}
impl Pane {
    fn index(self) -> usize {
        if self == Self::Model { 0 } else { 1 }
    }
}

#[derive(Clone)]
enum Gesture {
    Note {
        id: DocId,
        revision: u64,
        action: notes::Action,
    },
    Paint,
    Sample,
    Placement(PlacementDrag),
    Pan,
    Orbit,
    Look,
    Zoom,
    Cube([f32; 3]),
}
#[derive(Clone)]
struct Drag {
    pane: Pane,
    gesture: Gesture,
    last: [f32; 2],
    start: [f32; 2],
    velocity: [f32; 2],
    moved_at: std::time::Instant,
}

/// LivingEntity.SwingState advances an empty-hand WHACK over six 20 Hz ticks.
/// Render between tick values, including the wrap when a late click restarts it.
#[derive(Clone, Copy)]
struct ArmSwing {
    start: Instant,
    from: f32,
}

impl ArmSwing {
    fn start(previous: Option<Self>, now: Instant) -> Option<Self> {
        let mut from = 0.;
        if let Some(swing) = previous {
            let ticks = now.duration_since(swing.start).as_secs_f32() * 20.;
            if ticks < 3. {
                return None;
            }
            if ticks < 7. {
                from = (ticks.floor() / 6.).min(1.);
            }
        }
        Some(Self { start: now, from })
    }

    fn phase(self, now: Instant) -> Option<f32> {
        let ticks = now.duration_since(self.start).as_secs_f32() * 20.;
        if ticks < 1. {
            Some(if self.from == 0. {
                0.
            } else {
                self.from + (1. - self.from) * ticks
            })
        } else {
            (ticks < 7.).then_some((ticks - 1.) / 6.)
        }
    }
}

#[derive(Default)]
struct Surface {
    preview: Option<(u64, Arc<RenderImage>)>,
    bounds: Bounds<Pixels>,
    cube_offset: Point<Pixels>,
    size: [u32; 2],
    generation: u64,
    image: Option<Arc<RenderImage>>,
}

impl Surface {
    fn clear_preview(&mut self, w: &mut Window) {
        if let Some((_, old)) = self.preview.take() {
            let _ = w.drop_image(old);
        }
    }

    fn clear(&mut self, w: &mut Window) {
        self.clear_preview(w);
        if let Some(old) = self.image.take() {
            let _ = w.drop_image(old);
            self.generation = 0;
        }
    }

    fn render_scale(&self) -> f32 {
        self.size[0] as f32 / f32::from(self.bounds.size.width).max(1.)
    }
    fn cube_extent(&self) -> u32 {
        (120. * self.render_scale())
            .round()
            .min(self.size[0] as f32 * 0.45) as u32
    }
    fn cube_target(&self, p: Point<Pixels>, camera: &Camera) -> Option<[f32; 3]> {
        cube::target(
            self.size,
            self.local(p - self.cube_offset),
            camera,
            self.cube_extent(),
        )
    }
    fn local(&self, p: Point<Pixels>) -> [f32; 2] {
        let p = p - self.bounds.origin;
        [
            f32::from(p.x) * self.size[0] as f32 / f32::from(self.bounds.size.width).max(1.),
            f32::from(p.y) * self.size[1] as f32 / f32::from(self.bounds.size.height).max(1.),
        ]
    }
    /// Store an already-BGRA image directly into GPUI without a UI-thread channel swap.
    fn replace_bgra(&mut self, bgra: RgbaImage, generation: u64, hover: bool, w: &mut Window) {
        let image = Arc::new(RenderImage::new(vec![Frame::new(bgra)]));
        let old = if hover {
            self.preview
                .replace((generation, image))
                .map(|(_, old)| old)
        } else {
            self.generation = generation;
            self.image.replace(image)
        };
        if let Some(old) = old {
            let _ = w.drop_image(old);
        }
    }
    /// Sample the displayed scene without copying the frame. While a resize
    /// renders, the previous frame is stretched to the new viewport.
    fn sample(&self, at: [f32; 2]) -> Option<[u8; 4]> {
        let frame = self.image.as_ref()?;
        let dims = frame.size(0);
        let [width, height] = [dims.width.0, dims.height.0].map(|n| n as usize);
        let index = |axis: usize, extent: usize| {
            let pixel = f64::from(at[axis]) * extent as f64 / f64::from(self.size[axis]);
            (0.0..extent as f64)
                .contains(&pixel)
                .then_some(pixel as usize)
        };
        let x = index(0, width)?;
        let y = index(1, height)?;
        let offset = (y * width + x) * 4;
        let [b, g, r, a] = *frame.as_bytes(0)?.get(offset..)?.first_chunk::<4>()?;
        Some([r, g, b, a])
    }

    fn screenshot(&self) -> Result<RgbaImage> {
        let frame = self
            .image
            .as_ref()
            .context("The viewport is still rendering")?;
        let dims = frame.size(0);
        let mut pixels = RgbaImage::from_raw(
            dims.width.0 as u32,
            dims.height.0 as u32,
            frame.as_bytes(0).context("No viewport frame")?.to_vec(),
        )
        .context("Invalid viewport frame")?;
        for px in pixels.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        Ok(pixels)
    }
}

type CubeKey = ([u32; 2], Option<[u32; 3]>, u32, cube::Palette);
type PaneImages = (
    Option<Arc<RenderImage>>,
    Option<(Arc<RenderImage>, Bounds<Pixels>)>,
    Option<Handles>,
);

#[derive(Clone, Copy, PartialEq, Eq)]
struct HoverHit {
    pane: Pane,
    document: DocId,
    pixel: [u32; 2],
    face: Option<[u32; 4]>,
    shift: bool,
}

#[derive(Default)]
pub(super) struct Viewport {
    swing: Option<ArmSwing>,
    clipboard: Option<arboard::Clipboard>,
    hover: Option<HoverHit>,
    stamp_cursor: Option<(Pane, u64)>,
    cube_hover: Option<[f32; 3]>,
    handle_hover: Option<PlacementHandle>,
    cube_overlay: Option<(CubeKey, Arc<RenderImage>)>,
    hover_generation: u64,
    hover_image: Option<RgbaImage>,
    pub camera: Camera,
    sheet_view: sheet::SheetView,
    renderer: Option<Renderer>,
    scene_generation: u64,
    generations: [u64; 2],
    surfaces: [Surface; 2],
    models: RefCell<(u64, BTreeMap<String, Model>)>,
    drag: Option<Drag>,
    overlay: RefCell<Option<(String, Option<Arc<RgbaImage>>)>>,
    failed: Option<String>,
    last_render: [std::time::Duration; 2],
    gesture_id: u64,
}

impl Viewport {
    pub(super) fn scene_changed(&mut self) {
        self.scene_generation = self.scene_generation.wrapping_add(1);
        if let Some(renderer) = &mut self.renderer {
            renderer.clear_world();
        }
    }

    pub(super) fn clear_swing(&mut self) {
        self.swing = None;
    }
    /// The visible canvas in window coordinates, including both panes in hybrid view.
    pub(super) fn canvas_bounds(&self, mode: ViewMode) -> Bounds<Pixels> {
        let [model, sheet] = &self.surfaces;
        match mode {
            ViewMode::Hybrid => model.bounds.union(&sheet.bounds),
            ViewMode::Texture => sheet.bounds,
            _ => model.bounds,
        }
    }

    pub fn new(cx: &mut Context<EditorWindow>) -> Self {
        let task = cx
            .background_executor()
            .spawn(async { Renderer::new().await });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(renderer) => this.viewport.renderer = Some(renderer),
                    Err(error) => {
                        this.viewport.failed = Some(format!("3D renderer unavailable · {error:#}"));
                        this.app.status = format!("{error:#}");
                    }
                }
                this.viewport.invalidate_pane(Pane::Model);
                this.gallery.invalidate_preview();
                cx.notify();
            });
        })
        .detach();
        Self {
            generations: [1, 1],
            ..Default::default()
        }
    }
    pub fn timing(&self, mode: ViewMode) -> String {
        [
            (0, "3D", mode != ViewMode::Texture),
            (
                1,
                "2D",
                matches!(mode, ViewMode::Texture | ViewMode::Hybrid),
            ),
        ]
        .into_iter()
        .filter(|(_, _, show)| *show)
        .map(|(i, name, _)| {
            let [w, h] = self.surfaces[i].size;
            let ms = self.last_render[i].as_secs_f64() * 1000.;
            format!("{name} {w} × {h} · {ms:.1} ms")
        })
        .collect::<Vec<_>>()
        .join("    ")
    }
    pub(super) fn reset_sheet(&mut self) {
        self.sheet_view = Default::default();
    }
    pub fn reset(&mut self, combined: bool) {
        self.clear_swing();
        self.camera.reset_scene(combined);
        self.sheet_view = sheet::SheetView::default();
    }
    pub fn invalidate(&mut self) {
        self.clear_hover();
        self.generations[0] = self.generations[0].wrapping_add(1);
        self.generations[1] = self.generations[1].wrapping_add(1);
    }
    pub fn invalidate_pane(&mut self, pane: Pane) {
        self.clear_hover();
        let idx = pane.index();
        self.generations[idx] = self.generations[idx].wrapping_add(1);
    }
    pub fn has_hover(&self) -> bool {
        self.hover.is_some()
    }
    pub(super) fn end_placement_gesture(&mut self) {
        self.drag = None;
        self.gesture_id = self.gesture_id.wrapping_add(1);
        self.stamp_cursor = None;
        self.clear_hover();
    }
    fn clear_hover(&mut self) {
        self.handle_hover = None;
        self.hover = None;
        self.hover_image = None;
        self.cube_hover = None;
    }
}

impl EditorWindow {
    /// A hidden pane won't replace its last full-resolution frame. Remove
    /// its image from GPUI's atlas and release any idle GPU render targets.
    pub(super) fn release_hidden_frames(&mut self, w: &mut Window) {
        let mode = self.view_mode();
        let model =
            !self.gallery_open && mode != ViewMode::Texture && self.view_model_id().is_some();
        let sheet = !self.gallery_open && matches!(mode, ViewMode::Texture | ViewMode::Hybrid);
        for (surface, visible) in self.viewport.surfaces.iter_mut().zip([model, sheet]) {
            if !visible {
                surface.clear(w);
            } else if self.viewport.hover_image.is_none() {
                surface.clear_preview(w);
            }
        }
        if !model {
            if let Some((_, image)) = self.viewport.cube_overlay.take() {
                let _ = w.drop_image(image);
            }
            if let Some(renderer) = &mut self.viewport.renderer {
                if self.gallery_open
                    && self.gallery.loaded.is_some()
                    && self.gallery.preview_mode != PreviewMode::SkinMap
                {
                    renderer.clear_world();
                } else {
                    renderer.release_viewport();
                }
            }
        }
        if !self.gallery_open {
            // Also handles switching directly from the gallery to Scenes.
            self.gallery.release_preview(w);
        }
    }

    pub(crate) fn frame_scene_player(&mut self) {
        if self.placement_active() {
            self.anchor_placement_camera();
        }
        let combined = self.app.combined;
        let mut options = self.render_options();
        options.first_person = None;
        if let Some(camera) =
            self.with_scene_options(options, |scene| scene.placement_camera(combined))
        {
            self.viewport.camera = camera;
        } else {
            self.viewport.camera.reset_scene(combined);
        }
        self.viewport.invalidate_pane(Pane::Model);
    }

    pub(super) fn with_model<T>(&self, name: &str, read: impl FnOnce(&Model) -> T) -> Result<T> {
        let mut cache = self.viewport.models.borrow_mut();
        if cache.0 != self.app.library_version {
            cache.0 = self.app.library_version;
            cache.1.clear();
        }
        if let Some(model) = cache.1.get(name) {
            return Ok(read(model));
        }
        let model = self.app.model(name)?;
        let result = read(&model);
        cache.1.insert(name.into(), model);
        Ok(result)
    }
    fn model(&self, name: &str) -> Result<Model> {
        self.with_model(name, Clone::clone)
    }
    pub(super) fn view_supports_first_person(&self) -> Option<bool> {
        let size = self
            .app
            .editor
            .document(self.main_id()?)?
            .image()
            .dimensions();
        self.with_model(self.view_model_id()?, |model| {
            model.supports_first_person(size.into())
        })
        .ok()
    }
    pub(super) fn main_id(&self) -> Option<DocId> {
        if self.app.combined {
            self.app.skin_slot
        } else {
            self.app.active
        }
    }
    pub(super) fn view_model_id(&self) -> Option<&str> {
        Some(self.app.documents.get(&self.main_id()?)?.model.as_str())
    }
    fn pane_model(&self) -> Result<Model> {
        self.model(self.view_model_id().context("Select a skin to preview")?)
    }
    pub(super) fn view_model(&self) -> Option<Model> {
        self.pane_model().ok()
    }
    fn visible_model(&self) -> Result<Model> {
        let mut model = self.pane_model()?;
        for part in &mut model.parts {
            part.visible ^= self.hidden.contains(&part.name);
        }
        Ok(model)
    }
    fn render_options(&self) -> Options {
        let s = &self.app.settings;
        Options {
            grass: s.grass,
            show_mobs: s.scene_show_mobs,
            ghost: s.ghost,
            lighting: s.minecraft_lighting,
            smooth_lighting: s.smooth_lighting,
            level: s.light_level,
            surroundings: s.light_surroundings,
            layers: s.skin_layers_3d,
            resolution_percent: s.preview_resolution,
            background: s.background_color.map(|v| v as f32 / 255.),
            first_person: (self.view_mode() == ViewMode::FirstPerson).then_some(
                if s.first_person_left_hand {
                    Hand::Left
                } else {
                    Hand::Right
                },
            ),
            first_person_fov: s.first_person_fov,
            hand_swing: self.swing_phase(Instant::now()),
            fast_layers: s.layer_fast_render,
            pixel_scale: s.pixel_scale,
            head_scale: s.head_scale,
            body_width: s.body_width,
            layer_parts: s.layer_parts,
            transparency: match s.transparency {
                mcskin_storage::Transparency::Off => mcskin_renderer::Transparency::Off,
                mcskin_storage::Transparency::Helmet => mcskin_renderer::Transparency::Helmet,
                mcskin_storage::Transparency::All => mcskin_renderer::Transparency::All,
            },
        }
    }
    fn cape(&self) -> Option<(Model, &RgbaImage)> {
        if !self.app.combined {
            return None;
        }
        let id = self.app.cape_slot?;
        let model = self
            .model(if self.elytra {
                "Items/Elytra"
            } else {
                "Players/Cape"
            })
            .ok()?;
        Some((model, self.app.editor.document(id)?.image()))
    }
    fn sheets(&self, [w, h]: [u32; 2]) -> Vec<Sheet> {
        let ids = if self.app.combined {
            vec![self.app.cape_slot, self.app.skin_slot]
        } else {
            vec![self.app.active]
        };
        let docs: Vec<_> = ids
            .into_iter()
            .flatten()
            .filter_map(|id| {
                let img = self.app.editor.document(id)?.image();
                let dims = [img.width(), img.height()];
                let baseline = self
                    .with_model(&self.app.documents.get(&id)?.model, |m| m.texture_size)
                    .unwrap_or(dims);
                Some((id, dims, baseline))
            })
            .collect();
        let width = docs.iter().map(|(_, _, b)| b[0]).max().unwrap_or(1) as f32;
        let height = docs.iter().map(|(_, _, b)| b[1]).sum::<u32>() as f32
            + docs.len().saturating_sub(1) as f32 * 2.;
        let margin = if self.app.project().is_some() {
            0.70
        } else {
            1.
        };
        let scale = (w as f32 * 0.86 / width).min(h as f32 * 0.84 / height.max(1.))
            * margin
            * self.viewport.sheet_view.zoom;
        let x = w as f32 / 2. + self.viewport.sheet_view.pan[0];
        let mut y = (h as f32 - height * scale) / 2. + self.viewport.sheet_view.pan[1];
        docs.into_iter()
            .map(|(id, dims, b)| {
                let sheet = Sheet {
                    id,
                    dims,
                    rect: [
                        x - b[0] as f32 * scale / 2.,
                        y,
                        b[0] as f32 * scale,
                        b[1] as f32 * scale,
                    ],
                };
                y += (b[1] as f32 + 2.) * scale;
                sheet
            })
            .collect()
    }
    fn overlay_image(&self, name: &str) -> Option<Arc<RgbaImage>> {
        let mut cache = self.viewport.overlay.borrow_mut();
        if let Some((key, img)) = &*cache
            && key == name
        {
            return img.clone();
        }
        let data = self
            .app
            .asset_files("Overlays")
            .into_iter()
            .find(|(n, _)| n == name)
            .and_then(|(_, p)| std::fs::read(p).ok());
        let bytes = data.as_deref().or_else(|| {
            sheet::OVERLAYS
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, bytes)| *bytes)
        });
        let img = bytes
            .and_then(|b| mcskin_editor::decode_png(b).ok())
            .map(Arc::new);
        *cache = Some((name.into(), img.clone()));
        img
    }
    fn display_texture(&self, id: DocId, hover: bool) -> Option<&RgbaImage> {
        if hover
            && self.viewport.hover.is_some_and(|h| h.document == id)
            && let Some(image) = &self.viewport.hover_image
        {
            return Some(image);
        }
        Some(self.app.editor.document(id)?.image())
    }

    fn draw_atlas_guides(
        &self,
        pixels: &mut RgbaImage,
        model_id: &str,
        dims: [u32; 2],
        rect: [f32; 4],
    ) {
        let s = &self.app.settings;
        if let Some(overlay) = s
            .overlay
            .as_deref()
            .and_then(|name| self.overlay_image(name))
        {
            sheet::composite_bgra(pixels, rect, &overlay, None);
        } else {
            let line_color = sheet::to_bgra(s.guide_line_color);
            let text_color = sheet::to_bgra(s.guide_text_color);
            let _ = self.with_model(model_id, |model| {
                for (label, bounds) in model.uv_faces(dims) {
                    let projected = sheet::project(rect, dims, bounds);
                    sheet::line_rect(pixels, projected, line_color, s.guide_line_size);
                    sheet::label(pixels, &label, projected, text_color, s.guide_text_size);
                }
            });
        }
    }

    fn draw_sheet_bgra(&self, size: [u32; 2], hover: bool) -> RgbaImage {
        let s = &self.app.settings;
        let mut pixels = sheet::background(
            size,
            sheet::to_bgra(s.background_color),
            s.checkerboard
                .then(|| s.checkerboard_colors.map(sheet::to_bgra)),
        );
        let sheets = self.sheets(size);
        if self.app.project().is_some() {
            // Keep the checkerboard inside the atlas. A quiet surround makes
            // the edges of a transparent layer and the notes easy to read.
            let outside = sheet::to_bgra([56, 60, 69, 255]);
            let width = size[0] as usize;
            for (y, row) in pixels.as_chunks_mut::<4>().0.chunks_mut(width).enumerate() {
                let region = sheets.iter().find(|s| {
                    let [_, top, _, height] = s.rect;
                    (top..top + height).contains(&(y as f32))
                });
                if let Some(sheet) = region {
                    let [x, _, w, _] = sheet.rect;
                    row[..(x as usize).min(width)].fill(outside);
                    row[((x + w) as usize).min(width)..].fill(outside);
                } else {
                    row.fill(outside);
                }
            }
        }
        for sheet in sheets {
            let image = self.display_texture(sheet.id, hover).unwrap();
            sheet::composite_bgra(
                &mut pixels,
                sheet.rect,
                image,
                s.grid.then_some(s.grid_color),
            );
            if s.texture_overlay {
                self.draw_atlas_guides(
                    &mut pixels,
                    &self.app.documents[&sheet.id].model,
                    sheet.dims,
                    sheet.rect,
                );
            }
            if self.app.active == Some(sheet.id) && self.app.project().is_some() {
                let bounds =
                    sheet::project(sheet.rect, sheet.dims, [0, 0, sheet.dims[0], sheet.dims[1]]);
                sheet::line_rect(&mut pixels, bounds, sheet::to_bgra([120, 135, 157, 200]), 1);
                self.draw_references(&mut pixels, sheet);
            }
            if self.app.combined {
                let [x, y, r, b] =
                    sheet::project(sheet.rect, sheet.dims, [0, 0, sheet.dims[0], sheet.dims[1]]);
                if self.app.active == Some(sheet.id) {
                    sheet::line_rect(
                        &mut pixels,
                        [x - 1, y - 1, r, b],
                        sheet::to_bgra([243, 183, 48, 255]),
                        1,
                    );
                }
                let cape = Some(sheet.id) == self.app.cape_slot;
                let top = if cape { y - 11 } else { b + 2 };
                sheet::label(
                    &mut pixels,
                    if cape { "Cape" } else { "Skin" },
                    [x, top, r, top + 11],
                    [255; 4],
                    1,
                );
            }
        }
        pixels
    }

    /// Snapshot the live document on the UI thread. Both windows use the
    /// same rendering path, including the brush preview, layers and cape.
    fn model_job(
        &self,
        hover: bool,
        detached: bool,
    ) -> Result<impl FnOnce(&mut Renderer, [u32; 2]) -> Result<RgbaImage> + Send + use<>> {
        let model = self.visible_model()?;
        let image = self
            .display_texture(self.main_id().context("Select a skin")?, hover)
            .context("Skin closed")?
            .clone();
        let cape = self.cape().map(|(m, i)| {
            let tex = self
                .app
                .cape_slot
                .and_then(|id| self.display_texture(id, hover))
                .unwrap_or(i);
            (m, tex.clone())
        });
        let camera = if detached {
            self.viewport.camera
        } else {
            self.render_camera()
        };
        let mut opts = self.render_options();
        if detached {
            opts.first_person = None;
        }
        let setup = self.scene_setup();
        let spread = self.spread;
        let catalog = self.scenes_open && !detached;
        let combined = self.app.combined;
        Ok(move |renderer: &mut Renderer, size| {
            let preview_camera;
            let mut scene = setup.apply(Scene::new(&model, &image, &camera, &opts));
            if let Some((m, i)) = cape.as_ref() {
                scene = scene.with_accessory(m, i, spread);
            }
            if catalog {
                // The catalog always presents the skin's front, independently of
                // any pan, zoom or orbit the user wants to keep in the editor.
                preview_camera = scene.placement_camera(combined);
                scene = scene.with_camera(&preview_camera);
            }
            renderer.render_bgra(&scene, size)
        })
    }

    fn model_frame(
        &mut self,
        size: [u32; 2],
        hover: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if self.viewport.renderer.is_none() {
            return Ok(());
        }
        let job = self.model_job(hover, false)?;
        let gen_id = if hover {
            self.viewport.hover_generation
        } else {
            self.viewport.generations[0]
        };
        let mut renderer = self.viewport.renderer.take().unwrap();
        let benchmark = self.app.settings.render_benchmark;
        let scene_generation = self.viewport.scene_generation;
        let worker = cx.background_executor().spawn(async move {
            let start = benchmark.then(std::time::Instant::now);
            let image = job(&mut renderer, size);
            (renderer, image, start.map(|s| s.elapsed()))
        });
        cx.spawn_in(w, async move |this, cx| {
            let (mut renderer, image, elapsed) = worker.await;
            let _ = this.update_in(cx, |this, w, cx| {
                // A render can finish after a scene switch, even in a pane
                // that is no longer visible. Never reinstall the old world.
                if scene_generation != this.viewport.scene_generation {
                    renderer.clear_world();
                    this.viewport.renderer = Some(renderer);
                    cx.notify();
                    return;
                }
                this.viewport.renderer = Some(renderer);
                if let Some(elapsed) = elapsed {
                    this.viewport.last_render[0] = elapsed;
                }
                match image {
                    Ok(image) => {
                        this.viewport.failed = None;
                        this.viewport.surfaces[0].replace_bgra(image, gen_id, hover, w);
                    }
                    Err(error) => {
                        let msg = format!("{error:#}");
                        this.viewport.failed = Some(msg.clone());
                        this.app.status = msg;
                        if !hover {
                            this.viewport.surfaces[0].generation = gen_id;
                        } else {
                            this.viewport.clear_hover();
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }

    fn show_view_cube(&self) -> bool {
        !self.placement_active() && self.view_mode() != ViewMode::FirstPerson
    }

    fn cube_overlay_image(
        &mut self,
        surface_size: [u32; 2],
        w: &mut Window,
        cx: &Context<Self>,
    ) -> Option<(Arc<RenderImage>, Bounds<Pixels>)> {
        let cube_px = self
            .show_view_cube()
            .then(|| {
                surface_size[0]
                    .min(surface_size[1])
                    .min(self.viewport.surfaces[0].cube_extent())
            })
            .filter(|&n| n > 0)?;
        let palette = cube::Palette::from_theme(cx.theme());
        let key = (
            self.viewport.camera.angles().map(f32::to_bits),
            self.viewport.cube_hover.map(|v| v.map(f32::to_bits)),
            cube_px,
            palette,
        );
        if self
            .viewport
            .cube_overlay
            .as_ref()
            .is_none_or(|(k, _)| *k != key)
        {
            let bgra = cube::render_bgra(
                &self.viewport.camera,
                self.viewport.cube_hover,
                cube_px,
                &palette,
            );
            let image = Arc::new(RenderImage::new(vec![Frame::new(bgra)]));
            if let Some((_, old)) = self.viewport.cube_overlay.replace((key, image)) {
                let _ = w.drop_image(old);
            }
        }
        let logical = px(cube_px as f32 / w.scale_factor().max(0.01));
        let bounds = self.viewport.surfaces[0].bounds;
        let corner = point(bounds.right() - logical, bounds.top());
        // The floating mode bar is centered over the split, while display
        // controls run down the right edge. Keep the cube clear of both.
        let offset = if self.app.settings.layout == EditorLayout::Floating
            && self.view_mode() == ViewMode::Hybrid
        {
            match self.app.settings.preview_side {
                PreviewSide::Left => point(px(0.), ui_size(52.).to_pixels(w.rem_size())),
                PreviewSide::Bottom => point(logical - bounds.size.width, px(0.)),
                _ => Point::default(),
            }
        } else {
            Point::default()
        };
        self.viewport.surfaces[0].cube_offset = offset;
        let rect = Bounds::new(corner + offset, size(logical, logical));
        self.viewport
            .cube_overlay
            .as_ref()
            .map(|(_, img)| (img.clone(), rect))
    }

    fn frame(
        &mut self,
        pane: Pane,
        b: Bounds<Pixels>,
        interactive: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> PaneImages {
        let idx = pane.index();
        // Render in physical pixels. The same viewport mapping drives display and picking.
        let scale = w.scale_factor();
        let size = [f32::from(b.size.width), f32::from(b.size.height)]
            .map(|n| (n * scale).round().clamp(1., 8192.) as u32);
        if self.viewport.surfaces[idx].size != size {
            self.viewport.surfaces[idx].size = size;
            self.viewport.invalidate_pane(pane);
        }
        if self.viewport.surfaces[idx].bounds != b {
            self.viewport.surfaces[idx].bounds = b;
            if self.layers_open {
                cx.notify();
            }
        }
        // A library update or skin switch invalidates the rendered image even if
        // the pointer hasn't moved. Re-pick on the new texture and geometry.
        if interactive
            && self
                .viewport
                .stamp_cursor
                .is_some_and(|(over, generation)| {
                    over == pane && generation != self.viewport.generations[idx]
                })
        {
            self.refresh_stamp_cursor(pane, w.mouse_position(), w.modifiers(), cx);
        }
        let target_gen = self.viewport.generations[idx];
        let clean = self.viewport.surfaces[idx].generation == target_gen;
        let want_hover = interactive && clean && self.viewport.hover_image.is_some();
        let hover_ready = self.viewport.surfaces[idx]
            .preview
            .as_ref()
            .is_some_and(|(g, _)| *g == self.viewport.hover_generation);
        if !clean || (want_hover && !hover_ready) {
            match pane {
                Pane::Model => {
                    if let Err(error) = self.model_frame(size, want_hover, w, cx) {
                        self.viewport.failed = Some(format!("{error:#}"));
                        self.viewport.surfaces[idx].generation = target_gen;
                        if let Some(old) = self.viewport.surfaces[idx].image.take() {
                            let _ = w.drop_image(old);
                        }
                    }
                }
                Pane::Sheet => {
                    let start = self
                        .app
                        .settings
                        .render_benchmark
                        .then(std::time::Instant::now);
                    let pixels = self.draw_sheet_bgra(size, want_hover);
                    let generation = if want_hover {
                        self.viewport.hover_generation
                    } else {
                        target_gen
                    };
                    self.viewport.surfaces[idx].replace_bgra(pixels, generation, want_hover, w);
                    if let Some(start) = start {
                        self.viewport.last_render[1] = start.elapsed();
                        w.on_next_frame({
                            let weak = cx.weak_entity();
                            move |_, cx| {
                                let _ = weak.update(cx, |_, cx| cx.notify());
                            }
                        });
                    }
                }
            }
        }
        let surface = &self.viewport.surfaces[idx];
        let main = want_hover
            .then_some(surface.preview.as_ref())
            .flatten()
            .filter(|(g, _)| *g == self.viewport.hover_generation)
            .map(|(_, frame)| frame.clone())
            .or_else(|| surface.image.clone());
        let cube = if interactive && pane == Pane::Model && main.is_some() {
            self.cube_overlay_image(size, w, cx)
        } else {
            None
        };
        let handles = if interactive && pane == Pane::Model && main.is_some() {
            self.placement_handles()
        } else {
            None
        };
        (main, cube, handles)
    }

    pub(super) fn scenes_preview(&self, cx: &Context<Self>) -> AnyElement {
        let weak = cx.weak_entity();
        let mut preview = div()
            .id("scene-live-preview")
            .relative()
            .size_full()
            .role(Role::Image)
            .aria_label(self.app.tr("Scene preview"))
            .child(
                canvas(
                    move |bounds, w, cx| {
                        weak.update(cx, |this, cx| {
                            this.frame(Pane::Model, bounds, false, w, cx).0
                        })
                        .ok()
                        .flatten()
                    },
                    move |bounds, frame, w, _| {
                        if let Some(frame) = frame {
                            let _ =
                                w.paint_image(bounds, bounds, Corners::default(), frame, 0, false);
                        }
                    },
                )
                .size_full(),
            );
        if self.viewport.surfaces[0].image.is_none() {
            preview = preview.child(
                div().absolute().top_2().left_2().child(
                    self.viewport
                        .failed
                        .clone()
                        .unwrap_or_else(|| self.app.tr("Loading 3D preview…")),
                ),
            );
        }
        preview.into_any_element()
    }

    fn gallery_model_frame(
        &mut self,
        size: [u32; 2],
        bg: [f32; 4],
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if self.viewport.renderer.is_none() {
            return Ok(());
        }
        let Some(loaded) = self.gallery.loaded.as_ref() else {
            return Ok(());
        };
        let mut model = self.model(&loaded.model_id)?;
        let has_head = model
            .parts
            .iter()
            .any(|p| matches!(p.kind.as_str(), "Head" | "Helmet"));
        let head_only = self.gallery.preview_mode == PreviewMode::Head && has_head;
        let outer_layers = self.gallery.outer_layers;
        for part in &mut model.parts {
            if head_only && !matches!(part.kind.as_str(), "Head" | "Helmet") {
                part.visible = false;
            }
            if !outer_layers && part.overlay {
                part.visible = false;
            }
        }
        let image = loaded.image.clone();
        let mut camera = self.gallery.camera;
        if let Some(start) = self.gallery.animation_start {
            let elapsed = start.elapsed().as_secs_f32();
            if model.is_player() {
                model.pose_walk(elapsed * 5.2, 1.);
            } else {
                // Models without a player rig turn on the preview stand.
                camera.orbit(elapsed * 40., 0.);
            }
        }
        let mut opts = self.render_options();
        opts.lighting = self.gallery.lighting;
        opts.grass = false;
        opts.ghost = false;
        opts.first_person = None;
        opts.level = 15;
        opts.surroundings = false;
        opts.background = bg;
        let gen_id = self.gallery.preview_generation;
        let mut renderer = self.viewport.renderer.take().unwrap();
        let worker = cx.background_executor().spawn(async move {
            let scene = Scene::new(&model, &image, &camera, &opts);
            let rendered = renderer.render_bgra(&scene, size);
            (renderer, rendered)
        });
        cx.spawn_in(w, async move |this, cx| {
            let (renderer, rendered) = worker.await;
            let _ = this.update_in(cx, |this, w, cx| {
                this.viewport.renderer = Some(renderer);
                if !this.gallery_open || this.gallery.preview_generation != gen_id {
                    cx.notify();
                    return;
                }
                match rendered {
                    Ok(bgra) => {
                        this.viewport.failed = None;
                        this.gallery.replace_preview_bgra(bgra, gen_id, w);
                        if this.gallery.animation_start.is_some() {
                            this.gallery.invalidate_preview();
                        }
                    }
                    Err(error) => {
                        let msg = format!("{error:#}");
                        this.viewport.failed = Some(msg.clone());
                        this.app.status = msg;
                        this.gallery.rendered_generation = gen_id;
                    }
                }
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }

    fn gallery_frame(
        &mut self,
        bounds: Bounds<Pixels>,
        bg: [f32; 4],
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        let scale = w.scale_factor();
        let size = [f32::from(bounds.size.width), f32::from(bounds.size.height)]
            .map(|n| (n * scale).round().clamp(1., 8192.) as u32);
        if self.gallery.preview_size != size {
            self.gallery.preview_size = size;
            self.gallery.invalidate_preview();
        }
        self.gallery.preview_bounds = bounds;
        let Some(loaded) = self.gallery.loaded.as_ref() else {
            self.gallery.clear_preview_image(w);
            return None;
        };
        if self.gallery.rendered_generation != self.gallery.preview_generation {
            if self.gallery.preview_mode == PreviewMode::SkinMap {
                // Fit the complete atlas, including rectangular legacy skins, with nearest-neighbor sampling.
                let dims = [loaded.image.width(), loaded.image.height()];
                let rect = self.gallery.map_view.atlas_rect(size, dims);
                let settings = &self.app.settings;
                let bg = sheet::to_bgra(settings.background_color);
                let checker = settings
                    .checkerboard
                    .then(|| settings.checkerboard_colors.map(sheet::to_bgra));
                let mut pixels = sheet::background(size, bg, checker);
                let grid = (self.gallery.map_grid && rect[2] / loaded.image.width() as f32 >= 2.)
                    .then_some(settings.grid_color);
                sheet::composite_bgra(&mut pixels, rect, &loaded.image, grid);
                if self.gallery.map_grid {
                    self.draw_atlas_guides(&mut pixels, &loaded.model_id, dims, rect);
                }
                self.gallery
                    .replace_preview_bgra(pixels, self.gallery.preview_generation, w);
            } else if let Err(error) = self.gallery_model_frame(size, bg, w, cx) {
                self.viewport.failed = Some(format!("{error:#}"));
                self.gallery.rendered_generation = self.gallery.preview_generation;
                self.gallery.clear_preview_image(w);
            }
        }
        self.gallery.preview_image.clone()
    }

    pub(super) fn gallery_preview_stage(&self, stage_bg: Hsla, cx: &Context<Self>) -> AnyElement {
        let rgb = stage_bg.to_rgb();
        let bg = [rgb.r, rgb.g, rgb.b, 1.];
        let weak = cx.weak_entity();
        let skin_map = self.gallery.preview_mode == PreviewMode::SkinMap;
        let mut stage = div()
            .id("gallery-skin-preview")
            .relative()
            .size_full()
            .cursor(if self.gallery.preview_drag.is_some() {
                CursorStyle::ClosedHand
            } else {
                CursorStyle::OpenHand
            })
            .bg(stage_bg)
            .role(Role::Image)
            .aria_label(self.app.tr(if skin_map {
                "Skin map"
            } else {
                "Skin 3D preview"
            }))
            .child(
                canvas(
                    move |bounds, w, cx| {
                        weak.update(cx, |this, cx| this.gallery_frame(bounds, bg, w, cx))
                            .ok()
                            .flatten()
                    },
                    move |bounds, frame, w, _| {
                        if let Some(frame) = frame {
                            let _ =
                                w.paint_image(bounds, bounds, Corners::default(), frame, 0, false);
                        }
                    },
                )
                .size_full(),
            );
        if self.gallery.loaded.is_none() || (self.gallery.preview_image.is_none() && !skin_map) {
            let msg = if self.gallery.selected_skin.is_none() {
                self.app.tr("Select a skin to preview")
            } else if let Some(err) = &self.gallery.load_error {
                err.clone()
            } else if !skin_map && let Some(err) = &self.viewport.failed {
                err.clone()
            } else {
                self.app.tr("Loading preview…")
            };
            stage = stage.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .px_3()
                    .text_color(cx.theme().muted_foreground)
                    .child(msg),
            );
        }
        for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
            stage = stage
                .on_mouse_down(
                    button,
                    cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                        let pan = button != MouseButton::Left || e.modifiers.shift;
                        this.gallery.begin_preview_drag(e.position, pan);
                        cx.notify();
                    }),
                )
                .on_mouse_up(
                    button,
                    cx.listener(|this, _, _, cx| {
                        if this.gallery.preview_drag.take().is_some() {
                            cx.notify();
                        }
                    }),
                )
                .on_mouse_up_out(
                    button,
                    cx.listener(|this, _, _, cx| {
                        if this.gallery.preview_drag.take().is_some() {
                            cx.notify();
                        }
                    }),
                );
        }
        stage
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if this.gallery.drag_preview(e.position) {
                    cx.notify();
                }
            }))
            .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
                let steps = match e.delta {
                    ScrollDelta::Lines(p) => p.y,
                    ScrollDelta::Pixels(p) => f32::from(p.y) / 36.,
                };
                if this.gallery.preview_mode == PreviewMode::SkinMap {
                    let from_center = e.position - this.gallery.preview_bounds.center();
                    let anchor = this.gallery.map_delta(from_center);
                    this.gallery.map_view.zoom_at(steps, anchor);
                } else {
                    this.gallery.camera.zoom(steps);
                }
                this.gallery.invalidate_preview();
                cx.notify();
                cx.stop_propagation();
            }))
            .into_any_element()
    }

    pub(super) fn pane(&self, pane: Pane, cx: &Context<Self>) -> AnyElement {
        let weak = cx.weak_entity();
        let floating = self.app.settings.layout == EditorLayout::Floating;
        let mut panel = div()
            .relative()
            .id(("viewport", pane.index()))
            .flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .cursor(if self.placement_active() {
                if self.viewport.handle_hover.is_some() {
                    CursorStyle::OpenHand
                } else {
                    CursorStyle::Crosshair
                }
            } else if self.camera_tool && !self.notes_mode() {
                CursorStyle::OpenHand
            } else {
                CursorStyle::Crosshair
            })
            .bg(rgba(u32::from_be_bytes(self.app.settings.background_color)))
            .child(
                canvas(
                    move |b, w, cx| {
                        weak.update(cx, |this, cx| this.frame(pane, b, true, w, cx))
                            .unwrap_or_default()
                    },
                    move |b, (frame, cube, handles), w, _| {
                        if let Some(frame) = frame {
                            let _ = w.paint_image(b, b, Corners::default(), frame, 0, false);
                        }
                        if let Some(handles) = handles {
                            handles.paint(b, w);
                        }
                        if let Some((cube_img, rect)) = cube {
                            let _ = w.paint_image(b, rect, Corners::default(), cube_img, 0, false);
                        }
                    },
                )
                .size_full(),
            );
        if self.app.project().is_some() {
            let folder = self.app.skin().unwrap().path.clone();
            let references = self.notes_mode();
            let bg = cx.theme().primary;
            panel = panel
                .drag_over::<ExternalPaths>(move |s, _, _, _| s.border_2().border_color(bg))
                .on_drop(cx.listener(move |this, files: &ExternalPaths, _, cx| {
                    this.drop_project_images(&folder, files.paths(), references, cx)
                }));
        }
        if pane == Pane::Sheet && self.app.project().is_some() {
            panel = panel.child(self.note_canvas(cx));
        }
        if pane == Pane::Model
            && self.viewport.drag.as_ref().is_some_and(|drag| {
                matches!(
                    drag.gesture,
                    Gesture::Placement(PlacementDrag::Handle { .. })
                )
            })
        {
            // A constrained drag can continue beyond the canvas without
            // transferring the gesture to an adjacent panel or toolbar.
            let move_handle = cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                this.pointer_move(Pane::Model, e, cx);
                cx.stop_propagation();
            });
            let release = cx.listener(|this, e: &MouseUpEvent, _, cx| {
                if e.button == MouseButton::Left {
                    this.pointer_up(e, cx);
                    cx.stop_propagation();
                }
            });
            panel = panel.child(
                canvas(
                    |_, _, _| {},
                    move |_, _, w, _| {
                        w.on_mouse_event(move |e, phase, w, cx| {
                            if phase == DispatchPhase::Capture {
                                move_handle(e, w, cx);
                            }
                        });
                        w.on_mouse_event(move |e, phase, w, cx| {
                            if phase == DispatchPhase::Capture {
                                release(e, w, cx);
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            );
        }
        if pane == Pane::Model && self.viewport.surfaces[0].image.is_none() {
            let msg = self.viewport.failed.clone().unwrap_or_else(|| {
                if self.main_id().is_some() {
                    "Loading 3D preview…".into()
                } else {
                    "Open a skin to preview".into()
                }
            });
            panel = panel.child(
                div()
                    .absolute()
                    // Clear the floating model pill.
                    .top(ui_size(if floating { 56. } else { 12. }))
                    .left_3()
                    .bg(cx.theme().background)
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .child(msg),
            );
        }
        if pane == Pane::Model && !floating && !self.placement_active() {
            panel = panel.child(self.viewport_actions(cx));
        }
        for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
            panel = panel
                .on_mouse_down(
                    button,
                    cx.listener(move |this, e, w, cx| this.pointer_down(pane, e, w, cx)),
                )
                .on_mouse_up(
                    button,
                    cx.listener(move |this, e, _, cx| this.pointer_up(e, cx)),
                )
                .on_mouse_up_out(
                    button,
                    cx.listener(move |this, e, _, cx| this.pointer_up(e, cx)),
                );
        }
        panel
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                if *over {
                    return;
                }
                if this.viewport.stamp_cursor.is_some_and(|(p, _)| p == pane) {
                    this.viewport.stamp_cursor = None;
                }
                if this.viewport.hover.is_some_and(|h| h.pane == pane)
                    || (pane == Pane::Model && this.viewport.cube_hover.is_some())
                {
                    this.viewport.clear_hover();
                    cx.notify();
                }
            }))
            .on_mouse_move(
                cx.listener(move |this, e: &MouseMoveEvent, _, cx| this.pointer_move(pane, e, cx)),
            )
            .on_scroll(cx.listener(move |this, e: &ScrollEvent, _, cx| {
                if this
                    .viewport
                    .drag
                    .as_ref()
                    .is_some_and(|drag| matches!(drag.gesture, Gesture::Placement(_)))
                {
                    cx.stop_propagation();
                    return;
                }
                let steps = match e.delta {
                    ScrollDelta::Lines(p) => p.y,
                    ScrollDelta::Pixels(p) => f32::from(p.y) / 36.,
                };
                this.zoom_pane(pane, steps, e.position);
                this.viewport.invalidate_pane(pane);
                cx.notify();
                cx.stop_propagation();
            }))
            .into_any_element()
    }

    pub(super) fn walk_button(&self, cx: &Context<Self>) -> AnyElement {
        self.bar_control(
            "walk",
            "Walk around the scene",
            Some(self.walkthrough_active()),
            controls::Action::Walk,
            cx,
        )
        .into_any_element()
    }

    /// Camera controls in the corner of the 3D view they act on.
    fn viewport_actions(&self, cx: &Context<Self>) -> AnyElement {
        super::chrome::pill("viewport-actions", cx)
            .absolute()
            .right(ui_size(10.))
            .bottom(ui_size(10.))
            .when(self.can_walkthrough(), |bar| {
                bar.child(self.walk_button(cx))
            })
            .child(self.bar_control("reset", "Reset camera", None, controls::Action::Reset, cx))
            .child(self.bar_control(
                "screenshot",
                "Copy screenshot",
                None,
                controls::Action::Capture(false),
                cx,
            ))
            .into_any_element()
    }

    fn zoom_pane(&mut self, pane: Pane, steps: f32, pos: Point<Pixels>) {
        if pane == Pane::Model {
            if self.view_mode() != ViewMode::FirstPerson {
                self.viewport.camera.zoom(steps);
            }
            return;
        }
        let surface = &self.viewport.surfaces[1];
        let at = surface.local(pos);
        let anchor = std::array::from_fn(|i| at[i] - surface.size[i] as f32 * 0.5);
        self.viewport.sheet_view.zoom_at(steps, anchor);
    }
    fn pointer_down(
        &mut self,
        pane: Pane,
        e: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.walkthrough_active() {
            return;
        }
        // A canvas click commits any inspector text before the next gesture
        // captures its camera and projected handle geometry.
        self.finish_inspector_rotation();
        self.app.editor.end();
        self.focus.focus(w, cx);
        let surface = &self.viewport.surfaces[pane.index()];
        let at = surface.local(e.position);
        let cube = if pane == Pane::Model && self.show_view_cube() {
            surface.cube_target(e.position, &self.viewport.camera)
        } else {
            None
        };
        let gesture = match e.button {
            MouseButton::Left if let Some(target) = cube => Gesture::Cube(target),
            _ if self.placement_active() => self.placement_gesture(pane, e, at),
            MouseButton::Left if pane == Pane::Sheet && self.notes_mode() => {
                cx.stop_propagation();
                let Some(note) = self.start_note(at, w, cx) else {
                    return;
                };
                note
            }
            MouseButton::Left if self.dropper_active() => Gesture::Sample,
            MouseButton::Left if !self.camera_tool => Gesture::Paint,
            _ if pane == Pane::Model && self.view_mode() == ViewMode::FirstPerson => Gesture::Look,
            MouseButton::Left | MouseButton::Right if pane == Pane::Sheet => Gesture::Pan,
            MouseButton::Middle if self.camera_tool || e.modifiers.shift => Gesture::Pan,
            MouseButton::Middle => Gesture::Zoom,
            MouseButton::Right if self.camera_tool => Gesture::Zoom,
            _ if e.modifiers.shift => Gesture::Pan,
            _ => Gesture::Orbit,
        };
        self.viewport.drag = Some(Drag {
            pane,
            gesture: gesture.clone(),
            last: at,
            start: at,
            velocity: [0.; 2],
            moved_at: std::time::Instant::now(),
        });
        self.viewport.gesture_id = self.viewport.gesture_id.wrapping_add(1);
        if self.app.settings.infinite_mouse
            && matches!(
                gesture,
                Gesture::Orbit | Gesture::Look | Gesture::Pan | Gesture::Zoom | Gesture::Cube(_)
            )
        {
            Self::edge_frame(
                cx.weak_entity(),
                self.viewport.gesture_id,
                std::time::Instant::now(),
                w,
            );
        }
        if matches!(gesture, Gesture::Sample) {
            self.sample_pane(pane, at, e.modifiers.shift, cx);
        } else if matches!(gesture, Gesture::Paint)
            && let Some(id) = self.app.active
        {
            if self
                .app
                .editor
                .document(id)
                .is_some_and(|d| d.hidden_layer())
            {
                self.app.status = self.app.tr("Show the selected layer to paint");
            }
            self.app.editor.begin(id);
            self.stroke(pane, at, at, e.modifiers);
            self.changed(cx);
        } else if let Gesture::Placement(placement) = &gesture {
            self.viewport.clear_hover();
            if matches!(placement, PlacementDrag::Surface) {
                self.place_at(placement, at, at, e.modifiers.shift, cx);
            }
            cx.notify();
        } else if self.viewport.hover.is_some()
            || self.viewport.cube_hover.is_some()
            || self.viewport.handle_hover.is_some()
        {
            self.viewport.clear_hover();
            cx.notify();
        }
        cx.stop_propagation();
    }

    pub(super) fn swing_phase(&self, now: Instant) -> f32 {
        self.viewport
            .swing
            .and_then(|swing| swing.phase(now))
            .unwrap_or(0.)
    }

    pub(super) fn air_punch(&mut self, w: &Window, cx: &mut Context<Self>) {
        if !self.walkthrough_active() {
            return;
        }
        let Some(swing) = ArmSwing::start(self.viewport.swing, Instant::now()) else {
            return;
        };
        self.viewport.swing = Some(swing);
        self.punch_frame(swing.start, w, cx);
    }

    fn punch_frame(&mut self, start: Instant, w: &Window, cx: &mut Context<Self>) {
        let Some(swing) = self.viewport.swing.filter(|s| s.start == start) else {
            return;
        };
        self.viewport.invalidate_pane(Pane::Model);
        cx.notify();
        if self.walkthrough_active() && swing.phase(Instant::now()).is_some() {
            let editor = cx.weak_entity();
            w.on_next_frame(move |w, cx| {
                let _ = editor.update(cx, |this, cx| this.punch_frame(start, w, cx));
            });
        } else {
            self.viewport.clear_swing();
        }
    }
    fn pointer_move(&mut self, pane: Pane, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.walkthrough_active() {
            return;
        }
        let Some(mut drag) = self.viewport.drag.clone() else {
            if e.pressed_button.is_none() {
                self.hover_at(pane, e.position, e.modifiers, cx);
            }
            return;
        };
        if e.pressed_button.is_none() {
            self.app.editor.end();
            self.viewport.drag = None;
            self.project_ui.draft = None;
            cx.notify();
            return;
        }
        if drag.pane != pane {
            return;
        }
        let surface = &self.viewport.surfaces[pane.index()];
        let at = surface.local(e.position);
        let size = surface.size;
        let (dx, dy) = (at[0] - drag.last[0], at[1] - drag.last[1]);
        let moved = dx != 0. || dy != 0.;
        let (mut both, mut one) = (false, false);
        match &drag.gesture {
            Gesture::Placement(placement) if moved => {
                self.place_at(placement, drag.start, at, e.modifiers.shift, cx);
            }
            Gesture::Note { .. } if moved => {
                self.drag_note(&drag, at);
                // Only reference pictures are rasterized into the sheet.
                if self.project_ui.draft.as_ref().is_some_and(|n| {
                    matches!(n.content, mcskin_editor::project::Content::Reference { .. })
                }) {
                    one = true;
                } else {
                    cx.notify();
                }
            }
            Gesture::Sample if moved => self.sample_pane(pane, at, e.modifiers.shift, cx),
            Gesture::Paint => {
                self.stroke(pane, drag.last, at, e.modifiers);
                both = true;
            }
            Gesture::Pan if moved => {
                if pane == Pane::Sheet {
                    self.viewport.sheet_view.pan_by([dx, dy]);
                } else {
                    self.viewport.camera.pan(dx, dy);
                }
                one = true;
            }
            Gesture::Orbit if moved => {
                self.viewport.camera.orbit_drag(size[0] as f32, dx, dy);
                one = true;
            }
            Gesture::Look if moved => {
                self.viewport.camera.look_drag(dx, dy);
                one = true;
            }
            Gesture::Zoom if dy != 0. => {
                self.zoom_pane(pane, -dy / 16., e.position);
                one = true;
            }
            Gesture::Cube(_)
                if (at[0] - drag.start[0])
                    .abs()
                    .max((at[1] - drag.start[1]).abs())
                    > 3. =>
            {
                self.viewport.camera.orbit_drag(
                    size[0] as f32,
                    at[0] - drag.start[0],
                    at[1] - drag.start[1],
                );
                drag.gesture = Gesture::Orbit;
                one = true;
            }
            _ => {}
        }
        drag.last = at;
        drag.velocity = [dx.clamp(-12., 12.), dy.clamp(-12., 12.)];
        drag.moved_at = std::time::Instant::now();
        self.viewport.drag = Some(drag);
        if both {
            self.changed(cx);
        } else if one {
            self.viewport.invalidate_pane(pane);
            cx.notify();
        }
    }
    /// GPUI reports absolute positions on every desktop, including Wayland.
    /// Continue the last outward camera movement while the pointer rests on an edge.
    fn edge_frame(
        weak: WeakEntity<Self>,
        gesture_id: u64,
        previous: std::time::Instant,
        w: &Window,
    ) {
        w.on_next_frame(move |w, cx| {
            let next = weak.clone();
            let _ = weak.update(cx, move |this, cx| {
                let Some(drag) = this.viewport.drag.clone() else {
                    return;
                };
                if !w.is_window_active() {
                    this.viewport.drag = None;
                    this.app.editor.end();
                    return;
                }
                if gesture_id != this.viewport.gesture_id
                    || !this.app.settings.infinite_mouse
                    || matches!(drag.gesture, Gesture::Paint | Gesture::Placement(_))
                {
                    return;
                }
                let now = std::time::Instant::now();
                if now.duration_since(drag.moved_at).as_millis() > 35 {
                    let surface = &this.viewport.surfaces[drag.pane.index()];
                    let pos = w.mouse_position();
                    let at = surface.local(pos);
                    let factor = (now.duration_since(previous).as_secs_f32() * 60.).clamp(0., 2.);
                    let delta: [f32; 2] = std::array::from_fn(|i| {
                        let speed = drag.velocity[i];
                        if at[i] <= 5. && speed < 0.
                            || at[i] >= surface.size[i] as f32 - 5. && speed > 0.
                        {
                            speed * factor
                        } else {
                            0.
                        }
                    });
                    if delta != [0.; 2] {
                        match drag.gesture {
                            Gesture::Look => this.viewport.camera.look_drag(delta[0], delta[1]),
                            Gesture::Orbit => this.viewport.camera.orbit_drag(
                                surface.size[0] as f32,
                                delta[0],
                                delta[1],
                            ),
                            Gesture::Pan if drag.pane == Pane::Sheet => {
                                this.viewport.sheet_view.pan_by(delta);
                            }
                            Gesture::Pan => this.viewport.camera.pan(delta[0], delta[1]),
                            Gesture::Zoom => this.zoom_pane(drag.pane, -delta[1] / 16., pos),
                            _ => {}
                        }
                        this.viewport.invalidate_pane(drag.pane);
                        cx.notify();
                    }
                }
                Self::edge_frame(next, gesture_id, now, w);
            });
        });
    }

    fn pointer_up(&mut self, e: &MouseUpEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.viewport.drag.take() else {
            return;
        };
        self.app.editor.end();
        if matches!(drag.gesture, Gesture::Note { .. }) {
            let at = self.viewport.surfaces[Pane::Sheet.index()].local(e.position);
            self.finish_note(&drag, at, cx);
        } else if let Gesture::Cube(target) = drag.gesture
            && self.viewport.surfaces[0].cube_target(e.position, &self.viewport.camera)
                == Some(target)
        {
            cube::snap(&mut self.viewport.camera, target);
            self.viewport.invalidate_pane(Pane::Model);
            cx.notify();
        } else if let Gesture::Placement(placement) = &drag.gesture {
            let surface = &self.viewport.surfaces[0];
            let at = surface.local(e.position);
            if at != drag.last
                && (!matches!(placement, PlacementDrag::Surface)
                    || surface.bounds.contains(&e.position))
            {
                self.place_at(placement, drag.start, at, e.modifiers.shift, cx);
            }
            if let PlacementDrag::Handle {
                handle: PlacementHandle::Rotate(_),
                rotation,
                ..
            } = placement
                && *rotation != self.placement_transform().1
            {
                self.frame_scene_player();
            }
            cx.notify();
        } else if matches!(drag.gesture, Gesture::Paint) {
            cx.notify();
        }
    }

    fn with_scene<T>(&self, f: impl FnOnce(Scene<'_>) -> T) -> Option<T> {
        self.with_scene_options(self.render_options(), f)
    }

    fn with_scene_options<T>(&self, options: Options, f: impl FnOnce(Scene<'_>) -> T) -> Option<T> {
        let model = self.visible_model().ok()?;
        let image = self.app.editor.document(self.main_id()?)?.image();
        let setup = self.scene_setup();
        let cape = self.cape();
        let camera = self.render_camera();
        let mut scene = setup.apply(Scene::new(&model, image, &camera, &options));
        if let Some((m, i)) = &cape {
            scene = scene.with_accessory(m, i, self.spread);
        }
        Some(f(scene))
    }

    fn sheet_face(&self, sheet: Sheet, pixel: [u32; 2], control: bool) -> Option<[u32; 4]> {
        control
            .then(|| {
                self.with_model(&self.app.documents[&sheet.id].model, |m| {
                    m.face_bounds(pixel, sheet.dims)
                })
                .ok()
                .flatten()
            })
            .flatten()
    }

    fn hover_hit(&self, pane: Pane, p: Point<Pixels>, m: Modifiers) -> Option<HoverHit> {
        let id = self.app.active?;
        if self.camera_tool
            || self.notes_mode()
            || self.app.editor.document(id)?.is_read_only()
            || self.options.tool == mcskin_editor::Tool::Dropper
        {
            return None;
        }
        let surface = &self.viewport.surfaces[pane.index()];
        let pos = surface.local(p);
        let (pixel, bounds) = match pane {
            Pane::Sheet => {
                let sheet = self.sheets(surface.size).into_iter().find(|s| s.id == id)?;
                let pixel = sheet.pixel(pos)?;
                (pixel, self.sheet_face(sheet, pixel, m.control))
            }
            Pane::Model => {
                let editing = self.app.combined && Some(id) == self.app.cape_slot;
                let hit = self.with_scene(|s| s.pick_target(surface.size, pos, editing))??;
                (hit.pixel, m.control.then_some(hit.bounds))
            }
        };
        Some(HoverHit {
            pane,
            document: id,
            pixel,
            shift: m.shift,
            face: bounds.map(|[l, t, r, b]| [l, t, r - l, b - t]),
        })
    }

    pub(super) fn refresh_brush_modifiers(
        &mut self,
        modifiers: Modifiers,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            self.options.tool,
            mcskin_editor::Tool::DarkenLighten | mcskin_editor::Tool::DodgeBurn
        ) {
            if let Some(mut hit) = self.viewport.hover {
                hit.shift = modifiers.shift;
                self.update_hover(Some(hit), None, cx);
            }
        } else if let Some((pane, _)) = self.viewport.stamp_cursor {
            self.refresh_stamp_cursor(pane, w.mouse_position(), modifiers, cx);
        }
    }

    fn refresh_stamp_cursor(
        &mut self,
        pane: Pane,
        position: Point<Pixels>,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) {
        if self.placement_active()
            || self.camera_tool
            || self.options.tool != mcskin_editor::Tool::Stamp
            || !self.viewport.surfaces[pane.index()]
                .bounds
                .contains(&position)
        {
            self.viewport.stamp_cursor = None;
        } else if self.viewport.drag.is_none() {
            self.hover_at(pane, position, modifiers, cx);
        }
    }

    fn hover_at(
        &mut self,
        pane: Pane,
        position: Point<Pixels>,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) {
        self.viewport.stamp_cursor = (!self.placement_active()
            && !self.camera_tool
            && self.options.tool == mcskin_editor::Tool::Stamp)
            .then_some((pane, self.viewport.generations[pane.index()]));
        let cube = (pane == Pane::Model && self.show_view_cube())
            .then(|| self.viewport.surfaces[0].cube_target(position, &self.viewport.camera))
            .flatten();
        if self.placement_active() {
            let handle = if pane == Pane::Model && cube.is_none() {
                self.hover_handle(self.viewport.surfaces[0].local(position))
            } else {
                None
            };
            if handle != self.viewport.handle_hover {
                self.viewport.handle_hover = handle;
                cx.notify();
            }
            self.update_hover(None, cube, cx);
            return;
        }
        let hit = if cube.is_some() {
            None
        } else {
            self.hover_hit(pane, position, modifiers)
        };
        self.update_hover(hit, cube, cx);
    }

    fn update_hover(
        &mut self,
        hit: Option<HoverHit>,
        cube: Option<[f32; 3]>,
        cx: &mut Context<Self>,
    ) {
        let hit_changed = hit != self.viewport.hover;
        let cube_changed = cube != self.viewport.cube_hover;
        if !hit_changed && !cube_changed {
            return;
        }
        self.viewport.cube_hover = cube;
        if hit_changed {
            self.viewport.hover = hit;
            self.viewport.hover_image = hit.and_then(|h| {
                let mut options = self.options.clone();
                options.shift = h.shift;
                options.face = h.face;
                self.app
                    .editor
                    .preview_image(h.document, h.pixel[0], h.pixel[1], &options)
            });
            self.viewport.hover_generation = self.viewport.hover_generation.wrapping_add(1);
        }
        // Only cube_changed updates the tiny cached cube overlay without touching the 3D GPU render.
        cx.notify();
    }

    fn dropper_active(&self) -> bool {
        !self.camera_tool && !self.notes_mode() && self.options.tool == mcskin_editor::Tool::Dropper
    }

    /// Prefer unlit texture pixels on the character. Blocks, skies and other
    /// scenery have no editable UV, so use the color rendered under the cursor.
    fn sampled_color(&self, pane: Pane, surface: &Surface, at: [f32; 2]) -> Option<[u8; 4]> {
        let size = surface.size;
        let texel = |id, [x, y]: [u32; 2]| {
            Some(
                self.app
                    .editor
                    .document(id)?
                    .image()
                    .get_pixel_checked(x, y)?
                    .0,
            )
        };
        let color = match pane {
            Pane::Sheet => self.sheets(size).into_iter().find_map(|sheet| {
                let xy = sheet.pixel(at)?;
                if Some(sheet.id) == self.app.active && self.reference_at(sheet, at) {
                    return None;
                }
                texel(sheet.id, xy)
            }),
            Pane::Model => {
                let editing_cape = self.app.combined && self.app.active == self.app.cape_slot;
                self.with_scene(|scene| scene.pick_target(size, at, editing_cape))
                    .flatten()
                    .and_then(|hit| texel(self.app.active?, hit.pixel))
                    .filter(|color| color[3] != 0)
            }
        };
        color.or_else(|| surface.sample(at))
    }

    fn sample_pane(&mut self, pane: Pane, at: [f32; 2], secondary: bool, cx: &mut Context<Self>) {
        let surface = &self.viewport.surfaces[pane.index()];
        if let Some(color) = self.sampled_color(pane, surface, at) {
            self.picked(color, secondary);
            cx.notify();
        }
    }

    fn stroke(&mut self, pane: Pane, from: [f32; 2], to: [f32; 2], modifiers: Modifiers) {
        let shift = modifiers.shift;
        self.options.shift = shift;
        let size = self.viewport.surfaces[pane.index()].size;
        if pane == Pane::Sheet {
            let Some(sheet) = self
                .sheets(size)
                .into_iter()
                .find(|s| Some(s.id) == self.app.active)
            else {
                return;
            };
            let Some([x, y]) = sheet.pixel(to) else {
                return;
            };
            let [fx, fy] = sheet.pixel(from).unwrap_or([x, y]);
            self.options.face = self
                .sheet_face(sheet, [x, y], modifiers.control)
                .map(|[l, t, r, b]| [l, t, r - l, b - t]);
            self.app.editor.paint_line((fx, fy), (x, y), &self.options);
        } else {
            let editing = self.app.combined && self.app.active == self.app.cape_slot;
            let Some(hits) = self.with_scene(|s| s.pick_path(size, from, to, editing)) else {
                return;
            };
            for hit in hits.into_iter().flatten() {
                let [l, t, r, b] = hit.bounds;
                self.options.face = modifiers.control.then_some([l, t, r - l, b - t]);
                self.app
                    .editor
                    .paint(hit.pixel[0], hit.pixel[1], &self.options);
            }
        }
    }

    pub(super) fn picked(&mut self, color: [u8; 4], secondary: bool) {
        if secondary {
            self.options.secondary = color;
        } else {
            self.options.color = color;
        }
    }

    pub(super) fn capture(&mut self, save: bool, cx: &mut Context<Self>) -> Result<()> {
        let frames = &self.viewport.surfaces;
        let model_screenshot = || -> Result<RgbaImage> {
            let mut img = frames[0].screenshot()?;
            if self.view_mode() != ViewMode::FirstPerson {
                let palette = cube::Palette::from_theme(cx.theme());
                cube::draw(
                    &mut img,
                    &self.viewport.camera,
                    None,
                    frames[0].cube_extent(),
                    &palette,
                );
            }
            Ok(img)
        };
        let img = match self.view_mode() {
            ViewMode::Texture => frames[1].screenshot()?,
            ViewMode::Hybrid => hybrid::combine(
                self.app.settings.preview_side,
                &model_screenshot()?,
                &frames[1].screenshot()?,
            ),
            _ => model_screenshot()?,
        };
        ensure!(img.width() > 0, "Empty viewport");
        if save {
            let picker = cx.prompt_for_new_path(self.app.primary_library(), Some("Preview.png"));
            cx.spawn(async move |this, cx| {
                let r: Result<()> = async {
                    if let Some(path) = picker.await?? {
                        cx.background_executor()
                            .spawn(async move {
                                Ok::<_, anyhow::Error>(std::fs::write(&path, encode_png(&img)?)?)
                            })
                            .await?;
                    }
                    Ok(())
                }
                .await;
                let _ = this.update(cx, |this, cx| {
                    this.report(r);
                    cx.notify();
                });
            })
            .detach();
        } else {
            // Keep the selection owner alive for asynchronous X11 requests.
            if self.viewport.clipboard.is_none() {
                self.viewport.clipboard = Some(arboard::Clipboard::new()?);
            }
            let data = arboard::ImageData {
                width: img.width() as usize,
                height: img.height() as usize,
                bytes: std::borrow::Cow::Owned(img.into_raw()),
            };
            self.viewport.clipboard.as_mut().unwrap().set_image(data)?;
            self.app.status = "Screenshot copied".into();
        }
        Ok(())
    }
}

#[cfg(test)]
mod eyedropper_tests {
    use super::{Arc, Frame, RenderImage, RgbaImage, Surface};
    use gpui::{Bounds, point, px, size};

    #[test]
    fn scene_sample_uses_the_rendered_pixel_with_the_panels_offset_and_scale() {
        let mut frame = RgbaImage::new(4, 4);
        frame.put_pixel(3, 2, image::Rgba([17, 59, 203, 255]));
        let surface = Surface {
            image: Some(Arc::new(RenderImage::new(vec![Frame::new(frame)]))),
            bounds: Bounds::new(point(px(250.), px(75.)), size(px(2.), px(2.))),
            size: [4, 4],
            ..Default::default()
        };
        let at = surface.local(point(px(251.75), px(76.25)));
        assert_eq!(surface.sample(at), Some([203, 59, 17, 255]));

        // The previous frame is still visible while a wider one renders.
        let resized = Surface {
            size: [8, 4],
            ..surface
        };
        assert_eq!(resized.sample([7., 2.]), Some([203, 59, 17, 255]));
    }

    #[test]
    fn missing_frames_and_out_of_bounds_positions_do_not_change_the_ink() {
        let mut surface = Surface {
            size: [2, 3],
            ..Default::default()
        };
        assert_eq!(surface.sample([1., 1.]), None);
        let frame = RgbaImage::new(2, 3);
        surface.image = Some(Arc::new(RenderImage::new(vec![Frame::new(frame)])));
        for at in [[-0.1, 1.], [2., 0.], [1., 3.], [f32::NAN, 0.]] {
            assert_eq!(surface.sample(at), None);
        }
    }
}

#[cfg(test)]
mod swing_tests {
    use super::{ArmSwing, Instant};
    use std::time::Duration;

    #[test]
    fn air_punch_interpolates_six_ticks_and_only_restarts_on_a_late_press() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let first = ArmSwing::start(None, now).unwrap();
        assert_eq!(first.phase(at(0)), Some(0.));
        assert_eq!(first.phase(at(200)), Some(0.5));
        assert!(ArmSwing::start(Some(first), at(149)).is_none());
        let restart = ArmSwing::start(Some(first), at(200)).unwrap();
        assert!((restart.phase(at(225)).unwrap() - 5. / 6.).abs() < 1e-5);
        assert_eq!(restart.phase(at(250)), Some(0.));
        assert_eq!(first.phase(at(350)), None);
        assert_eq!(
            ArmSwing::start(Some(first), at(400))
                .unwrap()
                .phase(at(400)),
            Some(0.)
        );
    }
}
