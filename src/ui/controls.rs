use super::{sliders::Parameter, *};
use crate::assets::icon;
use gpui_kit::component::{
    Disableable, Selectable, Sizable, WindowExt as _,
    button::{Button, ButtonGroup, ButtonVariants},
};
use mcskin_editor::{ResizeMode, Tool};

#[derive(Clone, PartialEq)]
pub(super) enum Action {
    New,
    QuickNew,
    Open,
    Import,
    Save,
    SaveAll,
    SaveAs,
    Undo,
    Redo,
    History { redo: bool, count: usize },
    Close,
    Quit,
    InterfaceZoom(shortcuts::Zoom),
    Settings,
    Download,
    Capes,
    Update,
    AutoUpdate,
    Licenses,
    HelpLink(&'static str),
    Mode(ViewMode),
    Tool(Option<Tool>),
    Grid,
    Grass,
    Ghost,
    Guide,
    Checker,
    Lighting,
    Surroundings,
    Layers,
    SetHand(mcskin_renderer::Hand),
    Combine,
    Slot(bool),
    SelectFile(PathBuf, bool),
    ClearCape,
    Elytra(bool),
    Reset,
    Menu(Menu),
    Model(model_picker::Target),
    Part(String),
    PartGroup(&'static str),
    PartPanel,
    Brush(i32),
    CircleBrush(bool),
    Incremental,
    Invert,
    Swap,
    SwatchEdit,
    SwatchAdd,
    SwatchRemove,
    Resize(bool),
    ResizeExact,
    Capture(bool),
    Overlay(Option<String>),
    SavedBrush(PathBuf),
    LanguageEditor,
    Shortcuts,
    CustomModel,
    BrushFile,
    PaletteFile(bool),
    Wheel,
}

pub(super) const TOOLS: &[(&str, &str, Option<Tool>)] = &[
    ("camera", "Camera (C)", None),
    ("pencil", "Pencil (P)", Some(Tool::Pencil)),
    ("eraser", "Eraser (E)", Some(Tool::Eraser)),
    ("dropper", "Eyedropper (D)", Some(Tool::Dropper)),
    ("dodge-burn", "Dodge / Burn (B)", Some(Tool::DodgeBurn)),
    (
        "darken-lighten",
        "Darken / Lighten (L)",
        Some(Tool::DarkenLighten),
    ),
    ("fill", "Fill (F)", Some(Tool::Fill)),
    ("noise", "Noise (N)", Some(Tool::Noise)),
    ("stamp", "Stamp (M)", Some(Tool::Stamp)),
];

impl EditorWindow {
    pub(super) fn act(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        if !self.parts_locked
            && !matches!(
                action,
                Action::PartPanel
                    | Action::Part(_)
                    | Action::PartGroup(_)
                    | Action::InterfaceZoom(_)
            )
        {
            self.layers_open = false;
        }
        if !matches!(action, Action::InterfaceZoom(_)) {
            self.app.editor.end();
            // Keep keyboard focus on visibility controls so Space can toggle the
            // same piece again, and Tab can move directly to the next one.
            if !matches!(action, Action::Part(_) | Action::PartGroup(_)) {
                self.focus.focus(w, cx);
            }
        }
        use self::Action::*;
        let mut settings = false;
        let result: Result<()> = (|| {
            match action {
                QuickNew => self.app.new_skin()?,
                New => self.new_skin_dialog(None, w, cx)?,
                Open => self.choose_file(false, cx),
                Import => self.choose_file(true, cx),
                Save => self.app.save()?,
                SaveAll => self.app.save_all()?,
                SaveAs => self.save_as(cx),
                History { redo, count } => self.replay_history(redo, count)?,
                Undo => self.replay_history(false, 1)?,
                Redo => self.replay_history(true, 1)?,
                Close => {
                    if self.confirm_close(w, cx) {
                        w.remove_window()
                    }
                }
                Quit => super::request_quit(cx),
                InterfaceZoom(zoom) => self.zoom_interface(zoom, cx),
                LanguageEditor => crate::language_editor::open(cx)?,
                Shortcuts => self.shortcuts.open = true,
                Settings => self.panels.show_settings = true,
                Download => self.panels.show_download = true,
                Capes => self.panels.show_capes = true,
                Update => crate::updates::check(true, w, cx),
                AutoUpdate => {
                    self.app.settings.auto_update ^= true;
                    settings = true;
                }
                HelpLink(url) => cx.open_url(url),
                Licenses => {
                    let title = self.app.tr("Licenses and credits");
                    w.open_dialog(cx, move |dialog, w, _| {
                        dialog.title(title.clone()).w(ui_size(620.).to_pixels(w.rem_size())).child(
                            div()
                                .id("license-notices")
                                .h(ui_size(360.))
                                .overflow_y_scroll()
                                .text_sm()
                                .child(concat!(
                                    "AE Skin 3D is licensed under GPL-3.0-or-later.\n",
                                    "Source: https://github.com/karilaa-dev/ae-skin-3d\n\n",
                                    "Minecraft cape artwork belongs to Mojang Studios / Microsoft and its respective creators.\n\n",
                                    "Original program assets © Paril & whtdragon. Original splash © DezoLord.\n\n",
                                    include_str!("../../assets/CREDITS.txt"),
                                    "\n\nLucide and Feather icons\n\n",
                                    include_str!("../../assets/icons/LICENSE-LUCIDE"),
                                    "\n\n",
                                    include_str!("../../LICENSE"),
                                )),
                        )
                    });
                }
                Menu(m) => {
                    if m == super::Menu::Model {
                        self.model_folder.clear();
                    }
                    self.menu = Some(m);
                    self.menu_index = None;
                    self.menu_scroll = ScrollHandle::new();
                }
                Mode(mode) => {
                    self.app.settings.view_mode = mode;
                    settings = true;
                }
                Tool(tool) => self.select_tool(tool),
                Grid => {
                    self.app.settings.grid ^= true;
                    settings = true;
                }
                Grass => {
                    self.app.settings.grass ^= true;
                    settings = true;
                }
                Guide => {
                    self.app.settings.texture_overlay ^= true;
                    settings = true;
                }
                Ghost => {
                    self.app.settings.ghost ^= true;
                    settings = true;
                }
                Checker => {
                    self.app.settings.checkerboard ^= true;
                    settings = true;
                }
                Lighting => {
                    self.app.settings.minecraft_lighting ^= true;
                    settings = true;
                }
                Overlay(name) => {
                    self.app.settings.texture_overlay = true;
                    self.app.settings.overlay = name;
                    settings = true;
                }
                SavedBrush(path) => {
                    self.options.brush = mcskin_editor::Brush::from_png(&std::fs::read(path)?)?;
                }
                Layers => {
                    self.app.settings.skin_layers_3d ^= true;
                    settings = true;
                }
                Surroundings => {
                    self.app.settings.light_surroundings ^= true;
                    settings = true;
                }
                SetHand(hand) => {
                    self.app.settings.first_person_left_hand = hand == mcskin_renderer::Hand::Left;
                    settings = true;
                }
                Wheel => {
                    self.app.settings.square_color_picker ^= true;
                    settings = true;
                }
                Combine => self.app.set_combined(!self.app.combined)?,
                Slot(cape) => self.app.edit_slot(cape)?,
                SelectFile(path, cape) => self.app.select_slot(&path, cape)?,
                ClearCape => self.app.clear_cape()?,
                Elytra(enabled) => self.elytra = enabled,
                Reset => {
                    if self.app.settings.view_mode != ViewMode::FirstPerson {
                        self.viewport.reset(self.app.combined)
                    }
                }
                Model(target) => {
                    if let Some(id) = target.open(&mut self.model_folder) {
                        self.choose_model(&id, w, cx)?;
                    } else {
                        self.menu = Some(super::Menu::Model);
                        self.menu_index = None;
                        self.menu_scroll = ScrollHandle::new();
                    }
                }
                PartPanel => self.layers_open ^= true,
                PartGroup(kind) => {
                    if let Some(model) = self.view_model() {
                        let group = model
                            .parts
                            .iter()
                            .filter(|p| p.kind == kind)
                            .collect::<Vec<_>>();
                        let show = !group
                            .iter()
                            .any(|p| p.visible ^ self.hidden.contains(&p.name));
                        for p in group {
                            if show == p.visible {
                                self.hidden.remove(&p.name);
                            } else {
                                self.hidden.insert(p.name.clone());
                            }
                        }
                    }
                }
                Part(id) => {
                    if !self.hidden.remove(&id) {
                        self.hidden.insert(id);
                    }
                }
                CircleBrush(circle) => {
                    self.circle = circle;
                    self.app.settings.brush_circle = self.circle;
                    self.set_brush_size(self.app.settings.brush_size);
                    settings = true;
                }
                Brush(delta) => {
                    self.set_brush_size(
                        (self.app.settings.brush_size as i32 + delta).clamp(1, 256) as u32,
                    );
                    settings = true;
                }
                Incremental => {
                    self.options.incremental ^= true;
                    let s = &mut self.app.settings;
                    match self.options.tool {
                        mcskin_editor::Tool::DodgeBurn => {
                            s.dodge_burn_incremental = self.options.incremental
                        }
                        mcskin_editor::Tool::DarkenLighten => {
                            s.darken_lighten_incremental = self.options.incremental
                        }
                        _ => s.pencil_incremental = self.options.incremental,
                    }
                    settings = true;
                }
                Invert => self.options.inverted ^= true,
                Swap => {
                    std::mem::swap(&mut self.options.color, &mut self.options.secondary);
                    std::mem::swap(&mut self.selected_swatch, &mut self.color.secondary_swatch);
                }
                SwatchEdit => self.toggle_swatch_edit(w, cx),
                SwatchAdd => {
                    self.app
                        .settings
                        .swatch_names
                        .resize(self.app.settings.swatches.len(), String::new());
                    self.app.settings.swatch_names.push("New Color".into());
                    self.app.settings.swatches.push(self.options.color);
                    self.selected_swatch = Some(self.app.settings.swatches.len() - 1);
                    settings = true;
                }
                SwatchRemove => {
                    if let Some(i) = self
                        .selected_swatch
                        .take()
                        .filter(|i| *i < self.app.settings.swatches.len())
                    {
                        self.app.settings.swatches.remove(i);
                        self.color.secondary_swatch = self.color.secondary_swatch.and_then(|s| {
                            if s > i {
                                Some(s - 1)
                            } else if s == i {
                                None
                            } else {
                                Some(s)
                            }
                        });
                        self.selected_swatch = self
                            .app
                            .settings
                            .swatches
                            .len()
                            .checked_sub(1)
                            .map(|last| i.min(last));
                        if i < self.app.settings.swatch_names.len() {
                            self.app.settings.swatch_names.remove(i);
                        }
                        settings = true;
                    }
                }
                ResizeExact => self.size_dialog(w, cx)?,
                Resize(larger) => {
                    if let Some(img) = self.app.image() {
                        let (w, h) = img.dimensions();
                        let (w, h) = if larger {
                            (w.saturating_mul(2), h.saturating_mul(2))
                        } else {
                            ((w / 2).max(1), (h / 2).max(1))
                        };
                        self.app.resize(w, h, ResizeMode::Scale)?;
                    }
                }
                Capture(save) => self.capture(save, cx)?,
                CustomModel => self.extra_file(false, cx),
                BrushFile => self.extra_file(true, cx),
                PaletteFile(save) => self.palette_file(save, cx),
            };
            Ok(())
        })();
        self.report(result);
        if settings {
            self.persist(cx)
        } else {
            self.changed(cx)
        }
    }

    fn replay_history(&mut self, redo: bool, count: usize) -> Result<()> {
        let previous_model = self.view_model_id().map(str::to_owned);
        for _ in 0..count {
            if redo {
                self.app.redo()?;
            } else {
                self.app.undo()?;
            }
        }
        if previous_model.as_deref() != self.view_model_id() {
            self.hidden.clear();
        }
        Ok(())
    }

    fn select_tool(&mut self, tool: Option<Tool>) {
        self.camera_tool = tool.is_none();
        let Some(tool) = tool else {
            return;
        };
        let s = &self.app.settings;
        self.options.tool = tool;
        self.options.inverted = false;
        self.options.incremental = match tool {
            Tool::DodgeBurn => s.dodge_burn_incremental,
            Tool::DarkenLighten => s.darken_lighten_incremental,
            Tool::Pencil | Tool::Stamp => s.pencil_incremental,
            _ => false,
        };
        self.options.exposure = if tool == Tool::DarkenLighten {
            s.darken_lighten_exposure
        } else {
            s.dodge_burn_exposure
        };
        self.options.noise = s.noise_saturation;
        self.options.threshold = s.flood_fill_threshold;
    }

    fn set_brush_size(&mut self, n: u32) {
        self.app.settings.brush_size = n;
        self.options.brush = if self.circle {
            Brush::circle(n)
        } else {
            Brush::square(n)
        };
    }

    fn save_as(&self, cx: &mut Context<Self>) {
        let Some(doc) = self.app.skin() else { return };
        let dir = doc
            .path
            .parent()
            .unwrap_or_else(|| self.app.primary_library());
        let path = cx.prompt_for_new_path(dir, doc.path.file_name().and_then(|n| n.to_str()));
        cx.spawn(async move |this, cx| {
            let r: Result<Option<PathBuf>> = async { Ok(path.await??) }.await;
            let _ = this.update(cx, |this, cx| {
                let res = r.and_then(|p| {
                    if let Some(p) = p {
                        this.app.save_as(&p)
                    } else {
                        Ok(())
                    }
                });
                this.report(res);
                this.changed(cx);
            });
        })
        .detach();
    }

    fn extra_file(&self, brush: bool, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                if brush {
                    "Choose PNG brush"
                } else {
                    "Choose Techne model"
                }
                .into(),
            ),
        });
        cx.spawn(async move |this, cx| {
            let r: Result<Option<PathBuf>> =
                async { Ok(paths.await??.and_then(|paths| paths.into_iter().next())) }.await;
            let _ = this.update_in(cx, |this, w, cx| {
                let res = r.and_then(|p| {
                    if let Some(p) = p {
                        if brush {
                            this.options.brush = Brush::from_png(&std::fs::read(p)?)?;
                        } else {
                            let id = this.app.import_model(&p)?;
                            this.choose_model(&id, w, cx)?;
                        }
                    }
                    Ok(())
                });
                this.report(res);
                this.changed(cx);
            });
        })
        .detach();
    }

    pub(super) fn action_disabled(&self, action: &Action) -> bool {
        match action {
            Action::Undo | Action::Menu(Menu::Undo) => !self.app.editor.can_undo(),
            Action::Redo | Action::Menu(Menu::Redo) => !self.app.editor.can_redo(),
            Action::PartPanel => self.view_is_player().is_none(),
            Action::Surroundings => !self.app.settings.minecraft_lighting,
            Action::Save => self.app.skin().is_none_or(|f| f.read_only),
            Action::SaveAll => !self.app.has_dirty(),
            Action::Mode(ViewMode::FirstPerson) => self.view_is_player() != Some(true),
            Action::Slot(true) => self
                .app
                .cape_slot
                .and_then(|id| self.app.documents.get(&id))
                .is_none_or(|f| f.read_only),
            _ => false,
        }
    }

    pub(super) fn control(
        &self,
        id: impl Into<ElementId>,
        label: &str,
        key: Option<&'static str>,
        pressed: Option<bool>,
        action: Action,
        cx: &Context<Self>,
    ) -> Button {
        let disabled = self.action_disabled(&action);
        let menu = match action {
            Action::Menu(m) => Some(m),
            _ => None,
        };
        let navigation_icon = menu.and_then(|m| m.navigation()).map(|(_, icon)| icon);
        let label_icon = if menu == Some(Menu::Model) {
            Some(action.menu_icon(self.app.skin().map(|skin| skin.model.as_str())))
        } else {
            navigation_icon
        };
        let selected = pressed.unwrap_or_else(|| menu.is_some_and(|m| self.menu == Some(m)));
        let fg = if disabled {
            cx.theme().muted_foreground
        } else if selected {
            cx.theme().primary_foreground
        } else {
            cx.theme().foreground
        };
        let label = self.app.tr(label);
        let mut button = if let Some(pressed) = pressed {
            choice_button(id, pressed)
        } else {
            Button::new(id)
                .when(navigation_icon.is_some(), |b| b.ghost())
                .when(selected, |b| b.primary().selected(true))
        }
        .when_some(menu, |b, _| b.aria_expanded(selected))
        .dropdown_caret(menu.is_some() && key.is_none() && navigation_icon.is_none())
        .small()
        .compact()
        .disabled(disabled)
        .when(!disabled, |b| b.cursor_pointer())
        .accessibility_label(label.clone())
        .tooltip(label.clone())
        .on_click(cx.listener(move |this, event: &ClickEvent, w, cx| {
            if matches!(action, Action::Menu(_)) {
                let pos = event.position();
                let view = w.viewport_size();
                this.menu_anchor = point(
                    (pos.x - ui_size(12.).to_pixels(w.rem_size())).clamp(
                        px(0.),
                        (view.width - ui_size(247.).to_pixels(w.rem_size())).max(px(0.)),
                    ),
                    (pos.y + ui_size(13.).to_pixels(w.rem_size())).min(view.height * 0.3),
                );
            }
            this.act(action.clone(), w, cx)
        }));
        if let Some(key) = key.or(label_icon) {
            button = button.child(
                div()
                    .flex()
                    .when(disabled, |el| el.opacity(0.5))
                    .child(icon(key, self.app.settings.icons, fg, 16.)),
            );
        }
        if label_icon.is_some() {
            button = button.px_2().child(label);
        } else if key.is_none() {
            button = button.label(label);
        }
        button
    }

    fn paired_controls(
        &self,
        id: &'static str,
        choices: [(&'static str, Action); 2],
        selected: usize,
        cx: &Context<Self>,
    ) -> ButtonGroup {
        ButtonGroup::new(id).children(choices.into_iter().enumerate().map(
            |(i, (label, action))| {
                self.control((id, i), label, None, Some(i == selected), action, cx)
            },
        ))
    }

    pub(super) fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut row = div()
            .id("tools")
            .flex()
            .items_center()
            .gap_0p5()
            .px_2()
            .py_1()
            .flex_shrink_0()
            .overflow_x_scroll()
            .border_b_1()
            .border_color(cx.theme().border);
        for (key, label, cmd) in [
            ("save", "Save", Action::Save),
            ("save-all", "Save all", Action::SaveAll),
            ("undo", "Undo", Action::Undo),
            ("redo", "Redo", Action::Redo),
        ] {
            row = row.child(self.control(key, label, Some(key), None, cmd, cx));
            if matches!(key, "undo" | "redo") {
                let redo = key == "redo";
                let name = if redo { "Redo history" } else { "Undo history" };
                row = row.child(
                    self.control(
                        name,
                        name,
                        Some("chevron-down"),
                        None,
                        Action::Menu(if redo { Menu::Redo } else { Menu::Undo }),
                        cx,
                    )
                    .w_5()
                    .min_w_0()
                    .p_0(),
                );
            }
        }
        let divider = || {
            div()
                .w(px(1.))
                .h(ui_size(16.))
                .mx_1()
                .bg(cx.theme().border)
                .flex_shrink_0()
        };
        row = row.child(divider());
        for &(key, label, tool) in TOOLS {
            row = row.child(self.control(
                key,
                label,
                Some(key),
                Some(tool == (!self.camera_tool).then_some(self.options.tool)),
                Action::Tool(tool),
                cx,
            ));
        }
        row = row.child(divider());
        for (key, label, mode) in [
            ("view-3d", "3D", ViewMode::Perspective),
            ("view-2d", "2D", ViewMode::Texture),
            ("hybrid", "Hybrid", ViewMode::Hybrid),
            ("first-person", "First person", ViewMode::FirstPerson),
        ] {
            row = row.child(self.control(
                key,
                label,
                Some(key),
                Some(self.app.settings.view_mode == mode),
                Action::Mode(mode),
                cx,
            ));
        }
        row = row.child(divider());
        for (key, label, sel, cmd) in [
            ("reset", "Reset camera", None, Action::Reset),
            (
                "screenshot",
                "Copy screenshot",
                None,
                Action::Capture(false),
            ),
            (
                "skin-layers",
                "Raised outer layer",
                Some(self.app.settings.skin_layers_3d),
                Action::Layers,
            ),
            (
                "lighting",
                "Minecraft lighting",
                Some(self.app.settings.minecraft_lighting),
                Action::Lighting,
            ),
            (
                "skin-cape",
                "Skin + Cape",
                Some(self.app.combined),
                Action::Combine,
            ),
            ("capes", "Official capes", None, Action::Capes),
        ] {
            row = row.child(self.control(key, label, Some(key), sel, cmd, cx));
        }
        row.into_any_element()
    }

    pub(super) fn parameters(
        &self,
        compact: bool,
        modal_open: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let s = &self.app.settings;
        let mut row = div()
            .id("tool-parameters")
            .flex()
            .flex_shrink_0()
            .map(|row| {
                if compact {
                    row.overflow_x_scroll()
                } else {
                    row.flex_wrap()
                }
            })
            .items_center()
            .gap_x_1()
            .gap_y_1()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(cx.theme().border);
        let model = self
            .app
            .skin()
            .map(|s| s.model.rsplit('/').next().unwrap_or(&s.model))
            .unwrap_or("Model");
        row = row
            .child(self.control(
                "select-model",
                model,
                None,
                None,
                Action::Menu(Menu::Model),
                cx,
            ))
            .child(self.parts_picker(modal_open, cx));
        if !self.camera_tool && !matches!(self.options.tool, Tool::Dropper | Tool::Fill) {
            row = row
                .child(self.paired_controls(
                    "brush-shape",
                    [
                        ("Square", Action::CircleBrush(false)),
                        ("Circle", Action::CircleBrush(true)),
                    ],
                    usize::from(self.circle),
                    cx,
                ))
                .child(self.control(
                    "brush-minus",
                    "Smaller brush",
                    Some("minus"),
                    None,
                    Action::Brush(-1),
                    cx,
                ))
                .child(format!("{} px", self.options.brush.width()))
                .child(self.control(
                    "brush-plus",
                    "Larger brush",
                    Some("plus"),
                    None,
                    Action::Brush(1),
                    cx,
                ))
                .when(
                    matches!(
                        self.options.tool,
                        Tool::Pencil | Tool::Stamp | Tool::DodgeBurn | Tool::DarkenLighten
                    ),
                    |row| {
                        row.child(self.control(
                            "incremental",
                            "Incremental",
                            None,
                            Some(self.options.incremental),
                            Action::Incremental,
                            cx,
                        ))
                    },
                );
        }
        if !self.camera_tool {
            match self.options.tool {
                Tool::DodgeBurn | Tool::DarkenLighten | Tool::Noise => {
                    row = row.child(self.slider(Parameter::Strength, cx));
                    if self.options.tool != Tool::Noise {
                        row = row.child(self.control(
                            "invert-effect",
                            "Invert",
                            None,
                            Some(self.options.inverted),
                            Action::Invert,
                            cx,
                        ));
                    }
                }
                Tool::Fill => row = row.child(self.slider(Parameter::Threshold, cx)),
                _ => {}
            }
        }
        if s.view_mode == ViewMode::FirstPerson {
            use mcskin_renderer::Hand;
            row = row.child(self.paired_controls(
                "first-person-hand",
                [
                    ("Left hand", Action::SetHand(Hand::Left)),
                    ("Right hand", Action::SetHand(Hand::Right)),
                ],
                usize::from(!s.first_person_left_hand),
                cx,
            ));
        }
        if s.view_mode != ViewMode::Texture
            && (s.minecraft_lighting || s.view_mode == ViewMode::FirstPerson)
        {
            row = row
                .child(self.slider(Parameter::Brightness, cx))
                .when(s.view_mode == ViewMode::FirstPerson, |row| {
                    row.child(self.slider(Parameter::Angle, cx))
                })
                .child(self.control(
                    "surround",
                    "Surroundings",
                    None,
                    Some(s.light_surroundings),
                    Action::Surroundings,
                    cx,
                ));
        }
        row.into_any_element()
    }

    pub(super) fn accessories(&self, compact: bool, cx: &Context<Self>) -> AnyElement {
        let slot_name = |slot: Option<u64>, default: &str| {
            slot.and_then(|id| self.app.documents.get(&id))
                .and_then(|s| s.path.file_stem())
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| default.into())
        };
        let mut row = div()
            .id("accessory-controls")
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .map(|row| {
                if compact {
                    row.overflow_x_scroll()
                } else {
                    row.flex_wrap()
                }
            })
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(self.control(
                "skin-slot",
                &slot_name(self.app.skin_slot, "Choose skin"),
                None,
                None,
                Action::Menu(Menu::SkinFiles),
                cx,
            ))
            .child(self.control(
                "cape-slot",
                &slot_name(self.app.cape_slot, "Choose cape"),
                None,
                None,
                Action::Menu(Menu::CapeFiles),
                cx,
            ))
            .child(self.control(
                "edit-skin",
                "Edit skin",
                None,
                Some(self.app.active == self.app.skin_slot),
                Action::Slot(false),
                cx,
            ))
            .child(self.control(
                "edit-cape",
                "Edit cape",
                None,
                Some(self.app.cape_slot.is_some() && self.app.active == self.app.cape_slot),
                Action::Slot(true),
                cx,
            ))
            .child(self.paired_controls(
                "cape-mode",
                [
                    ("Cape", Action::Elytra(false)),
                    ("Elytra", Action::Elytra(true)),
                ],
                usize::from(self.elytra),
                cx,
            ));
        if self.elytra {
            row = row.child(self.slider(Parameter::Spread, cx));
        }
        row.into_any_element()
    }

    pub(super) fn menu_bar(&self, narrow: bool, cx: &Context<Self>) -> AnyElement {
        let mut bar = div()
            .id("menu-bar")
            .flex()
            .items_center()
            .overflow_x_scroll()
            .h(ui_size(30.))
            .px_1()
            .flex_shrink_0()
            .border_b_1()
            .border_color(cx.theme().border);
        for &m in super::navigation::TOP_MENUS {
            let (text, _) = m.navigation().expect("top-level menu");
            bar = bar.child(
                self.control(text, text, None, None, Action::Menu(m), cx)
                    .when(narrow, |button| button.px_1()),
            );
        }
        bar.into_any_element()
    }

    fn menu_items(&mut self, m: Menu) -> Vec<(String, Action)> {
        use self::Action::*;
        if let Some(section) = self.navigation_section(m) {
            return section
                .items
                .into_iter()
                .flatten()
                .map(|item| (item.label, item.action))
                .collect();
        }
        match m {
            super::Menu::Undo | super::Menu::Redo => {
                let redo = m == super::Menu::Redo;
                return self
                    .app
                    .editor
                    .history(redo)
                    .enumerate()
                    .map(|(i, (id, action))| {
                        let name = self
                            .app
                            .documents
                            .get(&id)
                            .and_then(|f| f.path.file_name())
                            .unwrap_or_default()
                            .to_string_lossy();
                        let description = match action {
                            mcskin_editor::HistoryAction::Paint { tool, pixels } => {
                                let tool = TOOLS
                                    .iter()
                                    .find(|(_, _, t)| *t == Some(tool))
                                    .map(|(_, s, _)| s.split(" (").next().unwrap_or(s))
                                    .unwrap_or("Brush");
                                format!("{tool} ({pixels} px)")
                            }
                            mcskin_editor::HistoryAction::Resize {
                                from: (old_width, old_height),
                                to: (new_width, new_height),
                            } => format!(
                                "Resize {old_width} × {old_height} → {new_width} × {new_height}"
                            ),
                            mcskin_editor::HistoryAction::Model { from, to } => {
                                format!("Model {from} → {to}")
                            }
                        };
                        (
                            format!("{name} · {description}"),
                            History { redo, count: i + 1 },
                        )
                    })
                    .collect();
            }
            super::Menu::Brushes => {
                let mut list = vec![("Load brush PNG…".into(), BrushFile)];
                list.extend(
                    self.app
                        .asset_files("Brushes")
                        .into_iter()
                        .map(|(name, path)| (name, SavedBrush(path))),
                );
                return list;
            }
            super::Menu::Overlays => {
                let mut names: std::collections::BTreeSet<String> = super::sheet::OVERLAYS
                    .iter()
                    .map(|(name, _)| name.to_string())
                    .collect();
                names.extend(
                    self.app
                        .asset_files("Overlays")
                        .into_iter()
                        .map(|(name, _)| name),
                );
                return std::iter::once(("Dynamic face labels".to_owned(), Overlay(None)))
                    .chain(names.into_iter().map(|n| (n.clone(), Overlay(Some(n)))))
                    .collect();
            }
            super::Menu::Model => {
                return model_picker::entries(&self.app.model_ids(), &self.model_folder, "")
                    .into_iter()
                    .map(|(label, target)| (label, Model(target)))
                    .collect();
            }
            super::Menu::SkinFiles | super::Menu::CapeFiles => {
                let cape = m == super::Menu::CapeFiles;
                let mut items = Vec::new();
                if cape {
                    items.push(("Clear accessory".into(), ClearCape));
                    items.push(("Official capes…".into(), Capes));
                }
                items.extend(self.app.compatible_paths(cape).into_iter().map(|p| {
                    let name = self
                        .app
                        .library
                        .iter()
                        .find_map(|r| p.strip_prefix(r).ok())
                        .unwrap_or(&p)
                        .display()
                        .to_string();
                    (name, SelectFile(p, cape))
                }));
                return items;
            }
            _ => unreachable!("handled by navigation_section"),
        }
    }

    pub(super) fn menu_overlay(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let m = self.menu.expect("open menu");
        let groups = if let Some(section) = self.navigation_section(m) {
            section.items
        } else {
            let entries = self
                .menu_items(m)
                .into_iter()
                .map(|(label, action)| self.menu_entry(label, action))
                .collect();
            vec![entries]
        };
        let mut list = div()
            .id("menu-items")
            .occlude()
            .absolute()
            .top(self.menu_anchor.y)
            .left(self.menu_anchor.x)
            .track_scroll(&self.menu_scroll)
            .bg(cx.theme().background)
            .w(ui_size(245.))
            .max_h(relative(0.7))
            .overflow_y_scroll()
            .border_1()
            .border_color(cx.theme().border)
            .rounded_md()
            .shadow_lg()
            .p_1();
        let mut index = 0;
        for (group_index, group) in groups.into_iter().enumerate() {
            for (item_index, entry) in group.into_iter().enumerate() {
                let selected = self.menu_index == Some(index);
                let current_model = m == Menu::Model && entry.checked;
                let action = entry.action;
                let color = if entry.enabled {
                    cx.theme().foreground
                } else {
                    cx.theme().muted_foreground
                };
                let mut row = div()
                    .id(("menu-command", index))
                    .role(Role::MenuItem)
                    .aria_label(entry.label.clone())
                    .when(
                        matches!(&action, Action::Model(model_picker::Target::Model(_))),
                        |row| {
                            row.role(Role::MenuItemRadio)
                                .aria_toggled(if entry.checked {
                                    gpui::Toggled::True
                                } else {
                                    gpui::Toggled::False
                                })
                        },
                    )
                    .when(group_index > 0 && item_index == 0, |row| {
                        row.border_t_1().border_color(cx.theme().border)
                    })
                    .flex()
                    .items_center()
                    .gap_2()
                    .py_1()
                    .px_2()
                    .text_color(color)
                    .when(current_model, |row| {
                        row.bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(selected, |row| {
                        row.bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                    })
                    .child(icon(entry.icon, self.app.settings.icons, color, 15.))
                    .child(div().flex_1().min_w_0().truncate().child(entry.label))
                    .when(entry.checked, |row| {
                        row.child(icon(
                            "check",
                            self.app.settings.icons,
                            cx.theme().primary,
                            12.,
                        ))
                    })
                    .when(!entry.shortcut.is_empty(), |row| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(shortcuts::display(&entry.shortcut)),
                        )
                    });
                if entry.enabled {
                    row = row
                        .cursor_pointer()
                        .when(!current_model, |row| row.hover(|s| s.bg(cx.theme().muted)))
                        .on_click(
                            cx.listener(move |this, _, w, cx| this.act(action.clone(), w, cx)),
                        );
                }
                list = list.child(row);
                index += 1;
            }
        }
        div()
            .id("menu-layer")
            .occlude()
            .absolute()
            .inset_0()
            .child(
                div()
                    .id("close-menu")
                    .absolute()
                    .inset_0()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.menu = None;
                        cx.notify();
                    })),
            )
            .child(list)
            .into_any_element()
    }

    pub(super) fn key_down(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(menu) = self.menu {
            let items = self.menu_items(menu);
            let len = items.len();
            match event.keystroke.key.as_str() {
                "escape" => self.menu = None,
                "left" | "backspace" if menu == Menu::Model && !self.model_folder.is_empty() => {
                    self.act(Action::Model(model_picker::Target::Back), w, cx);
                }
                "right" if menu == Menu::Model => {
                    if let Some((_, action @ Action::Model(model_picker::Target::Folder(_)))) =
                        self.menu_index.and_then(|i| items.get(i))
                    {
                        self.act(action.clone(), w, cx);
                    }
                }
                "up" if len > 0 => {
                    self.menu_index = Some(self.menu_index.map_or(len - 1, |i| (i + len - 1) % len))
                }
                "down" if len > 0 => {
                    self.menu_index = Some(self.menu_index.map_or(0, |i| (i + 1) % len))
                }
                "home" if len > 0 => self.menu_index = Some(0),
                "end" if len > 0 => self.menu_index = Some(len - 1),
                "enter" | "space" => {
                    if let Some((_, a)) = self.menu_index.and_then(|i| items.get(i))
                        && !self.action_disabled(a)
                    {
                        self.act(a.clone(), w, cx);
                    }
                }
                key if key.chars().count() == 1 => {
                    let letter = key.to_lowercase();
                    self.menu_index = items.iter().position(|(label, _)| {
                        label
                            .rsplit('/')
                            .next()
                            .unwrap_or(label)
                            .to_lowercase()
                            .starts_with(&letter)
                    });
                }
                _ => {}
            }
            if let Some(i) = self.menu_index {
                self.menu_scroll.scroll_to_item(i);
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        self.handle_shortcut(event, w, cx);
    }
}
