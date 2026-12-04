use super::*;
use gpui_kit::component::color_picker::{
    ColorPicker, ColorPickerEvent, ColorPickerState, ColorSelect,
};
use gpui_kit::component::input::NumberInput;
use gpui_kit::component::switch::Switch;
use mcskin_storage::{EditorLayout, IconSet, Settings, Theme, Transparency, UpdateChannel};

fn rgba_bytes(color: Hsla) -> [u8; 4] {
    let rgb = color.to_rgb();
    [rgb.r, rgb.g, rgb.b, rgb.a].map(|c| (c * 255.).round() as u8)
}

const ACCENT_LABEL: &str = "Accent color";

const THEME_CHOICES: [(Theme, &str); 3] = [
    (Theme::Light, "Light"),
    (Theme::Dark, "Dark"),
    (Theme::Gray, "Gray"),
];

const ICON_CHOICES: [(IconSet, &str); 2] =
    [(IconSet::Lucid, "Lucid"), (IconSet::Classic, "Classic")];

const LAYOUT_CHOICES: [(EditorLayout, &str); 2] = [
    (EditorLayout::Toolbars, "Toolbars"),
    (EditorLayout::Floating, "Floating canvas"),
];

const UPDATE_CHANNELS: [UpdateChannel; 3] = [
    UpdateChannel::Stable,
    UpdateChannel::PreRelease,
    UpdateChannel::Nightly,
];

impl EditorWindow {
    pub(crate) fn settings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.panels.page == Page::Layers {
            self.prepare_scale_inputs(window, cx);
        }
        let mut nav = div()
            .flex()
            .flex_col()
            .gap_1()
            .w(ui_size(150.))
            .flex_shrink_0();
        for (page, key, label) in [
            (Page::Appearance, "settings", "Appearance"),
            (Page::Canvas, "grid", "Canvas"),
            (Page::Layers, "skin-layers", "3D skin layers"),
            (Page::Lighting, "lighting", "Lighting"),
            (Page::Library, "library", "Library"),
        ] {
            nav = nav.child(
                crate::ui::choice_button(format!("settings-{key}"), self.panels.page == page)
                    .justify_start()
                    .child(icon(
                        key,
                        IconSet::Lucid,
                        if self.panels.page == page {
                            cx.theme().button_primary_foreground
                        } else {
                            cx.theme().foreground
                        },
                        15.,
                    ))
                    .child(self.app.tr(label))
                    .accessibility_label(self.app.tr(label))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.panels.page = page;
                        cx.notify();
                    })),
            );
        }
        let mut body = div()
            .id("preference-content")
            .overflow_y_scroll()
            .min_w_0()
            .flex()
            .flex_1()
            .flex_col()
            .gap_2()
            .pr_2();
        if self.panels.page == Page::Canvas {
            self.prepare_canvas_colors(window, cx);
        }
        let s = &self.app.settings;
        match self.panels.page {
            Page::Appearance => {
                let accent_row = self.accent_color_row(window, cx);
                let s = &self.app.settings;
                body = body
                    .child(
                        self.choice(
                            "Theme",
                            &THEME_CHOICES.map(|(_, label)| label),
                            THEME_CHOICES
                                .iter()
                                .position(|(theme, _)| *theme == s.theme)
                                .unwrap_or_default(),
                            cx,
                            |s, i| s.theme = THEME_CHOICES[i].0,
                        ),
                    )
                    .child(accent_row)
                    .child(
                        self.choice(
                            "Editor layout",
                            &LAYOUT_CHOICES.map(|(_, label)| label),
                            LAYOUT_CHOICES
                                .iter()
                                .position(|(layout, _)| *layout == s.layout)
                                .unwrap_or_default(),
                            cx,
                            |s, i| s.layout = LAYOUT_CHOICES[i].0,
                        ),
                    )
                    .child(
                        self.choice(
                            "Icons",
                            &ICON_CHOICES.map(|(_, label)| label),
                            ICON_CHOICES
                                .iter()
                                .position(|(set, _)| *set == s.icons)
                                .unwrap_or_default(),
                            cx,
                            |s, i| s.icons = ICON_CHOICES[i].0,
                        ),
                    );
                let mut languages = div().flex().flex_wrap().gap_1();
                for lang in self.app.languages.names() {
                    languages = languages.child(
                        crate::ui::choice_button(format!("lang-{lang}"), s.language == lang)
                            .small()
                            .label(lang.clone())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let r = this.app.language(&lang);
                                this.report(r);
                                this.changed(cx);
                            })),
                    );
                }
                body = body
                    .child(self.preference_row("Language", languages, cx))
                    .child(
                        self.choice(
                            "Update channel",
                            &UPDATE_CHANNELS.map(UpdateChannel::label),
                            UPDATE_CHANNELS
                                .iter()
                                .position(|channel| *channel == s.update_channel())
                                .expect("each update channel has a choice"),
                            cx,
                            |s, i| s.update_channel = Some(UPDATE_CHANNELS[i]),
                        ),
                    )
                    .child(
                        self.flag("Check for updates at startup", s.auto_update, cx, |s, v| {
                            s.auto_update = v
                        }),
                    )
                    .child(
                        Button::new("custom-shortcuts")
                            .label("Keyboard shortcuts…")
                            .on_click(cx.listener(|this, _, w, cx| this.open_shortcuts(w, cx))),
                    );
            }
            Page::Canvas => {
                body = body
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.app.tr("Color and texture guides")),
                    )
                    .child(self.choice(
                        "Color picker",
                        &["Square", "Wheel"],
                        usize::from(!s.square_color_picker),
                        cx,
                        |s, i| s.square_color_picker = i == 0,
                    ))
                    .child(self.flag("Pixel grid", s.grid, cx, |s, v| s.grid = v))
                    .child(self.flag("Checkerboard", s.checkerboard, cx, |s, v| {
                        s.checkerboard = v
                    }))
                    .child(self.flag("Texture overlay", s.texture_overlay, cx, |s, v| {
                        s.texture_overlay = v
                    }));
                for (name, state) in CANVAS_COLORS.iter().filter_map(|(name, _)| {
                    self.panels
                        .color_inputs
                        .get(name)
                        .map(|state| (*name, state))
                }) {
                    body = body.child(self.preference_row(
                        name,
                        ColorPicker::new(state).small().accessibility_label(name),
                        cx,
                    ));
                }
                body = body
                    .child(self.stepper(
                        "Outline thickness",
                        s.guide_line_size.into(),
                        1,
                        16,
                        1,
                        " px",
                        cx,
                        |s, v| s.guide_line_size = v as u8,
                    ))
                    .child(self.stepper(
                        "Label size",
                        s.guide_text_size.into(),
                        1,
                        16,
                        1,
                        "×",
                        cx,
                        |s, v| s.guide_text_size = v as u8,
                    ))
                    .child(self.stepper(
                        "Grid opacity",
                        s.grid_color[3].into(),
                        0,
                        255,
                        1,
                        "",
                        cx,
                        |s, v| s.grid_color[3] = v as u8,
                    ));
                body = body
                    .child(
                        div()
                            .mt_2()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.app.tr("3D viewport")),
                    )
                    .child(
                        self.flag("Show grass beneath the model", s.grass, cx, |s, enabled| {
                            s.grass = enabled
                        }),
                    )
                    .child(self.flag(
                        "Show hidden parts translucently",
                        s.ghost,
                        cx,
                        |s, enabled| s.ghost = enabled,
                    ))
                    .child(self.choice(
                        "Texture transparency",
                        &["Off", "Model default", "All parts"],
                        match s.transparency {
                            Transparency::Off => 0,
                            Transparency::Helmet => 1,
                            Transparency::All => 2,
                        },
                        cx,
                        |s, i| {
                            s.transparency =
                                [Transparency::Off, Transparency::Helmet, Transparency::All][i]
                        },
                    ))
                    .child(self.choice(
                        "First-person hand",
                        &["Right", "Left"],
                        usize::from(s.first_person_left_hand),
                        cx,
                        |s, i| s.first_person_left_hand = i == 1,
                    ))
                    .child(self.flag(
                        "Continue camera drag at viewport edges",
                        s.infinite_mouse,
                        cx,
                        |s, enabled| s.infinite_mouse = enabled,
                    ))
                    .child(self.preference_row(
                        "3D render resolution",
                        self.render_resolution_control(cx),
                        cx,
                    ))
                    .child(self.flag(
                        "Show render statistics",
                        s.render_benchmark,
                        cx,
                        |s, enabled| s.render_benchmark = enabled,
                    ));
            }
            Page::Lighting => {
                body = body.child(self.flag(
                    "Minecraft lighting",
                    s.minecraft_lighting,
                    cx,
                    |s, enabled| s.minecraft_lighting = enabled,
                ));
                if s.minecraft_lighting {
                    body = body
                        .child(self.stepper(
                            "Light level",
                            s.light_level.into(),
                            0,
                            15,
                            1,
                            "",
                            cx,
                            |s, level| s.light_level = level as u8,
                        ))
                        .child(self.flag(
                            "Apply light level to the sky and grass",
                            s.light_surroundings,
                            cx,
                            |s, enabled| s.light_surroundings = enabled,
                        ))
                        .when(
                            s.view_mode == mcskin_storage::ViewMode::FirstPerson,
                            |body| {
                                body.child(self.stepper(
                                    "First-person light angle",
                                    s.light_angle.into(),
                                    -90,
                                    90,
                                    5,
                                    "°",
                                    cx,
                                    |s, angle| s.light_angle = angle as i16,
                                ))
                            },
                        );
                }
            }
            Page::Layers => {
                body = body.child(self.flag(
                    "Render outer skin layers in 3D",
                    s.skin_layers_3d,
                    cx,
                    |s, v| s.skin_layers_3d = v,
                ));
                for scale in SCALES {
                    let input = NumberInput::new(&self.panels.scale_inputs[scale.label])
                        .small()
                        .w(ui_size(116.))
                        .accessibility_label(scale.label);
                    body = body.child(self.preference_row(scale.label, input, cx));
                }
                let mut parts = div().flex().flex_wrap().gap_2();
                for (i, label) in [
                    "Hat",
                    "Jacket",
                    "Left sleeve",
                    "Right sleeve",
                    "Left trouser leg",
                    "Right trouser leg",
                ]
                .into_iter()
                .enumerate()
                {
                    let enabled = s.layer_parts & (1 << i) != 0;
                    parts = parts.child(
                        Switch::new(label)
                            .small()
                            .label(label)
                            .checked(enabled)
                            .on_change(cx.listener(move |this, enabled, _, cx| {
                                if *enabled {
                                    this.app.settings.layer_parts |= 1 << i;
                                } else {
                                    this.app.settings.layer_parts &= !(1 << i);
                                }
                                this.save_preferences(cx);
                            })),
                    );
                }
                body = body.child(self.app.tr("Raised parts")).child(parts).child(
                    Button::new("restore-layer-settings")
                        .small()
                        .label(self.app.tr("Reset part selection and scales"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let defaults = Settings::default();
                            this.app.settings.layer_parts = defaults.layer_parts;
                            this.app.settings.pixel_scale = defaults.pixel_scale;
                            this.app.settings.head_scale = defaults.head_scale;
                            this.app.settings.body_width = defaults.body_width;
                            this.save_preferences(cx);
                        })),
                );
            }
            Page::Library => {
                let label = "Preview skins on single click";
                body = body.child(
                    self.preference_row(
                        label,
                        Switch::new("preview-skin-tabs")
                            .small()
                            .checked(s.preview_skin_tabs)
                            .accessibility_label(self.app.tr(label))
                            .on_change(cx.listener(|this, enabled, _, cx| {
                                this.app.set_preview_tabs(*enabled);
                                this.save_preferences(cx);
                            })),
                        cx,
                    ),
                );
                body = body.child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Skin folders"),
                );
                for path in &self.app.library {
                    let p = path.clone();
                    let name = p.display().to_string();
                    let row = div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_1()
                        .child(div().min_w_0().flex_1().child(name.clone()))
                        .child(
                            Button::new(format!("remove-{name}"))
                                .small()
                                .tooltip("Remove this folder from the explorer")
                                .label("Remove")
                                .disabled(self.app.library.len() == 1)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let r = this.app.remove_root(&p);
                                    this.report(r);
                                    this.changed(cx);
                                })),
                        );
                    body = body.child(row);
                }
                body = body
                    .child(
                        Button::new("add-library")
                            .label("Add skin folder…")
                            .on_click(
                                cx.listener(|this, _, _, cx| this.pick_library_paths(None, cx)),
                            ),
                    )
                    .child(
                        Button::new("legacy-install")
                            .label("Import MCSkin3D installation…")
                            .on_click(cx.listener(|this, _, _, cx| this.select_legacy_install(cx))),
                    );
            }
        }
        div()
            .flex()
            .gap_3()
            .min_h_0()
            .h(ui_size(356.))
            .max_h(relative(0.8))
            .child(nav)
            .child(body)
            .into_any_element()
    }

    fn select_legacy_install(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose the folder containing settings.ini".into()),
        });
        cx.spawn(async move |this, cx| {
            let result: anyhow::Result<Option<Vec<PathBuf>>> = async { Ok(picker.await??) }.await;
            let _ = this.update(cx, |this, cx| {
                let import = result.and_then(|selection| {
                    if let Some(path) = selection.and_then(|paths| paths.into_iter().next()) {
                        this.app.import_installation(&path)?;
                        this.panels
                            .expanded
                            .extend(this.app.library.iter().cloned());
                    }
                    Ok(())
                });
                this.panels.dialog_error =
                    import.err().map(|e| format!("{e:#}")).unwrap_or_default();
                this.changed(cx);
            });
        })
        .detach();
    }
    fn prepare_scale_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for scale in SCALES {
            let value = (scale.read)(&self.app.settings);
            if let Some(input) = self.panels.scale_inputs.get(scale.label) {
                let state = input.read(cx);
                if !state.focus_handle(cx).is_focused(window)
                    && state.value().parse::<f32>().ok() != Some(value)
                {
                    input.update(cx, |s, cx| s.set_value(format!("{value:.3}"), window, cx));
                }
            } else {
                let input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .default_value(format!("{value:.3}"))
                        .step(0.001)
                        .min(1.001)
                        .max(f64::from(scale.max))
                });
                let subscription =
                    cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                        if !matches!(event, InputEvent::Change | InputEvent::Blur) {
                            return;
                        }
                        if let Ok(v) = input.read(cx).value().parse::<f32>()
                            && (1.001..=scale.max).contains(&v)
                            && (scale.read)(&this.app.settings) != v
                        {
                            (scale.write)(&mut this.app.settings, v);
                            this.save_preferences(cx);
                        }
                    });
                self.panels._subscriptions.push(subscription);
                self.panels.scale_inputs.insert(scale.label, input);
            }
        }
    }

    fn save_preferences(&mut self, cx: &mut Context<Self>) {
        let r = self.app.persist_settings();
        self.panels.dialog_error = r.err().map(|e| e.to_string()).unwrap_or_default();
        self.changed(cx);
    }

    fn accent_color_row(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let accent = self
            .app
            .settings
            .accent_color
            .map(|color| Hsla::from(rgba(u32::from_be_bytes(color))));
        let picker =
            self.setting_color_input(ACCENT_LABEL, accent, window, cx, |settings, color| {
                settings.accent_color = color.map(rgba_bytes);
            });
        let (reset_label, reset_description) = if self.app.settings.theme == Theme::Gray {
            ("Default", "Use default accent")
        } else {
            ("Neutral", "Use neutral accent")
        };
        let controls = div()
            .flex()
            .items_center()
            .flex_wrap()
            .justify_end()
            .gap_1()
            .child(
                crate::ui::choice_button("neutral-accent", accent.is_none())
                    .small()
                    .label(self.app.tr(reset_label))
                    .accessibility_label(self.app.tr(reset_description))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.app.settings.accent_color = None;
                        this.save_preferences(cx);
                    })),
            )
            .child(
                div().w(ui_size(166.)).max_w_full().child(
                    ColorSelect::new(&picker)
                        .small()
                        .placeholder(self.app.tr("Choose color…"))
                        .accessibility_label(self.app.tr("Choose accent color")),
                ),
            );
        self.preference_row(ACCENT_LABEL, controls, cx)
    }

    fn prepare_canvas_colors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for &(name, field) in CANVAS_COLORS {
            let value = Hsla::from(rgba(u32::from_be_bytes(*field(&mut self.app.settings))));
            self.setting_color_input(name, Some(value), window, cx, move |settings, color| {
                if let Some(color) = color {
                    *field(settings) = rgba_bytes(color);
                }
            });
        }
    }

    fn setting_color_input(
        &mut self,
        name: &'static str,
        value: Option<Hsla>,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl Fn(&mut Settings, Option<Hsla>) + 'static,
    ) -> Entity<ColorPickerState> {
        if let Some(picker) = self.panels.color_inputs.get(name) {
            // Keep the picker's precise hue and saturation while its stored bytes agree.
            if picker.read(cx).value().map(rgba_bytes) != value.map(rgba_bytes) {
                picker.update(cx, |picker, cx| match value {
                    Some(value) => picker.set_value(value, window, cx),
                    None => picker.clear_value(window, cx),
                });
            }
            return picker.clone();
        }
        let picker = cx.new(|cx| {
            let picker = ColorPickerState::new(window, cx);
            match value {
                Some(color) => picker.default_value(color),
                None => picker,
            }
        });
        self.panels._subscriptions.push(cx.subscribe(
            &picker,
            move |this, _, event: &ColorPickerEvent, cx| {
                let ColorPickerEvent::Change(color) = event;
                change(&mut this.app.settings, *color);
                this.save_preferences(cx);
            },
        ));
        self.panels.color_inputs.insert(name, picker.clone());
        picker
    }

    fn preference_row(
        &self,
        label: &str,
        control: impl IntoElement,
        cx: &Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .min_h(ui_size(36.))
            .border_b_1()
            .border_color(cx.theme().border)
            .child(div().flex_1().min_w_0().child(self.app.tr(label)))
            .child(control)
            .into_any_element()
    }

    fn choice(
        &self,
        label: &'static str,
        options: &[&'static str],
        current: usize,
        cx: &Context<Self>,
        change: fn(&mut Settings, usize),
    ) -> AnyElement {
        let mut buttons = div().flex().flex_wrap().justify_end().min_w_0().gap_1();
        for (i, &text) in options.iter().enumerate() {
            buttons = buttons.child(
                crate::ui::choice_button(format!("{label}-{text}"), i == current)
                    .small()
                    .label(self.app.tr(text))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        change(&mut this.app.settings, i);
                        this.save_preferences(cx);
                    })),
            );
        }
        self.preference_row(label, buttons, cx)
    }

    fn flag(
        &self,
        label: &'static str,
        value: bool,
        cx: &Context<Self>,
        change: fn(&mut Settings, bool),
    ) -> AnyElement {
        let switch = Switch::new(label)
            .small()
            .checked(value)
            .accessibility_label(self.app.tr(label))
            .on_change(cx.listener(move |this, v, _, cx| {
                change(&mut this.app.settings, *v);
                this.save_preferences(cx);
            }));
        self.preference_row(label, switch, cx)
    }

    #[allow(clippy::too_many_arguments)]
    fn stepper(
        &self,
        label: &'static str,
        value: i32,
        min: i32,
        max: i32,
        step: i32,
        unit: &str,
        cx: &Context<Self>,
        change: fn(&mut Settings, i32),
    ) -> AnyElement {
        let button = |add: bool| {
            let delta = if add { step } else { -step };
            let name = if add { "Increase" } else { "Decrease" };
            Button::new(format!("{name}-{label}"))
                .small()
                .label(if add { "+" } else { "−" })
                .tooltip(format!("{name} {label}"))
                .disabled((add && value >= max) || (!add && value <= min))
                .on_click(cx.listener(move |this, _, _, cx| {
                    change(&mut this.app.settings, (value + delta).clamp(min, max));
                    this.save_preferences(cx);
                }))
        };
        self.preference_row(
            label,
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(button(false))
                .child(
                    div()
                        .min_w(ui_size(44.))
                        .text_center()
                        .child(format!("{value}{unit}")),
                )
                .child(button(true)),
            cx,
        )
    }
}

struct Scale {
    label: &'static str,
    max: f32,
    read: fn(&Settings) -> f32,
    write: fn(&mut Settings, f32),
}
const SCALES: &[Scale] = &[
    Scale {
        label: "Jacket depth and limb thickness",
        max: 1.4,
        read: |s| s.pixel_scale,
        write: |s, v| s.pixel_scale = v,
    },
    Scale {
        label: "Hat scale",
        max: 1.25,
        read: |s| s.head_scale,
        write: |s, v| s.head_scale = v,
    },
    Scale {
        label: "Jacket width",
        max: 1.4,
        read: |s| s.body_width,
        write: |s, v| s.body_width = v,
    },
];

type ColorField = fn(&mut Settings) -> &mut [u8; 4];
const CANVAS_COLORS: &[(&str, ColorField)] = &[
    ("Background color", |s| &mut s.background_color),
    ("Checkerboard color 1", |s| &mut s.checkerboard_colors[0]),
    ("Checkerboard color 2", |s| &mut s.checkerboard_colors[1]),
    ("Grid color", |s| &mut s.grid_color),
    ("Outline color", |s| &mut s.guide_line_color),
    ("Label color", |s| &mut s.guide_text_color),
];
