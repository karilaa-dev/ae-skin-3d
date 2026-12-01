use super::{controls::Action, *};
use gpui_kit::component::{
    Sizable,
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
};
use mcskin_editor::{
    Color, Palette, Swatch,
    color::{from_hsv, parse_hex, to_hsv},
};
use std::{cell::Cell, f32::consts::TAU, rc::Rc, sync::Arc};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Surface {
    Field,
    Strip,
    Channel(usize),
}

#[derive(Default)]
pub(super) struct ColorPanel {
    swatches: bool,
    hsv_channels: bool,
    hsv: [f32; 3],
    rgba: Option<Color>,
    drag: Option<Surface>,
    focus: Option<FocusHandle>,
    fields: Vec<Entity<InputState>>,
    subscriptions: Vec<Subscription>,
    // Cached bitmap for the square, or for the wheel at the current value.
    background: Option<((bool, u16), Arc<RenderImage>)>,
    displayed_fields: Vec<String>,
    editing_field: Option<usize>,
    palette_focus: Option<FocusHandle>,
    edit_swatches: bool,
    pub(super) secondary_swatch: Option<usize>,
    previous_ink: Option<[Color; 2]>,
    save_palette_task: Option<Task<()>>,
    show_palette_list: bool,
    rename: Option<Entity<InputState>>,
}

fn hex(value: Color) -> String {
    let [r, g, b, a] = value;
    format!("{r:02X}{g:02X}{b:02X}{a:02X}")
}
fn swatch_color(value: Color) -> Hsla {
    rgba(u32::from_be_bytes(value)).into()
}
fn wheel(x: f32, y: f32) -> (f32, f32) {
    let (dx, dy) = (x * 2.0 - 1.0, 1.0 - 2.0 * y);
    (dy.atan2(dx).to_degrees().rem_euclid(360.0), dx.hypot(dy))
}
fn wheel_xy(hue: f32, saturation: f32) -> (f32, f32) {
    let angle = hue * TAU / 360.0;
    (
        (1.0 + angle.cos() * saturation) / 2.0,
        (1.0 - angle.sin() * saturation) / 2.0,
    )
}

impl EditorWindow {
    fn write_hsv(&mut self, hsv: [f32; 3]) {
        self.color.hsv = hsv;
        self.options.color = from_hsv(hsv, self.options.color[3]);
        self.color.rgba = Some(self.options.color);
    }
    fn sync_color(&mut self) {
        if self.color.rgba == Some(self.options.color) {
            return;
        }
        let mut hsv = to_hsv(self.options.color);
        // Hue remains a useful choice at grayscale and black.
        if hsv[1] == 0.0 {
            hsv[0] = self.color.hsv[0];
        }
        if hsv[2] == 0.0 {
            hsv[1] = self.color.hsv[1];
        }
        self.color.hsv = hsv;
        self.color.rgba = Some(self.options.color);
    }
    fn pick(&mut self, surface: Surface, x: f32, y: f32) {
        let mut hsv = self.color.hsv;
        let square = self.app.settings.square_color_picker;
        match surface {
            Surface::Field if square => {
                hsv[1] = x;
                hsv[2] = 1.0 - y;
            }
            Surface::Field => {
                let (h, s) = wheel(x, y);
                hsv[0] = h;
                hsv[1] = s.min(1.0);
            }
            Surface::Strip if square => hsv[0] = y * 359.99,
            Surface::Strip => hsv[2] = 1.0 - y,
            Surface::Channel(i) if i == 3 || !self.color.hsv_channels => {
                self.options.color[i] = (255.0 * x).round() as u8;
                self.sync_color();
                return;
            }
            Surface::Channel(i) => hsv[i] = if i == 0 { x * 359.99 } else { x },
        }
        self.write_hsv(hsv);
    }

    fn color_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let m = e.keystroke.modifiers;
        let n = if m.shift { 10.0 } else { 1.0 };
        let mut hsv = self.color.hsv;
        match (e.keystroke.key.as_str(), m.control || m.platform) {
            ("left" | "down", true) => hsv[0] = (hsv[0] - n).rem_euclid(360.0),
            ("right" | "up", true) => hsv[0] = (hsv[0] + n).rem_euclid(360.0),
            ("left", false) => hsv[1] = (hsv[1] - n / 100.0).max(0.0),
            ("right", false) => hsv[1] = (hsv[1] + n / 100.0).min(1.0),
            ("down", false) => hsv[2] = (hsv[2] - n / 100.0).max(0.0),
            ("up", false) => hsv[2] = (hsv[2] + n / 100.0).min(1.0),
            _ => return,
        }
        self.write_hsv(hsv);
        cx.stop_propagation();
        cx.notify();
    }

    fn picker_image(&mut self, w: &mut Window) -> Arc<RenderImage> {
        let square = self.app.settings.square_color_picker;
        let [h, _, v] = self.color.hsv;
        let key = (
            square,
            if square {
                (h * 4.0).round() as u16
            } else {
                (v * 255.0).round() as u16
            },
        );
        if let Some((cached, image)) = &self.color.background
            && *cached == key
        {
            return image.clone();
        }
        if let Some((_, image)) = self.color.background.take() {
            let _ = w.drop_image(image);
        }
        let pixels = image::RgbaImage::from_fn(128, 128, |x, y| {
            let (x, y) = (x as f32 / 127.0, y as f32 / 127.0);
            let hsv = if square {
                [h, x, 1.0 - y]
            } else {
                let (h, s) = wheel(x, y);
                if s > 1.0 {
                    return image::Rgba([0; 4]);
                }
                [h, s, v]
            };
            let [r, g, b, a] = from_hsv(hsv, 255);
            image::Rgba([b, g, r, a]) // GPUI RenderImage accepts premultiplied BGRA.
        });
        let image = Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]));
        self.color.background = Some((key, image.clone()));
        image
    }

    fn picker_surface(
        &self,
        surface: Surface,
        bitmap: Option<Arc<RenderImage>>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let (track, down, drag) = (bounds.clone(), bounds.clone(), bounds);
        let [h, s, v] = self.color.hsv;
        let square = self.app.settings.square_color_picker;
        let hsv_channels = self.color.hsv_channels;
        let selected = self.options.color;
        let pos = move |p: Point<Pixels>, b: Bounds<Pixels>| {
            (
                ((p.x - b.origin.x) / b.size.width).clamp(0., 1.),
                ((p.y - b.origin.y) / b.size.height).clamp(0., 1.),
            )
        };
        let canvas = canvas(
            move |bounds, _, _| track.set(bounds),
            move |bounds, _, w, _| {
                let at = |x: f32, y: f32| {
                    point(
                        bounds.origin.x + bounds.size.width * x,
                        bounds.origin.y + bounds.size.height * y,
                    )
                };
                if let Some(image) = bitmap {
                    let _ = w.paint_image(bounds, bounds, Default::default(), image, 0, false);
                }
                let cursor = match surface {
                    Surface::Field => {
                        let (x, y) = if square { (s, 1.0 - v) } else { wheel_xy(h, s) };
                        let p = at(x, y);
                        let box_at = |n: f32| {
                            Bounds::new(
                                point(p.x - px(n / 2.0), p.y - px(n / 2.0)),
                                size(px(n), px(n)),
                            )
                        };
                        w.paint_quad(outline(box_at(8.0), black(), BorderStyle::Solid));
                        w.paint_quad(outline(box_at(6.0), white(), BorderStyle::Solid));
                        return;
                    }
                    Surface::Strip => {
                        for i in 0..64 {
                            let t = i as f32 / 63.0;
                            let color = if square {
                                from_hsv([t * 360.0, 1.0, 1.0], 255)
                            } else {
                                from_hsv([h, s, 1.0 - t], 255)
                            };
                            w.paint_quad(fill(
                                Bounds::new(
                                    at(0.0, i as f32 / 64.0),
                                    size(bounds.size.width, bounds.size.height / 64.0 + px(1.0)),
                                ),
                                swatch_color(color),
                            ));
                        }
                        Bounds::new(
                            at(0.0, if square { h / 360.0 } else { 1.0 - v }),
                            size(bounds.size.width, px(2.0)),
                        )
                    }
                    Surface::Channel(i) => {
                        for step in 0..32 {
                            let t = step as f32 / 31.0;
                            let mut color = selected;
                            if i == 3 {
                                let shade = if step % 2 == 0 { 190.0 } else { 230.0 };
                                for c in &mut color[..3] {
                                    *c = (*c as f32 * t + shade * (1.0 - t)).round() as u8;
                                }
                            } else if hsv_channels {
                                let mut hsv = [h, s, v];
                                hsv[i] = if i == 0 { t * 360.0 } else { t };
                                if i == 0 {
                                    hsv[1] = 1.0;
                                    hsv[2] = 1.0;
                                }
                                color = from_hsv(hsv, 255);
                            } else {
                                color[i] = (t * 255.0).round() as u8;
                            }
                            color[3] = 255;
                            w.paint_quad(fill(
                                Bounds::new(
                                    at(step as f32 / 32.0, 0.0),
                                    size(bounds.size.width / 32.0 + px(1.0), bounds.size.height),
                                ),
                                swatch_color(color),
                            ));
                        }
                        let f = if i < 3 && hsv_channels {
                            [h / 360.0, s, v][i]
                        } else {
                            selected[i] as f32 / 255.0
                        };
                        Bounds::new(at(f, 0.0), size(px(2.0), bounds.size.height))
                    }
                };
                w.paint_quad(fill(cursor, white()));
                w.paint_quad(outline(cursor, black(), BorderStyle::Solid));
            },
        )
        .size_full();
        let mut elem = div()
            .id((
                "color-control",
                match surface {
                    Surface::Field => 0,
                    Surface::Strip => 1,
                    Surface::Channel(i) => i + 2,
                },
            ))
            .cursor_crosshair()
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                    this.color.drag = Some(surface);
                    if let Some(focus) = &this.color.focus {
                        focus.focus(w, cx);
                    }
                    let (x, y) = pos(e.position, down.get());
                    this.pick(surface, x, y);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                if e.pressed_button == Some(MouseButton::Left) && this.color.drag == Some(surface) {
                    let (x, y) = pos(e.position, drag.get());
                    this.pick(surface, x, y);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.color.drag = None),
            )
            .child(canvas);
        elem = match surface {
            Surface::Field => elem.size(px(110.0)),
            Surface::Strip => elem.h(px(110.0)).w(px(17.0)),
            Surface::Channel(_) => elem.h(px(12.)).flex_1(),
        };
        elem.into_any_element()
    }

    fn channel_max(&self, i: usize) -> f32 {
        if !self.color.hsv_channels || i == 3 {
            255.
        } else if i == 0 {
            360.
        } else {
            100.
        }
    }

    fn setup_fields(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.color.fields.is_empty() {
            self.color.focus = Some(cx.focus_handle());
            self.color.palette_focus = Some(cx.focus_handle());
            for i in 0..5 {
                let field = cx.new(|cx| InputState::new(w, cx));
                self.color.subscriptions.push(cx.subscribe_in(
                    &field,
                    w,
                    move |this, field, event: &InputEvent, w, cx| {
                        match event {
                            InputEvent::Focus => {
                                this.color.editing_field = Some(i);
                                return;
                            }
                            InputEvent::Blur => {
                                if this.color.editing_field == Some(i) {
                                    this.color.editing_field = None;
                                }
                                this.color.displayed_fields.clear();
                                cx.notify();
                                return;
                            }
                            InputEvent::Change | InputEvent::PressEnter { .. } => {}
                        }
                        let raw = field.read(cx).value();
                        if i == 4 {
                            if let Some(value) = parse_hex(&raw) {
                                this.options.color = value;
                            } else if matches!(event, InputEvent::PressEnter { .. }) {
                                this.app.status = "Enter six RGB or eight RGBA hex digits".into();
                            }
                        } else if let Ok(n) = raw.trim().parse::<u16>() {
                            let fraction = (n as f32 / this.channel_max(i)).clamp(0.0, 1.0);
                            this.pick(Surface::Channel(i), fraction, 0.0);
                        }
                        this.sync_color();
                        if matches!(event, InputEvent::PressEnter { .. }) {
                            this.color.editing_field = None;
                            this.color.displayed_fields.clear();
                            this.focus.focus(w, cx);
                        }
                        cx.notify();
                    },
                ));
                self.color.fields.push(field);
            }
        }
        let mut values = (0..4)
            .map(|i| {
                if self.color.hsv_channels && i < 3 {
                    let val = self.color.hsv[i] * if i == 0 { 1.0 } else { 100.0 };
                    format!("{val:.0}")
                } else {
                    self.options.color[i].to_string()
                }
            })
            .collect::<Vec<_>>();
        values.push(hex(self.options.color));
        for (i, value) in values.iter().enumerate() {
            if self.color.editing_field != Some(i)
                && self.color.displayed_fields.get(i) != Some(value)
            {
                self.color.fields[i].update(cx, |s, cx| s.set_value(value.clone(), w, cx));
            }
        }
        self.color.displayed_fields = values;
    }

    pub(super) fn colors(&mut self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.app.settings.swatch_palette.is_empty() {
            let stock = Palette::quick_picks();
            self.app.settings.swatch_palette = "Quick Picks".into();
            if self.app.settings.swatches.is_empty() {
                self.app.settings.swatches = stock.colors.iter().map(|s| s.color).collect();
                self.app.settings.swatch_names = stock.colors.into_iter().map(|s| s.name).collect();
            }
        }
        self.sync_color();
        self.sync_selected_swatches(cx);
        self.setup_fields(w, cx);
        let mut panel = div()
            .id("color-panel")
            .flex()
            .flex_col()
            .gap_1()
            .px_2()
            .py_1()
            .flex_shrink_0()
            .overflow_y_scroll()
            .max_h(relative(0.58))
            .border_t_1()
            .border_color(cx.theme().border);
        let mut tabs = div().flex().items_center().gap_1();
        for (i, label) in ["RGBA", "HSVA", "Swatches"].iter().enumerate() {
            let active = if i == 2 {
                self.color.swatches
            } else {
                !self.color.swatches && (i == 1) == self.color.hsv_channels
            };
            tabs = tabs.child(
                div()
                    .id(("color-tab", i))
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .when(active, |s| s.bg(cx.theme().muted))
                    .child(*label)
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.color.swatches = i == 2;
                        if i == 2 {
                            this.focus_swatches(w, cx);
                        } else {
                            this.focus.focus(w, cx);
                        }
                        if i < 2 {
                            this.color.hsv_channels = i == 1;
                        }
                        cx.notify();
                    })),
            );
        }
        panel = panel.child(tabs);
        if self.color.swatches {
            return panel.child(self.swatches_panel(cx)).into_any_element();
        }
        let image = self.picker_image(w);
        let square = self.app.settings.square_color_picker;
        let chips = div()
            .flex()
            .flex_col()
            .items_start()
            .gap_1()
            .child(
                div()
                    .size(px(26.))
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(swatch_color(self.options.color)),
            )
            .child(
                div()
                    .id("swap-colors")
                    .ml_2()
                    .size(px(26.))
                    .cursor_pointer()
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(swatch_color(self.options.secondary))
                    .on_click(cx.listener(|this, _, w, cx| this.act(Action::Swap, w, cx))),
            )
            .child(self.control("color-swap", "Swap colors", None, false, Action::Swap, cx))
            .child(self.control(
                "picker-shape",
                if square { "Square" } else { "Wheel" },
                None,
                square,
                Action::Wheel,
                cx,
            ));
        let picker = div()
            .flex()
            .items_center()
            .gap_2()
            .track_focus(self.color.focus.as_ref().unwrap())
            .on_key_down(cx.listener(|this, e, w, cx| {
                if this.color.focus.as_ref().is_some_and(|f| f.is_focused(w)) {
                    this.color_key(e, cx);
                }
            }))
            .child(self.picker_surface(Surface::Field, Some(image), cx))
            .child(self.picker_surface(Surface::Strip, None, cx))
            .child(chips);
        panel = panel.child(picker);
        let names = if self.color.hsv_channels {
            ["H", "S", "V", "A"]
        } else {
            ["R", "G", "B", "A"]
        };
        for (i, name) in names.iter().enumerate() {
            panel = panel.child(
                div()
                    .flex()
                    .gap_1()
                    .items_center()
                    .child(div().w(px(15.)).child(*name))
                    .child(self.picker_surface(Surface::Channel(i), None, cx))
                    .child(
                        div()
                            .w(px(49.))
                            .child(Input::new(&self.color.fields[i]).xsmall().aria_label(*name)),
                    ),
            );
        }
        panel
            .child(
                div().flex().items_center().gap_2().child("Hex").child(
                    Input::new(&self.color.fields[4])
                        .xsmall()
                        .aria_label("Hex RGBA"),
                ),
            )
            .into_any_element()
    }

    fn palette_entries(&self) -> Vec<(Color, String)> {
        self.app
            .settings
            .swatches
            .iter()
            .enumerate()
            .map(|(i, &color)| {
                (
                    color,
                    self.app
                        .settings
                        .swatch_names
                        .get(i)
                        .cloned()
                        .unwrap_or_default(),
                )
            })
            .collect()
    }

    fn store_palette(&mut self) {
        let entries = self.palette_entries();
        self.app
            .settings
            .saved_palettes
            .insert(self.app.settings.swatch_palette.clone(), entries);
    }

    fn show_palette(
        &mut self,
        name: String,
        entries: Vec<(Color, String)>,
        cx: &mut Context<Self>,
    ) {
        self.app.settings.swatch_palette = name;
        (self.app.settings.swatches, self.app.settings.swatch_names) = entries.into_iter().unzip();
        self.selected_swatch = None;
        self.color.secondary_swatch = None;
        self.color.swatches = true;
        self.color.show_palette_list = false;
        self.color.rename = None;
        self.persist(cx);
    }

    fn switch_palette(&mut self, name: &str, cx: &mut Context<Self>) {
        self.store_palette();
        if let Some(entries) = self.app.settings.saved_palettes.remove(name) {
            self.show_palette(name.to_owned(), entries, cx);
        }
    }

    fn unique_palette_name(&self, name: &str) -> String {
        if self.app.settings.swatch_palette != name
            && !self.app.settings.saved_palettes.contains_key(name)
        {
            return name.into();
        }
        (2..)
            .map(|n| format!("{name} ({n})"))
            .find(|n| {
                *n != self.app.settings.swatch_palette
                    && !self.app.settings.saved_palettes.contains_key(n)
            })
            .unwrap()
    }

    fn confirm_delete_palette(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let name = self.app.settings.swatch_palette.clone();
        let reply = w.prompt(
            PromptLevel::Warning,
            "Delete this palette?",
            Some(&name),
            &["Delete", "Cancel"],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if reply.await.ok() != Some(0) {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                if this.app.settings.swatch_palette != name {
                    return;
                }
                if let Some((name, entries)) = this.app.settings.saved_palettes.pop_first() {
                    this.show_palette(name, entries, cx);
                } else {
                    this.show_palette("Palette".into(), Vec::new(), cx);
                }
            });
        })
        .detach();
    }

    fn rename_palette(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let field = cx.new(|cx| {
            InputState::new(w, cx).default_value(self.app.settings.swatch_palette.clone())
        });
        cx.subscribe_in(&field, w, |this, field, e: &InputEvent, w, cx| {
            if !matches!(e, InputEvent::PressEnter { .. }) {
                return;
            }
            let raw = field.read(cx).value();
            let name = raw.trim();
            if name.is_empty() || this.app.settings.saved_palettes.contains_key(name) {
                this.app.status = "Enter a unique palette name".into();
                cx.notify();
                return;
            }
            this.app.settings.swatch_palette = name.into();
            this.color.rename = None;
            this.focus.focus(w, cx);
            this.persist(cx);
        })
        .detach();
        field.read(cx).focus_handle(cx).focus(w, cx);
        self.color.rename = Some(field);
        cx.notify();
    }

    pub(super) fn toggle_swatch_edit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.color.edit_swatches = !self.color.edit_swatches;
        if self.color.swatches {
            self.focus_swatches(w, cx);
        }
    }

    fn focus_swatches(&self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(focus) = &self.color.palette_focus {
            focus.focus(w, cx);
        }
    }
    pub(super) fn swatches_focused(&self, w: &Window) -> bool {
        self.color.swatches
            && self
                .color
                .palette_focus
                .as_ref()
                .is_some_and(|f| f.is_focused(w))
    }
    pub(super) fn zoom_swatches(&mut self, increase: bool, cx: &mut Context<Self>) {
        let size = self.app.settings.swatch_size;
        self.app.settings.swatch_size = if increase {
            size.saturating_add(1)
        } else {
            size.saturating_sub(1)
        }
        .clamp(11, 128);
        self.persist(cx);
    }

    fn sync_selected_swatches(&mut self, cx: &mut Context<Self>) {
        let ink = [self.options.color, self.options.secondary];
        let previous = self.color.previous_ink.replace(ink);
        if !self.color.edit_swatches {
            return;
        }
        let Some(previous) = previous else {
            return;
        };
        let mut changed = false;
        for (slot, index) in [self.selected_swatch, self.color.secondary_swatch]
            .into_iter()
            .enumerate()
        {
            if previous[slot] != ink[slot]
                && let Some(entry) = index.and_then(|i| self.app.settings.swatches.get_mut(i))
                && *entry != ink[slot]
            {
                *entry = ink[slot];
                changed = true;
            }
        }
        if changed {
            // Coalesce color-picker drags before atomically writing settings.
            self.color.save_palette_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    let r = this.app.persist_settings();
                    this.report(r);
                    cx.notify();
                });
            }));
        }
    }

    fn swatches_panel(&self, cx: &Context<Self>) -> AnyElement {
        let n = self.app.settings.swatches.len();
        let width = f32::from(self.app.settings.swatch_size);
        let columns = (229.0 / width).floor().max(1.0) as usize;
        let cells = uniform_list(
            "palette-grid",
            n.div_ceil(columns),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|row| {
                        let mut cells = div().flex().h(px(width));
                        for i in row * columns
                            ..((row + 1) * columns).min(this.app.settings.swatches.len())
                        {
                            let color = this.app.settings.swatches[i];
                            cells = cells.child(
                                div()
                                    .id(("swatch", i))
                                    .size(px(width))
                                    .bg(swatch_color(color))
                                    .border_1()
                                    .border_color(if this.selected_swatch == Some(i) {
                                        rgb(0xf5c400).into()
                                    } else if this.color.secondary_swatch == Some(i) {
                                        rgb(0xe94137).into()
                                    } else {
                                        cx.theme().border
                                    })
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, w, cx| {
                                            this.focus_swatches(w, cx);
                                            this.options.color = color;
                                            this.selected_swatch = Some(i);
                                            cx.notify();
                                        }),
                                    )
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(move |this, _, w, cx| {
                                            this.focus_swatches(w, cx);
                                            this.options.secondary = color;
                                            this.color.secondary_swatch = Some(i);
                                            cx.notify();
                                        }),
                                    ),
                            );
                        }
                        cells
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .h(px(140.))
        .w_full();
        let mut panel = div()
            .flex()
            .flex_col()
            .gap_1()
            .track_focus(self.color.palette_focus.as_ref().unwrap());
        if let Some(field) = &self.color.rename {
            panel = panel.child(Input::new(field).xsmall().aria_label("Palette name"));
        } else {
            panel = panel.child(
                div()
                    .id("palette-list-toggle")
                    .cursor_pointer()
                    .child(format!("{} ▾", self.app.settings.swatch_palette))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.color.show_palette_list ^= true;
                        cx.notify();
                    })),
            );
        }
        if self.color.show_palette_list {
            let mut list = div()
                .id("palette-selector")
                .max_h(px(75.))
                .overflow_y_scroll();
            for (i, name) in self.app.settings.saved_palettes.keys().enumerate() {
                let choice = name.clone();
                list = list.child(
                    div()
                        .id(("saved-palette", i))
                        .cursor_pointer()
                        .child(name.clone())
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.switch_palette(&choice, cx)),
                        ),
                );
            }
            if self.app.settings.saved_palettes.is_empty() {
                list = list.child("No other palettes");
            }
            panel = panel.child(list);
        }
        let button = |id: &'static str, label: &'static str| {
            Button::new(id).ghost().compact().xsmall().label(label)
        };
        let manage = div()
            .flex()
            .gap_1()
            .child(
                button("palette-new", "New").on_click(cx.listener(|this, _, _, cx| {
                    let name = this.unique_palette_name("Palette");
                    this.store_palette();
                    this.show_palette(name, Vec::new(), cx);
                })),
            )
            .child(
                button("palette-rename", "Rename")
                    .on_click(cx.listener(|this, _, w, cx| this.rename_palette(w, cx))),
            )
            .child(
                button("palette-delete", "Delete")
                    .on_click(cx.listener(|this, _, w, cx| this.confirm_delete_palette(w, cx))),
            )
            .child(
                button("palette-in", "＋")
                    .tooltip("Increase swatch size")
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.focus_swatches(w, cx);
                        this.zoom_swatches(true, cx);
                    })),
            )
            .child(
                button("palette-out", "−")
                    .tooltip("Decrease swatch size")
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.focus_swatches(w, cx);
                        this.zoom_swatches(false, cx);
                    })),
            );
        let edit = div()
            .flex()
            .gap_1()
            .child(self.control(
                "swatch-edit-mode",
                "Edit",
                None,
                self.color.edit_swatches,
                Action::SwatchEdit,
                cx,
            ))
            .child(self.control("swatch-add", "Add", None, false, Action::SwatchAdd, cx))
            .child(self.control(
                "swatch-remove",
                "Remove",
                None,
                false,
                Action::SwatchRemove,
                cx,
            ))
            .child(
                button("swatch-replace", "Replace").on_click(cx.listener(|this, _, _, cx| {
                    if let Some(entry) = this
                        .selected_swatch
                        .and_then(|i| this.app.settings.swatches.get_mut(i))
                    {
                        *entry = this.options.color;
                        this.persist(cx);
                    }
                })),
            );
        let file = div()
            .flex()
            .gap_1()
            .items_center()
            .child(self.control(
                "swatch-import",
                "Import",
                None,
                false,
                Action::PaletteFile(false),
                cx,
            ))
            .child(self.control(
                "swatch-export",
                "Export",
                None,
                false,
                Action::PaletteFile(true),
                cx,
            ))
            .child(
                div().flex_1().truncate().child(
                    self.selected_swatch
                        .and_then(|i| self.app.settings.swatch_names.get(i))
                        .cloned()
                        .unwrap_or_default(),
                ),
            );
        panel
            .child(manage)
            .child(cells)
            .child(edit)
            .child(file)
            .into_any_element()
    }

    pub(super) fn palette_file(&mut self, save: bool, cx: &mut Context<Self>) {
        if save {
            let palette = Palette {
                name: self.app.settings.swatch_palette.clone(),
                colors: self
                    .app
                    .settings
                    .swatches
                    .iter()
                    .enumerate()
                    .map(|(i, &color)| Swatch {
                        color,
                        name: self
                            .app
                            .settings
                            .swatch_names
                            .get(i)
                            .cloned()
                            .unwrap_or_default(),
                    })
                    .collect(),
            };
            let path = cx.prompt_for_new_path(self.app.primary_library(), Some("Palette.swtch"));
            cx.spawn(async move |this, cx| {
                let result: Result<()> = async {
                    if let Some(path) = path.await?? {
                        let extension =
                            path.extension().and_then(|s| s.to_str()).unwrap_or("swtch");
                        let encoded = palette.encode(extension)?;
                        let mut file = tempfile::NamedTempFile::new_in(
                            path.parent().unwrap_or(std::path::Path::new(".")),
                        )?;
                        std::io::Write::write_all(&mut file, &encoded)?;
                        file.persist(path)?;
                    }
                    Ok(())
                }
                .await;
                let _ = this.update(cx, |this, cx| {
                    this.report(result);
                    cx.notify();
                });
            })
            .detach();
        } else {
            let path = cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Open a swatch palette".into()),
            });
            cx.spawn(async move |this, cx| {
                let result: Result<Option<Palette>> = async {
                    let Some(path) = path.await??.and_then(|p| p.into_iter().next()) else {
                        return Ok(None);
                    };
                    let extension = path.extension().and_then(|s| s.to_str()).unwrap_or("");
                    let mut palette = Palette::decode(extension, &std::fs::read(&path)?)?;
                    if palette.name.is_empty() {
                        palette.name = path
                            .file_stem()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned();
                    }
                    Ok(Some(palette))
                }
                .await;
                let _ = this.update(cx, |this, cx| match result {
                    Ok(Some(palette)) => {
                        let name = this.unique_palette_name(&palette.name);
                        this.store_palette();
                        let entries = palette
                            .colors
                            .into_iter()
                            .map(|s| (s.color, s.name))
                            .collect();
                        this.show_palette(name, entries, cx);
                    }
                    Err(error) => {
                        this.report(Err(error));
                        cx.notify();
                    }
                    Ok(None) => {}
                });
            })
            .detach();
        }
    }
}
