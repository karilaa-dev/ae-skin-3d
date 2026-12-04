use super::*;
use gpui_kit::component::{
    Sizable,
    input::{Input, InputEvent, InputState, NumberInput},
    slider::{Slider, SliderEvent, SliderState},
    tooltip::Tooltip,
};
use mcskin_editor::Tool;
use mcskin_storage::Settings;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Parameter {
    Brightness,
    Angle,
    Spread,
    Strength,
    Threshold,
    RenderResolution,
}

use Parameter::*;
const PARAMETERS: [Parameter; 6] = [
    Brightness,
    Angle,
    Spread,
    Strength,
    Threshold,
    RenderResolution,
];
pub(super) const DEFAULT_SPREAD: f32 = 0.;

impl Parameter {
    fn label(self) -> &'static str {
        match self {
            Brightness => "Brightness",
            Angle => "Angle",
            Spread => "Spread",
            Strength => "Strength",
            Threshold => "Threshold",
            RenderResolution => "3D render resolution",
        }
    }

    fn range(self) -> (i16, i16) {
        match self {
            Brightness => (0, 15),
            Angle => (-90, 90),
            RenderResolution => (50, 200),
            _ => (0, 100),
        }
    }

    fn unit(self) -> &'static str {
        match self {
            Brightness => "",
            Angle => "°",
            _ => "%",
        }
    }

    fn value(self, settings: &Settings, tool: Tool, spread: f32) -> i16 {
        let fraction = match self {
            Brightness => return settings.light_level.into(),
            Angle => return settings.light_angle,
            RenderResolution => return settings.preview_resolution as i16,
            Spread => spread,
            Strength => match tool {
                Tool::Noise => settings.noise_saturation,
                Tool::DarkenLighten => settings.darken_lighten_exposure,
                _ => settings.dodge_burn_exposure,
            },
            Threshold => settings.flood_fill_threshold,
        };
        (fraction * 100.).round() as i16
    }
}

struct ParameterControl {
    slider: Entity<SliderState>,
    input: Entity<InputState>,
    track_focus: FocusHandle,
}

pub(super) struct ParameterControls([ParameterControl; PARAMETERS.len()]);

impl ParameterControls {
    pub(super) fn new(w: &mut Window, cx: &mut Context<EditorWindow>) -> Self {
        let sliders = PARAMETERS.map(|parameter| {
            let (min, max) = parameter.range();
            let slider = cx.new(|_| SliderState::new().min(min.into()).max(max.into()));
            cx.subscribe(&slider, move |editor, _, event, cx| match event {
                SliderEvent::Change(value) => {
                    editor.set_parameter(parameter, value.end() as i16);
                    editor.changed(cx);
                }
                SliderEvent::Release(_) if parameter != Spread => editor.persist(cx),
                _ => {}
            })
            .detach();
            let input = cx.new(|cx| {
                let field = InputState::new(w, cx);
                if parameter == Strength {
                    field.step(1.).min(f64::from(min)).max(f64::from(max))
                } else {
                    field
                }
            });
            cx.subscribe_in(
                &input,
                w,
                move |editor, input, event: &InputEvent, w, cx| match event {
                    InputEvent::Change if parameter == Strength => {
                        if let Ok(value) = input.read(cx).value().trim().parse::<i16>()
                            && (min..=max).contains(&value)
                            && parameter.value(
                                &editor.app.settings,
                                editor.options.tool,
                                editor.spread,
                            ) != value
                        {
                            editor.commit_parameter(parameter, value, cx);
                        }
                    }
                    InputEvent::Blur => cx.notify(),
                    InputEvent::PressEnter { .. } => {
                        let raw = input.read(cx).value();
                        match raw
                            .trim()
                            .trim_end_matches(['%', '°'])
                            .trim()
                            .parse::<i32>()
                        {
                            Ok(value) => editor.commit_parameter(
                                parameter,
                                value.clamp(i32::from(min), i32::from(max)) as i16,
                                cx,
                            ),
                            Err(_) => editor.app.status = "Enter a whole number".into(),
                        }
                        editor.focus.focus(w, cx);
                        cx.notify();
                    }
                    _ => {}
                },
            )
            .detach();
            ParameterControl {
                slider,
                input,
                track_focus: cx.focus_handle(),
            }
        });
        Self(sliders)
    }

    pub(super) fn track_focused(&self, w: &Window, cx: &App) -> bool {
        self.0
            .iter()
            .any(|control| control.track_focus.contains_focused(w, cx))
    }
}

impl EditorWindow {
    pub(super) fn sync_parameters(&self, w: &mut Window, cx: &mut Context<Self>) {
        for (parameter, control) in PARAMETERS.iter().zip(&self.parameter_controls.0) {
            let ParameterControl { slider, input, .. } = control;
            let value = parameter.value(&self.app.settings, self.options.tool, self.spread);
            if slider.read(cx).value().end() != f32::from(value) {
                slider.update(cx, |s, cx| s.set_value(f32::from(value), w, cx));
            }
            if !input.read(cx).focus_handle(cx).is_focused(w) {
                let text = value.to_string();
                if input.read(cx).value().as_str() != text {
                    input.update(cx, |s, cx| s.set_value(text, w, cx));
                }
            }
        }
    }

    fn set_parameter(&mut self, parameter: Parameter, value: i16) {
        let fraction = f32::from(value) / 100.;
        let s = &mut self.app.settings;
        match parameter {
            Spread => self.spread = fraction,
            Brightness => s.light_level = value as u8,
            Angle => s.light_angle = value,
            RenderResolution => s.preview_resolution = value as u16,
            Threshold => {
                self.options.threshold = fraction;
                s.flood_fill_threshold = fraction;
            }
            Strength => match self.options.tool {
                Tool::Noise => {
                    self.options.noise = fraction;
                    s.noise_saturation = fraction;
                }
                Tool::DarkenLighten => {
                    self.options.exposure = fraction;
                    s.darken_lighten_exposure = fraction;
                }
                _ => {
                    self.options.exposure = fraction;
                    s.dodge_burn_exposure = fraction;
                }
            },
        }
    }

    fn commit_parameter(&mut self, parameter: Parameter, value: i16, cx: &mut Context<Self>) {
        self.set_parameter(parameter, value);
        if parameter == Spread {
            self.changed(cx);
        } else {
            self.persist(cx);
        }
    }

    pub(super) fn slider(&self, parameter: Parameter, cx: &Context<Self>) -> AnyElement {
        self.labelled_slider(parameter, true, cx)
    }

    /// A slider whose name takes a fixed width, so a column of them lines up.
    pub(super) fn aligned_slider(
        &self,
        parameter: Parameter,
        label_width: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let row = div().child(
            div()
                .flex_shrink_0()
                .w(ui_size(label_width))
                .whitespace_nowrap()
                .child(self.app.tr(parameter.label())),
        );
        self.slider_fields(parameter, row, cx)
    }

    /// A slider with or without its name in front. Without it, the name stays in
    /// the slider's and the field's accessibility labels.
    pub(super) fn labelled_slider(
        &self,
        parameter: Parameter,
        label: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let row = div().when(label, |row| {
            row.child(
                div()
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .child(self.app.tr(parameter.label())),
            )
        });
        self.slider_fields(parameter, row, cx)
    }

    /// A parameter labelled by an icon, with its name in the tooltip.
    pub(super) fn parameter_with_icon(
        &self,
        parameter: Parameter,
        key: &'static str,
        cx: &Context<Self>,
    ) -> AnyElement {
        let label = self.app.tr(parameter.label());
        let row = div().child(
            div()
                .id((parameter.label(), 1usize))
                .flex()
                .tooltip(move |w, cx| Tooltip::new(label.clone()).build(w, cx))
                .child(self.glyph(key, cx.theme().foreground, super::chrome::LABEL_ICON)),
        );
        self.slider_fields(parameter, row, cx)
    }

    pub(crate) fn render_resolution_control(&self, cx: &Context<Self>) -> AnyElement {
        self.slider_fields(RenderResolution, div(), cx)
    }

    fn slider_fields(&self, parameter: Parameter, row: Div, cx: &Context<Self>) -> AnyElement {
        let control = &self.parameter_controls.0[parameter as usize];
        let label = self.app.tr(parameter.label());
        let unit = parameter.unit();
        let disabled =
            matches!(parameter, Angle | Brightness) && !self.app.settings.minecraft_lighting;
        row.flex()
            .flex_shrink_0()
            .items_center()
            .gap_1p5()
            .when(disabled, |row| row.opacity(0.5))
            .child(
                div()
                    .id(parameter.label())
                    .track_focus(&control.track_focus)
                    .mx(ui_size(6.))
                    .w(ui_size(if parameter == Strength { 136. } else { 80. }))
                    .when(parameter == Strength, |track| track.min_w(px(118.)))
                    .when(!disabled, |track| {
                        track
                            .tooltip(|w, cx| Tooltip::new("Double-click to reset").build(w, cx))
                            .capture_any_mouse_down(cx.listener(
                                move |this, e: &MouseDownEvent, w, cx| {
                                    if e.button == MouseButton::Left && e.click_count == 2 {
                                        let default = parameter.value(
                                            &Settings::default(),
                                            this.options.tool,
                                            DEFAULT_SPREAD,
                                        );
                                        this.focus.focus(w, cx);
                                        this.commit_parameter(parameter, default, cx);
                                        w.prevent_default();
                                        cx.stop_propagation();
                                    }
                                },
                            ))
                    })
                    .child(
                        Slider::new(&control.slider)
                            .disabled(disabled)
                            .accessibility_label(label.clone()),
                    ),
            )
            .when(parameter == Strength, |row| {
                row.child(
                    div().w(ui_size(102.)).child(
                        NumberInput::new(&control.input)
                            .small()
                            .h(ui_size(super::chrome::CONTROL))
                            .text_size(ui_size(super::chrome::TEXT))
                            .accessibility_label(label.clone())
                            .suffix(unit),
                    ),
                )
            })
            .when(parameter != Strength, |row| {
                row.child(
                    div()
                        .w(ui_size(if unit.is_empty() { 44. } else { 52. }))
                        .child(
                            super::chrome::field(Input::new(&control.input))
                                .disabled(disabled)
                                .aria_label(label)
                                .when(!unit.is_empty(), |n| n.suffix(unit)),
                        ),
                )
            })
            .into_any_element()
    }
}
