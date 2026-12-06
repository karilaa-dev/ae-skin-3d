//! The editor's control kit. Every bar, pill, panel and dialog builds its buttons,
//! fields and rows here, so they share one height, type size and corner radius,
//! and one look for hover, pressed, focus and disabled states.
//!
//! Shared behavior lives here too: every slider and every number field resets to
//! its default on double-click, and every number field centers its value with the
//! unit right after it.
use super::*;
use gpui_kit::{
    base::{
        Button as HitRegion, NumberInput as BaseNumberInput, Slider as BaseSlider, SliderIndicator,
        SliderThumb, SliderTrack, StepAction,
    },
    component::{
        Sizable as _,
        input::{Input, InputState},
        slider::SliderState,
        tooltip::Tooltip,
    },
};
use std::rc::Rc;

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
/// Width of a `−` or `+` step button inside `number_input` and `stepper`, in unzoomed pixels.
pub(crate) const NUMBER_STEP_W: f32 = 22.;
/// Size of the `−` and `+` glyphs in every stepper.
const STEP_ICON: f32 = 13.;
/// Fixed border (2), inner horizontal padding (8), and suffix gap (2) inside `number_input`.
pub(crate) const NUMBER_INPUT_CHROME_PX: f32 = 12.;
/// How strongly a disabled control or row fades.
pub(crate) const DISABLED_OPACITY: f32 = 0.4;
/// The tooltip of every control that resets on double-click.
pub(crate) const RESET_HINT: &str = "Double-click to reset";

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Look {
    /// No frame until hovered or pressed: icon buttons and everything inside a pill.
    Ghost,
    /// A hairline frame: text buttons, toggles and menus in bars, panels and dialogs.
    Outline,
    /// The filled action that completes a dialog or form.
    Primary,
    /// The filled action that deletes or discards.
    Danger,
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
    let ring = theme.ring;
    let filled = match look {
        Look::Primary => Some((
            theme.button_primary,
            theme.button_primary_foreground,
            theme.button_primary_hover,
            theme.button_primary_active,
        )),
        Look::Danger => Some((
            theme.danger,
            theme.danger_foreground,
            theme.danger_hover,
            theme.danger_active,
        )),
        Look::Ghost | Look::Outline => None,
    };
    let hover = hover_fill(theme);
    let fill = pressed_fill(theme);
    let fill_hover = fill.blend(theme.foreground.opacity(0.05));
    let (rest, text, over, down) = filled.unwrap_or((
        if pressed { fill } else { transparent_black() },
        theme.foreground,
        if pressed { fill_hover } else { hover },
        fill,
    ));
    let border = match look {
        Look::Ghost => None,
        Look::Outline if !pressed => Some(theme.border),
        _ => Some(rest),
    };
    HitRegion::new(id)
        .flex_shrink_0()
        .gap(ui_size(6.))
        .h(ui_size(CONTROL))
        .px(ui_size(10.))
        .rounded(ui_size(RADIUS))
        .text_size(ui_size(TEXT))
        .text_color(text)
        .whitespace_nowrap()
        .disabled(disabled)
        .selected(pressed)
        .when_some(border, |button, border| {
            button.border_1().border_color(border)
        })
        .bg(rest)
        .map(|button| {
            if disabled {
                button.opacity(DISABLED_OPACITY)
            } else {
                button
                    .cursor_pointer()
                    .hover(move |s| s.bg(over))
                    .active(move |s| s.bg(down))
            }
        })
        .focus_visible(move |s| s.shadow(focus_ring(ring)).border_color(ring))
}

/// A button that names itself with its text, such as a dialog action.
pub(crate) fn text_button(
    id: impl Into<ElementId>,
    look: Look,
    label: impl Into<SharedString>,
    disabled: bool,
    cx: &App,
) -> HitRegion {
    let label = label.into();
    button(id, look, false, disabled, cx)
        .accessibility_label(label.clone())
        .child(label)
}

/// A mutually exclusive choice or an on/off option shown as a framed button that
/// stays pressed while selected.
pub(crate) fn toggle_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    cx: &App,
) -> HitRegion {
    let label = label.into();
    button(id, Look::Outline, on, false, cx)
        .aria_toggled(toggled(on))
        .accessibility_label(label.clone())
        .child(label)
}

/// One row in a list, tree or menu of choices: the same height, inset, hover and
/// selected look everywhere. The caller adds an optional icon, the label, and an
/// optional trailing check.
pub(crate) fn list_row(id: impl Into<ElementId>, selected: bool, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    let (hover, current, ring) = (hover_fill(theme), pressed_fill(theme), theme.ring);
    div()
        .id(id)
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(ui_size(8.))
        .h(ui_size(CONTROL))
        .px(ui_size(8.))
        .rounded(ui_size(RADIUS - 1.))
        .cursor_pointer()
        .text_color(theme.foreground)
        .aria_selected(selected)
        .when(selected, |row| {
            row.bg(current).font_weight(FontWeight::MEDIUM)
        })
        .when(!selected, |row| row.hover(move |s| s.bg(hover)))
        .focus_visible(move |s| s.shadow(focus_ring(ring)))
}

/// The trailing mark of the current choice in a list or menu.
pub(crate) fn check_mark(cx: &App) -> AnyElement {
    crate::assets::icon(
        "check",
        mcskin_storage::IconSet::Lucid,
        cx.theme().foreground,
        13.,
    )
}

/// The heading of a group of rows in a panel or dialog.
pub(crate) fn section_title(text: impl Into<SharedString>) -> Div {
    div()
        .flex_shrink_0()
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}

/// The title of a modal dialog.
pub(crate) fn dialog_title(text: impl Into<SharedString>) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .truncate()
        .text_size(ui_size(16.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}

/// The action row at the bottom of a dialog: secondary actions, then the primary
/// one at the far right. Put a spacer first to keep an extra action at the left.
pub(crate) fn dialog_footer() -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap_2()
}

/// Small explanatory text under or beside a control.
pub(crate) fn hint(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(ui_size(SMALL_TEXT))
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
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
                segment.opacity(DISABLED_OPACITY)
            } else {
                segment
                    .cursor_pointer()
                    .hover(move |s| s.text_color(foreground))
            }
        })
        .focus_visible(move |s| s.shadow(focus_ring(ring)).border_color(ring))
}

/// The frame shared by every stepper and number field.
fn field_frame(focused: bool, disabled: bool, cx: &App) -> Div {
    let theme = cx.theme();
    let border = if focused {
        theme.ring
    } else if disabled {
        theme.input.opacity(0.5)
    } else {
        theme.input
    };
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .h(ui_size(CONTROL))
        .rounded(ui_size(RADIUS))
        .bg(if disabled {
            theme.input.opacity(0.2)
        } else {
            theme.input_background()
        })
        .border_1()
        .border_color(border)
        .when(focused, |frame| frame.shadow(focus_ring(theme.ring)))
}

#[derive(Clone, Copy)]
struct StepColors {
    foreground: Hsla,
    hover: Hsla,
    pressed: Hsla,
    ring: Hsla,
}

impl StepColors {
    fn new(cx: &App) -> Self {
        let theme = cx.theme();
        Self {
            foreground: theme.foreground,
            hover: hover_fill(theme),
            pressed: pressed_fill(theme),
            ring: theme.ring,
        }
    }
}

/// A − or + at either end of a stepper or number field.
fn style_step(button: HitRegion, decrement: bool, inactive: bool, c: StepColors) -> HitRegion {
    let r = ui_size(RADIUS - 1.);
    let (key, label) = if decrement {
        ("minus", "Decrement")
    } else {
        ("plus", "Increment")
    };
    let button = button
        .accessibility_label(label)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .w(ui_size(NUMBER_STEP_W))
        .h_full()
        .px_0()
        .child(crate::assets::icon(
            key,
            mcskin_storage::IconSet::Lucid,
            if inactive {
                c.foreground.opacity(0.35)
            } else {
                c.foreground
            },
            STEP_ICON,
        ))
        .focus_visible(move |s| s.shadow(focus_ring(c.ring)));
    let button = if decrement {
        button.rounded_tl(r).rounded_bl(r)
    } else {
        button.rounded_tr(r).rounded_br(r)
    };
    button.when(!inactive, |b| {
        b.cursor_pointer()
            .hover(move |s| s.bg(c.hover))
            .active(move |s| s.bg(c.pressed))
    })
}

/// A framed − value + control whose value is a button, such as the brush size.
/// It shares its frame and step buttons with `number_input`.
pub(crate) fn stepper(cx: &App) -> Div {
    field_frame(false, false, cx)
}

/// A − or + inside a stepper.
pub(crate) fn step_button(
    id: impl Into<ElementId>,
    decrement: bool,
    disabled: bool,
    cx: &App,
) -> HitRegion {
    style_step(
        HitRegion::new(id).disabled(disabled),
        decrement,
        disabled,
        StepColors::new(cx),
    )
}

/// A text field at control height.
pub(crate) fn field(input: Input) -> Input {
    input
        .small()
        .h(ui_size(CONTROL))
        .text_size(ui_size(TEXT))
        .rounded(ui_size(RADIUS))
}

/// A search or filter field: a magnifier in front and a clear button at the end.
pub(crate) fn search_field(input: Input, cx: &App) -> Input {
    field(input).cleanable(true).prefix(crate::assets::icon(
        "search",
        mcskin_storage::IconSet::Lucid,
        cx.theme().muted_foreground,
        14.,
    ))
}

/// Outer width for `number_input`, keeping `text_width` unzoomed pixels free for digits and unit.
pub(crate) fn number_input_width(text_width: f32, rem: Pixels) -> Pixels {
    ui_size(NUMBER_STEP_W * 2. + text_width).to_pixels(rem) + px(NUMBER_INPUT_CHROME_PX)
}

/// Outer width for a dense `number_input` without step buttons.
pub(crate) fn dense_number_width(text_width: f32, rem: Pixels) -> Pixels {
    ui_size(text_width).to_pixels(rem) + px(NUMBER_INPUT_CHROME_PX)
}

/// What a `number_input` shows besides its value.
pub(crate) struct NumberField {
    /// The name for assistive technology.
    pub label: SharedString,
    /// Shown right after the value, which centers together with it.
    pub unit: &'static str,
    /// Unzoomed room for the widest value and its unit, or `None` to fill the
    /// container.
    pub text_width: Option<f32>,
    /// Whether the value sits at its minimum and maximum, which disables − and +.
    pub limits: (bool, bool),
    pub disabled: bool,
    /// A field in a dense list, such as the color channels, leaves out − and +
    /// and is a little shorter. Up and Down still step its value.
    pub dense: bool,
    /// `RESET_HINT` in the interface language, the value's tooltip.
    pub reset_hint: SharedString,
}

/// A caller-controlled step, for a field whose range the `InputState` does not know.
pub(crate) type StepHandler = Rc<dyn Fn(StepAction, &mut Window, &mut App)>;

/// An editable numeric spinbutton. Every number field in the app is one: the value
/// is centered with its unit right after it, Up and Down step it, and a
/// double-click on the value calls `reset`, which restores the default.
pub(crate) fn number_input(
    state: &Entity<InputState>,
    field: NumberField,
    reset: impl Fn(&mut Window, &mut App) + 'static,
    step: Option<StepHandler>,
    window: &Window,
    cx: &App,
) -> Div {
    let NumberField {
        label,
        unit,
        text_width,
        limits: (at_min, at_max),
        disabled,
        dense,
        reset_hint,
    } = field;
    let focused = !disabled && state.read(cx).focus_handle(cx).is_focused(window);
    let colors = StepColors::new(cx);
    let muted = cx.theme().muted_foreground;
    let height = if dense { CONTROL - 4. } else { CONTROL };
    let gap = if unit == "px" { px(2.) } else { px(1.) };
    let input = Input::new(state)
        .xsmall()
        .appearance(false)
        .flex_1()
        .min_w_0()
        .h(ui_size(height - 2.))
        .px(px(4.))
        .text_size(ui_size(TEXT))
        .disabled(disabled)
        .rounded_none()
        .text_align(TextAlign::Center);
    let reset = Rc::new(reset);
    // The editor centers the value in the room left of an invisible copy of the unit.
    // The visible unit floats over it, right after an invisible copy of the value,
    // so value and unit center as one group however wide the value is.
    let value = div()
        .id("number-value")
        .relative()
        .flex()
        .items_center()
        .w_full()
        .h(ui_size(height - 2.))
        .min_w_0()
        .child(input)
        .when(!unit.is_empty(), |value| {
            value
                .child(div().invisible().flex_shrink_0().pl(gap).child(unit))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .px(px(4.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_size(ui_size(TEXT))
                        .child(div().invisible().child(state.read(cx).value()))
                        .child(div().pl(gap).text_color(muted).child(unit)),
                )
        })
        .when(!disabled, |value| {
            value.tooltip(tip(reset_hint)).capture_any_mouse_down(
                move |e: &MouseDownEvent, w, cx| {
                    if e.button == MouseButton::Left && e.click_count == 2 {
                        reset(w, cx);
                        w.prevent_default();
                        cx.stop_propagation();
                    }
                },
            )
        });
    let rem = window.rem_size();
    field_frame(focused, disabled, cx)
        .map(|frame| match text_width {
            Some(width) if dense => frame.w(dense_number_width(width, rem)),
            Some(width) => frame.w(number_input_width(width, rem)),
            None => frame.w_full().flex_shrink(1.).min_w_0(),
        })
        .h(ui_size(height))
        .when(dense, |frame| frame.rounded(ui_size(RADIUS - 1.)))
        .child(
            BaseNumberInput::new(state)
                .disabled(disabled)
                .accessibility_label(label)
                .size_full()
                .stepper(!dense)
                .when_some(step, |input, step| {
                    input.on_step(move |action, w, cx| step(action, w, cx))
                })
                .decrement_button(move |b| style_step(b, true, disabled || at_min, colors))
                .input(value)
                .increment_button(move |b| style_step(b, false, disabled || at_max, colors)),
        )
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

/// A thin rule between groups. Bars give it room with a horizontal margin.
pub(crate) fn divider(cx: &App) -> Div {
    div()
        .flex_shrink_0()
        .w(px(1.))
        .h(ui_size(20.))
        .bg(cx.theme().border)
}

/// A thin horizontal rule between groups in a column.
pub(crate) fn rule(cx: &App) -> Div {
    div().flex_shrink_0().h(px(1.)).bg(cx.theme().border)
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
        .rounded(ui_size(super::floating::PILL_RADIUS))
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

    /// An icon button in a panel or dialog header, at text-control height so it
    /// lines up with the fields and buttons around it.
    pub(crate) fn panel_icon_button(
        &self,
        id: impl Into<ElementId>,
        key: &'static str,
        label: &str,
        active: bool,
        disabled: bool,
        cx: &App,
    ) -> HitRegion {
        self.icon_button(id, key, label, active, disabled, cx)
            .size(ui_size(CONTROL))
    }

    /// The title row of every modal dialog, with its close button at the right.
    pub(crate) fn dialog_header(
        &self,
        title: &str,
        close: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Div {
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .child(dialog_title(self.app.tr(title)))
            .child(
                self.panel_icon_button("close-dialog", "x", "Close", false, false, cx)
                    .on_click(cx.listener(move |this, _, w, cx| close(this, w, cx))),
            )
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
