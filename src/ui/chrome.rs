//! The editor's control kit. Every bar, pill and panel builds its buttons here, so
//! they share one height, type size and corner radius, and one look for hover,
//! pressed, focus and disabled states.
use super::*;
use gpui_kit::{
    base::{
        Button as HitRegion, NumberInput as BaseNumberInput, Slider as BaseSlider, SliderIndicator,
        SliderThumb, SliderTrack,
    },
    component::{
        Sizable as _,
        input::{Input, InputState},
        slider::SliderState,
        tooltip::Tooltip,
    },
};

/// Square icon buttons in bars and floating pills.
pub(crate) const ICON_BUTTON: f32 = 30.;
/// Text buttons, toggles, menus, steppers, segmented controls and number fields.
pub(crate) const CONTROL: f32 = 28.;
/// Buttons inside a segmented control's track, which is `CONTROL` tall.
const SEGMENT: f32 = CONTROL - 4.;
pub(crate) const RADIUS: f32 = 6.;
/// Body text in every control, row and tab.
pub(crate) const TEXT: f32 = 13.;
/// Secondary text: the status bar and shortcut hints.
pub(crate) const SMALL_TEXT: f32 = 12.;
pub(crate) const ICON: f32 = 16.;
/// Icons beside a label, which sit a little smaller than icons on their own.
pub(crate) const LABEL_ICON: f32 = 15.;
/// Horizontal slider width, including symmetrical end clearance for its thumb.
pub(crate) const SLIDER_WIDTH: f32 = 116.;
/// Narrow rows shrink the slider to this width before its number field.
const SLIDER_MIN_WIDTH: f32 = 48.;
const SLIDER_TRACK_H: f32 = 6.;
const SLIDER_THUMB: f32 = 14.;
/// End padding around the inner rail: thumb radius (7) + 2px ring clearance on both ends.
const SLIDER_END_PAD: f32 = SLIDER_THUMB / 2. + 2.;
/// Width of a `−` or `+` step button inside `number_input`, in unzoomed pixels.
pub(crate) const NUMBER_STEP_W: f32 = 22.;
/// Fixed border (2), inner horizontal padding (8), and suffix gap (2) inside `number_input`.
pub(crate) const NUMBER_INPUT_CHROME_PX: f32 = 12.;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Look {
    /// No frame until hovered or pressed: icon buttons and everything inside a pill.
    Ghost,
    /// A hairline frame: text buttons, toggles and menus in bars and panels.
    Outline,
}

pub(crate) fn hover_fill(theme: &KitTheme) -> Hsla {
    theme.background.blend(theme.foreground.opacity(0.06))
}

/// The one pressed and selected fill: a light tint of the accent color.
pub(crate) fn pressed_fill(theme: &KitTheme) -> Hsla {
    theme.background.blend(theme.primary.opacity(0.17))
}

fn band_shadow(color: Hsla, width: f32, inset: bool) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(width),
        inset,
    }]
}

pub(crate) fn outline_shadow(color: Hsla, width: f32) -> Vec<BoxShadow> {
    band_shadow(color, width, false)
}

/// The keyboard focus ring, a band just inside the control's edge. GPUI fills the
/// whole box under an outer shadow, which would show through transparent controls.
pub(crate) fn focus_ring(color: Hsla) -> Vec<BoxShadow> {
    focus_band(color, 2.)
}

/// A focus ring `width` pixels deep. A control with a thick border, which covers
/// the outer part of the band, passes its border width plus the ring's.
pub(crate) fn focus_band(color: Hsla, width: f32) -> Vec<BoxShadow> {
    band_shadow(color, width, true)
}

pub(crate) fn tip(text: SharedString) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |w, cx| Tooltip::new(text.clone()).build(w, cx)
}

pub(crate) fn toggled(on: bool) -> gpui::Toggled {
    if on {
        gpui::Toggled::True
    } else {
        gpui::Toggled::False
    }
}

/// A button with the shared metrics and states. Callers add the content and any
/// size of their own.
pub(crate) fn button(
    id: impl Into<ElementId>,
    look: Look,
    pressed: bool,
    disabled: bool,
    cx: &App,
) -> HitRegion {
    let theme = cx.theme();
    let hover = hover_fill(theme);
    let fill = pressed_fill(theme);
    let fill_hover = fill.blend(theme.foreground.opacity(0.05));
    let ring = theme.ring;
    HitRegion::new(id)
        .flex_shrink_0()
        .gap(ui_size(6.))
        .h(ui_size(CONTROL))
        .px(ui_size(10.))
        .rounded(ui_size(RADIUS))
        .text_size(ui_size(TEXT))
        .text_color(theme.foreground)
        .whitespace_nowrap()
        .disabled(disabled)
        .selected(pressed)
        .when(look == Look::Outline, |button| {
            button
                .border_1()
                .border_color(if pressed { fill } else { theme.border })
        })
        .when(pressed, |button| button.bg(fill))
        .map(|button| {
            if disabled {
                button.opacity(0.4)
            } else {
                button
                    .cursor_pointer()
                    .hover(move |s| s.bg(if pressed { fill_hover } else { hover }))
            }
        })
        .focus_visible(move |s| s.shadow(focus_ring(ring)).border_color(ring))
}

/// The track of a segmented control. Inside a pill, which is its own frame,
/// the track is dropped and the segments look like the pill's other buttons.
pub(crate) fn segmented(track: bool, cx: &App) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(2.))
        .when(track, |row| {
            row.h(ui_size(CONTROL))
                .p(px(2.))
                .rounded(ui_size(RADIUS + 1.))
                .bg(hover_fill(cx.theme()))
        })
}

/// One choice in a segmented control. The caller adds an icon, a label or both.
pub(crate) fn segment(
    id: impl Into<ElementId>,
    selected: bool,
    disabled: bool,
    track: bool,
    cx: &App,
) -> HitRegion {
    if !track {
        return button(id, Look::Ghost, selected, disabled, cx)
            .h(ui_size(ICON_BUTTON))
            .px(ui_size(8.))
            .aria_toggled(toggled(selected));
    }
    let theme = cx.theme();
    let (foreground, muted, border, background) = (
        theme.foreground,
        theme.muted_foreground,
        theme.border,
        theme.background,
    );
    let ring = theme.ring;
    HitRegion::new(id)
        .flex_shrink_0()
        .gap(ui_size(6.))
        .h(ui_size(SEGMENT))
        .px(ui_size(9.))
        .rounded(ui_size(RADIUS - 1.))
        .text_size(ui_size(TEXT))
        .whitespace_nowrap()
        .disabled(disabled)
        .selected(selected)
        .aria_toggled(toggled(selected))
        .map(|segment| {
            if selected {
                segment
                    .bg(background)
                    .text_color(foreground)
                    .shadow(outline_shadow(border, 1.))
            } else {
                segment.text_color(muted)
            }
        })
        .map(|segment| {
            if disabled {
                segment.opacity(0.4)
            } else {
                segment
                    .cursor_pointer()
                    .hover(move |s| s.text_color(foreground))
            }
        })
        .focus_visible(move |s| s.shadow(focus_ring(ring)).border_color(ring))
}

/// A framed − value + control.
pub(crate) fn stepper(cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .h(ui_size(CONTROL))
        .border_1()
        .border_color(theme.border)
        .rounded(ui_size(RADIUS))
        .bg(theme.background)
}

/// A − or + inside a stepper.
pub(crate) fn step_button(id: impl Into<ElementId>, disabled: bool, cx: &App) -> HitRegion {
    button(id, Look::Ghost, false, disabled, cx)
        .size(ui_size(CONTROL - 2.))
        .px_0()
        .rounded(ui_size(RADIUS - 1.))
}

/// A text or number field at control height.
pub(crate) fn field(input: Input) -> Input {
    input
        .small()
        .h(ui_size(CONTROL))
        .text_size(ui_size(TEXT))
        .rounded(ui_size(RADIUS))
}

/// A field in a dense list, such as the color channels.
pub(crate) fn dense_field(input: Input) -> Input {
    input
        .xsmall()
        .h(ui_size(CONTROL - 4.))
        .text_size(ui_size(TEXT))
        .rounded(ui_size(RADIUS - 1.))
}

/// Outer width for `number_input`, keeping `text_width` unzoomed pixels free for digits and unit.
pub(crate) fn number_input_width(text_width: f32, rem: Pixels) -> Pixels {
    ui_size(NUMBER_STEP_W * 2. + text_width).to_pixels(rem) + px(NUMBER_INPUT_CHROME_PX)
}

/// A horizontal slider with symmetrical end clearance and zoom-accurate thumb alignment.
pub(crate) fn slider(
    state: &Entity<SliderState>,
    focus: &FocusHandle,
    label: SharedString,
    disabled: bool,
    window: &Window,
    cx: &App,
) -> impl IntoElement + Styled {
    let pct = state.read(cx).percentage().end.clamp(0., 1.);
    let focused = !disabled && focus.is_focused(window);
    let theme = cx.theme();
    let bar = theme.slider_bar;
    let ring = theme.ring;
    let thumb_border = if disabled {
        theme.muted_foreground.opacity(0.4)
    } else {
        bar.opacity(0.65)
    };
    let handle = focus.clone().tab_index(0).tab_stop(!disabled);
    BaseSlider::new(state)
        .disabled(disabled)
        .accessibility_label(label)
        .when(!disabled || focus.is_focused(window), |s| {
            s.track_focus(&handle)
        })
        .flex()
        .items_center()
        .w(ui_size(SLIDER_WIDTH))
        .min_w(ui_size(SLIDER_MIN_WIDTH))
        .h(ui_size(CONTROL))
        .child(
            SliderTrack::new(state)
                .disabled(disabled)
                .flex()
                .items_center()
                .size_full()
                .px(ui_size(SLIDER_END_PAD))
                .when(!disabled, |track| track.cursor_pointer())
                .child(
                    SliderIndicator::new(state)
                        .relative()
                        .w_full()
                        .h(ui_size(SLIDER_TRACK_H))
                        .rounded_full()
                        .bg(bar.opacity(0.22))
                        .child(
                            div()
                                .absolute()
                                .h_full()
                                .left(relative(0.))
                                .right(relative(1. - pct))
                                .rounded_full()
                                .bg(bar),
                        )
                        .child(
                            SliderThumb::new(state)
                                .disabled(disabled)
                                .absolute()
                                .top(ui_size((SLIDER_TRACK_H - SLIDER_THUMB) / 2.))
                                .left(relative(pct))
                                .ml(ui_size(-SLIDER_THUMB / 2.))
                                .size(ui_size(SLIDER_THUMB))
                                .rounded_full()
                                .bg(theme.slider_thumb)
                                .border_1()
                                .border_color(thumb_border)
                                .when(!disabled, |thumb| {
                                    thumb.cursor_pointer().hover(move |s| {
                                        s.shadow(outline_shadow(ring.opacity(0.35), 2.))
                                    })
                                })
                                .when(focused, |thumb| thumb.shadow(outline_shadow(ring, 2.))),
                        ),
                ),
        )
}

/// An editable numeric spinbutton matching `chrome` height, corners, and step icons.
pub(crate) fn number_input(
    state: &Entity<InputState>,
    label: (SharedString, &'static str),
    text_width: f32,
    limits: (bool, bool),
    disabled: bool,
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    number_input_with_text(
        state,
        label,
        Some(text_width),
        (limits.0, limits.1, disabled),
        window,
        cx,
        |input| input,
    )
}

/// Decorate the editable text independently of its two step buttons.
pub(crate) fn number_input_with_text<E: IntoElement>(
    state: &Entity<InputState>,
    (label, unit): (SharedString, &'static str),
    text_width: Option<f32>,
    (at_min, at_max, disabled): (bool, bool, bool),
    window: &Window,
    cx: &App,
    text: impl FnOnce(Input) -> E,
) -> impl IntoElement {
    let focused = !disabled && state.read(cx).focus_handle(cx).is_focused(window);
    let theme = cx.theme();
    let hover = hover_fill(theme);
    let pressed = pressed_fill(theme);
    let fg = theme.foreground;
    let muted = theme.muted_foreground;
    let bg = if disabled {
        theme.input.opacity(0.2)
    } else {
        theme.input_background()
    };
    let border = if focused {
        theme.ring
    } else if disabled {
        theme.input.opacity(0.5)
    } else {
        theme.input
    };
    let step_btn =
        move |button: HitRegion, key: &'static str, action: &'static str, limit: bool| {
            let inactive = disabled || limit;
            let color = if inactive { fg.opacity(0.35) } else { fg };
            let r = ui_size(RADIUS - 1.);
            let button = button
                .accessibility_label(action)
                .flex()
                .items_center()
                .justify_center()
                .w(ui_size(NUMBER_STEP_W))
                .h_full()
                .px_0()
                .child(crate::assets::icon(
                    key,
                    mcskin_storage::IconSet::Lucid,
                    color,
                    13.,
                ));
            let button = if key == "minus" {
                button.rounded_tl(r).rounded_bl(r)
            } else {
                button.rounded_tr(r).rounded_br(r)
            };
            button.when(!inactive, |b| {
                b.cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .active(move |s| s.bg(pressed))
            })
        };
    let gap = if unit == "px" { px(2.) } else { px(1.) };
    let input = Input::new(state)
        .xsmall()
        .appearance(false)
        .h(ui_size(CONTROL - 2.))
        .px(px(4.))
        .gap(gap)
        .text_size(ui_size(TEXT))
        .disabled(disabled)
        .rounded_none()
        .text_align(if unit.is_empty() {
            TextAlign::Center
        } else {
            TextAlign::Right
        })
        .when(!unit.is_empty(), |input| {
            input.suffix(
                div()
                    .flex_shrink_0()
                    .pr(ui_size(4.))
                    .text_color(muted)
                    .child(unit),
            )
        });
    div()
        .flex_shrink_0()
        .w_full()
        .when_some(text_width, |el, width| {
            el.w(number_input_width(width, window.rem_size()))
        })
        .h(ui_size(CONTROL))
        .rounded(ui_size(RADIUS))
        .bg(bg)
        .border_1()
        .border_color(border)
        .when(focused, |el| el.shadow(focus_ring(theme.ring)))
        .child(
            BaseNumberInput::new(state)
                .disabled(disabled)
                .accessibility_label(label)
                .size_full()
                .decrement_button(move |b| step_btn(b, "minus", "Decrement", at_min))
                .input(text(input))
                .increment_button(move |b| step_btn(b, "plus", "Increment", at_max)),
        )
}

/// A thin rule between groups. Bars give it room with a horizontal margin.
pub(crate) fn divider(cx: &App) -> Div {
    div()
        .flex_shrink_0()
        .w(px(1.))
        .h(ui_size(20.))
        .bg(cx.theme().border)
}

/// A floating group of controls over the canvas.
pub(crate) fn pill(id: impl Into<ElementId>, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    div()
        .id(id)
        // Clicks on a pill must not reach the canvas beneath it and start a stroke.
        .occlude()
        .flex()
        .items_center()
        .gap(px(2.))
        .p(ui_size(3.))
        .rounded(ui_size(10.))
        .bg(theme.background.opacity(0.94))
        .border_1()
        .border_color(theme.border)
        .shadow_md()
        .text_size(ui_size(TEXT))
}

/// Backdrop for modal dialogs.
pub(crate) fn modal_scrim(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .absolute()
        .inset_0()
        .size_full()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x00000068))
}

/// Shared container card for modal dialogs.
pub(crate) fn modal_card(id: impl Into<ElementId>, cx: &App) -> Stateful<Div> {
    div()
        .id(id)
        .occlude()
        .bg(cx.theme().background)
        .border_1()
        .border_color(cx.theme().border)
        .text_color(cx.theme().foreground)
        .shadow_lg()
        .rounded_lg()
        .p_4()
        .flex()
        .flex_col()
}

impl EditorWindow {
    pub(crate) fn glyph(&self, key: &'static str, color: Hsla, size: f32) -> AnyElement {
        crate::assets::icon(key, self.app.settings.icons, color, size)
    }

    /// A square icon button with its name in the tooltip.
    pub(crate) fn icon_button(
        &self,
        id: impl Into<ElementId>,
        key: &'static str,
        label: &str,
        active: bool,
        disabled: bool,
        cx: &App,
    ) -> HitRegion {
        let label = SharedString::from(self.app.tr(label));
        button(id, Look::Ghost, active, disabled, cx)
            .size(ui_size(ICON_BUTTON))
            .px_0()
            .accessibility_label(label.clone())
            .when(!self.walkthrough_active(), |button| {
                button.tooltip(tip(label))
            })
            .child(self.glyph(key, cx.theme().foreground, ICON))
    }

    /// A button that opens a menu or popover: an optional icon, the label and a chevron.
    pub(crate) fn menu_button(
        &self,
        id: impl Into<ElementId>,
        look: Look,
        key: Option<&'static str>,
        label: impl Into<SharedString>,
        open: bool,
        cx: &App,
    ) -> HitRegion {
        let theme = cx.theme();
        let label = label.into();
        button(id, look, open, false, cx)
            .pl(ui_size(if key.is_some() { 8. } else { 10. }))
            .pr(ui_size(6.))
            .aria_expanded(open)
            .accessibility_label(label.clone())
            .when_some(key, |button, key| {
                button.child(self.glyph(key, theme.foreground, LABEL_ICON))
            })
            // A menu stretched across a panel keeps its chevron at the far end.
            .child(div().flex_grow(1.).min_w_0().truncate().child(label))
            .child(self.glyph("chevron-down", theme.muted_foreground, 12.))
    }
}
