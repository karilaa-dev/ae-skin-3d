mod palette_panel;

use super::{
    chrome::{self, Look},
    controls::Action,
    *,
};
use gpui_kit::{
    base::{Button, StepAction},
    component::{
        Sizable as _,
        input::{Input, InputEvent, InputState},
        switch::Switch,
    },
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

const PANEL_GAP: f32 = 10.;
const PANEL_PAD: f32 = 12.;
const HEADER_HEIGHT: f32 = 36.;
const INK_SWATCH_HEIGHT: f32 = 48.;
const INK_LABEL_GAP: f32 = 3.;
const INK_LABEL_HEIGHT: f32 = 16.;
const STRIP_WIDTH: f32 = 14.;
const PICKER_GAP: f32 = 8.;
const CHANNEL_GAP: f32 = 6.;
const CHANNEL_ROW_HEIGHT: f32 = chrome::CONTROL - 4.;

#[derive(Default)]
pub(super) struct ColorPanel {
    palette_open: bool,
    hsv_channels: bool,
    editing_secondary: bool,
    hsv: [[f32; 3]; 2],
    rgba: [Option<Color>; 2],
    drag: Option<Surface>,
    focus: Option<FocusHandle>,
    fields: Vec<Entity<InputState>>,
    subscriptions: Vec<Subscription>,
    // The square depends only on hue, and the wheel only on value.
    background: Option<((bool, u16), Arc<RenderImage>)>,
    displayed_fields: Vec<String>,
    editing_field: Option<usize>,
    palette_focus: Option<FocusHandle>,
    palette_locked: bool,
    palette_size: Option<Size<Rems>>,
    resize: Option<palette_panel::PaletteResize>,
    palette_trigger_bounds: Rc<Cell<Bounds<Pixels>>>,
    edit_swatches: bool,
    pub(super) secondary_swatch: Option<usize>,
    previous_ink: Option<[Color; 2]>,
    save_palette_task: Option<Task<()>>,
    show_palette_list: bool,
    name_form: Option<PaletteNameForm>,
}

impl ColorPanel {
    pub(super) fn swap_state(&mut self) {
        self.hsv.swap(0, 1);
        self.rgba.swap(0, 1);
        self.displayed_fields.clear();
    }
}

struct PaletteNameForm {
    field: Entity<InputState>,
    create: bool,
    error: Option<String>,
}

fn hex(value: Color) -> String {
    let [r, g, b, a] = value;
    format!("{r:02X}{g:02X}{b:02X}{a:02X}")
}

fn valid_hex_edit(text: &str) -> bool {
    let digits = text.strip_prefix('#').unwrap_or(text);
    digits.len() <= 8 && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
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
    segments: usize,
    color_at: impl Fn(f32) -> Color,
    w: &mut Window,
) {
    // GPUI interpolates linear gradients in sRGB: 1 segment is exact for linear
    // RGB/A/S/V ramps, and 6 segments hits every vertex of the piecewise-linear HSV hue ramp.
    let mut from = swatch_color(color_at(0.));
    let angle = if vertical { 180. } else { 90. };
    for i in 0..segments {
        let start = i as f32 / segments as f32;
        let end = (i + 1) as f32 / segments as f32;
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
                angle,
                linear_color_stop(from, 0.),
                linear_color_stop(to, 1.),
            ),
        ));
        from = to;
    }
}

fn paint_transparency(bounds: Bounds<Pixels>, radius: Pixels, w: &mut Window) {
    w.paint_quad(fill(bounds, rgb(0xf6f6f6)).corner_radii(radius));
    w.paint_quad(fill(bounds, checkerboard(rgb(0xb4b4b4), 5.)).corner_radii(radius));
}

/// Paint both colors on the same checkerboard so nearby shades and alpha can be compared at their seam.
fn ink_band(primary: Color, secondary: Color, cx: &App) -> impl IntoElement + Styled {
    let border = cx.theme().border;
    canvas(
        |_, _, _| {},
        move |bounds, _, w, _| {
            let radius = ui_size(5.).to_pixels(w.rem_size());
            if primary[3] < 255 || secondary[3] < 255 {
                paint_transparency(bounds, radius, w);
            }
            let middle = bounds.left() + (bounds.size.width / 2.).round();
            let left = Bounds::from_corners(bounds.origin, point(middle, bounds.bottom()));
            let right = Bounds::from_corners(point(middle, bounds.top()), bounds.bottom_right());
            w.paint_quad(fill(left, swatch_color(primary)).corner_radii(Corners {
                top_left: radius,
                bottom_left: radius,
                ..Default::default()
            }));
            w.paint_quad(fill(right, swatch_color(secondary)).corner_radii(Corners {
                top_right: radius,
                bottom_right: radius,
                ..Default::default()
            }));
            w.paint_quad(outline(bounds, border, BorderStyle::Solid).corner_radii(radius));
        },
    )
}

/// Paint a single color swatch tile with an alpha checkerboard only when translucent.
fn ink_tile(color: Color, cx: &App) -> impl IntoElement + Styled {
    let border = cx.theme().foreground.opacity(0.14);
    canvas(
        |_, _, _| {},
        move |bounds, _, w, _| {
            let radius = ui_size(6.).to_pixels(w.rem_size());
            if color[3] < 255 {
                paint_transparency(bounds, radius, w);
            }
            w.paint_quad(fill(bounds, swatch_color(color)).corner_radii(radius));
            w.paint_quad(outline(bounds, border, BorderStyle::Solid).corner_radii(radius));
        },
    )
}

/// Minimum (header + Primary/Secondary swatches + color field) and full heights for `#color-panel`.
fn color_panel_heights(
    sidebar_width: Pixels,
    viewport_height: Pixels,
    rem: Pixels,
) -> (Pixels, Pixels) {
    let u = |v: f32| ui_size(v).to_pixels(rem);
    let inner_w = (sidebar_width - u(PANEL_PAD * 2.)).max(px(0.));
    let picker_w = inner_w.min(viewport_height * 0.34).min(u(320.));
    let field_side = (picker_w - u(PICKER_GAP + STRIP_WIDTH)).max(px(0.));
    // Outer active ring adds 2px border + 2px padding on top and bottom (8px total).
    let inks_h = u(INK_SWATCH_HEIGHT + INK_LABEL_GAP + INK_LABEL_HEIGHT) + px(8.);
    // Stop right below the color square with one panel gap of breathing room so Hex & sliders
    // stay cleanly below the fold at minimum height.
    let min_h = u(HEADER_HEIGHT + PANEL_GAP) + inks_h + u(PANEL_GAP) + field_side + u(PANEL_GAP);
    let hex_w = u(96.) + px(22.);
    let modes_w = u(76.) + px(6.);
    let values_h = if inner_w < hex_w + modes_w + u(4.) {
        u(chrome::CONTROL * 2. + 4.)
    } else {
        u(chrome::CONTROL)
    };
    let channels_h = u(CHANNEL_ROW_HEIGHT * 4. + CHANNEL_GAP * 3.);
    let full_h = min_h + values_h + u(PANEL_GAP) + channels_h + u(PANEL_PAD);
    (min_h, full_h)
}

impl EditorWindow {
    fn active_slot(&self) -> usize {
        usize::from(self.color.editing_secondary)
    }

    fn active_ink(&self) -> Color {
        if self.color.editing_secondary {
            self.options.secondary
        } else {
            self.options.color
        }
    }

    fn active_ink_mut(&mut self) -> &mut Color {
        if self.color.editing_secondary {
            &mut self.options.secondary
        } else {
            &mut self.options.color
        }
    }

    fn select_ink(
        &mut self,
        secondary: bool,
        event: &ClickEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.color.editing_secondary == secondary {
            return;
        }
        let focus = w.focused(cx);
        self.color.editing_secondary = secondary;
        self.color.editing_field = None;
        self.color.displayed_fields.clear();
        self.sync_color();
        if event.is_keyboard()
            && let Some(focus) = focus
        {
            focus.focus(w, cx);
        }
        cx.notify();
    }
    fn ink_swap_tip(&self) -> SharedString {
        let shortcut = self.shortcut_for(&Action::Swap);
        let action = self.app.tr("Swap colors");
        if shortcut.is_empty() {
            action.into()
        } else {
            format!("{action} ({})", shortcuts::display(shortcut)).into()
        }
    }

    fn swap_inks(&mut self, event: &ClickEvent, w: &mut Window, cx: &mut Context<Self>) {
        let focus = w.focused(cx);
        self.act(Action::Swap, w, cx);
        if event.is_keyboard()
            && let Some(focus) = focus
        {
            focus.focus(w, cx);
        }
    }

    /// The floating dock shows both inks as one strip with a single swap target.
    pub(super) fn color_pair(&self, cx: &Context<Self>) -> AnyElement {
        let label = format!(
            "Primary color #{}, secondary #{}. Click to swap.",
            hex(self.options.color),
            hex(self.options.secondary)
        );
        let theme = cx.theme();
        Button::new("tool-dock-colors")
            .accessibility_label(label.clone())
            .tooltip(chrome::tip(label.into()))
            .relative()
            .flex_shrink_0()
            .w(ui_size(68.))
            .h(ui_size(28.))
            .rounded(ui_size(5.))
            .cursor_pointer()
            .focus_visible(|s| s.shadow(chrome::focus_ring(theme.ring)))
            .child(
                ink_band(self.options.color, self.options.secondary, cx)
                    .absolute()
                    .inset_0(),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(ui_size(17.))
                    .h(ui_size(17.))
                    .rounded(ui_size(4.))
                    .bg(theme.background)
                    .border_1()
                    .border_color(theme.border)
                    .child(self.glyph("swap", theme.foreground, 12.)),
            )
            .on_click(cx.listener(Self::swap_inks))
            .into_any_element()
    }

    fn write_hsv(&mut self, hsv: [f32; 3]) {
        let slot = self.active_slot();
        let alpha = self.active_ink()[3];
        let color = from_hsv(hsv, alpha);
        self.color.hsv[slot] = hsv;
        *self.active_ink_mut() = color;
        self.color.rgba[slot] = Some(color);
    }
    fn sync_color(&mut self) {
        for (slot, color) in [self.options.color, self.options.secondary]
            .into_iter()
            .enumerate()
        {
            if self.color.rgba[slot] == Some(color) {
                continue;
            }
            let mut hsv = to_hsv(color);
            // Hue remains a useful choice at grayscale and black.
            if hsv[1] == 0.0 {
                hsv[0] = self.color.hsv[slot][0];
            }
            if hsv[2] == 0.0 {
                hsv[1] = self.color.hsv[slot][1];
            }
            self.color.hsv[slot] = hsv;
            self.color.rgba[slot] = Some(color);
        }
    }
    fn pick(&mut self, surface: Surface, x: f32, y: f32) {
        let slot = self.active_slot();
        let mut hsv = self.color.hsv[slot];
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
                self.active_ink_mut()[i] = (255.0 * x).round() as u8;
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
        let mut hsv = self.color.hsv[self.active_slot()];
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
        let defaults = PaintOptions::default();
        let default = if self.color.editing_secondary {
            defaults.secondary
        } else {
            defaults.color
        };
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
            Surface::Field => {
                let (x, y) = if self.app.settings.square_color_picker {
                    (hsv[1], 1. - hsv[2])
                } else {
                    wheel_xy(hsv[0], hsv[1])
                };
                self.pick(surface, x, y);
            }
        }
    }

    /// Up and Down in a channel field step its value by one.
    fn step_channel(&mut self, i: usize, up: bool, w: &mut Window, cx: &mut Context<Self>) {
        let max = self.channel_max(i);
        let current = if self.color.hsv_channels && i < 3 {
            let hsv = self.color.hsv[self.active_slot()];
            (hsv[i] * if i == 0 { 1. } else { 100. }).round()
        } else {
            f32::from(self.active_ink()[i])
        };
        let next = (current + if up { 1. } else { -1. }).clamp(0., max);
        self.pick(Surface::Channel(i), next / max, 0.);
        self.sync_color();
        let text = format!("{next:.0}");
        self.color.fields[i].update(cx, |field, cx| field.set_value(text, w, cx));
        cx.notify();
    }

    fn picker_image(&mut self, w: &mut Window) -> Arc<RenderImage> {
        let square = self.app.settings.square_color_picker;
        let [h, _, v] = self.color.hsv[self.active_slot()];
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
        let [h, s, v] = self.color.hsv[self.active_slot()];
        let square = self.app.settings.square_color_picker;
        let hsv_channels = self.color.hsv_channels;
        let selected = self.active_ink();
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
                            if square { 6 } else { 1 },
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
                            paint_transparency(bounds, px(0.), w);
                        }
                        paint_color_ramp(
                            bounds,
                            false,
                            if hsv_channels && i == 0 { 6 } else { 1 },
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
            .tooltip(chrome::tip(self.app.tr(chrome::RESET_HINT).into()))
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                    if let Some(focus) = &this.color.focus {
                        focus.focus(w, cx);
                    }
                    if e.click_count == 2 {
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
            Surface::Strip => elem.w(ui_size(STRIP_WIDTH)).flex_shrink_0(),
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
            self.setup_palette_focus(w, cx);
            for i in 0..5 {
                let field = cx.new(|cx| {
                    let state = InputState::new(w, cx);
                    if i == 4 {
                        state.validate(|text, _| valid_hex_edit(text))
                    } else {
                        state
                    }
                });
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
                                *this.active_ink_mut() = value;
                            } else if matches!(event, InputEvent::PressEnter { .. }) {
                                this.input_error("Enter six RGB or eight RGBA hex digits");
                            }
                        } else if let Ok(n) = raw.trim().parse::<u16>() {
                            let fraction = (n as f32 / this.channel_max(i)).clamp(0.0, 1.0);
                            this.pick(Surface::Channel(i), fraction, 0.0);
                        } else if matches!(event, InputEvent::PressEnter { .. }) {
                            this.input_error("Enter a whole number");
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
        let active = self.active_ink();
        let active_hsv = self.color.hsv[self.active_slot()];
        let mut values = Vec::with_capacity(5);
        for i in 0..4 {
            values.push(if self.color.hsv_channels && i < 3 {
                let val = active_hsv[i] * if i == 0 { 1.0 } else { 100.0 };
                format!("{val:.0}")
            } else {
                active[i].to_string()
            });
        }
        values.push(hex(active));
        for (i, value) in values.iter().enumerate() {
            if self.color.editing_field != Some(i)
                && self.color.displayed_fields.get(i) != Some(value)
            {
                self.color.fields[i].update(cx, |s, cx| s.set_value(value.clone(), w, cx));
            }
        }
        self.color.displayed_fields = values;
    }

    /// Minimum (header + Primary/Secondary swatches + color field) and full heights for `#color-panel`.
    pub(super) fn color_panel_bounds(&self, sidebar_width: Pixels, w: &Window) -> (Pixels, Pixels) {
        color_panel_heights(sidebar_width, w.viewport_size().height, w.rem_size())
    }

    pub(super) fn colors(&mut self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let s = &mut self.app.settings;
        if s.swatch_palette.is_empty() {
            let stock = Palette::quick_picks();
            s.swatch_palette = "Quick Picks".into();
            if s.swatches.is_empty() {
                (s.swatches, s.swatch_names) =
                    stock.colors.into_iter().map(|s| (s.color, s.name)).unzip();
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
            .size_full()
            .min_h_0()
            .gap(ui_size(PANEL_GAP))
            .px(ui_size(PANEL_PAD))
            .pb(ui_size(PANEL_PAD))
            .overflow_y_scroll();
        let header = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .h(ui_size(HEADER_HEIGHT))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.app.tr("Color")),
            )
            .child(self.palette_trigger(cx));
        let inks = self.selected_inks(w, cx);
        let image = self.picker_image(w);
        let picker = div()
            .flex()
            .w_full()
            .max_w((w.viewport_size().height * 0.34).min(ui_size(320.).to_pixels(w.rem_size())))
            .self_center()
            .items_stretch()
            .flex_shrink_0()
            .gap(ui_size(PICKER_GAP))
            .track_focus(self.color.focus.as_ref().unwrap())
            .on_key_down(cx.listener(|this, e, w, cx| {
                if this.color.focus.as_ref().is_some_and(|f| f.is_focused(w)) {
                    this.color_key(e, cx);
                }
            }))
            .child(self.picker_surface(Surface::Field, Some(image), cx))
            .child(self.picker_surface(Surface::Strip, None, cx));

        let mut modes = chrome::segmented(true, cx);
        for (i, name) in ["RGB", "HSV"].into_iter().enumerate() {
            let hsv = i == 1;
            modes = modes.child(
                chrome::segment(
                    ("color-tab", i),
                    self.color.hsv_channels == hsv,
                    false,
                    true,
                    cx,
                )
                .px(ui_size(7.))
                .accessibility_label(name)
                .child(name)
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.color.hsv_channels = hsv;
                    this.focus.focus(w, cx);
                    cx.notify();
                })),
            );
        }
        // The text and its prefix scale with interface zoom. The input's padding and gap are fixed.
        let hex_width = ui_size(96.).to_pixels(w.rem_size()) + px(22.);
        let values = div()
            .flex()
            .flex_wrap()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .child(
                chrome::field(Input::new(&self.color.fields[4]))
                    .w(hex_width)
                    .max_w_full()
                    .when(
                        !self.color.fields[4].read(cx).value().starts_with('#'),
                        |field| field.prefix(div().text_color(theme.muted_foreground).child("#")),
                    )
                    .aria_label("Hex RGBA"),
            )
            .child(modes);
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
        let mut channels = div()
            .flex()
            .flex_col()
            .gap(ui_size(CHANNEL_GAP))
            .flex_shrink_0();
        for (i, (label, name)) in names.into_iter().enumerate() {
            let editor = cx.weak_entity();
            let reset = move |w: &mut Window, cx: &mut App| {
                let _ = editor.update(cx, |this, cx| {
                    // Leave the field so it shows the restored value at once.
                    if let Some(focus) = &this.color.focus {
                        focus.focus(w, cx);
                    }
                    this.reset_color_slider(Surface::Channel(i));
                    cx.notify();
                });
            };
            let editor = cx.weak_entity();
            let step: chrome::StepHandler = Rc::new(move |action, w, cx| {
                let _ = editor.update(cx, |this, cx| {
                    this.step_channel(i, action == StepAction::Increment, w, cx)
                });
            });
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
                    .child(chrome::number_input(
                        &self.color.fields[i],
                        chrome::NumberField {
                            label: self.app.tr(name).into(),
                            unit: "",
                            text_width: Some(36.),
                            limits: (false, false),
                            disabled: false,
                            dense: true,
                            reset_hint: self.app.tr(chrome::RESET_HINT).into(),
                        },
                        reset,
                        Some(step),
                        w,
                        cx,
                    )),
            );
        }
        panel
            .child(header)
            .child(inks)
            .child(picker)
            .child(values)
            .child(channels)
            .into_any_element()
    }

    fn selected_inks(&self, w: &Window, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let border = theme.border;
        let ring = theme.ring;
        let foreground = theme.foreground;
        let muted = theme.muted_foreground;
        let tile_box_h = ui_size(INK_SWATCH_HEIGHT).to_pixels(w.rem_size()) + px(8.);

        let slot = |id: &'static str, label: &'static str, color: Color, secondary: bool| {
            let active = self.color.editing_secondary == secondary;
            let code = hex(color);
            let accessibility = if active {
                format!("{label} color #{code} (editing)")
            } else {
                format!("{label} color #{code}. Click to edit.")
            };
            let tip = format!(
                "#{code} · {}",
                self.app
                    .tr(if active { "Editing" } else { "Click to edit" })
            );
            Button::new(id)
                .group(id)
                .accessibility_label(accessibility)
                .tooltip(chrome::tip(tip.into()))
                .selected(active)
                .aria_toggled(chrome::toggled(active))
                .flex_1()
                .min_w_0()
                .flex_col()
                .items_stretch()
                .gap(ui_size(INK_LABEL_GAP))
                .rounded(ui_size(9.))
                .cursor_pointer()
                .focus_visible(move |s| s.shadow(chrome::focus_ring(ring)))
                .child(
                    div()
                        .w_full()
                        .rounded(ui_size(9.))
                        .p(px(2.))
                        .border_2()
                        .border_color(if active { ring } else { black().opacity(0.) })
                        .when(!active, move |frame| {
                            frame.group_hover(id, move |s| s.border_color(border))
                        })
                        .child(ink_tile(color, cx).w_full().h(ui_size(INK_SWATCH_HEIGHT))),
                )
                .child(
                    div()
                        .h(ui_size(INK_LABEL_HEIGHT))
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(ui_size(chrome::SMALL_TEXT))
                        .line_height(relative(1.))
                        .when(active, move |text| {
                            text.font_weight(FontWeight::SEMIBOLD)
                                .text_color(foreground)
                        })
                        .when(!active, move |text| {
                            text.text_color(muted)
                                .group_hover(id, move |s| s.text_color(foreground))
                        })
                        .child(self.app.tr(label)),
                )
                .on_click(cx.listener(move |this, e, w, cx| this.select_ink(secondary, e, w, cx)))
        };

        div()
            .flex()
            .flex_shrink_0()
            .items_start()
            .w_full()
            .gap(ui_size(4.))
            .child(slot(
                "primary-color-preview",
                "Primary",
                self.options.color,
                false,
            ))
            .child(
                div()
                    .h(tile_box_h)
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .child(
                        chrome::button("color-swap", Look::Ghost, false, false, cx)
                            .accessibility_label(self.app.tr("Swap colors"))
                            .tooltip(chrome::tip(self.ink_swap_tip()))
                            .w(ui_size(24.))
                            .px_0()
                            .child(self.glyph("swap", muted, chrome::LABEL_ICON))
                            .on_click(cx.listener(Self::swap_inks)),
                    ),
            )
            .child(slot(
                "secondary-color-preview",
                "Secondary",
                self.options.secondary,
                true,
            ))
            .into_any_element()
    }

    fn palette_entries(&self) -> Vec<(Color, String)> {
        let s = &self.app.settings;
        s.swatches
            .iter()
            .enumerate()
            .map(|(i, &c)| (c, s.swatch_names.get(i).cloned().unwrap_or_default()))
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
        self.color.show_palette_list = false;
        self.color.name_form = None;
        self.persist_ui(cx);
    }

    fn switch_palette(&mut self, name: &str, cx: &mut Context<Self>) {
        self.store_palette();
        if let Some(entries) = self.app.settings.saved_palettes.remove(name) {
            self.show_palette(name.to_owned(), entries, cx);
        }
    }

    fn unique_palette_name(&self, name: &str) -> String {
        let s = &self.app.settings;
        let free = |n: &str| s.swatch_palette != n && !s.saved_palettes.contains_key(n);
        if free(name) {
            return name.into();
        }
        (2..)
            .map(|n| format!("{name} ({n})"))
            .find(|n| free(n))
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

    fn start_palette_name(&mut self, create: bool, w: &mut Window, cx: &mut Context<Self>) {
        let name = if create {
            self.unique_palette_name("Palette")
        } else {
            self.app.settings.swatch_palette.clone()
        };
        let field = cx.new(|cx| InputState::new(w, cx).default_value(name));
        cx.subscribe_in(&field, w, |this, _, event: &InputEvent, w, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.commit_palette_name(w, cx);
            }
        })
        .detach();
        field.read(cx).focus_handle(cx).focus(w, cx);
        field.update(cx, |field, cx| field.select_all(w, cx));
        self.color.name_form = Some(PaletteNameForm {
            field,
            create,
            error: None,
        });
        self.color.show_palette_list = false;
        cx.notify();
    }

    fn commit_palette_name(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &mut self.color.name_form else {
            return;
        };
        let name = form.field.read(cx).value().trim().to_owned();
        if name.is_empty()
            || self.app.settings.saved_palettes.contains_key(&name)
            || (form.create && self.app.settings.swatch_palette == name)
        {
            form.error = Some(self.app.tr("Enter a unique palette name."));
            cx.notify();
            return;
        }
        let create = form.create;
        self.focus_swatches(w, cx);
        if create {
            self.store_palette();
            self.show_palette(name, Vec::new(), cx);
        } else {
            self.app.settings.swatch_palette = name;
            self.color.name_form = None;
            self.persist_ui(cx);
        }
    }

    pub(super) fn toggle_swatch_edit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.color.edit_swatches = !self.color.edit_swatches;
        if self.color.palette_open {
            self.focus_swatches(w, cx);
        }
    }

    pub(super) fn focus_swatches(&self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(focus) = &self.color.palette_focus {
            focus.focus(w, cx);
        }
    }
    pub(super) fn swatches_focused(&self, w: &Window) -> bool {
        self.color.palette_open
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
        self.persist_ui(cx);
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
                let _ = this.update(cx, |this, cx| this.persist_ui(cx));
            }));
        }
    }

    fn swatches_panel(
        &self,
        panel_size: Size<Pixels>,
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let n = self.app.settings.swatches.len();
        let width = ui_size(f32::from(self.app.settings.swatch_size));
        // The body's padding on both sides and the panel's border.
        let content_width = panel_size.width - ui_size(PANEL_PAD * 2. + 2.).to_pixels(w.rem_size());
        let columns = (content_width / width.to_pixels(w.rem_size()))
            .floor()
            .max(1.) as usize;
        let rows_h = width.to_pixels(w.rem_size()) * n.div_ceil(columns) as f32;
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
                            let name = this
                                .app
                                .settings
                                .swatch_names
                                .get(i)
                                .map(String::as_str)
                                .filter(|name| !name.is_empty())
                                .unwrap_or("Swatch");
                            let description = SharedString::from(format!("{name} #{}", hex(color)));
                            let pick = |secondary: bool| {
                                cx.listener(move |this, _, w, cx| {
                                    this.focus_swatches(w, cx);
                                    if secondary {
                                        this.options.secondary = color;
                                        this.color.secondary_swatch = Some(i);
                                    } else {
                                        this.options.color = color;
                                        this.selected_swatch = Some(i);
                                    }
                                    cx.notify();
                                })
                            };
                            cells = cells.child(
                                div()
                                    .id(("swatch", i))
                                    .size(width)
                                    .flex_shrink_0()
                                    .relative()
                                    .role(Role::Button)
                                    .aria_label(description.clone())
                                    .tooltip(chrome::tip(description))
                                    .bg(swatch_color(color))
                                    .border_1()
                                    .border_color(cx.theme().border)
                                    .when(color[3] < 255, |cell| {
                                        cell.child(
                                            canvas(
                                                |_, _, _| {},
                                                move |bounds, _, w, _| {
                                                    paint_transparency(bounds, px(0.), w);
                                                    w.paint_quad(fill(bounds, swatch_color(color)));
                                                },
                                            )
                                            .size_full(),
                                        )
                                    })
                                    .when(primary || secondary, |cell| {
                                        cell.border_color(black()).child(
                                            div()
                                                .absolute()
                                                .inset_0()
                                                .border_1()
                                                .border_color(white())
                                                .when(secondary, |mark| mark.border_dashed()),
                                        )
                                    })
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, pick(false))
                                    .on_mouse_down(MouseButton::Right, pick(true)),
                            );
                        }
                        cells
                    })
                    .collect::<Vec<_>>()
            }),
        )
        // The grid takes the height the other controls leave, up to its full rows.
        // When the panel is too short, the grid keeps a few rows and the body scrolls.
        .flex_1()
        .min_h(rows_h.min(ui_size(96.).to_pixels(w.rem_size())))
        .max_h(rows_h)
        .w_full();
        let mut panel = div()
            .id("saved-colors-body")
            .flex()
            .flex_col()
            .min_h_0()
            .p(ui_size(PANEL_PAD))
            .gap(ui_size(8.))
            .flex_1()
            .overflow_y_scroll();
        let button = |id: &'static str, label: &str, look: Look| {
            chrome::text_button(id, look, self.app.tr(label), false, cx)
        };
        let action_btn = |id: &'static str, label: &str, action: Action| {
            self.control(id, label, None, None, action, cx)
        };
        if let Some(form) = &self.color.name_form {
            let label = if form.create {
                "New palette name"
            } else {
                "Palette name"
            };
            panel = panel.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(self.app.tr(label))
                    .child(chrome::field(Input::new(&form.field)).aria_label(label))
                    .when_some(form.error.clone(), |form, error| {
                        form.child(div().text_color(cx.theme().danger).child(error))
                    })
                    .child(
                        chrome::dialog_footer()
                            .gap_1()
                            .child(
                                button("cancel-palette-name", "Cancel", Look::Outline).on_click(
                                    cx.listener(|this, _, w, cx| {
                                        this.color.name_form = None;
                                        this.focus_swatches(w, cx);
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                button(
                                    "save-palette-name",
                                    if form.create {
                                        "Create palette"
                                    } else {
                                        "Save name"
                                    },
                                    Look::Primary,
                                )
                                .on_click(
                                    cx.listener(|this, _, w, cx| this.commit_palette_name(w, cx)),
                                ),
                            ),
                    ),
            );
        } else {
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .min_w_0()
                    .child(
                        self.menu_button(
                            "palette-list-toggle",
                            Look::Outline,
                            Some("palette"),
                            self.app.settings.swatch_palette.clone(),
                            self.color.show_palette_list,
                            cx,
                        )
                        .flex_1()
                        .min_w_0()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.color.show_palette_list ^= true;
                            cx.notify();
                        })),
                    )
                    .child(
                        button("palette-new", "New palette", Look::Outline).on_click(cx.listener(
                            |this, _, w, cx| {
                                this.start_palette_name(true, w, cx);
                            },
                        )),
                    ),
            );
        }
        if self.color.show_palette_list {
            let mut list = div()
                .id("palette-selector")
                .role(Role::ListBox)
                .aria_label(self.app.tr("Palettes"))
                .flex()
                .flex_col()
                .max_h(ui_size(96.))
                .overflow_y_scroll()
                .child(
                    chrome::list_row("current-palette", true, cx)
                        .role(Role::ListBoxOption)
                        .aria_label(self.app.settings.swatch_palette.clone())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(self.app.settings.swatch_palette.clone()),
                        )
                        .child(chrome::check_mark(cx))
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.color.show_palette_list = false;
                            this.focus_swatches(w, cx);
                            cx.notify();
                        })),
                );
            for (i, name) in self.app.settings.saved_palettes.keys().enumerate() {
                let choice = name.clone();
                list = list.child(
                    chrome::list_row(("saved-palette", i), false, cx)
                        .role(Role::ListBoxOption)
                        .aria_label(name.clone())
                        .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.focus_swatches(w, cx);
                            this.switch_palette(&choice, cx);
                        })),
                );
            }
            panel = panel.child(list);
        }
        if self.color.name_form.is_none() {
            panel = panel.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .child(
                        button("palette-rename", "Rename", Look::Outline)
                            .accessibility_label(self.app.tr("Rename palette"))
                            .on_click(
                                cx.listener(|this, _, w, cx| this.start_palette_name(false, w, cx)),
                            ),
                    )
                    .child(
                        button("palette-delete", "Delete", Look::Outline)
                            .accessibility_label(self.app.tr("Delete palette"))
                            .on_click(
                                cx.listener(|this, _, w, cx| this.confirm_delete_palette(w, cx)),
                            ),
                    )
                    .child(action_btn(
                        "swatch-import",
                        "Import…",
                        Action::PaletteFile(false),
                    ))
                    .child(action_btn(
                        "swatch-export",
                        "Export…",
                        Action::PaletteFile(true),
                    )),
            )
        }
        let s = &self.app.settings;
        let selected = self.selected_swatch.filter(|i| *i < n);
        let selected_name = selected.map(|i| {
            s.swatch_names
                .get(i)
                .filter(|name| !name.is_empty())
                .cloned()
                .unwrap_or_else(|| format!("#{}", hex(s.swatches[i])))
        });
        let zoom = |id, key, label, increase| {
            self.panel_icon_button(id, key, label, false, false, cx)
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.focus_swatches(w, cx);
                    this.zoom_swatches(increase, cx);
                }))
        };
        let info = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .flex_shrink_0()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(cx.theme().muted_foreground)
                    .child(selected_name.unwrap_or_else(|| {
                        format!(
                            "{n} {}",
                            self.app.tr(if n == 1 { "color" } else { "colors" })
                        )
                    })),
            )
            .child(zoom(
                "palette-out",
                "zoom-out",
                "Decrease swatch size",
                false,
            ))
            .child(zoom("palette-in", "zoom-in", "Increase swatch size", true));
        let edit = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .child(action_btn("swatch-add", "Add primary", Action::SwatchAdd))
            .child(
                chrome::text_button(
                    "swatch-replace",
                    Look::Outline,
                    self.app.tr("Replace"),
                    selected.is_none(),
                    cx,
                )
                .accessibility_label(self.app.tr("Replace selected swatch with primary"))
                .tooltip(chrome::tip(
                    self.app.tr("Replace selected swatch with primary").into(),
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(entry) = this
                        .selected_swatch
                        .and_then(|i| this.app.settings.swatches.get_mut(i))
                    {
                        *entry = this.options.color;
                        this.persist_ui(cx);
                    }
                })),
            )
            .child(
                action_btn("swatch-remove", "Remove", Action::SwatchRemove)
                    .accessibility_label(self.app.tr("Remove selected swatch")),
            );
        // An on/off option in a panel is a switch beside its label, as in the
        // lighting popover and in Settings.
        let link_label = self.app.tr("Update selected swatches while picking");
        let link = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .gap_2()
            .min_h(ui_size(chrome::CONTROL))
            .child(div().flex_1().min_w_0().child(link_label.clone()))
            .child(
                Switch::new("swatch-edit-mode")
                    .small()
                    .checked(self.color.edit_swatches)
                    .accessibility_label(link_label)
                    .on_change(cx.listener(|this, _, w, cx| {
                        this.toggle_swatch_edit(w, cx);
                        cx.notify();
                    })),
            );
        panel
            .child(info)
            .when(n > 0, |panel| panel.child(cells))
            .child(chrome::hint(
                self.app.tr(if n == 0 {
                    "Choose a color in the editor, then click Add primary."
                } else if self.color.edit_swatches {
                    "Editing a color updates its selected swatch."
                } else {
                    "Click for primary, right-click for secondary."
                }),
                cx,
            ))
            .child(edit)
            .child(link)
            .into_any_element()
    }

    pub(super) fn palette_file(&mut self, save: bool, cx: &mut Context<Self>) {
        if save {
            let palette = Palette {
                name: self.app.settings.swatch_palette.clone(),
                colors: self
                    .palette_entries()
                    .into_iter()
                    .map(|(color, name)| Swatch { color, name })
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

#[cfg(test)]
mod tests {
    use super::{ColorPanel, color_panel_heights, valid_hex_edit};
    use gpui_kit::px;

    #[test]
    fn hex_field_accepts_partial_rgb_and_rgba_with_one_optional_prefix() {
        for edit in ["", "#", "#A", "1a2b3c", "#1a2b3c", "1a2B3c4D", "#1a2B3c4D"] {
            assert!(valid_hex_edit(edit), "{edit}");
        }
        for edit in [
            "123456789",
            "#123456789",
            "##123",
            "12#34",
            "12345G",
            "１２",
        ] {
            assert!(!valid_hex_edit(edit), "{edit}");
        }
    }

    #[test]
    fn color_panel_heights_keep_swatches_and_square_visible_at_minimum() {
        let rem = px(16.);
        let (min_default, full_default) = color_panel_heights(px(259.), px(775.), rem);
        assert_eq!(min_default, px(354.));
        assert_eq!(full_default, px(518.));

        // Narrow sidebar wraps Hex + RGB/HSV onto two rows, expanding full height without
        // shifting the compact minimum above the square.
        let (min_narrow, full_narrow) = color_panel_heights(px(201.), px(775.), rem);
        assert!(min_narrow < min_default);
        assert_eq!(full_narrow - min_narrow, px(196.));

        // Wider sidebar enlarges the square up to the 34% viewport / 320px cap.
        let (min_wide, full_wide) = color_panel_heights(px(360.), px(900.), rem);
        assert!(min_wide > min_default);
        assert!(full_wide > min_wide);
    }

    #[test]
    fn swap_state_exchanges_cached_slots_and_clears_displayed_fields() {
        let mut panel = ColorPanel {
            hsv: [[300., 0.7, 1.0], [172., 1.0, 0.59]],
            rgba: [Some([252, 81, 255, 255]), Some([0, 151, 130, 255])],
            displayed_fields: vec!["252".into()],
            ..Default::default()
        };

        panel.swap_state();

        assert_eq!(panel.hsv, [[172., 1.0, 0.59], [300., 0.7, 1.0]]);
        assert_eq!(
            panel.rgba,
            [Some([0, 151, 130, 255]), Some([252, 81, 255, 255])]
        );
        assert!(panel.displayed_fields.is_empty());
    }
}
