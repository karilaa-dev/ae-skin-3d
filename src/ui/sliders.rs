use super::{chrome, *};
use gpui_kit::component::{
    input::{InputEvent, InputState},
    slider::{SliderEvent, SliderState},
};
use mcskin_editor::Tool;
use mcskin_storage::Settings;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Parameter {
    Brightness,
    Spread,
    Strength,
    Threshold,
    RenderResolution,
    OutlineThickness,
    LabelSize,
    GridOpacity,
    SettingsBrightness,
    SceneTime,
    QuickSceneTime,
    FirstPersonFov,
    SettingsFov,
}

use Parameter::*;
const PARAMETERS: [Parameter; 13] = [
    Brightness,
    Spread,
    Strength,
    Threshold,
    RenderResolution,
    OutlineThickness,
    LabelSize,
    GridOpacity,
    SettingsBrightness,
    SceneTime,
    QuickSceneTime,
    FirstPersonFov,
    SettingsFov,
];
pub(super) const DEFAULT_SPREAD: f32 = 0.;
pub(super) const TIME_PRESETS: [(&str, u16); 4] = [
    ("Day", 0),
    ("Noon", 6_000),
    ("Night", 13_000),
    ("Midnight", 18_000),
];
/// Unzoomed pixel budget inside every parameter `number_input` (fits `110°`, `200%`, `16px`, `255`).
pub(crate) const PARAMETER_TEXT_W: f32 = 48.;
/// Unzoomed width of a bare slider + editable number input (`116 + 6 + 104`).
pub(super) const PARAMETER_CONTROL_W: f32 = chrome::SLIDER_WIDTH
    + 6.
    + chrome::NUMBER_STEP_W * 2.
    + PARAMETER_TEXT_W
    + chrome::NUMBER_INPUT_CHROME_PX;

impl Parameter {
    fn label(self) -> &'static str {
        match self {
            Brightness => "Brightness",
            Spread => "Spread",
            Strength => "Strength",
            Threshold => "Threshold",
            RenderResolution => "3D render resolution",
            OutlineThickness => "Outline thickness",
            LabelSize => "Label size",
            GridOpacity => "Grid opacity",
            SettingsBrightness => "Light level",
            SceneTime | QuickSceneTime => "Time of day (ticks)",
            FirstPersonFov | SettingsFov => "First-person field of view",
        }
    }

    fn range(self) -> (i16, i16) {
        match self {
            Brightness | SettingsBrightness => (0, 15),
            RenderResolution => (50, 200),
            OutlineThickness | LabelSize => (1, 16),
            GridOpacity => (0, 255),
            Spread | Strength | Threshold => (0, 100),
            SceneTime | QuickSceneTime => (0, 23_999),
            FirstPersonFov | SettingsFov => (30, 110),
        }
    }

    fn unit(self) -> &'static str {
        match self {
            Brightness | SettingsBrightness | GridOpacity | SceneTime | QuickSceneTime => "",
            FirstPersonFov | SettingsFov => "°",
            OutlineThickness => "px",
            LabelSize => "×",
            Spread | Strength | Threshold | RenderResolution => "%",
        }
    }

    fn value(self, settings: &Settings, tool: Tool, spread: f32) -> i16 {
        let fraction = match self {
            Brightness | SettingsBrightness => return settings.light_level.into(),
            FirstPersonFov | SettingsFov => return settings.first_person_fov.into(),
            SceneTime | QuickSceneTime => return settings.scene_time as i16,
            RenderResolution => return settings.preview_resolution as i16,
            OutlineThickness => return settings.guide_line_size.into(),
            LabelSize => return settings.guide_text_size.into(),
            GridOpacity => return settings.grid_color[3].into(),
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

fn parse_value(raw: &str) -> Option<i32> {
    raw.trim()
        .trim_end_matches("px")
        .trim_end_matches(['%', '°', '×'])
        .trim()
        .parse()
        .ok()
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
                    editor.set_parameter(parameter, value.end().round() as i16);
                    editor.notify_parameter(parameter, false, cx);
                }
                SliderEvent::Release(_) if parameter != Spread => {
                    editor.notify_parameter(parameter, true, cx);
                }
                _ => {}
            })
            .detach();
            let input = cx.new(|cx| {
                InputState::new(w, cx)
                    .step(1.)
                    .min(f64::from(min))
                    .max(f64::from(max))
            });
            cx.subscribe_in(
                &input,
                w,
                move |editor, input, event: &InputEvent, w, cx| match event {
                    // Commit clamped while typing: GPUI renders the new focus, which
                    // resyncs this field, before it delivers `Blur`.
                    InputEvent::Change => {
                        let raw = input.read(cx).value();
                        if let Some(value) = parse_value(&raw) {
                            let value = value.clamp(i32::from(min), i32::from(max)) as i16;
                            if editor.parameter_value(parameter) != value {
                                editor.commit_parameter(parameter, value, cx);
                            }
                        }
                        // The unit follows the typed text, valid or not.
                        cx.notify();
                    }
                    InputEvent::Blur => cx.notify(),
                    InputEvent::PressEnter { .. } => {
                        let raw = input.read(cx).value();
                        if let Some(value) = parse_value(&raw) {
                            editor.commit_parameter(
                                parameter,
                                value.clamp(i32::from(min), i32::from(max)) as i16,
                                cx,
                            );
                        } else {
                            editor.input_error("Enter a whole number");
                        }
                        if editor.panels.modal_open() {
                            editor.panels.focus_modal(w, cx);
                        } else {
                            editor.focus.focus(w, cx);
                        }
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
    fn parameter_value(&self, parameter: Parameter) -> i16 {
        if parameter == SceneTime
            && let Some(id) = &self.panels.scene_settings_target
        {
            return self.app.settings.scene_options(id).time as i16;
        }
        parameter.value(&self.app.settings, self.options.tool, self.spread)
    }

    pub(super) fn sync_parameters(&self, w: &mut Window, cx: &mut Context<Self>) {
        for (parameter, control) in PARAMETERS.iter().zip(&self.parameter_controls.0) {
            let ParameterControl { slider, input, .. } = control;
            let value = self.parameter_value(*parameter);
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
            Brightness | SettingsBrightness => s.light_level = value as u8,
            FirstPersonFov | SettingsFov => s.first_person_fov = value as u8,
            SceneTime => {
                if s.minecraft_lighting
                    && let Some(id) = &self.panels.scene_settings_target
                    && id.kind().has_time()
                {
                    let mut options = s.scene_options(id);
                    options.time = value as u16;
                    s.set_scene_options(id, options);
                }
            }
            QuickSceneTime => {
                if s.scene_time_visible() {
                    s.scene_time = value as u16;
                }
            }
            RenderResolution => s.preview_resolution = value as u16,
            OutlineThickness => s.guide_line_size = value as u8,
            LabelSize => s.guide_text_size = value as u8,
            GridOpacity => s.grid_color[3] = value as u8,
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

    fn notify_parameter(&mut self, parameter: Parameter, persist: bool, cx: &mut Context<Self>) {
        let inactive_scene = parameter == SceneTime
            && self.panels.scene_settings_target.as_ref()
                != Some(&self.app.settings.active_scene());
        let ui_only = inactive_scene
            || matches!(parameter, Strength | Threshold) && !self.viewport.has_hover();
        match (persist && parameter != Spread, ui_only) {
            (true, true) => self.persist_ui(cx),
            (true, false) => self.persist(cx),
            (false, true) => self.ui_changed(cx),
            (false, false) => self.changed(cx),
        }
    }

    fn commit_parameter(&mut self, parameter: Parameter, value: i16, cx: &mut Context<Self>) {
        self.set_parameter(parameter, value);
        self.notify_parameter(parameter, true, cx);
    }

    /// Restore a parameter's default, from a double-click on its slider or its value.
    /// Focus leaves the field first, so it shows the restored value at once.
    fn reset_parameter(&mut self, parameter: Parameter, w: &mut Window, cx: &mut Context<Self>) {
        let default = parameter.value(&Settings::default(), self.options.tool, DEFAULT_SPREAD);
        if self.panels.modal_open() {
            self.panels.focus_modal(w, cx);
        } else {
            self.focus.focus(w, cx);
        }
        self.commit_parameter(parameter, default, cx);
    }

    fn slider_label(&self, parameter: Parameter) -> Div {
        div()
            .flex_shrink_0()
            .whitespace_nowrap()
            .child(self.app.tr(parameter.label()))
    }

    pub(crate) fn scene_time_control(&self, w: &Window, cx: &Context<Self>) -> AnyElement {
        self.time_control(SceneTime, w, cx)
    }

    pub(super) fn quick_scene_time_control(&self, w: &Window, cx: &Context<Self>) -> AnyElement {
        self.time_control(QuickSceneTime, w, cx)
    }

    fn time_control(&self, parameter: Parameter, w: &Window, cx: &Context<Self>) -> AnyElement {
        div()
            .when(parameter == SceneTime, |clock| clock.w_full())
            .when(parameter == QuickSceneTime, |clock| {
                clock.w(ui_size(PARAMETER_CONTROL_W))
            })
            .flex()
            .flex_col()
            .gap_1p5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(self.app.tr(parameter.label()))
                    .child(clock_time(self.parameter_value(parameter) as u16)),
            )
            .child(self.slider(parameter, false, w, cx))
            .child(self.time_presets(parameter, cx))
            .into_any_element()
    }

    pub(super) fn time_presets(&self, parameter: Parameter, cx: &Context<Self>) -> Div {
        let id = match parameter {
            SceneTime => "scene-time-preset",
            QuickSceneTime => "lighting-time-preset",
            _ => unreachable!("time presets are only used on scene clocks"),
        };
        let current = self.parameter_value(parameter) as u16;
        chrome::segmented(true, cx)
            .w_full()
            .children(
                TIME_PRESETS
                    .iter()
                    .enumerate()
                    .map(|(index, &(label, ticks))| {
                        let label = SharedString::from(self.app.tr(label));
                        chrome::segment((id, index), current == ticks, false, true, cx)
                            .flex_grow(1.)
                            .flex_shrink(1.)
                            .min_w_0()
                            .justify_center()
                            .px(ui_size(2.))
                            .accessibility_label(label.clone())
                            .child(div().truncate().child(label))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.commit_parameter(parameter, ticks as i16, cx)
                            }))
                    }),
            )
    }

    pub(super) fn slider(
        &self,
        parameter: Parameter,
        label: bool,
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let row = div().when(label, |row| row.child(self.slider_label(parameter)));
        self.slider_fields(parameter, row, w, cx)
    }

    pub(super) fn aligned_slider(
        &self,
        parameter: Parameter,
        label_width: f32,
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.slider_fields(
            parameter,
            div().child(
                self.slider_label(parameter)
                    .w(ui_size(label_width))
                    .truncate(),
            ),
            w,
            cx,
        )
    }

    pub(super) fn parameter_with_icon(
        &self,
        parameter: Parameter,
        key: &'static str,
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let row = div().child(
            div()
                .id((parameter.label(), 1usize))
                .flex()
                .items_center()
                .tooltip(chrome::tip(self.app.tr(parameter.label()).into()))
                .child(self.glyph(key, cx.theme().foreground, chrome::LABEL_ICON)),
        );
        self.slider_fields(parameter, row, w, cx)
    }

    pub(crate) fn parameter_control(
        &self,
        parameter: Parameter,
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        // Settings rows wrap the number field below the slider when both cannot fit.
        self.slider_fields(parameter, div().flex_wrap().justify_end(), w, cx)
    }

    fn slider_fields(
        &self,
        parameter: Parameter,
        row: Div,
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let control = &self.parameter_controls.0[parameter as usize];
        let label = SharedString::from(self.app.tr(parameter.label()));
        let unit = parameter.unit();
        let (min, max) = parameter.range();
        let value = self.parameter_value(parameter);
        let disabled = matches!(parameter, Brightness | SettingsBrightness)
            && (!self.app.settings.minecraft_lighting || self.app.settings.scene_lighting_locked());
        let track_focus = control.track_focus.clone();
        let editor = cx.weak_entity();
        row.flex()
            .min_w_0()
            .items_center()
            .gap_1p5()
            .when(disabled, |row| row.opacity(chrome::DISABLED_OPACITY))
            .child(
                div()
                    .id(parameter.label())
                    .flex()
                    .when(parameter == SceneTime, |track| track.flex_1().min_w_0())
                    .when(!disabled, |track| {
                        track
                            .tooltip(chrome::tip(self.app.tr(chrome::RESET_HINT).into()))
                            .capture_any_mouse_down(cx.listener(
                                move |this, e: &MouseDownEvent, w, cx| {
                                    if e.button != MouseButton::Left {
                                        return;
                                    }
                                    if e.click_count == 2 {
                                        this.reset_parameter(parameter, w, cx);
                                        w.prevent_default();
                                        cx.stop_propagation();
                                    } else if !track_focus.is_focused(w) {
                                        // Blur the text input so dragging updates it live.
                                        track_focus.focus(w, cx);
                                    }
                                },
                            ))
                    })
                    .child(
                        chrome::slider(
                            &control.slider,
                            &control.track_focus,
                            label.clone(),
                            disabled,
                            w,
                            cx,
                        )
                        .when(parameter == SceneTime, |slider| slider.w_full()),
                    ),
            )
            .child(chrome::number_input(
                &control.input,
                chrome::NumberField {
                    label,
                    unit,
                    text_width: Some(PARAMETER_TEXT_W),
                    limits: (value <= min, value >= max),
                    disabled,
                    dense: false,
                    reset_hint: self.app.tr(chrome::RESET_HINT).into(),
                },
                move |w, cx| {
                    let _ = editor.update(cx, |this, cx| this.reset_parameter(parameter, w, cx));
                },
                None,
                w,
                cx,
            ))
            .into_any_element()
    }
}

/// Minecraft's day begins at 06:00 and advances one hour per 1,000 ticks.
pub(super) fn clock_time(ticks: u16) -> String {
    let minutes = (u32::from(ticks) * 60 / 1_000 + 6 * 60) % (24 * 60);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

#[cfg(test)]
mod tests {
    use super::{PARAMETER_TEXT_W, PARAMETERS, parse_value};
    use crate::ui::chrome;
    use gpui_kit::px;

    #[test]
    fn clock_matches_minecraft_time() {
        assert_eq!(super::TIME_PRESETS[0], ("Day", 0));
        for (ticks, clock) in [
            (0, "06:00"),
            (6_000, "12:00"),
            (12_500, "18:30"),
            (17_999, "23:59"),
            (18_000, "00:00"),
            (23_999, "05:59"),
        ] {
            assert_eq!(super::clock_time(ticks), clock);
        }
    }

    #[test]
    fn parse_value_strips_units_and_whitespace() {
        assert_eq!(parse_value("15"), Some(15));
        assert_eq!(parse_value(" -90° "), Some(-90));
        assert_eq!(parse_value("200%"), Some(200));
        assert_eq!(parse_value("16 px"), Some(16));
        assert_eq!(parse_value("4×"), Some(4));
        assert_eq!(parse_value(""), None);
        assert_eq!(parse_value("abc"), None);
    }

    #[test]
    fn parameter_number_inputs_fit_widest_values_at_every_zoom() {
        for zoom in [75u16, 90, 100, 110, 125, 150, 175, 200] {
            let rem = px(16. * f32::from(zoom) / 100.);
            let total = chrome::number_input_width(PARAMETER_TEXT_W, rem);
            let buttons = crate::ui::ui_size(chrome::NUMBER_STEP_W * 2.).to_pixels(rem);
            let inner = f32::from(total - buttons - px(chrome::NUMBER_INPUT_CHROME_PX));
            let char_w = f32::from(crate::ui::ui_size(chrome::TEXT).to_pixels(rem)) * 0.6;
            for param in PARAMETERS {
                let (min, max) = param.range();
                let unit = param.unit();
                let suffix_pad = if unit.is_empty() {
                    0.
                } else {
                    f32::from(crate::ui::ui_size(4.).to_pixels(rem))
                };
                let chars = min.to_string().len().max(max.to_string().len()) + unit.chars().count();
                let needed = chars as f32 * char_w + suffix_pad;
                assert!(
                    inner >= needed + 4.,
                    "{:?} at {zoom}%: inner {inner:.1}px < needed {needed:.1}px",
                    param.label()
                );
            }
        }
    }
}
