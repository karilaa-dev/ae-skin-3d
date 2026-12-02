use super::*;
use gpui_kit::component::input::NumberInput;
use gpui_kit::component::switch::Switch;
use mcskin_storage::{IconSet, Settings, Theme, Transparency};

const ICON_CHOICES: [(IconSet, &str); 3] = [
    (IconSet::Lucide, "Lucide"),
    (IconSet::Original, "Original"),
    (IconSet::SkinStudio, "Skin Studio"),
];

impl EditorWindow {
    pub(crate) fn settings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.panels.page == Page::Layers {
            self.prepare_scale_inputs(window, cx);
        }
        let mut nav = div().flex().flex_col().gap_1().w(px(133.)).flex_shrink_0();
        for (page, key, label) in [
            (Page::Appearance, "settings", "Appearance"),
            (Page::Canvas, "grid", "Canvas"),
            (Page::Preview, "lighting", "3D preview"),
            (Page::Layers, "skin-layers", "Raised layers"),
            (Page::Library, "library", "Library"),
        ] {
            nav = nav.child(
                Button::new(format!("settings-{key}"))
                    .ghost()
                    .when(self.panels.page == page, |s| s.secondary())
                    .justify_start()
                    .child(self.explorer_icon(key, cx.theme().foreground, 15.))
                    .label(self.app.tr(label))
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
                body = body
                    .child(self.choice(
                        "Theme",
                        &["Light", "Dark"],
                        usize::from(s.theme == Theme::Dark),
                        cx,
                        |s, i| s.theme = if i == 0 { Theme::Light } else { Theme::Dark },
                    ))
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
                        Button::new(format!("lang-{lang}"))
                            .small()
                            .ghost()
                            .when(s.language == lang, |b| b.secondary())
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
                    body = body.child(
                        self.preference_row(
                            name,
                            gpui_kit::component::color_picker::ColorPicker::new(state)
                                .small()
                                .accessibility_label(name),
                            cx,
                        ),
                    );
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
            }
            Page::Preview => {
                body = body
                    .child(self.flag(
                        "Continue camera drag at viewport edges",
                        s.infinite_mouse,
                        cx,
                        |s, v| s.infinite_mouse = v,
                    ))
                    .child(
                        self.flag("Show render statistics", s.render_benchmark, cx, |s, v| {
                            s.render_benchmark = v
                        }),
                    )
                    .child(
                        self.flag("Minecraft lighting", s.minecraft_lighting, cx, |s, v| {
                            s.minecraft_lighting = v
                        }),
                    )
                    .child(self.stepper(
                        "Light level",
                        s.light_level.into(),
                        0,
                        15,
                        1,
                        "",
                        cx,
                        |s, v| s.light_level = v as u8,
                    ))
                    .child(self.stepper(
                        "Lighting angle",
                        s.light_angle.into(),
                        -90,
                        90,
                        5,
                        "°",
                        cx,
                        |s, v| s.light_angle = v as i16,
                    ))
                    .child(
                        self.flag("Light surroundings", s.light_surroundings, cx, |s, v| {
                            s.light_surroundings = v
                        }),
                    )
                    .child(self.flag("Show grass", s.grass, cx, |s, v| s.grass = v))
                    .child(self.flag("Ghost hidden parts", s.ghost, cx, |s, v| s.ghost = v))
                    .child(self.choice(
                        "Transparency",
                        &["Off", "Helmet", "All"],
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
                    .child(self.stepper(
                        "Render resolution",
                        s.preview_resolution.into(),
                        50,
                        200,
                        10,
                        "%",
                        cx,
                        |s, v| s.preview_resolution = v as u16,
                    ))
                    .child(
                        self.choice(
                            "Antialiasing",
                            &["Off", "2×", "4×", "8×"],
                            [0, 2, 4, 8]
                                .iter()
                                .position(|v| *v == s.multisamples)
                                .unwrap_or(0),
                            cx,
                            |s, i| s.multisamples = [0, 2, 4, 8][i],
                        ),
                    );
            }
            Page::Layers => {
                body = body.child(
                    self.flag("Raised outer layer", s.skin_layers_3d, cx, |s, v| {
                        s.skin_layers_3d = v
                    }),
                );
                for scale in SCALES {
                    let input = NumberInput::new(&self.panels.scale_inputs[scale.label])
                        .small()
                        .w(px(116.))
                        .accessibility_label(scale.label);
                    body = body.child(self.preference_row(scale.label, input, cx));
                }
                body = body.child(self.stepper(
                    "Render distance",
                    s.layer_distance.into(),
                    5,
                    40,
                    1,
                    "",
                    cx,
                    |s, v| s.layer_distance = v as u8,
                ));
                let mut parts = div().flex().flex_wrap().gap_2();
                for (i, label) in [
                    "Hat",
                    "Jacket",
                    "Left sleeve",
                    "Right sleeve",
                    "Left trouser",
                    "Right trouser",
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
                body = body.child(self.app.tr("Render in 3D")).child(parts).child(
                    Button::new("restore-preview-quality")
                        .small()
                        .label("Reset layer and quality settings")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let defaults = Settings::default();
                            this.app.settings.layer_parts = defaults.layer_parts;
                            this.app.settings.layer_distance = defaults.layer_distance;
                            this.app.settings.pixel_scale = defaults.pixel_scale;
                            this.app.settings.head_scale = defaults.head_scale;
                            this.app.settings.body_width = defaults.body_width;
                            this.app.settings.preview_resolution = defaults.preview_resolution;
                            this.app.settings.multisamples = defaults.multisamples;
                            this.save_preferences(cx);
                        })),
                );
            }
            Page::Library => {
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
                                .ghost()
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
            .h(px(356.))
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

    fn prepare_canvas_colors(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        use gpui_kit::component::color_picker::{ColorPickerEvent, ColorPickerState};
        for &(name, field) in CANVAS_COLORS {
            let rgba8 = *field(&mut self.app.settings);
            let value = Hsla::from(rgba(u32::from_be_bytes(rgba8)));
            if let Some(picker) = self.panels.color_inputs.get(name) {
                if picker.read(cx).value() != Some(value) {
                    picker.update(cx, |picker, cx| picker.set_value(value, w, cx));
                }
            } else {
                let picker = cx.new(|cx| ColorPickerState::new(w, cx).default_value(value));
                self.panels._subscriptions.push(cx.subscribe(
                    &picker,
                    move |this, _, event: &ColorPickerEvent, cx| {
                        if let ColorPickerEvent::Change(Some(color)) = event {
                            *field(&mut this.app.settings) =
                                u32::from(color.to_rgb()).to_be_bytes();
                            this.save_preferences(cx);
                        }
                    },
                ));
                self.panels.color_inputs.insert(name, picker);
            }
        }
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
            .min_h(px(36.))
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
                Button::new(format!("{label}-{text}"))
                    .small()
                    .when(i == current, |s| s.primary())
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
                .ghost()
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
                        .min_w(px(44.))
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
        label: "Pixel scale",
        max: 1.4,
        read: |s| s.pixel_scale,
        write: |s, v| s.pixel_scale = v,
    },
    Scale {
        label: "Head scale",
        max: 1.25,
        read: |s| s.head_scale,
        write: |s, v| s.head_scale = v,
    },
    Scale {
        label: "Body width",
        max: 1.4,
        read: |s| s.body_width,
        write: |s, v| s.body_width = v,
    },
];

type ColorField = fn(&mut Settings) -> &mut [u8; 4];
const CANVAS_COLORS: &[(&str, ColorField)] = &[
    ("Background color", |s| &mut s.background_color),
    ("Grid color", |s| &mut s.grid_color),
    ("Outline color", |s| &mut s.guide_line_color),
    ("Label color", |s| &mut s.guide_text_color),
];
