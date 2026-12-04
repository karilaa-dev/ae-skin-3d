use super::{
    cube,
    sheet::{self, Sheet},
    *,
};
use anyhow::{Context as _, ensure};
use image::{Frame, RgbaImage};
use mcskin_editor::{DocId, encode_png};
use mcskin_renderer::{Camera, Hand, Model, Options, Renderer, Scene};
use std::{cell::RefCell, collections::BTreeMap, sync::Arc};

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

#[derive(Clone, Copy)]
enum Gesture {
    Paint,
    Pan,
    Orbit,
    Zoom,
    Cube([f32; 3]),
}
#[derive(Clone, Copy)]
struct Drag {
    pane: Pane,
    gesture: Gesture,
    last: [f32; 2],
    start: [f32; 2],
    velocity: [f32; 2],
    moved_at: std::time::Instant,
}

#[derive(Default)]
struct Surface {
    preview: Option<(u64, Arc<RenderImage>)>,
    bounds: Bounds<Pixels>,
    size: [u32; 2],
    generation: u64,
    image: Option<Arc<RenderImage>>,
}

impl Surface {
    fn cube_extent(&self) -> u32 {
        (120. * self.size[0] as f32 / f32::from(self.bounds.size.width).max(1.)).round() as u32
    }
    fn cube_target(&self, p: Point<Pixels>, camera: &Camera) -> Option<[f32; 3]> {
        cube::target(self.size, self.local(p), camera, self.cube_extent())
    }
    fn local(&self, p: Point<Pixels>) -> [f32; 2] {
        let p = p - self.bounds.origin;
        [
            f32::from(p.x) * self.size[0] as f32 / f32::from(self.bounds.size.width).max(1.),
            f32::from(p.y) * self.size[1] as f32 / f32::from(self.bounds.size.height).max(1.),
        ]
    }
    fn replace(&mut self, pixels: RgbaImage, generation: u64, hover: bool, w: &mut Window) {
        let mut pixels = pixels;
        // GPUI's RenderImage expects straight-alpha BGRA.
        pixels.pixels_mut().for_each(|p| p.0.swap(0, 2));
        let image = Arc::new(RenderImage::new(vec![Frame::new(pixels)]));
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
        pixels.pixels_mut().for_each(|p| p.0.swap(0, 2));
        Ok(pixels)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct HoverHit {
    pane: Pane,
    document: DocId,
    pixel: [u32; 2],
    face: Option<[u32; 4]>,
    shift: bool,
}

pub(super) struct Viewport {
    clipboard: Option<arboard::Clipboard>,
    hover: Option<HoverHit>,
    stamp_cursor: Option<(Pane, u64)>,
    cube_hover: Option<[f32; 3]>,
    hover_generation: u64,
    hover_image: Option<RgbaImage>,
    pub camera: Camera,
    zoom: f32,
    pan: [f32; 2],
    renderer: Option<Renderer>,
    generation: u64,
    surfaces: [Surface; 2],
    models: RefCell<(u64, BTreeMap<String, Model>)>,
    drag: Option<Drag>,
    overlay: RefCell<Option<(String, Option<Arc<RgbaImage>>)>>,
    failed: Option<String>,
    last_render: [std::time::Duration; 2],
    gesture_id: u64,
}

impl Viewport {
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
                this.changed(cx);
            });
        })
        .detach();
        Self {
            clipboard: None,
            hover: None,
            stamp_cursor: None,
            cube_hover: None,
            hover_generation: 0,
            hover_image: None,
            camera: Camera::default(),
            zoom: 1.,
            pan: [0.; 2],
            renderer: None,
            generation: 1,
            surfaces: Default::default(),
            models: Default::default(),
            drag: None,
            overlay: Default::default(),
            failed: None,
            last_render: Default::default(),
            gesture_id: 0,
        }
    }
    pub fn timing(&self, mode: ViewMode) -> String {
        let items = [
            (0, "3D", mode != ViewMode::Texture),
            (
                1,
                "2D",
                matches!(mode, ViewMode::Texture | ViewMode::Hybrid),
            ),
        ];
        items
            .into_iter()
            .filter(|(_, _, show)| *show)
            .map(|(i, name, _)| {
                let [w, h] = self.surfaces[i].size;
                format!(
                    "{name} {w} × {h} · {:.1} ms",
                    self.last_render[i].as_secs_f64() * 1000.
                )
            })
            .collect::<Vec<_>>()
            .join("    ")
    }
    pub fn reset(&mut self, combined: bool) {
        self.camera.reset_scene(combined);
        self.zoom = 1.;
        self.pan = [0.; 2];
    }
    pub fn invalidate(&mut self) {
        self.clear_hover();
        self.generation = self.generation.wrapping_add(1);
    }
    fn clear_hover(&mut self) {
        self.hover = None;
        self.hover_image = None;
        self.cube_hover = None;
    }
}

impl EditorWindow {
    fn with_model<T>(&self, name: &str, read: impl FnOnce(&Model) -> T) -> Result<T> {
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
    pub(super) fn view_is_player(&self) -> Option<bool> {
        self.with_model(self.view_model_id()?, Model::is_player)
            .ok()
    }
    fn main_id(&self) -> Option<DocId> {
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
            ghost: s.ghost,
            lighting: s.minecraft_lighting,
            level: s.light_level,
            angle: s.light_angle as f32,
            surroundings: s.light_surroundings,
            layers: s.skin_layers_3d,
            resolution_percent: s.preview_resolution,
            background: s.background_color.map(|v| v as f32 / 255.),
            first_person: (s.view_mode == ViewMode::FirstPerson).then_some(
                if s.first_person_left_hand {
                    Hand::Left
                } else {
                    Hand::Right
                },
            ),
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
                    .model(&self.app.documents.get(&id)?.model)
                    .ok()
                    .map(|m| m.texture_size)
                    .unwrap_or(dims);
                Some((id, dims, baseline))
            })
            .collect();
        let width = docs.iter().map(|(_, _, b)| b[0]).max().unwrap_or(1) as f32;
        let height = docs.iter().map(|(_, _, b)| b[1]).sum::<u32>() as f32
            + docs.len().saturating_sub(1) as f32 * 2.;
        let scale =
            (w as f32 * 0.86 / width).min(h as f32 * 0.84 / height.max(1.)) * self.viewport.zoom;
        let x = w as f32 / 2. + self.viewport.pan[0];
        let mut y = (h as f32 - height * scale) / 2. + self.viewport.pan[1];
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

    fn draw_sheet(&self, size: [u32; 2], hover: bool) -> RgbaImage {
        let s = &self.app.settings;
        let mut pixels = sheet::background(
            size,
            s.background_color,
            s.checkerboard.then_some(s.checkerboard_colors),
        );
        for sheet in self.sheets(size) {
            let image = self.display_texture(sheet.id, hover).unwrap();
            sheet::composite(&mut pixels, sheet, image, s.grid.then_some(s.grid_color));
            let overlay = s
                .overlay
                .as_deref()
                .filter(|_| s.texture_overlay)
                .and_then(|n| self.overlay_image(n));
            if let Some(img) = overlay {
                let guide = Sheet {
                    dims: [img.width(), img.height()],
                    ..sheet
                };
                sheet::composite(&mut pixels, guide, &img, None);
            } else if s.texture_overlay
                && let Ok(model) = self.model(&self.app.documents[&sheet.id].model)
            {
                for (label, bounds) in model.uv_faces(sheet.dims) {
                    let rect = sheet.project(bounds);
                    sheet::line_rect(&mut pixels, rect, s.guide_line_color, s.guide_line_size);
                    sheet::label(
                        &mut pixels,
                        &label,
                        rect,
                        s.guide_text_color,
                        s.guide_text_size,
                    );
                }
            }
            if self.app.combined {
                let [x, y, r, b] = sheet.project([0, 0, sheet.dims[0], sheet.dims[1]]);
                if self.app.active == Some(sheet.id) {
                    sheet::line_rect(&mut pixels, [x - 1, y - 1, r, b], [243, 183, 48, 255], 1);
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
        let camera = self.viewport.camera;
        let opts = self.render_options();
        let spread = self.spread;
        let gen_id = if hover {
            self.viewport.hover_generation
        } else {
            self.viewport.generation
        };
        let mut renderer = self.viewport.renderer.take().unwrap();
        let benchmark = self.app.settings.render_benchmark;
        let cube_hover = if hover {
            self.viewport.cube_hover
        } else {
            None
        };
        let extent = self.viewport.surfaces[0].cube_extent();
        let palette = cube::Palette::from_theme(cx.theme());
        let worker = cx.background_executor().spawn(async move {
            let start = benchmark.then(std::time::Instant::now);
            let mut scene = Scene::new(&model, &image, &camera, &opts);
            if let Some((m, i)) = cape.as_ref() {
                scene = scene.with_accessory(m, i, spread);
            }
            let mut image = renderer.render(&scene, size);
            if opts.first_person.is_none()
                && let Ok(frame) = image.as_mut()
            {
                cube::draw(frame, &camera, cube_hover, extent, &palette);
            }
            (renderer, image, start.map(|s| s.elapsed()))
        });
        cx.spawn_in(w, async move |this, cx| {
            let (renderer, image, elapsed) = worker.await;
            let _ = this.update_in(cx, |this, w, cx| {
                this.viewport.renderer = Some(renderer);
                if let Some(elapsed) = elapsed {
                    this.viewport.last_render[0] = elapsed;
                }
                match image {
                    Ok(image) => {
                        this.viewport.failed = None;
                        this.viewport.surfaces[0].replace(image, gen_id, hover, w);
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

    fn frame(
        &mut self,
        pane: Pane,
        b: Bounds<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        let idx = pane.index();
        // Render in physical pixels. The same viewport mapping drives display and picking.
        let scale = w.scale_factor();
        let size = [f32::from(b.size.width), f32::from(b.size.height)]
            .map(|n| (n * scale).round().clamp(1., 8192.) as u32);
        if self.viewport.surfaces[idx].size != size {
            self.viewport.surfaces[idx].size = size;
            self.viewport.invalidate();
        }
        if self.viewport.surfaces[idx].bounds != b {
            self.viewport.surfaces[idx].bounds = b;
            if self.layers_open {
                cx.notify();
            }
        }
        // A library update or skin switch invalidates the rendered image even if
        // the pointer hasn't moved. Re-pick on the new texture and geometry.
        if self
            .viewport
            .stamp_cursor
            .is_some_and(|(over, generation)| {
                over == pane && generation != self.viewport.generation
            })
        {
            self.refresh_stamp_cursor(pane, w.mouse_position(), w.modifiers(), cx);
        }
        let clean = self.viewport.surfaces[idx].generation == self.viewport.generation;
        let want_hover = clean
            && (self.viewport.hover_image.is_some()
                || (pane == Pane::Model && self.viewport.cube_hover.is_some()));
        let hover_ready = self.viewport.surfaces[idx]
            .preview
            .as_ref()
            .is_some_and(|(g, _)| *g == self.viewport.hover_generation);
        if !clean || (want_hover && !hover_ready) {
            match pane {
                Pane::Model => {
                    if let Err(error) = self.model_frame(size, want_hover, w, cx) {
                        self.viewport.failed = Some(format!("{error:#}"));
                        self.viewport.surfaces[idx].generation = self.viewport.generation;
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
                    let pixels = self.draw_sheet(size, want_hover);
                    let generation = if want_hover {
                        self.viewport.hover_generation
                    } else {
                        self.viewport.generation
                    };
                    self.viewport.surfaces[idx].replace(pixels, generation, want_hover, w);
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
        if want_hover
            && let Some((generation, frame)) = &surface.preview
            && *generation == self.viewport.hover_generation
        {
            return Some(frame.clone());
        }
        surface.image.clone()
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
            .cursor(if self.camera_tool {
                CursorStyle::OpenHand
            } else {
                CursorStyle::Crosshair
            })
            .bg(rgba(u32::from_be_bytes(self.app.settings.background_color)))
            .child(
                canvas(
                    move |b, w, cx| {
                        weak.update(cx, |this, cx| this.frame(pane, b, w, cx))
                            .ok()
                            .flatten()
                    },
                    move |b, frame, w, _| {
                        if let Some(frame) = frame {
                            let _ = w.paint_image(b, b, Corners::default(), frame, 0, false);
                        }
                    },
                )
                .size_full(),
            );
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
        if pane == Pane::Model && !floating {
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
                if !over
                    && this
                        .viewport
                        .stamp_cursor
                        .is_some_and(|(over, _)| over == pane)
                {
                    this.viewport.stamp_cursor = None;
                }
                if !over
                    && (this.viewport.hover.is_some_and(|h| h.pane == pane)
                        || (pane == Pane::Model && this.viewport.cube_hover.is_some()))
                {
                    this.viewport.clear_hover();
                    cx.notify();
                }
            }))
            .on_mouse_move(
                cx.listener(move |this, e: &MouseMoveEvent, _, cx| this.pointer_move(pane, e, cx)),
            )
            .on_scroll(cx.listener(move |this, e: &ScrollEvent, _, cx| {
                let steps = match e.delta {
                    ScrollDelta::Lines(p) => p.y,
                    ScrollDelta::Pixels(p) => f32::from(p.y) / 36.,
                };
                this.zoom_pane(pane, steps, e.position);
                this.changed(cx);
                cx.stop_propagation();
            }))
            .into_any_element()
    }

    /// Camera reset and screenshot, in the corner of the 3D view they act on.
    fn viewport_actions(&self, cx: &Context<Self>) -> AnyElement {
        super::chrome::pill("viewport-actions", cx)
            .absolute()
            .right(ui_size(10.))
            .bottom(ui_size(10.))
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
            if self.app.settings.view_mode != ViewMode::FirstPerson {
                self.viewport.camera.zoom(steps);
            }
            return;
        }
        let surface = &self.viewport.surfaces[1];
        let at = surface.local(pos);
        let old = self.viewport.zoom;
        self.viewport.zoom = (old * 1.15_f32.powf(steps)).clamp(0.05, 150.);
        let factor = self.viewport.zoom / old;
        for i in 0..2 {
            let offset = at[i] - surface.size[i] as f32 * 0.5;
            self.viewport.pan[i] = offset - (offset - self.viewport.pan[i]) * factor;
        }
    }
    fn pointer_down(
        &mut self,
        pane: Pane,
        e: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.app.editor.end();
        self.focus.focus(w, cx);
        let surface = &self.viewport.surfaces[pane.index()];
        let at = surface.local(e.position);
        let cube = if pane == Pane::Model && self.app.settings.view_mode != ViewMode::FirstPerson {
            surface.cube_target(e.position, &self.viewport.camera)
        } else {
            None
        };
        let gesture = match e.button {
            MouseButton::Left if cube.is_some() => Gesture::Cube(cube.unwrap()),
            MouseButton::Left if !self.camera_tool => Gesture::Paint,
            MouseButton::Left | MouseButton::Right if pane == Pane::Sheet => Gesture::Pan,
            MouseButton::Middle if self.camera_tool => Gesture::Pan,
            MouseButton::Right if self.camera_tool => Gesture::Zoom,
            MouseButton::Middle => {
                if e.modifiers.shift {
                    Gesture::Pan
                } else {
                    Gesture::Zoom
                }
            }
            _ if e.modifiers.shift => Gesture::Pan,
            _ => Gesture::Orbit,
        };
        self.viewport.drag = Some(Drag {
            pane,
            gesture,
            last: at,
            start: at,
            velocity: [0.; 2],
            moved_at: std::time::Instant::now(),
        });
        self.viewport.gesture_id = self.viewport.gesture_id.wrapping_add(1);
        if self.app.settings.infinite_mouse && !matches!(gesture, Gesture::Paint) {
            Self::edge_frame(
                cx.weak_entity(),
                self.viewport.gesture_id,
                std::time::Instant::now(),
                w,
            );
        }
        if matches!(gesture, Gesture::Paint)
            && let Some(id) = self.app.active
        {
            self.app.editor.begin(id);
            self.stroke(pane, at, at, e.modifiers);
        }
        self.changed(cx);
        cx.stop_propagation();
    }
    fn pointer_move(&mut self, pane: Pane, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(mut drag) = self.viewport.drag else {
            if e.pressed_button.is_none() {
                self.hover_at(pane, e.position, e.modifiers, cx);
            }
            return;
        };
        if e.pressed_button.is_none() {
            self.app.editor.end();
            self.viewport.drag = None;
            self.changed(cx);
            return;
        }
        if drag.pane != pane {
            return;
        }
        if pane == Pane::Model
            && self.app.settings.view_mode == ViewMode::FirstPerson
            && !matches!(drag.gesture, Gesture::Paint)
        {
            return;
        }
        let surface = &self.viewport.surfaces[pane.index()];
        let at = surface.local(e.position);
        let size = surface.size;
        let (dx, dy) = (at[0] - drag.last[0], at[1] - drag.last[1]);
        match drag.gesture {
            Gesture::Paint => self.stroke(pane, drag.last, at, e.modifiers),
            Gesture::Pan => {
                if pane == Pane::Sheet {
                    self.viewport.pan[0] += dx;
                    self.viewport.pan[1] += dy;
                } else {
                    self.viewport.camera.pan(dx, dy);
                }
            }
            Gesture::Orbit => self.viewport.camera.orbit_drag(size[0] as f32, dx, dy),
            Gesture::Zoom => self.zoom_pane(pane, -dy / 16., e.position),
            Gesture::Cube(_) => {
                if (at[0] - drag.start[0])
                    .abs()
                    .max((at[1] - drag.start[1]).abs())
                    > 3.
                {
                    self.viewport.camera.orbit_drag(
                        size[0] as f32,
                        at[0] - drag.start[0],
                        at[1] - drag.start[1],
                    );
                    drag.gesture = Gesture::Orbit;
                }
            }
        }
        drag.last = at;
        drag.velocity = [dx.clamp(-12., 12.), dy.clamp(-12., 12.)];
        drag.moved_at = std::time::Instant::now();
        self.viewport.drag = Some(drag);
        self.changed(cx);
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
                let Some(drag) = this.viewport.drag else {
                    return;
                };
                if !w.is_window_active() {
                    this.viewport.drag = None;
                    this.app.editor.end();
                    return;
                }
                if gesture_id != this.viewport.gesture_id
                    || !this.app.settings.infinite_mouse
                    || (drag.pane == Pane::Model
                        && this.app.settings.view_mode == ViewMode::FirstPerson)
                    || matches!(drag.gesture, Gesture::Paint)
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
                            Gesture::Orbit => this.viewport.camera.orbit_drag(
                                surface.size[0] as f32,
                                delta[0],
                                delta[1],
                            ),
                            Gesture::Pan if drag.pane == Pane::Sheet => {
                                this.viewport.pan[0] += delta[0];
                                this.viewport.pan[1] += delta[1];
                            }
                            Gesture::Pan => this.viewport.camera.pan(delta[0], delta[1]),
                            Gesture::Zoom => this.zoom_pane(drag.pane, -delta[1] / 16., pos),
                            _ => {}
                        }
                        this.changed(cx);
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
        if let Gesture::Cube(target) = drag.gesture {
            let surface = &self.viewport.surfaces[0];
            if surface.cube_target(e.position, &self.viewport.camera) == Some(target) {
                cube::snap(&mut self.viewport.camera, target);
            }
        }
        self.app.editor.end();
        self.changed(cx);
    }

    fn hover_hit(&self, pane: Pane, p: Point<Pixels>, m: Modifiers) -> Option<HoverHit> {
        let id = self.app.active?;
        if self.camera_tool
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
                let face = m
                    .control
                    .then(|| {
                        self.model(&self.app.documents[&id].model)
                            .ok()?
                            .face_bounds(pixel, sheet.dims)
                    })
                    .flatten();
                (pixel, face)
            }
            Pane::Model => {
                let model = self.visible_model().ok()?;
                let image = self.app.editor.document(self.main_id()?)?.image();
                let options = self.render_options();
                let cape = self.cape();
                let mut scene = Scene::new(&model, image, &self.viewport.camera, &options);
                if let Some((m, i)) = &cape {
                    scene = scene.with_accessory(m, i, self.spread);
                }
                let hit = scene.pick_target(
                    surface.size,
                    pos,
                    self.app.combined && Some(id) == self.app.cape_slot,
                )?;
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
        if self.camera_tool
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
        self.viewport.stamp_cursor = (!self.camera_tool
            && self.options.tool == mcskin_editor::Tool::Stamp)
            .then_some((pane, self.viewport.generation));
        let cube = (pane == Pane::Model && self.app.settings.view_mode != ViewMode::FirstPerson)
            .then(|| self.viewport.surfaces[0].cube_target(position, &self.viewport.camera))
            .flatten();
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
        if hit == self.viewport.hover && cube == self.viewport.cube_hover {
            return;
        }
        self.viewport.cube_hover = cube;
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
        cx.notify();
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
            let face = self
                .model(&self.app.documents[&sheet.id].model)
                .ok()
                .and_then(|m| m.face_bounds([x, y], sheet.dims));
            self.options.face = face
                .filter(|_| modifiers.control)
                .map(|[l, t, r, b]| [l, t, r - l, b - t]);
            if let Some(color) = self.app.editor.paint_line((fx, fy), (x, y), &self.options) {
                self.picked(color, shift);
            }
        } else {
            let Ok(model) = self.visible_model() else {
                return;
            };
            let Some(img) = self
                .main_id()
                .and_then(|id| self.app.editor.document(id))
                .map(|d| d.image())
            else {
                return;
            };
            let opts = self.render_options();
            let accessory = self.cape();
            let mut scene = Scene::new(&model, img, &self.viewport.camera, &opts);
            if let Some((m, i)) = &accessory {
                scene = scene.with_accessory(m, i, self.spread);
            }
            let editing = self.app.combined && self.app.active == self.app.cape_slot;
            let hits = scene.pick_path(size, from, to, editing);
            for hit in hits.into_iter().flatten() {
                let [l, t, r, b] = hit.bounds;
                self.options.face = modifiers.control.then_some([l, t, r - l, b - t]);
                if let Some(color) =
                    self.app
                        .editor
                        .paint(hit.pixel[0], hit.pixel[1], &self.options)
                {
                    self.picked(color, shift);
                }
            }
        }
    }

    fn picked(&mut self, color: [u8; 4], secondary: bool) {
        if secondary {
            self.options.secondary = color;
        } else {
            self.options.color = color;
        }
    }

    pub(super) fn capture(&mut self, save: bool, cx: &mut Context<Self>) -> Result<()> {
        let frames = &self.viewport.surfaces;
        let img = match self.app.settings.view_mode {
            ViewMode::Texture => frames[1].screenshot()?,
            ViewMode::Hybrid => {
                let a = frames[0].screenshot()?;
                let b = frames[1].screenshot()?;
                let mut merged = RgbaImage::new(a.width().max(b.width()), a.height() + b.height());
                image::imageops::replace(&mut merged, &a, 0, 0);
                image::imageops::replace(&mut merged, &b, 0, a.height() as i64);
                merged
            }
            _ => frames[0].screenshot()?,
        };
        ensure!(img.width() > 0, "Empty viewport");
        if save {
            let data = encode_png(&img)?;
            let picker = cx.prompt_for_new_path(self.app.primary_library(), Some("Preview.png"));
            cx.spawn(async move |this, cx| {
                let r: Result<()> = async {
                    if let Some(p) = picker.await?? {
                        std::fs::write(&p, data)?;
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
