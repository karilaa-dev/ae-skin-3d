use super::*;
use crate::ui::Parameter;
use gpui_kit::component::color_picker::{
    ColorPicker, ColorPickerEvent, ColorPickerState, ColorSelect,
};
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
            (Page::Mods, "controls", "Mods"),
            (Page::Layers, "skin-layers", "3D skin layers"),
            (Page::Lighting, "lighting", "Lighting"),
            (Page::Library, "library", "Library"),
        ] {
            if page == Page::Layers && !self.app.settings.skin_layers_mod {
                continue;
            }
            let active = self.panels.page == page;
            nav = nav.child(
                chrome::button(
                    format!("settings-{key}"),
                    chrome::Look::Ghost,
                    active,
                    false,
                    cx,
                )
                .w_full()
                .justify_start()
                .when(active, |b| b.font_weight(FontWeight::MEDIUM))
                .child(icon(
                    key,
                    IconSet::Lucid,
                    cx.theme().foreground,
                    chrome::LABEL_ICON,
                ))
                .child(self.app.tr(label))
                .accessibility_label(self.app.tr(label))
                .aria_toggled(chrome::toggled(active))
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
                    .child(self.choice_of("Theme", THEME_CHOICES, s.theme, cx, |s, v| s.theme = v))
                    .child(accent_row)
                    .child(
                        self.choice_of("Editor layout", LAYOUT_CHOICES, s.layout, cx, |s, v| {
                            s.layout = v
                        }),
                    )
                    .child(self.choice_of("Icons", ICON_CHOICES, s.icons, cx, |s, v| s.icons = v));
                let mut languages = chrome::segmented(true, cx)
                    .flex_wrap()
                    .flex_shrink(1.)
                    .min_w_0()
                    .h_auto()
                    .min_h(ui_size(chrome::CONTROL));
                for (i, lang) in self.app.languages.names().into_iter().enumerate() {
                    let selected = s.language == lang;
                    languages = languages.child(
                        chrome::segment(("language", i), selected, false, true, cx)
                            .accessibility_label(lang.clone())
                            .child(lang.clone())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let r = this.app.language(&lang);
                                this.report(r);
                                this.changed(cx);
                            })),
                    );
                }
                body = body
                    .child(self.preference_row("Language", languages, cx))
                    .child(self.choice_of(
                        "Update channel",
                        UPDATE_CHANNELS.map(|c| (c, c.label())),
                        s.update_channel(),
                        cx,
                        |s, v| s.update_channel = Some(v),
                    ))
                    .child(
                        self.flag("Check for updates at startup", s.auto_update, cx, |s, v| {
                            s.auto_update = v
                        }),
                    )
                    .child(
                        self.preference_row(
                            "Keyboard shortcuts",
                            chrome::text_button(
                                "custom-shortcuts",
                                chrome::Look::Outline,
                                self.app.tr("Customize…"),
                                false,
                                cx,
                            )
                            .on_click(cx.listener(|this, _, w, cx| this.open_shortcuts(w, cx))),
                            cx,
                        ),
                    );
            }
            Page::Canvas => {
                body = body
                    .child(chrome::section_title(
                        self.app.tr("Color and texture guides"),
                    ))
                    .child(self.choice_of(
                        "Color picker",
                        [(true, "Square"), (false, "Wheel")],
                        s.square_color_picker,
                        cx,
                        |s, v| s.square_color_picker = v,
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
                    .child(self.preference_row(
                        "Outline thickness",
                        self.parameter_control(Parameter::OutlineThickness, window, cx),
                        cx,
                    ))
                    .child(self.preference_row(
                        "Label size",
                        self.parameter_control(Parameter::LabelSize, window, cx),
                        cx,
                    ))
                    .child(self.preference_row(
                        "Grid opacity",
                        self.parameter_control(Parameter::GridOpacity, window, cx),
                        cx,
                    ));
                body = body
                    .child(chrome::section_title(self.app.tr("3D viewport")).mt_2())
                    .when(!s.scene.has_time(), |body| {
                        body.child(self.flag(
                            "Show grass beneath the model",
                            s.grass,
                            cx,
                            |s, enabled| s.grass = enabled,
                        ))
                    })
                    .when(s.scene == mcskin_storage::SceneKind::Litematica, |body| {
                        body.child(self.flag(
                            "Show mobs",
                            s.scene_show_mobs,
                            cx,
                            |s, enabled| s.scene_show_mobs = enabled,
                        ))
                    })
                    .child(self.flag(
                        "Show hidden parts translucently",
                        s.ghost,
                        cx,
                        |s, enabled| s.ghost = enabled,
                    ))
                    .child(self.choice_of(
                        "Texture transparency",
                        [
                            (Transparency::Off, "Off"),
                            (Transparency::Helmet, "Model default"),
                            (Transparency::All, "All parts"),
                        ],
                        s.transparency,
                        cx,
                        |s, v| s.transparency = v,
                    ))
                    .child(self.choice_of(
                        "First-person hand",
                        [(true, "Left"), (false, "Right")],
                        s.first_person_left_hand,
                        cx,
                        |s, v| s.first_person_left_hand = v,
                    ))
                    .child(self.preference_row(
                        "First-person field of view",
                        self.parameter_control(Parameter::SettingsFov, window, cx),
                        cx,
                    ))
                    .child(self.flag(
                        "Continue camera drag at viewport edges",
                        s.infinite_mouse,
                        cx,
                        |s, enabled| s.infinite_mouse = enabled,
                    ))
                    .child(self.preference_row(
                        "3D render resolution",
                        self.parameter_control(Parameter::RenderResolution, window, cx),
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
                // Like the lighting controls in the editor, the light settings stay in
                // view and turn inactive while Minecraft lighting is off, or while the
                // scene sets the light.
                let off = !s.minecraft_lighting;
                body = body
                    .child(self.flag(
                        "Minecraft lighting",
                        s.minecraft_lighting,
                        cx,
                        Settings::set_minecraft_lighting,
                    ))
                    .child(
                        self.flag("Smooth lighting", s.smooth_lighting, cx, |s, enabled| {
                            s.smooth_lighting = enabled
                        }),
                    )
                    .when(s.scene.has_time(), |body| {
                        body.child(self.flag_row(
                            "Lock lighting to scene",
                            s.scene_light_locked,
                            off,
                            cx,
                            |s, locked| s.scene_light_locked = locked,
                        ))
                    })
                    .child(self.setting_row(
                        "Light level",
                        self.parameter_control(Parameter::SettingsBrightness, window, cx),
                        off || s.scene_lighting_locked(),
                        cx,
                    ))
                    .when(!s.scene.has_time(), |body| {
                        body.child(self.flag_row(
                            "Apply light level to the sky and grass",
                            s.light_surroundings,
                            off,
                            cx,
                            |s, enabled| s.light_surroundings = enabled,
                        ))
                    });
            }
            Page::Mods => {
                body = body
                    .child(self.flag(
                        "3D Skin Layers",
                        s.skin_layers_mod,
                        cx,
                        Settings::set_skin_layers_mod,
                    ))
                    .child(
                        div().flex().child(
                            chrome::text_button(
                                "skin-layers-project",
                                chrome::Look::Ghost,
                                self.app.tr("Original mod on Modrinth"),
                                false,
                                cx,
                            )
                            .role(Role::Link)
                            .child(icon(
                                "external",
                                IconSet::Lucid,
                                cx.theme().foreground,
                                chrome::LABEL_ICON,
                            ))
                            .on_click(|_, _, cx| {
                                cx.open_url("https://modrinth.com/mod/3dskinlayers")
                            }),
                        ),
                    );
            }
            Page::Layers => {
                // The layer shape settings turn inactive while raised layers are off.
                let off = !s.skin_layers_3d;
                body = body.child(self.flag(
                    "Render outer skin layers in 3D",
                    s.skin_layers_3d,
                    cx,
                    |s, v| s.skin_layers_3d = v,
                ));
                let defaults = Settings::default();
                let scale_values = [s.pixel_scale, s.head_scale, s.body_width];
                for (&(label, max, field), value) in SCALES.iter().zip(scale_values) {
                    let editor = cx.weak_entity();
                    let default = *field(&mut defaults.clone());
                    let input = chrome::number_input(
                        &self.panels.scale_inputs[label],
                        chrome::NumberField {
                            label: self.app.tr(label).into(),
                            unit: "",
                            text_width: Some(crate::ui::PARAMETER_TEXT_W),
                            limits: (value <= SCALE_MIN + 1e-4, value >= max - 1e-4),
                            disabled: off,
                            dense: false,
                            reset_hint: self.app.tr(chrome::RESET_HINT).into(),
                        },
                        move |w, cx| {
                            let _ = editor.update(cx, |this, cx| {
                                this.panels.modal_focus.focus(w, cx);
                                *field(&mut this.app.settings) = default;
                                this.save_preferences(cx);
                            });
                        },
                        None,
                        window,
                        cx,
                    );
                    body = body.child(self.setting_row(label, input, off, cx));
                }
                body = body.child(chrome::section_title(self.app.tr("Raised parts")).mt_2());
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
                    let switch = Switch::new(("raised-part", i))
                        .small()
                        .checked(enabled)
                        .disabled(off)
                        .accessibility_label(self.app.tr(label))
                        .on_change(cx.listener(move |this, enabled, _, cx| {
                            if *enabled {
                                this.app.settings.layer_parts |= 1 << i;
                            } else {
                                this.app.settings.layer_parts &= !(1 << i);
                            }
                            this.save_preferences(cx);
                        }));
                    body = body.child(self.setting_row(label, switch, off, cx));
                }
                body = body.child(
                    div().flex().pt_1().child(
                        chrome::text_button(
                            "restore-layer-settings",
                            chrome::Look::Outline,
                            self.app.tr("Reset part selection and scales"),
                            false,
                            cx,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            let defaults = Settings::default();
                            this.app.settings.layer_parts = defaults.layer_parts;
                            this.app.settings.pixel_scale = defaults.pixel_scale;
                            this.app.settings.head_scale = defaults.head_scale;
                            this.app.settings.body_width = defaults.body_width;
                            this.save_preferences(cx);
                        })),
                    ),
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
                body = body.child(chrome::section_title(self.app.tr("Skin folders")).mt_2());
                let only_folder = self.app.library.len() == 1;
                for (index, path) in self.app.library.iter().enumerate() {
                    let p = path.clone();
                    let remove = chrome::text_button(
                        ("remove-library", index),
                        chrome::Look::Outline,
                        self.app.tr("Remove"),
                        only_folder,
                        cx,
                    )
                    .tooltip(chrome::tip(
                        self.app.tr("Remove this folder from the explorer").into(),
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let r = this.app.remove_root(&p);
                        this.report(r);
                        this.changed(cx);
                    }));
                    body = body.child(
                        self.row_frame(
                            div()
                                .flex_1()
                                .min_w(ui_size(96.))
                                .child(path.display().to_string()),
                            remove,
                            cx,
                        ),
                    );
                }
                body = body.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .pt_1()
                        .child(
                            chrome::text_button(
                                "add-library",
                                chrome::Look::Outline,
                                self.app.tr("Add skin folder…"),
                                false,
                                cx,
                            )
                            .on_click(
                                cx.listener(|this, _, _, cx| this.pick_library_paths(None, cx)),
                            ),
                        )
                        .child(
                            chrome::text_button(
                                "legacy-install",
                                chrome::Look::Outline,
                                self.app.tr("Import MCSkin3D installation…"),
                                false,
                                cx,
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.select_legacy_install(cx))),
                        ),
                );
            }
        }
        div()
            .flex()
            .gap_3()
            .min_h_0()
            .h(ui_size(404.))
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
            let result: anyhow::Result<Option<Vec<PathBuf>>> = async { picker.await? }.await;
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
        for &(label, max, field) in SCALES {
            let value = *field(&mut self.app.settings);
            if let Some(input) = self.panels.scale_inputs.get(label) {
                let state = input.read(cx);
                let text = format!("{value:.3}");
                if !state.focus_handle(cx).is_focused(window) && state.value().as_str() != text {
                    input.update(cx, |s, cx| s.set_value(text, window, cx));
                }
            } else {
                let input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .default_value(format!("{value:.3}"))
                        .step(0.001)
                        .min(f64::from(SCALE_MIN))
                        .max(f64::from(max))
                });
                let subscription = cx.subscribe_in(
                    &input,
                    window,
                    move |this, input, event: &InputEvent, w, cx| {
                        let parsed = input.read(cx).value().trim().parse::<f32>().ok();
                        match event {
                            // Clamp while typing; the field resyncs before `Blur` arrives.
                            InputEvent::Change => {
                                if let Some(v) = parsed.map(|v| v.clamp(SCALE_MIN, max))
                                    && *field(&mut this.app.settings) != v
                                {
                                    *field(&mut this.app.settings) = v;
                                    this.save_preferences(cx);
                                }
                            }
                            InputEvent::PressEnter { .. } => {
                                if parsed.is_none() {
                                    this.input_error("Enter a number");
                                }
                                this.panels.modal_focus.focus(w, cx);
                                cx.notify();
                            }
                            _ => {}
                        }
                    },
                );
                self.panels._subscriptions.push(subscription);
                self.panels.scale_inputs.insert(label, input);
            }
        }
    }

    fn save_preferences(&mut self, cx: &mut Context<Self>) {
        self.panels.save_settings_task = None;
        let r = self.app.persist_settings();
        self.panels.dialog_error = r.err().map(|e| e.to_string()).unwrap_or_default();
        self.changed(cx);
    }

    pub(crate) fn save_preferences_debounced(
        &mut self,
        redraw_viewport: bool,
        cx: &mut Context<Self>,
    ) {
        if redraw_viewport {
            self.changed(cx);
        } else {
            self.ui_changed(cx);
        }
        self.panels.save_settings_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(200))
                .await;
            let _ = this.update(cx, |this, cx| this.flush_preferences(cx));
        }));
    }

    pub(super) fn flush_preferences(&mut self, cx: &mut Context<Self>) {
        if self.panels.save_settings_task.take().is_some() {
            let r = self.app.persist_settings();
            self.panels.dialog_error = r.err().map(|e| e.to_string()).unwrap_or_default();
            cx.notify();
        }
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
                chrome::toggle_button(
                    "neutral-accent",
                    self.app.tr(reset_label),
                    accent.is_none(),
                    cx,
                )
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
                this.save_preferences_debounced(true, cx);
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
        self.setting_row(label, control, false, cx)
    }

    /// A labeled setting. While `inactive`, the label fades with its control,
    /// which shows its own disabled state.
    fn setting_row(
        &self,
        label: &str,
        control: impl IntoElement,
        inactive: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.row_frame(
            div()
                .flex_1()
                .min_w(ui_size(96.))
                .when(inactive, |label| label.opacity(chrome::DISABLED_OPACITY))
                .child(self.app.tr(label)),
            control,
            cx,
        )
    }

    fn row_frame(
        &self,
        label: impl IntoElement,
        control: impl IntoElement,
        cx: &Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .items_center()
            .flex_wrap()
            .justify_between()
            .gap_2()
            .flex_shrink_0()
            .min_h(ui_size(36.))
            .py(ui_size(4.))
            .border_b_1()
            .border_color(cx.theme().border)
            // Narrow rows put the control below its label instead of squeezing either.
            .child(label)
            .child(control)
            .into_any_element()
    }

    /// A choice among a few values, as the same segmented control the editor uses.
    fn choice_of<T: PartialEq + Copy + 'static, const N: usize>(
        &self,
        label: &'static str,
        choices: [(T, &'static str); N],
        current: T,
        cx: &Context<Self>,
        change: fn(&mut Settings, T),
    ) -> AnyElement {
        let mut segments = chrome::segmented(true, cx)
            .id(label)
            .role(Role::RadioGroup)
            .aria_label(self.app.tr(label));
        for (i, (value, text)) in choices.into_iter().enumerate() {
            let text = self.app.tr(text);
            segments = segments.child(
                chrome::segment((label, i), value == current, false, true, cx)
                    .role(Role::RadioButton)
                    .accessibility_label(text.clone())
                    .child(text)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        change(&mut this.app.settings, value);
                        this.save_preferences(cx);
                    })),
            );
        }
        self.preference_row(label, segments, cx)
    }

    fn flag(
        &self,
        label: &'static str,
        value: bool,
        cx: &Context<Self>,
        change: fn(&mut Settings, bool),
    ) -> AnyElement {
        self.flag_row(label, value, false, cx, change)
    }

    fn flag_row(
        &self,
        label: &'static str,
        value: bool,
        inactive: bool,
        cx: &Context<Self>,
        change: fn(&mut Settings, bool),
    ) -> AnyElement {
        let switch = Switch::new(label)
            .small()
            .checked(value)
            .disabled(inactive)
            .accessibility_label(self.app.tr(label))
            .on_change(cx.listener(move |this, v, _, cx| {
                change(&mut this.app.settings, *v);
                this.save_preferences(cx);
            }));
        self.setting_row(label, switch, inactive, cx)
    }
}

/// The smallest scale of a raised layer, which must stay just outside the base layer.
const SCALE_MIN: f32 = 1.001;

type ScaleField = fn(&mut Settings) -> &mut f32;
const SCALES: &[(&str, f32, ScaleField)] = &[
    ("Jacket depth and limb thickness", 1.4, |s| {
        &mut s.pixel_scale
    }),
    ("Hat scale", 1.25, |s| &mut s.head_scale),
    ("Jacket width", 1.4, |s| &mut s.body_width),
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
