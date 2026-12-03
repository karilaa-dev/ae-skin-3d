use super::{
    chrome::{self, Look},
    controls::Action,
    *,
};
use gpui_kit::component::input::{Input, InputEvent, InputState};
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
    // The square depends only on hue, and the wheel only on value.
    background: Option<((bool, u16), Arc<RenderImage>)>,
    displayed_fields: Vec<String>,
    editing_field: Option<usize>,
    palette_focus: Option<FocusHandle>,
    palette_columns: usize,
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

fn paint_color_ramp(
    bounds: Bounds<Pixels>,
    vertical: bool,
    color_at: impl Fn(f32) -> Color,
    w: &mut Window,
) {
    // Interpolate between samples from the same RGB/HSV model used for picking.
    // A multiple of six includes every primary and secondary stop of the hue ramp.
    const SEGMENTS: usize = 24;
    let mut from = swatch_color(color_at(0.));
    for i in 0..SEGMENTS {
        let start = i as f32 / SEGMENTS as f32;
        let end = (i + 1) as f32 / SEGMENTS as f32;
        let mut segment = bounds;
        if vertical {
            segment.origin.y += bounds.size.height * start;
            segment.size.height = bounds.size.height * (end - start);
        } else {
            segment.origin.x += bounds.size.width * start;
            segment.size.width = bounds.size.width * (end - start);
        }
        let to = swatch_color(color_at(end));
        w.paint_quad(fill(
            segment,
            linear_gradient(
                if vertical { 180. } else { 90. },
                linear_color_stop(from, 0.),
                linear_color_stop(to, 1.),
            ),
        ));
        from = to;
    }
}

fn paint_transparency(bounds: Bounds<Pixels>, w: &mut Window) {
    w.paint_quad(fill(bounds, rgb(0xf6f6f6)));
    w.paint_quad(fill(bounds, checkerboard(rgb(0xb4b4b4), 5.)));
}

/// A color sample framed so it stands out from both the panel and its neighbor.
fn ink_chip(color: Color, cx: &App) -> Div {
    div()
        .size(ui_size(24.))
        .flex_shrink_0()
        .rounded(ui_size(5.))
        .bg(cx.theme().background)
        .border_1()
        .border_color(cx.theme().border)
        .shadow_xs()
        .p(px(2.))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, w, _| {
                    paint_transparency(bounds, w);
                    w.paint_quad(fill(bounds, swatch_color(color)));
                },
            )
            .size_full(),
        )
}

impl EditorWindow {
    /// The primary color over the secondary one. Clicking the pair swaps them.
    pub(super) fn color_pair(&self, cx: &Context<Self>) -> AnyElement {
        let label = format!(
            "Primary color #{}, secondary #{}. Click to swap.",
            hex(self.options.color),
            hex(self.options.secondary)
        );
        div()
            .id("tool-dock-colors")
            .role(Role::Button)
            .aria_label(label.clone())
            .tooltip(move |w, cx| {
                gpui_kit::component::tooltip::Tooltip::new(label.clone()).build(w, cx)
            })
            .relative()
            .size(ui_size(30.))
            .flex_shrink_0()
            .cursor_pointer()
            .child(
                ink_chip(self.options.secondary, cx)
                    .size(ui_size(19.))
                    .absolute()
                    .bottom(ui_size(2.))
                    .right(ui_size(2.)),
            )
            .child(
                ink_chip(self.options.color, cx)
                    .size(ui_size(19.))
                    .absolute()
                    .top(ui_size(2.))
                    .left(ui_size(2.)),
            )
            .on_click(cx.listener(|this, _, w, cx| this.act(Action::Swap, w, cx)))
            .into_any_element()
    }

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

    fn reset_color_slider(&mut self, surface: Surface) {
        let default = PaintOptions::default().color;
        let hsv = to_hsv(default);
        match surface {
            Surface::Strip => self.pick(
                surface,
                0.,
                if self.app.settings.square_color_picker {
                    hsv[0] / 360.
                } else {
                    1. - hsv[2]
                },
            ),
            Surface::Channel(i) => {
                let value = if self.color.hsv_channels && i < 3 {
                    if i == 0 { hsv[0] / 360. } else { hsv[i] }
                } else {
                    f32::from(default[i]) / 255.
                };
                self.pick(surface, value, 0.);
            }
            Surface::Field => {}
        }
    }

    fn picker_image(&mut self, w: &mut Window) -> Arc<RenderImage> {
        let square = self.app.settings.square_color_picker;
        let [h, _, v] = self.color.hsv;
        let key = (
            square,
            if square {
                (h * 4.).round() as u16
            } else {
                (v * 255.).round() as u16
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
        const SIDE: u32 = 256;
        let scale = (SIDE - 1) as f32;
        let pixels = image::RgbaImage::from_fn(SIDE, SIDE, |x, y| {
            let (x, y) = (x as f32 / scale, y as f32 / scale);
            let (hsv, coverage) = if square {
                ([h, x, 1. - y], 1.)
            } else {
                let (h, s) = wheel(x, y);
                // A one-pixel transition smooths the transparent edge.
                ([h, s, v], ((1. - s) * scale / 2. + 0.5).clamp(0., 1.))
            };
            let [r, g, b, _] = from_hsv(hsv, 255);
            image::Rgba([b, g, r, 255].map(|v| (f32::from(v) * coverage).round() as u8))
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
                let cursor = match surface {
                    Surface::Field => {
                        if let Some(image) = bitmap {
                            let _ =
                                w.paint_image(bounds, bounds, Default::default(), image, 0, false);
                        }
                        let (x, y) = if square { (s, 1. - v) } else { wheel_xy(h, s) };
                        // Keep the entire selection ring visible even at white or black.
                        let inset = px(7.).min(bounds.size.width.min(bounds.size.height) / 2.);
                        let ring_area = bounds.inset(inset);
                        let p = at(x, y);
                        let p = point(
                            p.x.clamp(ring_area.left(), ring_area.right()),
                            p.y.clamp(ring_area.top(), ring_area.bottom()),
                        );
                        // A white ring with a soft dark edge, filled with the color itself.
                        for (diameter, width, color) in [
                            (px(14.), px(1.), black().opacity(0.4)),
                            (px(12.), px(2.), white()),
                        ] {
                            let ring = Bounds::new(
                                point(p.x - diameter / 2., p.y - diameter / 2.),
                                size(diameter, diameter),
                            );
                            w.paint_quad(
                                fill(
                                    ring,
                                    swatch_color([selected[0], selected[1], selected[2], 255]),
                                )
                                .corner_radii(diameter / 2.)
                                .border_widths(width)
                                .border_color(color),
                            );
                        }
                        return;
                    }
                    Surface::Strip => {
                        paint_color_ramp(
                            bounds,
                            true,
                            |t| {
                                if square {
                                    from_hsv([t * 360., 1., 1.], 255)
                                } else {
                                    from_hsv([h, s, 1. - t], 255)
                                }
                            },
                            w,
                        );
                        let f = if square { h / 360. } else { 1. - v };
                        Bounds::new(
                            point(
                                bounds.origin.x,
                                bounds.origin.y + (bounds.size.height - px(4.)) * f,
                            ),
                            size(bounds.size.width, px(4.)),
                        )
                    }
                    Surface::Channel(i) => {
                        if i == 3 {
                            paint_transparency(bounds, w);
                        }
                        paint_color_ramp(
                            bounds,
                            false,
                            |t| {
                                if hsv_channels && i < 3 {
                                    let mut hsv = [h, s, v];
                                    if i == 0 {
                                        hsv = [t * 360., 1., 1.];
                                    } else {
                                        hsv[i] = t;
                                    }
                                    from_hsv(hsv, 255)
                                } else {
                                    let mut color = selected;
                                    color[3] = 255;
                                    color[i] = (t * 255.).round() as u8;
                                    color
                                }
                            },
                            w,
                        );
                        let f = if i < 3 && hsv_channels {
                            [h / 360., s, v][i]
                        } else {
                            selected[i] as f32 / 255.
                        };
                        Bounds::new(
                            point(
                                bounds.origin.x + (bounds.size.width - px(4.)) * f,
                                bounds.origin.y,
                            ),
                            size(px(4.), bounds.size.height),
                        )
                    }
                };
                w.paint_quad(
                    fill(cursor, white())
                        .corner_radii(px(2.))
                        .border_widths(px(1.))
                        .border_color(black().opacity(0.45)),
                );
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
            .rounded(ui_size(match surface {
                Surface::Channel(_) => 4.,
                _ => chrome::RADIUS,
            }))
            .when(surface != Surface::Field || square, |el| {
                el.border_1().border_color(cx.theme().border)
            })
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                    if let Some(focus) = &this.color.focus {
                        focus.focus(w, cx);
                    }
                    if e.click_count == 2 && surface != Surface::Field {
                        this.color.drag = None;
                        this.reset_color_slider(surface);
                    } else {
                        this.color.drag = Some(surface);
                        let (x, y) = pos(e.position, down.get());
                        this.pick(surface, x, y);
                    }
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
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |this, _, _, _| {
                    if this.color.drag == Some(surface) {
                        this.color.drag = None;
                    }
                }),
            )
            .child(canvas);
        elem = match surface {
            Surface::Field => elem.flex_1().min_w_0().aspect_ratio(1.),
            Surface::Strip => elem.w(ui_size(14.)).flex_shrink_0(),
            Surface::Channel(_) => elem.h(ui_size(12.)).flex_1(),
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
        let theme = cx.theme();
        let panel = div()
            .id("color-panel")
            .flex()
            .flex_col()
            .gap(ui_size(10.))
            .px(ui_size(12.))
            .pb(ui_size(12.))
            .flex_shrink_0()
            .overflow_y_scroll()
            .max_h(relative(0.67))
            .border_t_1()
            .border_color(theme.border);
        // The header: the panel's name, the channel model or swatches, and the
        // picker shape.
        let mut modes = chrome::segmented(true, cx);
        for (i, (label, key)) in [("RGB", None), ("HSV", None), ("Swatches", Some("palette"))]
            .into_iter()
            .enumerate()
        {
            let active = if i == 2 {
                self.color.swatches
            } else {
                !self.color.swatches && (i == 1) == self.color.hsv_channels
            };
            let name = SharedString::from(self.app.tr(label));
            modes = modes.child(
                chrome::segment(("color-tab", i), active, false, true, cx)
                    .accessibility_label(name.clone())
                    .map(|segment| match key {
                        Some(key) => segment
                            .w(ui_size(30.))
                            .px_0()
                            .tooltip(chrome::tip(name))
                            .child(self.glyph(
                                key,
                                if active {
                                    theme.foreground
                                } else {
                                    theme.muted_foreground
                                },
                                chrome::LABEL_ICON,
                            )),
                        None => segment.child(name),
                    })
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.color.swatches = i == 2;
                        if i == 2 {
                            this.focus_swatches(w, cx);
                        } else {
                            this.color.hsv_channels = i == 1;
                            this.focus.focus(w, cx);
                        }
                        cx.notify();
                    })),
            );
        }
        let square = self.app.settings.square_color_picker;
        let header = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(ui_size(6.))
            .h(ui_size(36.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.app.tr("Color")),
            )
            .child(modes)
            .when(!self.color.swatches, |header| {
                let label = SharedString::from(self.app.tr("Color wheel"));
                header.child(
                    chrome::button("color-wheel", Look::Ghost, !square, false, cx)
                        .size(ui_size(chrome::CONTROL))
                        .px_0()
                        .aria_toggled(chrome::toggled(!square))
                        .accessibility_label(label.clone())
                        .tooltip(chrome::tip(label))
                        .child(self.glyph("circle", theme.foreground, chrome::LABEL_ICON))
                        .on_click(cx.listener(|this, _, w, cx| this.act(Action::Wheel, w, cx))),
                )
            });
        let panel = panel.child(header);
        if self.color.swatches {
            return panel.child(self.swatches_panel(cx)).into_any_element();
        }

        let image = self.picker_image(w);
        let picker = div()
            .flex()
            .w_full()
            .max_w((w.viewport_size().height * 0.34).min(ui_size(320.).to_pixels(w.rem_size())))
            .self_center()
            .items_stretch()
            .flex_shrink_0()
            .gap_2()
            .track_focus(self.color.focus.as_ref().unwrap())
            .on_key_down(cx.listener(|this, e, w, cx| {
                if this.color.focus.as_ref().is_some_and(|f| f.is_focused(w)) {
                    this.color_key(e, cx);
                }
            }))
            .child(self.picker_surface(Surface::Field, Some(image), cx))
            .child(self.picker_surface(Surface::Strip, None, cx));

        // The primary color over the secondary one, the hex value and the swap.
        let foreground = ink_chip(self.options.color, cx)
            .id("primary-color-preview")
            .absolute()
            .top_0()
            .left_0()
            .aria_label(format!("Primary color #{}", hex(self.options.color)));
        let background = ink_chip(self.options.secondary, cx)
            .id("swap-colors")
            .role(Role::Button)
            .aria_label(format!(
                "Swap with secondary color #{}",
                hex(self.options.secondary)
            ))
            .absolute()
            .bottom_0()
            .right_0()
            .cursor_pointer()
            .on_click(cx.listener(|this, _, w, cx| this.act(Action::Swap, w, cx)));
        let swap = SharedString::from(self.app.tr("Swap colors"));
        let inks = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(ui_size(10.))
            .child(
                div()
                    .relative()
                    .flex_shrink_0()
                    .w(ui_size(38.))
                    .h(ui_size(32.))
                    .child(background)
                    .child(foreground),
            )
            .child(
                div().flex_1().min_w_0().child(
                    chrome::field(Input::new(&self.color.fields[4]))
                        .prefix(div().text_color(theme.muted_foreground).child("#"))
                        .aria_label("Hex RGBA"),
                ),
            )
            .child(
                chrome::button("color-swap", Look::Ghost, false, false, cx)
                    .size(ui_size(chrome::CONTROL))
                    .px_0()
                    .accessibility_label(swap.clone())
                    .tooltip(chrome::tip(swap))
                    .child(self.glyph("swap", theme.foreground, chrome::LABEL_ICON))
                    .on_click(cx.listener(|this, _, w, cx| this.act(Action::Swap, w, cx))),
            );
        let names = if self.color.hsv_channels {
            [
                ("H", "Hue (degrees)"),
                ("S", "Saturation (percent)"),
                ("V", "Value (percent)"),
                ("A", "Alpha"),
            ]
        } else {
            [("R", "Red"), ("G", "Green"), ("B", "Blue"), ("A", "Alpha")]
        };
        let mut channels = div().flex().flex_col().gap(ui_size(6.)).flex_shrink_0();
        for (i, (label, name)) in names.into_iter().enumerate() {
            channels = channels.child(
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .w(ui_size(12.))
                            .flex_shrink_0()
                            .text_color(theme.muted_foreground)
                            .child(label),
                    )
                    .child(self.picker_surface(Surface::Channel(i), None, cx))
                    .child(div().w(ui_size(48.)).child(
                        chrome::dense_field(Input::new(&self.color.fields[i])).aria_label(name),
                    )),
            );
        }
        panel
            .child(picker)
            .child(inks)
            .child(channels)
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
        let width = ui_size(f32::from(self.app.settings.swatch_size));
        let columns = self.color.palette_columns.max(1);
        let cells = uniform_list(
            "palette-grid",
            n.div_ceil(columns),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|row| {
                        let mut cells = div().flex().h(width);
                        for i in row * columns
                            ..((row + 1) * columns).min(this.app.settings.swatches.len())
                        {
                            let color = this.app.settings.swatches[i];
                            let primary = this.selected_swatch == Some(i);
                            let secondary = this.color.secondary_swatch == Some(i);
                            cells = cells.child(
                                div()
                                    .id(("swatch", i))
                                    .size(width)
                                    .role(Role::Button)
                                    .aria_label(format!(
                                        "{} #{}",
                                        this.app
                                            .settings
                                            .swatch_names
                                            .get(i)
                                            .map(String::as_str)
                                            .unwrap_or("Swatch"),
                                        hex(color)
                                    ))
                                    .bg(swatch_color(color))
                                    .border_1()
                                    .border_color(cx.theme().border)
                                    .when(primary || secondary, |cell| {
                                        // The two rings stay visible on both light and dark swatches.
                                        cell.border_color(black()).child(
                                            div()
                                                .size_full()
                                                .border_1()
                                                .border_color(white())
                                                .when(secondary, |mark| mark.border_dashed()),
                                        )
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
        .h(ui_size(140.))
        .w_full();
        let cells = div()
            .w_full()
            .child(cells)
            .on_children_prepainted(cx.processor(
                move |this, bounds: Vec<Bounds<Pixels>>, w, _| {
                    let Some(grid) = bounds.first() else { return };
                    let columns = (grid.size.width / width.to_pixels(w.rem_size()))
                        .floor()
                        .max(1.) as usize;
                    if this.color.palette_columns != columns {
                        this.color.palette_columns = columns;
                        w.request_animation_frame();
                    }
                },
            ));
        let mut panel = div()
            .flex()
            .flex_col()
            .gap_1()
            .track_focus(self.color.palette_focus.as_ref().unwrap());
        if let Some(field) = &self.color.rename {
            panel = panel.child(chrome::field(Input::new(field)).aria_label("Palette name"));
        } else {
            panel = panel.child(
                self.menu_button(
                    "palette-list-toggle",
                    Look::Outline,
                    Some("palette"),
                    self.app.settings.swatch_palette.clone(),
                    self.color.show_palette_list,
                    cx,
                )
                .justify_start()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.color.show_palette_list ^= true;
                    cx.notify();
                })),
            );
        }
        if self.color.show_palette_list {
            let mut list = div()
                .id("palette-selector")
                .flex()
                .flex_col()
                .gap_1()
                .max_h(ui_size(75.))
                .overflow_y_scroll();
            for (i, name) in self.app.settings.saved_palettes.keys().enumerate() {
                let choice = name.clone();
                list = list.child(
                    chrome::button(("saved-palette", i), Look::Ghost, false, false, cx)
                        .justify_start()
                        .px(ui_size(8.))
                        .child(div().min_w_0().truncate().child(name.clone()))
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
            let label = SharedString::from(self.app.tr(label));
            chrome::button(id, Look::Outline, false, false, cx)
                .px(ui_size(8.))
                .accessibility_label(label.clone())
                .child(label)
        };
        let zoom = |id: &'static str, key: &'static str, label: &'static str| {
            let label = SharedString::from(self.app.tr(label));
            chrome::button(id, Look::Ghost, false, false, cx)
                .size(ui_size(chrome::CONTROL))
                .px_0()
                .accessibility_label(label.clone())
                .tooltip(chrome::tip(label))
                .child(self.glyph(key, cx.theme().foreground, 14.))
        };
        let manage = div()
            .flex()
            .flex_wrap()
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
                div()
                    .flex()
                    .flex_grow(1.)
                    .justify_end()
                    .child(
                        zoom("palette-out", "minus", "Decrease swatch size").on_click(cx.listener(
                            |this, _, w, cx| {
                                this.focus_swatches(w, cx);
                                this.zoom_swatches(false, cx);
                            },
                        )),
                    )
                    .child(zoom("palette-in", "plus", "Increase swatch size").on_click(
                        cx.listener(|this, _, w, cx| {
                            this.focus_swatches(w, cx);
                            this.zoom_swatches(true, cx);
                        }),
                    )),
            );
        let edit = div()
            .flex()
            .flex_wrap()
            .gap_1()
            .child(
                self.control(
                    "swatch-edit-mode",
                    "Edit",
                    None,
                    Some(self.color.edit_swatches),
                    Action::SwatchEdit,
                    cx,
                )
                .px(ui_size(8.)),
            )
            .child(
                self.control("swatch-add", "Add", None, None, Action::SwatchAdd, cx)
                    .px(ui_size(8.)),
            )
            .child(
                self.control(
                    "swatch-remove",
                    "Remove",
                    None,
                    None,
                    Action::SwatchRemove,
                    cx,
                )
                .px(ui_size(8.)),
            )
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
            .child(
                self.control(
                    "swatch-import",
                    "Import",
                    None,
                    None,
                    Action::PaletteFile(false),
                    cx,
                )
                .px(ui_size(8.)),
            )
            .child(
                self.control(
                    "swatch-export",
                    "Export",
                    None,
                    None,
                    Action::PaletteFile(true),
                    cx,
                )
                .px(ui_size(8.)),
            )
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
            #[cfg(target_family = "wasm")]
            {
                let result = palette
                    .encode("swtch")
                    .map_err(anyhow::Error::from)
                    .and_then(|data| {
                        crate::browser::download("Palette.swtch", "application/octet-stream", &data)
                    });
                self.report(result);
                cx.notify();
            }
            #[cfg(not(target_family = "wasm"))]
            {
                let path =
                    cx.prompt_for_new_path(self.app.primary_library(), Some("Palette.swtch"));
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
            }
        } else {
            #[cfg(not(target_family = "wasm"))]
            let path = cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Open a swatch palette".into()),
            });
            cx.spawn(async move |this, cx| {
                let result: Result<Option<Palette>> = async {
                    #[cfg(not(target_family = "wasm"))]
                    let (path, bytes) = {
                        let Some(path) = path.await??.and_then(|p| p.into_iter().next()) else {
                            return Ok(None);
                        };
                        let bytes = std::fs::read(&path)?;
                        (path, bytes)
                    };
                    #[cfg(target_family = "wasm")]
                    let (path, bytes) = {
                        let files =
                            crate::browser::pick_files(".swtch,.gpl,.aco,.act", false).await?;
                        let Some((name, bytes)) = files.into_iter().next() else {
                            return Ok(None);
                        };
                        (PathBuf::from(name), bytes)
                    };
                    let extension = path.extension().and_then(|s| s.to_str()).unwrap_or("");
                    let mut palette = Palette::decode(extension, &bytes)?;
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
