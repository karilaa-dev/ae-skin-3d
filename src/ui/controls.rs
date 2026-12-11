use super::{
    chrome::{self, ICON, ICON_BUTTON, LABEL_ICON, Look},
    sliders::Parameter,
    *,
};
use gpui_kit::{
    base::{A11yDisabledExt as _, Button as HitRegion},
    component::{Disableable as _, Sizable as _, popover::Popover, switch::Switch},
};
use mcskin_editor::{ResizeMode, Tool};
mod placement;
pub(super) use placement::PLACEMENT_TOOLS;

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
    OpenScenes,
    OpenGallery,
    SelectScene(mcskin_storage::SceneId),
    SceneSettings(mcskin_storage::SceneId),
    Download,
    Capes,
    Update,
    AutoUpdate,
    Licenses,
    HelpLink(&'static str),
    Mode(ViewMode),
    Split(PreviewSide),
    DefaultLayout,
    TogglePreview,
    FinishPlacement,
    Place(PlacementTool),
    TimePreset(u16),
    Tool(Option<Tool>),
    Grid,
    Grass,
    ShowMobs,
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
    Walk,
    Menu(Menu),
    Model(model_picker::Target),
    Part(String),
    PartGroup(&'static str),
    PartPanel,
    Brush(i32),
    BrushPreset(brushes::Preset),
    CircleBrush(bool),
    Incremental,
    EffectMode(bool),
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
}

pub(super) const VIEW_MODES: [(&str, &str, ViewMode); 4] = [
    ("view-3d", "3D", ViewMode::Perspective),
    ("view-2d", "2D", ViewMode::Texture),
    ("hybrid", "Hybrid", ViewMode::Hybrid),
    ("first-person", "First person", ViewMode::FirstPerson),
];

/// Display toggles that sit beside the view modes, in the order they fold away.
const DISPLAY_TOGGLES: [(&str, &str, Action); 4] = [
    ("skin-layers", "Raised outer layer", Action::Layers),
    ("lighting", "Minecraft lighting", Action::Lighting),
    ("skin-cape", "Skin + Cape", Action::Combine),
    ("capes", "Official capes", Action::Capes),
];

/// Tools that use a hint in place of settings.
fn tool_hint(tool: Option<Tool>, mode: ViewMode) -> Option<&'static str> {
    match tool {
        None if mode == ViewMode::Texture => Some("Drag to pan, scroll to zoom"),
        None if mode == ViewMode::FirstPerson => Some("Drag to look around"),
        None => Some("Drag to orbit, middle-drag to pan, scroll to zoom"),
        Some(Tool::Dropper) => Some("Click for primary, Shift-click for secondary"),
        _ => None,
    }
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
    pub(super) fn action_visible(&self, action: &Action) -> bool {
        !matches!(action, Action::Layers) || self.app.settings.skin_layers_mod
    }

    pub(super) fn display_toggles(
        &self,
    ) -> impl Iterator<Item = (&'static str, &'static str, Action)> + '_ {
        DISPLAY_TOGGLES
            .into_iter()
            .filter(|(_, _, action)| self.action_visible(action))
    }

    pub(super) fn act(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        use self::Action::*;
        use mcskin_editor::Tool as T;
        if !self.action_visible(&action) {
            return;
        }
        if self.walkthrough_active() {
            // Native menus can dispatch directly, without a canvas input event.
            if matches!(
                action,
                Mode(_)
                    | Split(_)
                    | DefaultLayout
                    | TogglePreview
                    | OpenScenes
                    | OpenGallery
                    | SelectScene(_)
                    | Settings
            ) {
                self.exit_walkthrough(cx);
            } else {
                return;
            }
        }
        self.menu = None;
        if !self.parts_locked
            && !matches!(
                action,
                PartPanel | Part(_) | PartGroup(_) | InterfaceZoom(_)
            )
        {
            self.layers_open = false;
        }
        if !matches!(action, InterfaceZoom(_)) {
            self.app.editor.end();
            // Swatch actions leave keyboard navigation in the palette.
            if matches!(
                action,
                Swap | SwatchAdd | SwatchRemove | SwatchEdit | PaletteFile(_)
            ) && self.palette_contains_focus(w, cx)
            {
                self.focus_swatches(w, cx);
            } else if !matches!(action, Part(_) | PartGroup(_)) {
                // Part visibility controls retain focus for repeated Space and Tab.
                self.focus.focus(w, cx);
            }
        }
        let mut settings = false;
        let mut invalidate_viewport = match &action {
            New | Open | Import | Save | SaveAll | SaveAs | Close | Quit | InterfaceZoom(_)
            | LanguageEditor | Shortcuts | Settings | Download | Capes | Update | AutoUpdate
            | HelpLink(_) | Licenses | Menu(_) | PartPanel | Incremental | SwatchEdit
            | SwatchAdd | SwatchRemove | ResizeExact | Capture(_) | CustomModel | BrushFile
            | PaletteFile(_) | OpenScenes | OpenGallery | SelectScene(_) | SceneSettings(_) => {
                false
            }
            Tool(_) | SavedBrush(_) | CircleBrush(_) | BrushPreset(_) | Brush(_)
            | EffectMode(_) | Swap => self.viewport.has_hover(),
            _ => true,
        };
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
                OpenScenes => self.open_scenes(w, cx),
                OpenGallery => self.open_gallery(w, cx),
                SelectScene(id) => self.select_scene(id, cx),
                SceneSettings(scene) => self.open_scene_settings_for(scene, w, cx),
                Download => self.panels.show_download = true,
                Capes => self.panels.show_capes = true,
                Update => crate::updates::check(true, w, cx),
                AutoUpdate | Grid | Grass | ShowMobs | Guide | Ghost | Checker | Lighting
                | Layers | Surroundings => {
                    let s = &mut self.app.settings;
                    match action {
                        AutoUpdate => s.auto_update ^= true,
                        Grid => s.grid ^= true,
                        Grass => s.grass ^= true,
                        ShowMobs => s.scene_show_mobs ^= true,
                        Guide => s.texture_overlay ^= true,
                        Ghost => s.ghost ^= true,
                        Checker => s.checkerboard ^= true,
                        Lighting => s.set_minecraft_lighting(!s.minecraft_lighting),
                        Layers => s.skin_layers_3d ^= true,
                        Surroundings => s.light_surroundings ^= true,
                        _ => unreachable!(),
                    }
                    settings = true;
                }
                HelpLink(url) => cx.open_url(url),
                Licenses => self.panels.show_licenses = true,
                Menu(m) => {
                    if m == super::Menu::Model {
                        self.model_folder.clear();
                    }
                    self.open_menu(m);
                }
                TogglePreview => {
                    if self.detached.is_some() {
                        self.dock_preview(cx);
                    } else {
                        self.open_preview(w, cx);
                    }
                }
                Mode(_) | Split(_) | DefaultLayout => {
                    let mode = match action {
                        Mode(mode) => mode,
                        DefaultLayout => {
                            self.app.settings.preview_side = PreviewSide::default();
                            self.app.settings.preview_fraction = 0.5;
                            ViewMode::Hybrid
                        }
                        Split(side) => {
                            self.app.settings.preview_side = side;
                            ViewMode::Hybrid
                        }
                        _ => unreachable!(),
                    };
                    if mode == ViewMode::FirstPerson
                        && self.view_supports_first_person() != Some(true)
                    {
                        return Ok(());
                    }
                    self.dock_preview(cx);
                    self.leave_notes();
                    self.project_ui.keep_sheet = false;
                    if !self.placement_active() || mode != ViewMode::Perspective {
                        if self.placement_active() {
                            self.set_placement_tool(None, cx);
                        }
                        self.app.settings.view_mode = mode;
                        settings = true;
                    }
                }
                FinishPlacement => self.set_placement_tool(None, cx),
                Place(tool) => {
                    if self.placement_active() {
                        self.set_placement_tool(Some(tool), cx);
                    }
                }
                TimePreset(time) => {
                    if self.app.settings.scene_time_visible() {
                        self.app.settings.scene_time = time;
                        settings = true;
                    }
                }
                Tool(tool) => {
                    if self.placement_active() {
                        self.set_placement_tool(None, cx);
                    }
                    self.select_tool(tool);
                }
                Overlay(name) => {
                    self.app.settings.texture_overlay = true;
                    self.app.settings.overlay = name;
                    settings = true;
                }
                SavedBrush(path) => self.load_brush(&path)?,
                SetHand(hand) => {
                    self.app.settings.first_person_left_hand = hand == mcskin_renderer::Hand::Left;
                    settings = true;
                }
                Combine => self.app.set_combined(!self.app.combined)?,
                Slot(cape) => self.app.edit_slot(cape)?,
                SelectFile(path, cape) => self.app.select_slot(&path, cape)?,
                ClearCape => self.app.clear_cape()?,
                Elytra(enabled) => self.elytra = enabled,
                Walk => self.enter_walkthrough(w, cx),
                Reset => {
                    if self.placement_active() {
                        self.frame_scene_player();
                    } else if self.view_mode() == ViewMode::FirstPerson {
                        self.viewport.camera.reset_look();
                    } else {
                        self.viewport.reset(self.app.combined);
                        if self.app.settings.active_scene().supports_rotation() {
                            self.frame_scene_player();
                        }
                    }
                }
                Model(target) => {
                    if let Some(id) = target.open(&mut self.model_folder) {
                        self.choose_model(&id, w, cx)?;
                    } else {
                        invalidate_viewport = false;
                        self.open_menu(super::Menu::Model);
                    }
                }
                PartPanel => self.layers_open ^= true,
                PartGroup(kind) => {
                    if let Some(model) = self.view_model() {
                        let group = model.parts.iter().filter(|p| p.kind == kind);
                        let show = !group
                            .clone()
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
                    self.set_brush_size(self.options.brush.width().clamp(1, 256));
                    settings = true;
                }
                BrushPreset(preset) => {
                    self.circle = preset.is_circle();
                    self.app.settings.brush_circle = self.circle;
                    self.set_brush_size(preset.size());
                    settings = true;
                }
                Brush(delta) => {
                    self.set_brush_size(
                        self.options
                            .brush
                            .width()
                            .saturating_add_signed(delta)
                            .clamp(1, 256),
                    );
                    settings = true;
                }
                Incremental => {
                    self.options.incremental ^= true;
                    let s = &mut self.app.settings;
                    match self.options.tool {
                        T::DodgeBurn => s.dodge_burn_incremental = self.options.incremental,
                        T::DarkenLighten => s.darken_lighten_incremental = self.options.incremental,
                        _ => s.pencil_incremental = self.options.incremental,
                    }
                    settings = true;
                }
                EffectMode(inverted) => {
                    match self.options.tool {
                        T::DodgeBurn => self.burn = inverted,
                        T::DarkenLighten => self.darken = inverted,
                        _ => return Ok(()),
                    }
                    self.options.inverted = inverted;
                }
                Swap => {
                    std::mem::swap(&mut self.options.color, &mut self.options.secondary);
                    std::mem::swap(&mut self.selected_swatch, &mut self.color.secondary_swatch);
                    self.color.swap_state();
                }
                SwatchEdit => self.toggle_swatch_edit(w, cx),
                SwatchAdd => {
                    let s = &mut self.app.settings;
                    s.swatch_names.resize(s.swatches.len(), String::new());
                    s.swatch_names.push("New Color".into());
                    s.swatches.push(self.options.color);
                    self.selected_swatch = Some(s.swatches.len() - 1);
                    settings = true;
                }
                SwatchRemove => {
                    let s = &mut self.app.settings;
                    if let Some(i) = self
                        .selected_swatch
                        .take()
                        .filter(|i| *i < s.swatches.len())
                    {
                        s.swatches.remove(i);
                        self.color.secondary_swatch =
                            self.color
                                .secondary_swatch
                                .and_then(|sec| match sec.cmp(&i) {
                                    std::cmp::Ordering::Greater => Some(sec - 1),
                                    std::cmp::Ordering::Equal => None,
                                    std::cmp::Ordering::Less => Some(sec),
                                });
                        self.selected_swatch = s.swatches.len().checked_sub(1).map(|l| i.min(l));
                        if i < s.swatch_names.len() {
                            s.swatch_names.remove(i);
                        }
                        settings = true;
                    }
                }
                ResizeExact => self.size_dialog(w, cx)?,
                Resize(larger) => {
                    if let Some(img) = self.app.image() {
                        let (w, h) = img.dimensions();
                        let scale = |n: u32| {
                            if larger {
                                n.saturating_mul(2)
                            } else {
                                (n / 2).max(1)
                            }
                        };
                        self.app.resize(scale(w), scale(h), ResizeMode::Scale)?;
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
        match (settings, invalidate_viewport) {
            (true, true) => self.persist(cx),
            (true, false) => self.persist_ui(cx),
            (false, true) => self.changed(cx),
            (false, false) => self.ui_changed(cx),
        }
    }

    fn open_menu(&mut self, menu: Menu) {
        self.menu = Some(menu);
        self.menu_index = None;
        self.menu_scroll = ScrollHandle::new();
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
        self.leave_notes();
        self.camera_tool = tool.is_none();
        let Some(tool) = tool else {
            return;
        };
        let s = &self.app.settings;
        self.options.tool = tool;
        self.options.inverted = match tool {
            Tool::DodgeBurn => self.burn,
            Tool::DarkenLighten => self.darken,
            _ => false,
        };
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
        self.custom_brush = None;
        self.app.settings.brush_size = n;
        self.options.brush = if self.circle {
            Brush::circle(n)
        } else {
            Brush::square(n)
        };
    }

    pub(super) fn save_as(&self, cx: &mut Context<Self>) {
        let Some(doc) = self.app.skin() else { return };
        let dir = self.app.save_as_directory();
        let Some(id) = self.app.active else {
            return;
        };
        let name = doc.path.file_name().and_then(|n| n.to_str());
        let export = self
            .app
            .project()
            .is_some()
            .then(|| format!("{}.png", name.unwrap_or("Skin")));
        let path = cx.prompt_for_new_path(&dir, export.as_deref().or(name));
        cx.spawn(async move |this, cx| {
            let r: Result<Option<PathBuf>> = async { path.await? }.await;
            let _ = this.update(cx, |this, cx| {
                let res = r.and_then(|p| {
                    p.map_or(Ok(()), |p| {
                        anyhow::ensure!(
                            this.app.active == Some(id),
                            "The selected skin has changed"
                        );
                        this.app.save_as(&p)
                    })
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
                async { Ok(paths.await??.and_then(|p| p.into_iter().next())) }.await;
            let _ = this.update_in(cx, |this, w, cx| {
                let res = r.and_then(|p| {
                    if let Some(p) = p {
                        if brush {
                            this.load_brush(&p)?;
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
            Action::Walk => !self.can_walkthrough(),
            Action::Place(_) | Action::FinishPlacement => !self.placement_active(),
            Action::Undo | Action::Menu(Menu::Undo) => !self.app.editor.can_undo(),
            Action::Redo | Action::Menu(Menu::Redo) => !self.app.editor.can_redo(),
            Action::PartPanel => self.view_supports_first_person().is_none(),
            Action::Grass => self.app.settings.scene.has_time(),
            Action::ShowMobs => self.app.settings.scene != mcskin_storage::SceneKind::Litematica,
            Action::Surroundings => {
                !self.app.settings.minecraft_lighting || self.app.settings.scene.has_time()
            }
            Action::Save => self.app.skin().is_none_or(|f| f.read_only),
            Action::SaveAll => !self.app.has_dirty(),
            Action::SwatchRemove => self.selected_swatch.is_none(),
            Action::Mode(ViewMode::FirstPerson) => self.view_supports_first_person() != Some(true),
            Action::Slot(true) => self
                .app
                .cape_slot
                .and_then(|id| self.app.documents.get(&id))
                .is_none_or(|f| f.read_only),
            _ => false,
        }
    }

    /// Runs an action from a button. A menu opens below the pointer.
    fn on_action(
        &self,
        action: Action,
        cx: &Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, event: &ClickEvent, w, cx| {
            this.click_action(action.clone(), event, w, cx)
        })
    }

    fn click_action(
        &mut self,
        action: Action,
        event: &ClickEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(action, Action::Menu(_)) {
            let pos = event.position();
            let view = w.viewport_size();
            self.menu_anchor = point(
                (pos.x - ui_size(12.).to_pixels(w.rem_size())).clamp(
                    px(0.),
                    (view.width - ui_size(247.).to_pixels(w.rem_size())).max(px(0.)),
                ),
                if action == Action::Menu(Menu::Brushes) {
                    pos.y + ui_size(16.).to_pixels(w.rem_size())
                } else {
                    (pos.y + ui_size(13.).to_pixels(w.rem_size())).min(view.height * 0.3)
                },
            );
        }
        self.act(action, w, cx)
    }

    /// A button for an action. With an icon key it is a square icon button that
    /// names itself in a tooltip; otherwise it is a framed text button, or a menu
    /// with a chevron. `pressed` makes it a toggle.
    pub(super) fn control(
        &self,
        id: impl Into<ElementId>,
        label: &str,
        key: Option<&'static str>,
        pressed: Option<bool>,
        action: Action,
        cx: &Context<Self>,
    ) -> HitRegion {
        let disabled = self.action_disabled(&action);
        let menu = match action {
            Action::Menu(m) => Some(m),
            _ => None,
        };
        let open = menu.is_some_and(|m| self.menu == Some(m));
        let button = if let Some(key) = key {
            self.icon_button(id, key, label, pressed == Some(true) || open, disabled, cx)
        } else if menu.is_some() {
            self.menu_button(id, Look::Outline, None, self.app.tr(label), open, cx)
                .disabled(disabled)
        } else {
            let text = SharedString::from(self.app.tr(label));
            chrome::button(id, Look::Outline, pressed == Some(true), disabled, cx)
                .accessibility_label(text.clone())
                .child(text)
        };
        button
            .when_some(pressed, |button, on| {
                button.aria_toggled(chrome::toggled(on))
            })
            .when(menu.is_some(), |button| button.aria_expanded(open))
            .on_click(self.on_action(action, cx))
    }

    /// Mutually exclusive actions as a segmented control. Without labels each
    /// segment is an icon that names itself in a tooltip.
    fn choice_group(
        &self,
        id: &'static str,
        choices: &[(&'static str, Option<&'static str>, Action)],
        selected: Option<usize>,
        track: bool,
        labels: bool,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.theme();
        chrome::segmented(track, cx).children(choices.iter().enumerate().map(
            |(i, (label, key, action))| {
                let on = Some(i) == selected;
                let text = SharedString::from(self.app.tr(label));
                let layout = on && *action == Action::Mode(ViewMode::Hybrid);
                let color = if on || !track {
                    theme.foreground
                } else {
                    theme.muted_foreground
                };
                chrome::segment((id, i), on, self.action_disabled(action), track, cx)
                    .accessibility_label(text.clone())
                    .when_some(*key, |segment, key| {
                        segment.child(self.glyph(
                            key,
                            color,
                            if labels { LABEL_ICON } else { ICON },
                        ))
                    })
                    .map(|segment| {
                        if labels || key.is_none() {
                            segment.child(text)
                        } else if layout {
                            segment.w(ui_size(46.)).px_0().gap(ui_size(3.))
                        } else {
                            segment
                                .w(ui_size(if track { 30. } else { ICON_BUTTON }))
                                .px_0()
                                .tooltip(chrome::tip(text))
                        }
                    })
                    .map(|segment| {
                        if layout {
                            self.preview_layout_trigger(segment, cx)
                        } else {
                            segment.on_click(self.on_action(action.clone(), cx))
                        }
                    })
            },
        ))
    }

    /// A square toolbar button.
    pub(super) fn bar_control(
        &self,
        key: &'static str,
        label: &str,
        pressed: Option<bool>,
        action: Action,
        cx: &Context<Self>,
    ) -> HitRegion {
        self.control(key, label, Some(key), pressed, action, cx)
    }

    pub(super) fn bar_divider(&self, cx: &Context<Self>) -> Div {
        chrome::divider(cx).mx(ui_size(8.))
    }

    fn history_control(&self, redo: bool, cx: &Context<Self>) -> Div {
        let (key, label, menu, id, name) = if redo {
            ("redo", "Redo", Menu::Redo, "redo-history", "Redo history")
        } else {
            ("undo", "Undo", Menu::Undo, "undo-history", "Undo history")
        };
        let action = if redo { Action::Redo } else { Action::Undo };
        let open = self.menu == Some(menu);
        let name = SharedString::from(self.app.tr(name));
        div()
            .flex()
            .items_center()
            .child(self.bar_control(key, label, None, action, cx))
            .child(
                chrome::button(
                    id,
                    Look::Ghost,
                    open,
                    self.action_disabled(&Action::Menu(menu)),
                    cx,
                )
                .w(ui_size(16.))
                .h(ui_size(ICON_BUTTON))
                .px_0()
                .aria_expanded(open)
                .accessibility_label(name.clone())
                .tooltip(chrome::tip(name))
                .child(self.glyph("chevron-down", cx.theme().muted_foreground, 12.))
                .on_click(self.on_action(Action::Menu(menu), cx)),
            )
    }

    /// Save and history, shared by the toolbar and the floating layout's tab row.
    pub(super) fn document_actions(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(2.))
            .child(self.bar_control("save", "Save", None, Action::Save, cx))
            .child(self.bar_control("save-all", "Save all", None, Action::SaveAll, cx))
            .child(self.bar_divider(cx))
            .child(self.history_control(false, cx))
            .child(self.history_control(true, cx))
    }

    pub(super) fn tool_buttons(&self, cx: &Context<Self>) -> Div {
        let active = (!self.camera_tool).then_some(self.options.tool);
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(2.))
            .children(TOOLS.iter().map(|&(key, label, tool)| {
                self.bar_control(
                    key,
                    label,
                    Some(!self.notes_mode() && tool == active),
                    Action::Tool(tool),
                    cx,
                )
            }))
    }

    /// In a folded toolbar the mode icon still opens the list of modes,
    /// so only the arrow opens the layout menu.
    fn preview_layout_trigger(&self, button: HitRegion, cx: &Context<Self>) -> HitRegion {
        let open = self.menu == Some(Menu::PreviewLayout);
        let label = SharedString::from(self.app.tr("3D preview layout"));
        button
            .aria_expanded(open)
            .accessibility_label(format!("{} · {label}", self.app.tr("Hybrid")))
            .when(!open, |s| s.tooltip(chrome::tip(label)))
            .child(self.glyph("chevron-down", cx.theme().foreground, 12.))
            .on_click(self.on_action(Action::Menu(Menu::PreviewLayout), cx))
    }

    /// The view modes as one segmented control, with or without their names.
    /// Inside a pill the track is dropped.
    pub(super) fn view_mode_group(&self, labels: bool, track: bool, cx: &Context<Self>) -> Div {
        let mode = self.view_mode();
        let choices = VIEW_MODES.map(|(key, label, m)| (label, Some(key), Action::Mode(m)));
        let selected = VIEW_MODES.iter().position(|&(_, _, m)| m == mode);
        self.choice_group("view-modes", &choices, selected, track, labels, cx)
    }

    pub(super) fn display_toggle(
        &self,
        key: &'static str,
        label: &str,
        action: Action,
        cx: &Context<Self>,
    ) -> HitRegion {
        let s = &self.app.settings;
        let pressed = match action {
            Action::Layers => Some(s.skin_layers_3d),
            Action::Lighting => Some(s.minecraft_lighting),
            Action::Combine => Some(self.app.combined),
            _ => None,
        };
        self.bar_control(key, label, pressed, action, cx)
    }

    pub(super) fn toolbar(&self, room: f32, cx: &mut Context<Self>) -> AnyElement {
        if let Some(tool) = self.placement_tool {
            return div()
                .id("placement-toolbar")
                .flex()
                .items_center()
                .min_h(ui_size(44.))
                .px(ui_size(10.))
                .py(ui_size(5.))
                .border_b_1()
                .border_color(cx.theme().border)
                .child(self.placement_controls(tool, room - 20., true, cx))
                .into_any_element();
        }
        // Widths in unzoomed pixels: padding, save, divider, history, divider, tools.
        const TOOLS_END: f32 = 10. + 62. + 17. + 94. + 17. + 286.;
        // Reserve the arrow's width so selecting Hybrid never folds its own button.
        const MODES: f32 = 4. * 30. + 3. * 2. + 4. + 16.;
        const COMPACT_MODES: f32 = 26. + 20. + 4.;
        const END: f32 = 8. + 17. + 10.;
        // Display toggles fold into a menu first, then the view modes into a dropdown.
        let toggle_count = self.display_toggles().count() as f32;
        let toggle_width = toggle_count * ICON_BUTTON + (toggle_count - 1.) * 2.;
        let fold_toggles = room < TOOLS_END + MODES + END + toggle_width;
        // At the narrowest windows the bar wraps rather than scroll the menus away.
        let wrap = room < TOOLS_END + COMPACT_MODES + END + ICON_BUTTON;
        let modes_room = room - if wrap { 10. } else { TOOLS_END };
        let fold_modes = modes_room < MODES + END + ICON_BUTTON;
        let theme = cx.theme();
        let modes = if fold_modes {
            let mode = self.view_mode();
            let (key, label, _) = VIEW_MODES
                .iter()
                .find(|(_, _, m)| *m == mode)
                .copied()
                .unwrap_or(VIEW_MODES[0]);
            let open = self.menu == Some(Menu::ViewModes);
            let name = SharedString::from(format!(
                "{} ({})",
                self.app.tr("View mode"),
                self.app.tr(label)
            ));
            chrome::segmented(true, cx)
                .gap_0()
                .child(
                    chrome::segment("view-mode-menu", open, false, true, cx)
                        .w(ui_size(26.))
                        .px_0()
                        .aria_expanded(open)
                        .accessibility_label(name.clone())
                        .tooltip(chrome::tip(name))
                        .child(self.glyph(key, theme.foreground, LABEL_ICON))
                        .on_click(self.on_action(Action::Menu(Menu::ViewModes), cx)),
                )
                .when(mode == ViewMode::Hybrid, |group| {
                    let open = self.menu == Some(Menu::PreviewLayout);
                    let arrow = chrome::segment("preview-layout", open, false, true, cx)
                        .w(ui_size(20.))
                        .px_0();
                    group.child(self.preview_layout_trigger(arrow, cx))
                })
                .into_any_element()
        } else {
            self.view_mode_group(false, true, cx).into_any_element()
        };
        let toggles = if fold_toggles {
            self.bar_control(
                "more",
                "More view options",
                None,
                Action::Menu(Menu::Display),
                cx,
            )
            .into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .gap(px(2.))
                .children(
                    self.display_toggles()
                        .map(|(key, label, action)| self.display_toggle(key, label, action, cx)),
                )
                .into_any_element()
        };
        div()
            .id("tools")
            .flex()
            .items_center()
            .px(ui_size(10.))
            .flex_shrink_0()
            .map(|bar| {
                // A group wider than its row, at high zoom, still scrolls into view.
                if wrap {
                    bar.flex_wrap().min_h(ui_size(44.)).py(ui_size(6.))
                } else {
                    bar.h(ui_size(44.))
                }
                .overflow_x_scroll()
            })
            .border_b_1()
            .border_color(cx.theme().border)
            .child(self.document_actions(cx))
            .child(self.bar_divider(cx))
            .child(self.tool_buttons(cx))
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .pl(ui_size(8.))
                    .child(modes)
                    .child(self.bar_divider(cx))
                    .child(toggles),
            )
            .into_any_element()
    }

    /// The brush size as a framed − size + control, in the same frame and with the
    /// same step buttons as a number field. The size opens the brush presets.
    fn brush_stepper(&self, cx: &Context<Self>) -> Div {
        let theme = cx.theme();
        let width = self.options.brush.width();
        let height = self.options.brush.height();
        let open = self.menu == Some(Menu::Brushes);
        let step = |key: &'static str, label: &str, delta: i32| {
            let label = SharedString::from(self.app.tr(label));
            chrome::step_button(
                key,
                delta < 0,
                (delta < 0 && width <= 1) || (delta > 0 && width >= 256),
                cx,
            )
            .accessibility_label(label.clone())
            .tooltip(chrome::tip(label))
            .on_click(self.on_action(Action::Brush(delta), cx))
        };
        let size = if width == height {
            div()
                .flex()
                .items_baseline()
                .child(width.to_string())
                .child(
                    div()
                        .pl(px(2.))
                        .text_color(theme.muted_foreground)
                        .child("px"),
                )
        } else {
            div().child(format!("{width} × {height}"))
        };
        let bounds = self.brush_size_bounds.clone();
        chrome::stepper(cx)
            .child(step("minus", "Smaller brush", -1))
            .child(
                div()
                    .flex()
                    .h_full()
                    .on_children_prepainted(move |children, _, _| {
                        if let Some(rect) = children.first() {
                            bounds.set(*rect);
                        }
                    })
                    .child(
                        chrome::button("brush-size", Look::Ghost, open, false, cx)
                            .h_full()
                            .min_w(ui_size(60.))
                            .px(ui_size(5.))
                            .gap(ui_size(4.))
                            .justify_center()
                            .rounded_none()
                            .aria_expanded(open)
                            .accessibility_label(format!(
                                "{}: {width} × {height}",
                                self.app.tr("Brush presets")
                            ))
                            .when(!open, |button| {
                                button.tooltip(chrome::tip(
                                    format!(
                                        "{}\n{}",
                                        self.app.tr("Choose a brush preset"),
                                        self.app.tr(chrome::RESET_HINT)
                                    )
                                    .into(),
                                ))
                            })
                            .child(size)
                            .child(self.glyph("chevron-down", theme.muted_foreground, 12.))
                            .on_click(cx.listener(|this, event: &ClickEvent, w, cx| {
                                if event.click_count() == 2 && !event.is_keyboard() {
                                    this.reset_brush_size(w, cx);
                                } else {
                                    this.click_action(Action::Menu(Menu::Brushes), event, w, cx);
                                }
                            })),
                    ),
            )
            .child(step("plus", "Larger brush", 1))
    }

    /// Like every other value, the brush size resets on double-click. Acting
    /// closes the presets that the first click opened.
    fn reset_brush_size(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let size = mcskin_storage::Settings::default().brush_size;
        let delta = size as i32 - self.options.brush.width() as i32;
        self.act(Action::Brush(delta), w, cx);
    }

    /// The selected tool's name and settings, or a hint for tools without settings.
    /// `compact` drops the brush shape and slider labels, which stay in tooltips.
    pub(super) fn tool_settings(
        &self,
        compact: bool,
        w: &Window,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        if self.notes_mode() {
            let (key, label) = match self.project_ui.tool {
                projects::NoteTool::Pen => ("pencil", "Draw a note"),
                projects::NoteTool::Text => ("rename", "Text note"),
                projects::NoteTool::Move => ("move-axis", "Move note or reference"),
            };
            return vec![
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.glyph(key, cx.theme().foreground, LABEL_ICON))
                    .child(self.app.tr(label))
                    .into_any_element(),
                chrome::divider(cx).into_any_element(),
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(cx.theme().muted_foreground)
                    .child(self.app.tr("Right-drag to pan, scroll to zoom"))
                    .into_any_element(),
            ];
        }
        if self.walkthrough_active() {
            return vec![
                div()
                    .flex()
                    .items_center()
                    .gap(ui_size(6.))
                    .child(self.glyph("walk", cx.theme().foreground, LABEL_ICON))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .text_size(ui_size(11.))
                            .line_height(ui_size(14.))
                            .child(
                                self.app
                                    .tr("WASD move · Ctrl sprint · Shift crouch/descend"),
                            )
                            .child(
                                self.app.tr(
                                    "Space jump/rise · Double-tap Space to fly · Click to punch",
                                ),
                            ),
                    )
                    .into_any_element(),
            ];
        }
        let tool = (!self.camera_tool).then_some(self.options.tool);
        let (key, label, _) = TOOLS
            .iter()
            .find(|(_, _, t)| *t == tool)
            .copied()
            .unwrap_or(TOOLS[0]);
        let name = self.app.tr(label.split(" (").next().unwrap_or(label));
        let theme = cx.theme();
        let mut items = vec![
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(ui_size(6.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(self.glyph(key, theme.foreground, LABEL_ICON))
                .child(name)
                .into_any_element(),
            chrome::divider(cx).into_any_element(),
        ];
        if let Some(hint) = tool_hint(tool, self.view_mode()) {
            #[cfg(any(target_os = "macos", windows))]
            if tool == Some(Tool::Dropper) {
                items.push(self.screen_pick_button(cx));
                if compact {
                    return items;
                }
            }
            items.push(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(theme.muted_foreground)
                    .child(self.app.tr(hint))
                    .into_any_element(),
            );
            return items;
        }
        let tool = self.options.tool;
        let modes = match tool {
            Tool::DodgeBurn => Some(["Dodge", "Burn"]),
            Tool::DarkenLighten => Some(["Lighten", "Darken"]),
            _ => None,
        };
        if let Some(modes) = modes {
            let group = chrome::segmented(true, cx)
                .id("effect-modes")
                .role(Role::RadioGroup)
                .aria_label(self.app.tr("Effect mode"));
            let buttons = modes.into_iter().enumerate().map(|(i, mode)| {
                let inverted = i == 1;
                let active = (self.options.inverted ^ self.options.shift) == inverted;
                chrome::segment(("effect-mode", i), active, false, true, cx)
                    .role(Role::RadioButton)
                    .accessibility_label(self.app.tr(mode))
                    .tooltip(chrome::tip(
                        self.app
                            .tr("Hold Shift while painting to use the opposite mode.")
                            .into(),
                    ))
                    .child(self.app.tr(mode))
                    .on_click(self.on_action(Action::EffectMode(inverted), cx))
            });
            items.push(group.children(buttons).into_any_element());
        }
        if tool != Tool::Fill {
            items.push(
                self.choice_group(
                    "brush-shape",
                    &[
                        ("Square", Some("square"), Action::CircleBrush(false)),
                        ("Circle", Some("circle"), Action::CircleBrush(true)),
                    ],
                    self.custom_brush
                        .is_none()
                        .then_some(usize::from(self.circle)),
                    true,
                    !compact,
                    cx,
                )
                .into_any_element(),
            );
            items.push(self.brush_stepper(cx).into_any_element());
        }
        if matches!(
            tool,
            Tool::Pencil | Tool::Stamp | Tool::DodgeBurn | Tool::DarkenLighten
        ) {
            items.push(
                self.control(
                    "incremental",
                    "Incremental",
                    None,
                    Some(self.options.incremental),
                    Action::Incremental,
                    cx,
                )
                .tooltip(chrome::tip(self.app.tr("Build up paint or effect strength when the brush passes over a pixel again during the same stroke.").into()))
                .into_any_element(),
            );
        }
        match tool {
            Tool::DodgeBurn | Tool::DarkenLighten | Tool::Noise => {
                items.push(self.slider(Parameter::Strength, !compact, w, cx));
            }
            Tool::Fill => items.push(self.slider(Parameter::Threshold, !compact, w, cx)),
            _ => {}
        }
        items
    }

    /// Estimated width of `tool_settings` with the gaps between its items, in
    /// unzoomed pixels.
    pub(super) fn tool_settings_width(&self, compact: bool) -> f32 {
        if self.notes_mode() {
            return 342.;
        }
        if self.walkthrough_active() {
            return 280.;
        }
        let slider = 8. + sliders::PARAMETER_CONTROL_W + if compact { 0. } else { 70. };
        let tool = (!self.camera_tool).then_some(self.options.tool);
        let name = TOOLS
            .iter()
            .find(|(_, _, t)| *t == tool)
            .map_or(8, |(_, label, _)| {
                label.split(" (").next().unwrap_or(label).len()
            });
        let mut width = LABEL_ICON + 6. + name as f32 * 7.5 + 8. + 1.;
        #[cfg(any(target_os = "macos", windows))]
        if tool == Some(Tool::Dropper) {
            return width + 8. + 134. + if compact { 0. } else { 8. + 258. };
        }
        if tool_hint(tool, self.view_mode()).is_some() {
            return width + 8. + 120.;
        }
        let tool = self.options.tool;
        if tool != Tool::Fill {
            width += 8. + if compact { 66. } else { 172. } + 8. + 114.;
        }
        if matches!(
            tool,
            Tool::Pencil | Tool::Stamp | Tool::DodgeBurn | Tool::DarkenLighten
        ) {
            width += 8. + 98.;
        }
        match tool {
            Tool::DodgeBurn | Tool::DarkenLighten => width + slider + 8. + 138.,
            Tool::Noise | Tool::Fill => width + slider,
            _ => width,
        }
    }

    pub(super) fn lighting_visible(&self) -> bool {
        let s = &self.app.settings;
        !self.placement_active() && self.view_mode() != ViewMode::Texture && s.minecraft_lighting
    }

    pub(super) fn first_person_controls(&self, track: bool, w: &Window, cx: &Context<Self>) -> Div {
        use mcskin_renderer::Hand;
        let hand = self.choice_group(
            "first-person-hand",
            &[
                ("Left hand", None, Action::SetHand(Hand::Left)),
                ("Right hand", None, Action::SetHand(Hand::Right)),
            ],
            Some(usize::from(!self.app.settings.first_person_left_hand)),
            track,
            true,
            cx,
        );
        let fov_label = self.app.tr("First-person field of view");
        let fov = Popover::new("first-person-fov")
            .anchor(Anchor::TopRight)
            .trigger(
                chrome::button(
                    "fov-trigger",
                    if track { Look::Outline } else { Look::Ghost },
                    false,
                    false,
                    cx,
                )
                .accessibility_label(fov_label.clone())
                .tooltip(chrome::tip(fov_label.clone().into()))
                .child(format!(
                    "{} {}°",
                    self.app.tr("FOV"),
                    self.app.settings.first_person_fov
                ))
                .child(self.glyph(
                    "chevron-down",
                    cx.theme().muted_foreground,
                    12.,
                )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(fov_label)
                    .child(self.slider(Parameter::FirstPersonFov, false, w, cx))
                    .child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child(self.app.tr("Right-drag to look around while painting")),
                    ),
            );
        div().flex().items_center().gap_1().child(hand).child(fov)
    }

    fn model_name(&self) -> &str {
        self.app
            .skin()
            .map_or("Model", |s| s.model.rsplit('/').next().unwrap_or(&s.model))
    }

    /// Estimated width of `model_button`, in unzoomed pixels.
    pub(super) fn model_button_width(&self, named: bool) -> f32 {
        // 14px padding, 15px model, 12px chevron, 6px gaps and a 2px border.
        if named {
            55. + self.model_name().chars().count() as f32 * 7.5
        } else {
            49.
        }
    }

    /// The model menu, framed in a bar and borderless inside a pill. Without its
    /// name it shows the model's icon, and the name moves to the tooltip.
    pub(super) fn model_button(&self, look: Look, named: bool, cx: &Context<Self>) -> HitRegion {
        let action = Action::Menu(Menu::Model);
        let key = action.menu_icon(self.app.skin().map(|skin| skin.model.as_str()));
        let name = self.model_name().to_owned();
        let open = self.menu == Some(Menu::Model);
        let tooltip = format!("{}: {name}", self.app.tr("Model"));
        chrome::button("select-model", look, open, false, cx)
            .pl(ui_size(8.))
            .pr(ui_size(6.))
            .aria_expanded(open)
            .accessibility_label(tooltip.clone())
            .child(self.glyph(key, cx.theme().foreground, LABEL_ICON))
            .when(named, |button| button.child(div().truncate().child(name)))
            .child(self.glyph("chevron-down", cx.theme().muted_foreground, 12.))
            .tooltip(chrome::tip(tooltip.into()))
            .on_click(self.on_action(action, cx))
    }

    fn surroundings_control(&self, cx: &Context<Self>) -> HitRegion {
        self.control(
            "surround",
            "Surroundings",
            None,
            Some(self.app.settings.light_surroundings),
            Action::Surroundings,
            cx,
        )
    }

    /// Lighting settings in one row: brightness and surroundings.
    fn lighting_row(&self, w: &Window, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .child(self.parameter_with_icon(Parameter::Brightness, "brightness", w, cx))
            .child(self.surroundings_control(cx))
    }

    /// A compact brightness button that opens the lighting settings in a popover.
    /// As a `chip` it floats over the canvas in a frame of its own, and the hand
    /// choice stays beside the view modes.
    pub(super) fn lighting_popover(
        &self,
        id: &'static str,
        anchor: Anchor,
        chip: bool,
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let s = &self.app.settings;
        let theme = cx.theme();
        let open = self.lighting_open;
        let label = SharedString::from(self.app.tr("Lighting settings"));
        let trigger = chrome::button(
            id,
            if chip { Look::Ghost } else { Look::Outline },
            open,
            false,
            cx,
        )
        .map(|button| {
            if chip {
                button.px(ui_size(9.)).gap(ui_size(5.))
            } else {
                button.pl(ui_size(8.)).pr(ui_size(6.))
            }
        })
        .aria_expanded(open)
        .accessibility_label(label.clone())
        .tooltip(chrome::tip(label))
        .when(chip, |chip| {
            chip.h(ui_size(super::floating::PILL))
                .rounded(ui_size(super::floating::PILL_RADIUS))
                .border_1()
                .border_color(theme.border)
                .shadow_md()
                .when(!open, |chip| chip.bg(theme.background.opacity(0.94)))
        })
        .child(self.glyph("brightness", theme.foreground, LABEL_ICON))
        .child(if s.scene_time_visible() {
            sliders::clock_time(s.scene_time)
        } else {
            s.light_level.to_string()
        })
        .when(!chip, |button| {
            button.child(self.glyph("chevron-down", theme.muted_foreground, 12.))
        });
        let lighting_disabled = !s.minecraft_lighting;
        let surroundings = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .h(ui_size(chrome::CONTROL))
            .child(
                div()
                    .when(lighting_disabled, |label| {
                        label.opacity(chrome::DISABLED_OPACITY)
                    })
                    .child(self.app.tr("Surroundings")),
            )
            .child(
                Switch::new("surround-popover")
                    .small()
                    .checked(s.light_surroundings)
                    .disabled(lighting_disabled)
                    .accessibility_label(self.app.tr("Surroundings"))
                    .on_change(cx.listener(|this, _, w, cx| {
                        this.act(Action::Surroundings, w, cx);
                    })),
            );
        Popover::new(id)
            .anchor(anchor)
            .open(open)
            .trigger(trigger)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.lighting_open = *open;
                cx.notify();
            }))
            .when(open, |popover| {
                popover.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .text_size(ui_size(chrome::TEXT))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(self.app.tr("Lighting")),
                        )
                        .when(s.scene_time_visible(), |col| {
                            col.child(self.quick_scene_time_control(w, cx))
                        })
                        .when(s.scene_time_visible(), |col| {
                            let label = self.app.tr("Lock lighting to scene");
                            col.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(label.clone())
                                    .child(
                                        Switch::new("lock-scene-light")
                                            .small()
                                            .checked(s.scene_light_locked)
                                            .accessibility_label(label)
                                            .on_change(cx.listener(|this, locked, _, cx| {
                                                this.app.settings.scene_light_locked = *locked;
                                                this.persist(cx);
                                            })),
                                    ),
                            )
                        })
                        .when(
                            !s.scene.has_time()
                                || (s.minecraft_lighting && !s.scene_lighting_locked()),
                            |col| col.child(self.aligned_slider(Parameter::Brightness, 76., w, cx)),
                        )
                        .when(!s.scene.has_time(), |col| col.child(surroundings)),
                )
            })
            .into_any_element()
    }

    /// The options bar of the toolbar layout: the selected tool's settings on the
    /// left and the model, parts and lighting on the right, where they stay put.
    pub(super) fn parameters(
        &self,
        room: f32,
        w: &Window,
        modal_open: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.placement_active() {
            return div().into_any_element();
        }
        // Widths in unzoomed pixels, each with the gap in front of it.
        const DIVIDER: f32 = 8. + 1.;
        const LIGHTING: f32 = 8. + (15. + 6. + sliders::PARAMETER_CONTROL_W) + 8. + 107.;
        const CHIP: f32 = 8. + 68.;
        const HAND: f32 = 8. + 166. + 4. + 96.;
        let rem = w.rem_size();
        let s = &self.app.settings;
        let first_person = self.view_mode() == ViewMode::FirstPerson;
        let lighting = self.lighting_visible();
        let model_width = self.model_button_width(true) + 8. + ICON_BUTTON;
        let full_scene = model_width
            + if lighting { DIVIDER + LIGHTING } else { 0. }
            + if first_person { HAND } else { 0. };
        let chip = CHIP + if s.scene_time_visible() { 24. } else { 0. };
        let compact_scene = model_width
            + if lighting || first_person {
                DIVIDER
            } else {
                0.
            }
            + if lighting { chip } else { 0. }
            + if first_person { HAND } else { 0. };
        // Padding, and the gap between the tool settings and the scene.
        let available = room - 20. - 8.;
        // Fold lighting into a popover first, then drop the brush shape labels.
        let fold_lighting =
            s.scene_time_visible() || self.tool_settings_width(false) + full_scene > available;
        let compact_tool =
            fold_lighting && self.tool_settings_width(false) + compact_scene > available;
        // Then the model menu drops its name. When even that does not fit, the
        // scene controls wrap onto a second row rather than scroll out of sight.
        let named = !compact_tool || self.tool_settings_width(true) + compact_scene <= available;
        let wrap = !named
            && self.tool_settings_width(true) + compact_scene - self.model_button_width(true)
                + self.model_button_width(false)
                > available;
        let mut scene = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .child(self.model_button(Look::Outline, named || wrap, cx))
            .child(self.parts_picker(modal_open, false, rem, cx));
        if lighting || first_person {
            scene = scene.child(chrome::divider(cx));
        }
        if first_person {
            scene = scene.child(self.first_person_controls(true, w, cx));
        }
        if fold_lighting {
            if lighting {
                scene = scene.child(self.lighting_popover(
                    "lighting-settings",
                    Anchor::TopRight,
                    false,
                    w,
                    cx,
                ));
            }
        } else if lighting {
            scene = scene.child(self.lighting_row(w, cx));
        }
        div()
            .id("tool-parameters")
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .px(ui_size(10.))
            .map(|bar| {
                // A group wider than its row, at high zoom, still scrolls into view.
                if wrap {
                    bar.flex_wrap().min_h(ui_size(40.)).py(ui_size(6.))
                } else {
                    bar.h(ui_size(40.))
                }
                .overflow_x_scroll()
            })
            .border_b_1()
            .border_color(cx.theme().border)
            .children(self.tool_settings(compact_tool, w, cx))
            // Holds the scene controls to the right, also when they wrap.
            .child(
                div()
                    .flex_grow(1.)
                    .flex_shrink_0()
                    .flex()
                    .justify_end()
                    .child(scene),
            )
            .into_any_element()
    }

    pub(super) fn accessories(&self, compact: bool, w: &Window, cx: &Context<Self>) -> AnyElement {
        let slot_name = |slot: Option<u64>, default: &str| {
            slot.and_then(|id| self.app.documents.get(&id))
                .and_then(|s| s.path.file_stem())
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| default.into())
        };
        let ctrl =
            |id, label: &str, pressed, action| self.control(id, label, None, pressed, action, cx);
        let mut row = div()
            .id("accessory-controls")
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .map(|row| {
                if compact {
                    row.overflow_x_scroll()
                } else {
                    row.flex_wrap()
                }
            })
            .min_h(ui_size(40.))
            .px(ui_size(10.))
            .py(ui_size(6.))
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(ctrl(
                "skin-slot",
                &slot_name(self.app.skin_slot, "Choose skin"),
                None,
                Action::Menu(Menu::SkinFiles),
            ))
            .child(ctrl(
                "cape-slot",
                &slot_name(self.app.cape_slot, "Choose cape"),
                None,
                Action::Menu(Menu::CapeFiles),
            ))
            .child(ctrl(
                "edit-skin",
                "Edit skin",
                Some(self.app.active == self.app.skin_slot),
                Action::Slot(false),
            ))
            .child(ctrl(
                "edit-cape",
                "Edit cape",
                Some(self.app.cape_slot.is_some() && self.app.active == self.app.cape_slot),
                Action::Slot(true),
            ))
            .child(self.choice_group(
                "cape-mode",
                &[
                    ("Cape", None, Action::Elytra(false)),
                    ("Elytra", None, Action::Elytra(true)),
                ],
                Some(usize::from(self.elytra)),
                true,
                true,
                cx,
            ));
        if self.elytra {
            row = row.child(self.slider(Parameter::Spread, true, w, cx));
        }
        row.into_any_element()
    }

    pub(super) fn menu_bar(&self, narrow: bool, cx: &Context<Self>) -> AnyElement {
        let mut bar = div()
            .id("menu-bar")
            .flex()
            .items_center()
            .gap(px(2.))
            .overflow_x_scroll()
            .h(ui_size(32.))
            .px(ui_size(6.))
            .flex_shrink_0()
            .border_b_1()
            .border_color(cx.theme().border);
        let button = |id: &'static str, open: bool| {
            let text = SharedString::from(self.app.tr(id));
            chrome::button(id, Look::Ghost, open, false, cx)
                .h(ui_size(26.))
                .px(ui_size(if narrow { 6. } else { 9. }))
                .accessibility_label(text.clone())
                .child(text)
        };
        for &m in super::navigation::TOP_MENUS {
            let id = m.navigation().expect("top-level menu");
            let open = self.menu == Some(m);
            bar = bar.child(
                button(id, open)
                    .aria_expanded(open)
                    .on_click(self.on_action(Action::Menu(m), cx)),
            );
            #[cfg(not(target_os = "macos"))]
            if m == Menu::Tools {
                bar = bar.child(
                    button("Settings", self.panels.show_settings)
                        .on_click(self.on_action(Action::Settings, cx)),
                );
            }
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
                self.app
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
                        use mcskin_editor::HistoryAction;
                        let description = match action {
                            HistoryAction::Paint { tool, pixels } => {
                                let tool = TOOLS
                                    .iter()
                                    .find(|(_, _, t)| *t == Some(tool))
                                    .map(|(_, s, _)| s.split(" (").next().unwrap_or(s))
                                    .unwrap_or("Brush");
                                format!("{tool} ({pixels} px)")
                            }
                            HistoryAction::Resize {
                                from: (ow, oh),
                                to: (nw, nh),
                            } => {
                                format!("Resize {ow} × {oh} → {nw} × {nh}")
                            }
                            HistoryAction::Project => self.app.tr("Edit project"),
                            HistoryAction::Model { from, to } => format!("Model {from} → {to}"),
                        };
                        (
                            format!("{name} · {description}"),
                            History { redo, count: i + 1 },
                        )
                    })
                    .collect()
            }
            super::Menu::ViewModes => VIEW_MODES
                .iter()
                .map(|&(_, label, mode)| (self.app.tr(label), Mode(mode)))
                .collect(),
            super::Menu::PreviewLayout => [
                ("Default", DefaultLayout),
                ("3D on top", Split(PreviewSide::Top)),
                ("3D on bottom", Split(PreviewSide::Bottom)),
                ("3D on left", Split(PreviewSide::Left)),
                ("3D on right", Split(PreviewSide::Right)),
                (self.preview_window_label(), TogglePreview),
            ]
            .map(|(label, action)| (self.app.tr(label), action))
            .into(),
            super::Menu::Display => self
                .display_toggles()
                .map(|(_, label, action)| (self.app.tr(label), action))
                .collect(),
            super::Menu::Brushes => self.brush_presets(),
            super::Menu::Overlays => {
                let names: std::collections::BTreeSet<String> = super::sheet::OVERLAYS
                    .iter()
                    .map(|(n, _)| (*n).to_owned())
                    .chain(self.app.asset_files("Overlays").into_iter().map(|(n, _)| n))
                    .collect();
                std::iter::once(("Dynamic face labels".to_owned(), Overlay(None)))
                    .chain(names.into_iter().map(|n| (n.clone(), Overlay(Some(n)))))
                    .collect()
            }
            super::Menu::Model => {
                model_picker::entries(&self.app.model_ids(), &self.model_folder, "")
                    .into_iter()
                    .map(|(label, target)| (label, Model(target)))
                    .collect()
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
                items
            }
            _ => unreachable!("handled by navigation_section"),
        }
    }

    pub(super) fn menu_overlay(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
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
            .map(|list| {
                let height = window.viewport_size().height;
                if m == Menu::Brushes && self.menu_anchor.y > height * 0.5 {
                    let bottom =
                        height - self.menu_anchor.y + ui_size(32.).to_pixels(window.rem_size());
                    list.bottom(bottom)
                        .max_h((height - bottom - px(4.)).max(px(0.)))
                } else {
                    list.top(self.menu_anchor.y).max_h(relative(0.7))
                }
            })
            .left(self.menu_anchor.x)
            .track_scroll(&self.menu_scroll)
            .bg(cx.theme().background)
            .w(ui_size(245.))
            .overflow_y_scroll()
            .border_1()
            .border_color(cx.theme().border)
            .rounded(ui_size(8.))
            .shadow_lg()
            .p(ui_size(4.))
            .text_size(ui_size(chrome::TEXT));
        let (hover, current) = (
            chrome::hover_fill(cx.theme()),
            chrome::pressed_fill(cx.theme()),
        );
        let mut index = 0;
        let show_icons = !matches!(
            m,
            Menu::Undo
                | Menu::Redo
                | Menu::SkinFiles
                | Menu::CapeFiles
                | Menu::Brushes
                | Menu::Overlays
        );
        for (group_index, group) in groups.into_iter().enumerate() {
            for (item_index, entry) in group.into_iter().enumerate() {
                let selected = self.menu_index == Some(index);
                let highlight_choice =
                    matches!(m, Menu::Model | Menu::Brushes | Menu::Scenes) && entry.checked;
                let action = entry.action;
                let color = if entry.enabled {
                    cx.theme().foreground
                } else {
                    cx.theme().muted_foreground
                };
                let role = {
                    use self::Action::*;
                    match &action {
                        Model(model_picker::Target::Model(_))
                        | SelectScene(_)
                        | Place(_)
                        | TimePreset(_)
                        | Mode(_)
                        | Split(_)
                        | BrushPreset(_)
                        | SavedBrush(_) => Some(Role::MenuItemRadio),
                        Layers | Lighting | Combine | Grid | Checker | Guide | Ghost | Grass
                        | ShowMobs | AutoUpdate | PartPanel | Overlay(_) => {
                            Some(Role::MenuItemCheckBox)
                        }
                        _ => None,
                    }
                };
                let mut row = div()
                    .id(("menu-command", index))
                    .role(Role::MenuItem)
                    .aria_label(entry.label.clone())
                    .when_some(role, |row, role| {
                        row.role(role).aria_toggled(chrome::toggled(entry.checked))
                    })
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .h(ui_size(chrome::CONTROL))
                    .px_2()
                    .rounded(ui_size(chrome::RADIUS - 1.))
                    .text_color(color)
                    .when(highlight_choice, |row| {
                        row.bg(current).font_weight(FontWeight::MEDIUM)
                    })
                    .when(selected, |row| row.bg(hover))
                    .when(m == Menu::Brushes, |row| {
                        row.child(self.brush_menu_icon(&action, entry.icon, color))
                    })
                    .when(show_icons, |row| {
                        row.child(crate::assets::icon(
                            entry.icon,
                            action.menu_icon_set(self.app.settings.icons),
                            color,
                            chrome::LABEL_ICON,
                        ))
                    })
                    .child(div().flex_1().min_w_0().truncate().child(entry.label))
                    .when(entry.checked, |row| row.child(chrome::check_mark(cx)))
                    .when(!entry.shortcut.is_empty(), |row| {
                        row.child(
                            div()
                                .text_size(ui_size(chrome::SMALL_TEXT))
                                .text_color(cx.theme().muted_foreground)
                                .child(shortcuts::display(&entry.shortcut)),
                        )
                    });
                if entry.enabled {
                    row = row
                        .cursor_pointer()
                        .when(!highlight_choice, |row| row.hover(|s| s.bg(hover)))
                        .on_click(
                            cx.listener(move |this, _, w, cx| this.act(action.clone(), w, cx)),
                        );
                }
                let row = row.a11y_disabled(!entry.enabled);
                if group_index > 0 && item_index == 0 {
                    // Keep one scroll child per command so keyboard navigation
                    // reaches the selected row even in a long scene catalog.
                    let separator = chrome::rule(cx).mx(ui_size(-4.)).my(ui_size(4.));
                    list = list.child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_shrink_0()
                            .child(separator)
                            .child(row),
                    );
                } else {
                    list = list.child(row);
                }
                index += 1;
            }
        }
        let brush_size = self.brush_size_bounds.clone();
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
                    .on_click(cx.listener(move |this, event: &ClickEvent, w, cx| {
                        // The second click of a double-click on the brush size lands
                        // here, over the presets that its first click opened.
                        if this.menu == Some(Menu::Brushes)
                            && event.click_count() == 2
                            && brush_size.get().contains(&event.position())
                        {
                            this.reset_brush_size(w, cx);
                        } else {
                            this.menu = None;
                            cx.notify();
                        }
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
        if self.split_drag.is_some() {
            if event.keystroke.key == "escape" {
                self.cancel_split(cx);
            }
            cx.stop_propagation();
            return;
        }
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
