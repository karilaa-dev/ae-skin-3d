use super::*;
use crate::assets::icon;
use gpui_kit::component::{
    Disableable, Selectable, Sizable, WindowExt as _,
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
};
use mcskin_editor::{ResizeMode, Tool};

#[derive(Clone)]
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
    Hand,
    Combine,
    Slot(bool),
    SelectFile(PathBuf, bool),
    ClearCape,
    Elytra,
    Spread(f32),
    Reset,
    Menu(Menu),
    Model(String),
    Part(String),
    PartGroup(&'static str),
    PartPanel,
    Brush(i32),
    Shape,
    Incremental,
    Invert,
    Strength(f32),
    Threshold(f32),
    Level(i16),
    Angle(i16),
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

const TOOLS: &[(&str, &str, Option<Tool>)] = &[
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
    pub(super) fn lighting_fields(
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> [Entity<InputState>; 2] {
        std::array::from_fn(|i| {
            let input = cx.new(|cx| InputState::new(w, cx));
            cx.subscribe_in(&input, w, move |this, input, event: &InputEvent, w, cx| {
                if !matches!(event, InputEvent::PressEnter { .. }) {
                    return;
                }
                let raw = input.read(cx).value();
                if let Ok(n) = raw.trim().trim_end_matches('°').parse::<i16>() {
                    this.act(
                        if i == 0 {
                            Action::Level(n)
                        } else {
                            Action::Angle(n)
                        },
                        w,
                        cx,
                    );
                } else {
                    this.app.status = "Enter a whole number".into();
                    this.focus.focus(w, cx);
                    cx.notify();
                }
            })
            .detach();
            input
        })
    }
    pub(super) fn sync_lighting_fields(&self, w: &mut Window, cx: &mut Context<Self>) {
        for (input, n) in self.lighting_inputs.iter().zip([
            self.app.settings.light_level as i16,
            self.app.settings.light_angle,
        ]) {
            let value = n.to_string();
            if !input.read(cx).focus_handle(cx).is_focused(w)
                && input.read(cx).value().as_str() != value
            {
                input.update(cx, |s, cx| s.set_value(value, w, cx));
            }
        }
    }
    pub(super) fn act(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        self.app.editor.end();
        self.focus.focus(w, cx);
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
                History { redo, count } => {
                    for _ in 0..count {
                        if redo {
                            self.app.redo()?
                        } else {
                            self.app.undo()?
                        };
                    }
                }
                Undo => self.app.undo()?,
                Redo => self.app.redo()?,
                Close => {
                    if self.confirm_close(w, cx) {
                        w.remove_window()
                    }
                }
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
                    w.open_dialog(cx, move |dialog, _, _| {
                        dialog.title(title.clone()).w(px(620.)).child(
                            div()
                                .id("license-notices")
                                .h(px(360.))
                                .overflow_y_scroll()
                                .text_sm()
                                .child(concat!(
                                    "MCSkin3D is licensed under GPL-3.0-or-later.\n",
                                    "Source: https://github.com/karilaa-dev/ae-skin-3d\n\n",
                                    "Minecraft cape artwork belongs to Mojang Studios / Microsoft and its respective creators.\n\n",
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
                Hand => {
                    self.app.settings.first_person_left_hand ^= true;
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
                Elytra => self.elytra ^= true,
                Spread(v) => self.spread = v,
                Reset => {
                    if self.app.settings.view_mode != ViewMode::FirstPerson {
                        self.viewport.reset(self.app.combined)
                    }
                }
                Model(id) => self.choose_model(&id, w, cx)?,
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
                Shape => {
                    self.circle ^= true;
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
                Strength(v) => {
                    let s = &mut self.app.settings;
                    match self.options.tool {
                        mcskin_editor::Tool::Noise => {
                            self.options.noise = v;
                            s.noise_saturation = v;
                        }
                        mcskin_editor::Tool::DarkenLighten => {
                            self.options.exposure = v;
                            s.darken_lighten_exposure = v;
                        }
                        _ => {
                            self.options.exposure = v;
                            s.dodge_burn_exposure = v;
                        }
                    }
                    settings = true;
                }
                Threshold(v) => {
                    self.options.threshold = v;
                    self.app.settings.flood_fill_threshold = v;
                    settings = true;
                }
                Level(v) => {
                    self.app.settings.light_level = v.clamp(0, 15) as u8;
                    settings = true;
                }
                Angle(v) => {
                    self.app.settings.light_angle = v.clamp(-90, 90);
                    settings = true;
                }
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

    pub(super) fn control(
        &self,
        id: impl Into<ElementId>,
        label: &str,
        key: Option<&'static str>,
        selected: bool,
        action: Action,
        cx: &Context<Self>,
    ) -> Button {
        let disabled = match &action {
            Action::Undo | Action::Menu(Menu::Undo) => !self.app.editor.can_undo(),
            Action::Redo | Action::Menu(Menu::Redo) => !self.app.editor.can_redo(),
            Action::Save => self.app.skin().is_none_or(|f| f.read_only),
            Action::SaveAll => !self.app.has_dirty(),
            Action::Mode(ViewMode::FirstPerson) => {
                !self.view_model().is_some_and(|m| m.is_player())
            }
            Action::Slot(true) => self
                .app
                .cape_slot
                .and_then(|id| self.app.documents.get(&id))
                .is_none_or(|f| f.read_only),
            _ => false,
        };
        let label = self.app.tr(label);
        let mut button = Button::new(id)
            .ghost()
            .xsmall()
            .compact()
            .selected(selected)
            .disabled(disabled)
            .accessibility_label(label.clone())
            .tooltip(label.clone())
            .on_click(cx.listener(move |this, event: &ClickEvent, w, cx| {
                if matches!(action, Action::Menu(_)) {
                    let pos = event.position();
                    let view = w.viewport_size();
                    this.menu_anchor = point(
                        (pos.x - px(12.)).clamp(px(0.), (view.width - px(247.)).max(px(0.))),
                        (pos.y + px(13.)).min(view.height * 0.3),
                    );
                }
                this.act(action.clone(), w, cx)
            }));
        if let Some(key) = key {
            button = button.child(icon(
                key,
                self.app.settings.icons,
                cx.theme().foreground,
                16.,
            ));
        } else {
            button = button.label(label);
        }
        button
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
            row = row.child(self.control(key, label, Some(key), false, cmd, cx));
            if matches!(key, "undo" | "redo") {
                let redo = key == "redo";
                let name = if redo { "Redo history" } else { "Undo history" };
                row = row.child(
                    self.control(
                        name,
                        name,
                        Some("chevron-down"),
                        false,
                        Action::Menu(if redo { Menu::Redo } else { Menu::Undo }),
                        cx,
                    )
                    .w(px(13.)),
                );
            }
        }
        let divider = || {
            div()
                .w(px(1.))
                .h(px(16.))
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
                tool == if self.camera_tool {
                    None
                } else {
                    Some(self.options.tool)
                },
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
                self.app.settings.view_mode == mode,
                Action::Mode(mode),
                cx,
            ));
        }
        row = row.child(divider());
        for (key, label, sel, cmd) in [
            ("reset", "Reset camera", false, Action::Reset),
            (
                "screenshot",
                "Copy screenshot",
                false,
                Action::Capture(false),
            ),
            (
                "skin-layers",
                "3D skin layers",
                self.app.settings.skin_layers_3d,
                Action::Layers,
            ),
            (
                "lighting",
                "Minecraft lighting",
                self.app.settings.minecraft_lighting,
                Action::Lighting,
            ),
            (
                "skin-cape",
                "Skin + Cape",
                self.app.combined,
                Action::Combine,
            ),
            ("capes", "Official capes", false, Action::Capes),
        ] {
            row = row.child(self.control(key, label, Some(key), sel, cmd, cx));
        }
        row.into_any_element()
    }

    pub(super) fn parameters(&self, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.app.settings;
        let mut row = div()
            .flex()
            .flex_wrap()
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
                false,
                Action::Menu(Menu::Model),
                cx,
            ))
            .child(self.control(
                "part-vis",
                "Parts",
                None,
                self.layers_open,
                Action::PartPanel,
                cx,
            ));
        if !self.camera_tool && !matches!(self.options.tool, Tool::Dropper | Tool::Fill) {
            row = row
                .child(self.control(
                    "brush-shape",
                    if self.circle { "Circle" } else { "Square" },
                    None,
                    false,
                    Action::Shape,
                    cx,
                ))
                .child(self.control(
                    "brush-minus",
                    "Smaller brush",
                    Some("minus"),
                    false,
                    Action::Brush(-1),
                    cx,
                ))
                .child(format!("{} px", self.options.brush.width()))
                .child(self.control(
                    "brush-plus",
                    "Larger brush",
                    Some("plus"),
                    false,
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
                            self.options.incremental,
                            Action::Incremental,
                            cx,
                        ))
                    },
                );
        }
        if !self.camera_tool {
            match self.options.tool {
                Tool::DodgeBurn | Tool::DarkenLighten | Tool::Noise => {
                    let v = if self.options.tool == Tool::Noise {
                        self.options.noise
                    } else {
                        self.options.exposure
                    };
                    row = row.child(self.slider(
                        "strength",
                        "Strength",
                        v,
                        |p| Action::Strength(p),
                        cx,
                    ));
                    if self.options.tool != Tool::Noise {
                        row = row.child(self.control(
                            "invert-effect",
                            "Invert",
                            None,
                            self.options.inverted,
                            Action::Invert,
                            cx,
                        ));
                    }
                }
                Tool::Fill => {
                    row = row.child(self.slider(
                        "threshold",
                        "Threshold",
                        self.options.threshold,
                        Action::Threshold,
                        cx,
                    ))
                }
                _ => {}
            }
        }
        if s.view_mode == ViewMode::FirstPerson {
            row = row.child(self.control(
                "hand",
                if s.first_person_left_hand {
                    "Left hand"
                } else {
                    "Right hand"
                },
                None,
                false,
                Action::Hand,
                cx,
            ));
        }
        if s.view_mode != ViewMode::Texture
            && (s.minecraft_lighting || s.view_mode == ViewMode::FirstPerson)
        {
            row = row
                .child(self.slider(
                    "light",
                    "Brightness",
                    s.light_level as f32 / 15.,
                    |v| Action::Level((v * 15.).round() as i16),
                    cx,
                ))
                .child(self.slider(
                    "angle",
                    "Angle",
                    (s.light_angle as f32 + 90.) / 180.,
                    |v| Action::Angle((v * 180. - 90.).round() as i16),
                    cx,
                ))
                .child(
                    self.control(
                        "surround",
                        "Surroundings",
                        None,
                        s.light_surroundings,
                        Action::Surroundings,
                        cx,
                    )
                    .disabled(!s.minecraft_lighting),
                )
                .child(
                    self.control(
                        "angle-default",
                        "Default angle",
                        Some("reset-angle"),
                        false,
                        Action::Angle(0),
                        cx,
                    )
                    .disabled(!s.minecraft_lighting),
                );
        }
        row.into_any_element()
    }

    fn slider(
        &self,
        id: &'static str,
        title: &str,
        value: f32,
        action: fn(f32) -> Action,
        cx: &Context<Self>,
    ) -> AnyElement {
        use std::{cell::Cell, rc::Rc};
        let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let measured = bounds.clone();
        let drag = bounds.clone();
        let val = move |p: Point<Pixels>, b: Bounds<Pixels>| -> f32 {
            (f32::from(p.x - b.origin.x) / f32::from(b.size.width).max(1.)).clamp(0., 1.)
        };
        let disabled = matches!(id, "light" | "angle") && !self.app.settings.minecraft_lighting;
        let label = match id {
            "light" => format!("{}", (value * 15.).round() as i32),
            "angle" => format!("{}°", (value * 180. - 90.).round() as i32),
            _ => format!("{}%", (value * 100.).round() as u32),
        };
        let number = match id {
            "light" | "angle" => div()
                .w(px(if id == "angle" { 40. } else { 31. }))
                .child(
                    Input::new(&self.lighting_inputs[usize::from(id == "angle")])
                        .xsmall()
                        .disabled(disabled)
                        .aria_label(title.to_owned()),
                )
                .into_any_element(),
            _ => label.into_any_element(),
        };
        let fg = cx.theme().primary;
        div()
            .when(disabled, |s| s.opacity(0.5))
            .flex()
            .items_center()
            .gap_1()
            .px_1()
            .child(self.app.tr(title))
            .child(
                div()
                    .id(id)
                    .relative()
                    .w(px(44.))
                    .h(px(20.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .child(
                        canvas(
                            move |b, _, _| measured.set(b),
                            move |b, (), w, _| {
                                let y = b.center().y;
                                let track = Bounds::new(
                                    point(b.origin.x, y - px(1.)),
                                    size(b.size.width, px(2.)),
                                );
                                w.paint_quad(fill(track, fg.opacity(0.32)));
                                w.paint_quad(fill(
                                    Bounds::new(
                                        point(
                                            b.origin.x + (b.size.width - px(5.)) * value,
                                            y - px(5.),
                                        ),
                                        size(px(5.), px(10.)),
                                    ),
                                    fg,
                                ));
                            },
                        )
                        .size_full(),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                            if !disabled {
                                this.act(action(val(e.position, bounds.get())), w, cx)
                            }
                        }),
                    )
                    .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, w, cx| {
                        if !disabled && e.dragging() {
                            this.act(action(val(e.position, drag.get())), w, cx)
                        }
                    })),
            )
            .child(number)
            .into_any_element()
    }

    pub(super) fn accessories(&self, cx: &Context<Self>) -> AnyElement {
        let slot_name = |slot: Option<u64>, default: &str| {
            slot.and_then(|id| self.app.documents.get(&id))
                .and_then(|s| s.path.file_stem())
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| default.into())
        };
        let mut row = div()
            .flex()
            .items_center()
            .gap_1()
            .flex_wrap()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(self.control(
                "skin-slot",
                &slot_name(self.app.skin_slot, "Choose skin"),
                None,
                false,
                Action::Menu(Menu::Skin),
                cx,
            ))
            .child(self.control(
                "cape-slot",
                &slot_name(self.app.cape_slot, "Choose cape"),
                None,
                false,
                Action::Menu(Menu::Cape),
                cx,
            ))
            .child(self.control(
                "edit-skin",
                "Edit skin",
                None,
                self.app.active == self.app.skin_slot,
                Action::Slot(false),
                cx,
            ))
            .child(self.control(
                "edit-cape",
                "Edit cape",
                None,
                self.app.cape_slot.is_some() && self.app.active == self.app.cape_slot,
                Action::Slot(true),
                cx,
            ))
            .child(self.control(
                "cape-mode",
                if self.elytra { "Elytra" } else { "Cape" },
                None,
                self.elytra,
                Action::Elytra,
                cx,
            ));
        if self.elytra {
            row = row.child(self.slider("spread", "Spread", self.spread, Action::Spread, cx));
        }
        row.into_any_element()
    }

    pub(super) fn menu_bar(&self, cx: &Context<Self>) -> AnyElement {
        let mut bar = div()
            .flex()
            .items_center()
            .h(px(30.))
            .px_1()
            .flex_shrink_0()
            .border_b_1()
            .border_color(cx.theme().border);
        for (text, m) in [
            ("File", Menu::File),
            ("Edit", Menu::Edit),
            ("View", Menu::View),
            ("Tools", Menu::Tools),
            ("Options", Menu::Options),
            ("Help", Menu::Help),
        ] {
            bar = bar.child(self.control(
                text,
                text,
                None,
                self.menu == Some(m),
                Action::Menu(m),
                cx,
            ));
        }
        bar.into_any_element()
    }

    fn menu_items(&mut self, m: Menu) -> Vec<(String, Action)> {
        use self::Action::*;
        let items = match m {
            super::Menu::File => vec![
                ("New skin", New),
                ("Open PNG…", Open),
                ("Import skins…", Import),
                ("Import Minecraft player…", Download),
                ("Save", Save),
                ("Save as…", SaveAs),
                ("Save all", SaveAll),
                ("Close", Close),
            ],
            super::Menu::Edit => vec![
                ("Undo", Undo),
                ("Redo", Redo),
                ("Swap colors", Swap),
                ("Edit swatches", SwatchEdit),
                ("Add swatch", SwatchAdd),
                ("Remove selected swatch", SwatchRemove),
                ("Import palette…", PaletteFile(false)),
                ("Export palette…", PaletteFile(true)),
                ("Resize texture…", ResizeExact),
                ("Double resolution", Resize(true)),
                ("Halve resolution", Resize(false)),
            ],
            super::Menu::View => vec![
                ("3D", Mode(ViewMode::Perspective)),
                ("2D", Mode(ViewMode::Texture)),
                ("Hybrid", Mode(ViewMode::Hybrid)),
                ("First person", Mode(ViewMode::FirstPerson)),
                ("Model…", Menu(super::Menu::Model)),
                ("Visible parts…", Menu(super::Menu::Parts)),
                ("Reset camera", Reset),
                ("Grid", Grid),
                ("Checkerboard", Checker),
                ("Texture guide", Guide),
                ("Texture guide style…", Menu(super::Menu::Overlays)),
                ("Grass", Grass),
                ("Ghost hidden parts", Ghost),
                ("Minecraft lighting", Lighting),
                ("3D skin layers", Layers),
                ("Skin + Cape", Combine),
                ("Official capes…", Capes),
                ("Copy screenshot", Capture(false)),
                ("Save screenshot…", Capture(true)),
            ],
            super::Menu::Tools => TOOLS
                .iter()
                .map(|(_, t, k)| (*t, Tool(*k)))
                .chain([
                    ("Brush presets…", Menu(super::Menu::Brushes)),
                    ("Load brush PNG…", BrushFile),
                ])
                .collect(),
            super::Menu::Options => vec![
                ("Settings…", Settings),
                ("Keyboard shortcuts…", Shortcuts),
                ("Language editor…", LanguageEditor),
                ("Import custom model…", CustomModel),
                ("Square / wheel color picker", Wheel),
            ],
            super::Menu::Help => vec![
                ("Check for updates", Update),
                (
                    if self.app.settings.auto_update {
                        "✓  Check at startup"
                    } else {
                        "Check at startup"
                    },
                    AutoUpdate,
                ),
                ("Licenses and credits", Licenses),
                (
                    "Planet Minecraft submission",
                    HelpLink("https://www.planetminecraft.com/mod/mcskin3d/"),
                ),
                (
                    "MCSkin3D on GitHub",
                    HelpLink("https://github.com/karilaa-dev/mcskin3d"),
                ),
            ],
            super::Menu::Undo | super::Menu::Redo => {
                let redo = m == super::Menu::Redo;
                return self
                    .app
                    .editor
                    .history(redo)
                    .enumerate()
                    .map(|(i, (id, tool, count))| {
                        let name = self
                            .app
                            .documents
                            .get(&id)
                            .and_then(|f| f.path.file_name())
                            .unwrap_or_default()
                            .to_string_lossy();
                        let tool = TOOLS
                            .iter()
                            .find(|(_, _, t)| *t == Some(tool))
                            .map(|(_, s, _)| s.split(" (").next().unwrap_or(s))
                            .unwrap_or("Brush");
                        (
                            format!("{name} · {tool} ({count} px)"),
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
                let mut ids = self.app.model_ids();
                ids.sort_by_key(|name| (!name.starts_with("Players/"), name.clone()));
                return ids
                    .into_iter()
                    .map(|id| {
                        let label = if self.app.skin().is_some_and(|s| s.model == id) {
                            format!("✓  {id}")
                        } else {
                            id.clone()
                        };
                        (label, Model(id))
                    })
                    .collect();
            }
            super::Menu::Parts => {
                return self
                    .view_model()
                    .map(|m| {
                        m.parts
                            .into_iter()
                            .map(|p| {
                                let checked = p.visible ^ self.hidden.contains(&p.name);
                                (
                                    format!("{}  {}", if checked { "✓" } else { "·" }, p.name),
                                    Part(p.name),
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();
            }
            super::Menu::Skin | super::Menu::Cape => {
                let cape = m == super::Menu::Cape;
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
        };
        items
            .into_iter()
            .map(|(s, a)| (self.app.tr(s), a))
            .collect()
    }

    pub(super) fn menu_overlay(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let m = self.menu.expect("open menu");
        let items = self.menu_items(m);
        let mut list = div()
            .id("menu-items")
            .occlude()
            .absolute()
            .top(self.menu_anchor.y)
            .left(self.menu_anchor.x)
            .track_scroll(&self.menu_scroll)
            .bg(cx.theme().background)
            .w(px(245.))
            .max_h(relative(0.7))
            .overflow_y_scroll()
            .border_1()
            .border_color(cx.theme().border)
            .rounded_md()
            .shadow_lg()
            .p_1();
        for (i, (label, action)) in items.into_iter().enumerate() {
            list = list.child(
                div()
                    .id(("menu-command", i))
                    .py_1()
                    .px_2()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|s| s.bg(cx.theme().muted))
                    .when(self.menu_index == Some(i), |s| s.bg(cx.theme().muted))
                    .child(label)
                    .on_click(cx.listener(move |this, _, w, cx| this.act(action.clone(), w, cx))),
            );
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
                "up" if len > 0 => {
                    self.menu_index = Some(self.menu_index.map_or(len - 1, |i| (i + len - 1) % len))
                }
                "down" if len > 0 => {
                    self.menu_index = Some(self.menu_index.map_or(0, |i| (i + 1) % len))
                }
                "home" if len > 0 => self.menu_index = Some(0),
                "end" if len > 0 => self.menu_index = Some(len - 1),
                "enter" | "space" => {
                    if let Some((_, a)) = self.menu_index.and_then(|i| items.get(i)) {
                        self.act(a.clone(), w, cx);
                    }
                }
                key if key.chars().count() == 1 => {
                    let letter = key.to_lowercase();
                    self.menu_index = items.iter().position(|(label, _)| {
                        label
                            .trim_start_matches("✓  ")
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
