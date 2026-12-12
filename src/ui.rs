mod brushes;
pub(crate) mod chrome;
mod color;
mod controls;
mod cube;
mod floating;
mod gallery;
mod hybrid;
mod lifecycle;
pub(crate) use lifecycle::request_quit;
#[cfg(target_os = "macos")]
pub(crate) use lifecycle::{CloseWindow, OpenSettings, QuitApplication, startup_menu};
mod model_dialog;
mod model_picker;
mod navigation;
pub(crate) use navigation::custom_scene_title;
mod parts;
mod placement;
mod projects;
pub(crate) use projects::ProjectPrompt;
mod scene_assets;
mod scenes;
#[cfg(any(target_os = "macos", windows))]
mod screen_picker;
mod sheet;
mod shortcuts;
mod sliders;
pub(crate) use sliders::{PARAMETER_TEXT_W, Parameter};
mod tabs;
mod theme;
mod viewport;
mod walk_pointer;
mod walkthrough;

use crate::{panels::PanelState, session::Session};
use anyhow::Result;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::resizable::{ResizableState, h_resizable, resizable_panel, v_resizable};
use gpui_kit::component::{ActiveTheme, Theme as KitTheme, ThemeMode, WindowExt as _};
use gpui_kit::{prelude::*, *};
use mcskin_editor::{Brush, PaintOptions};
use mcskin_storage::{EditorLayout, PreviewSide, Theme, ViewMode};
pub(crate) use placement::{PlacementTool, TransformInputs, TransformProperty};
use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
};
use viewport::Viewport;

/// A layout dimension expressed in pixels at the default 16-pixel rem.
pub(crate) const fn ui_size(value: f32) -> Rems {
    rems(value / 16.)
}

pub(crate) fn open_editor(
    session: Session,
    cx: &mut App,
) -> Result<(AnyWindowHandle, WeakEntity<EditorWindow>)> {
    theme::apply_theme(&session.settings, None, cx);
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1170.), px(775.)),
            cx,
        ))),
        window_min_size: Some(size(px(700.), px(470.))),
        titlebar: Some(TitlebarOptions {
            title: Some("AE Skin 3D".into()),
            ..Default::default()
        }),
        ..crate::assets::window_options()
    };
    let (window, editor) = gpui_kit::open_window(opts, cx, move |window, cx| {
        cx.new(|cx| EditorWindow::new(session, window, cx))
    })?;
    crate::updates::startup_ready();
    cx.activate(true);
    Ok((window, editor.downgrade()))
}

#[derive(Clone, Copy, PartialEq)]
enum Menu {
    #[cfg(target_os = "macos")]
    Application,
    Scenes,
    File,
    Edit,
    Skin,
    View,
    Tools,
    Help,
    Model,
    SkinFiles,
    CapeFiles,
    Overlays,
    Brushes,
    Undo,
    Redo,
    ViewModes,
    PreviewLayout,
    Display,
}

pub(crate) struct EditorWindow {
    pub(crate) app: Session,
    pub(crate) panels: PanelState,
    pub(crate) options: PaintOptions,
    pub(crate) focus: FocusHandle,
    layers_open: bool,
    lighting_open: bool,
    parts_locked: bool,
    parts_focus: FocusHandle,
    watch: crate::watch::LibraryWatch,
    observed_model_notice: Option<i64>,
    viewport: Viewport,
    detached: Option<AnyWindowHandle>,
    split_drag: Option<hybrid::SplitDrag>,
    /// While dragging the screen picker, remember which ink Shift selected.
    #[cfg(windows)]
    screen_drag: Option<bool>,
    project_ui: projects::ProjectUi,
    walkthrough: Option<walkthrough::Walkthrough>,
    paused_walks: HashMap<(mcskin_storage::SceneId, mcskin_editor::DocId), walkthrough::PausedWalk>,
    walk_pointer_cache: walk_pointer::WalkPointerCache,
    scene_assets: scene_assets::SceneAssets,
    scenes_open: bool,
    pub(crate) gallery_open: bool,
    pub(crate) gallery: gallery::GalleryState,
    placement_tool: Option<PlacementTool>,
    placement_anchor: Option<[f32; 3]>,
    placement_inspector: Option<TransformInputs>,
    camera_tool: bool,
    circle: bool,
    custom_brush: Option<PathBuf>,
    burn: bool,
    darken: bool,
    parameter_controls: sliders::ParameterControls,
    hidden: BTreeSet<String>,
    #[cfg(target_os = "macos")]
    native_menu: navigation::NativeMenu,
    last_window_edited: Option<bool>,
    last_window_title: String,
    menu: Option<Menu>,
    model_folder: String,
    menu_anchor: Point<Pixels>,
    menu_index: Option<usize>,
    menu_scroll: ScrollHandle,
    /// Where the brush size is drawn, so a double-click there resets it even
    /// after the first click has opened the presets over the window.
    brush_size_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    tab_scroll: ScrollHandle,
    revealed_tab: Option<(mcskin_editor::DocId, usize)>,
    sidebar_width: Rems,
    sidebar_rows: Entity<ResizableState>,
    sidebar_rows_zoom: u16,
    color_height: Option<Rems>,
    color_auto_height: Option<Pixels>,
    _keystroke_subscription: Subscription,
    closing: bool,
    pub(crate) updates: crate::updates::Updates,
    color: color::ColorPanel,
    elytra: bool,
    spread: f32,
    selected_swatch: Option<usize>,
    applied_appearance: (Theme, Option<[u8; 4]>),
    shortcuts: shortcuts::ShortcutEditor,
    model_dialog: Option<model_dialog::ModelDialog>,
}

impl EditorWindow {
    fn new(app: Session, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let watch = crate::watch::LibraryWatch::start(&app, cx);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let key_listener = cx.listener(Self::intercept_editor_key);
        let key_subscription = cx.intercept_keystrokes(key_listener);
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |this, cx| this.confirm_close(window, cx))
                .unwrap_or(true)
        });
        let applied_appearance = (app.settings.theme, app.settings.accent_color);
        let sidebar_rows_zoom = app.settings.interface_zoom;
        let circle = app.settings.brush_circle;
        let brush = if circle {
            Brush::circle(app.settings.brush_size)
        } else {
            Brush::square(app.settings.brush_size)
        };
        let options = PaintOptions {
            brush,
            incremental: app.settings.pencil_incremental,
            threshold: app.settings.flood_fill_threshold,
            noise: app.settings.noise_saturation,
            ..Default::default()
        };
        let parameter_controls = sliders::ParameterControls::new(window, cx);
        let panels = PanelState::new(window, cx);
        let gallery = gallery::GalleryState::new(app.settings.grid, window, cx);
        let sidebar_rows = cx.new(|_| ResizableState::default());
        cx.observe(&sidebar_rows, |_, _, cx| cx.notify()).detach();
        cx.observe_window_activation(window, |this, w, cx| {
            #[cfg(windows)]
            if !w.is_window_active() && this.screen_drag.take().is_some() {
                cx.notify();
            }
            if !w.is_window_active() && this.split_drag.is_some() {
                this.cancel_split(cx);
            }
        })
        .detach();
        crate::updates::check(false, window, cx);
        let mut editor = Self {
            app,
            panels,
            options,
            focus,
            layers_open: false,
            lighting_open: false,
            parts_locked: false,
            parts_focus: cx.focus_handle(),
            watch,
            observed_model_notice: None,
            viewport: Viewport::new(cx),
            detached: None,
            split_drag: None,
            #[cfg(windows)]
            screen_drag: None,
            project_ui: Default::default(),
            walkthrough: None,
            paused_walks: HashMap::new(),
            walk_pointer_cache: Default::default(),
            scene_assets: Default::default(),
            scenes_open: false,
            gallery_open: false,
            gallery,
            placement_tool: None,
            placement_anchor: None,
            placement_inspector: None,
            camera_tool: true,
            circle,
            custom_brush: None,
            burn: false,
            darken: false,
            parameter_controls,
            hidden: BTreeSet::new(),
            #[cfg(target_os = "macos")]
            native_menu: Default::default(),
            last_window_edited: None,
            last_window_title: String::new(),
            menu: None,
            model_folder: String::new(),
            menu_anchor: point(px(4.), px(29.)),
            menu_index: None,
            menu_scroll: Default::default(),
            brush_size_bounds: Default::default(),
            tab_scroll: Default::default(),
            revealed_tab: None,
            sidebar_width: ui_size(259.),
            sidebar_rows,
            sidebar_rows_zoom,
            color_height: None,
            color_auto_height: None,
            _keystroke_subscription: key_subscription,
            closing: false,
            updates: Default::default(),
            color: Default::default(),
            elytra: false,
            spread: sliders::DEFAULT_SPREAD,
            selected_swatch: None,
            applied_appearance,
            model_dialog: None,
            shortcuts: Default::default(),
        };
        editor.restore_scene(cx);
        editor
    }

    pub(crate) fn report(&mut self, result: Result<()>) {
        if let Err(error) = result {
            self.app.status = format!("{error:#}");
        }
    }

    /// Explain an entry that could not be used where the person is looking: in the
    /// open dialog, or else in the status bar.
    pub(crate) fn input_error(&mut self, message: &str) {
        let message = self.app.tr(message);
        if self.panels.modal_open() {
            self.panels.show_error(message);
        } else {
            self.app.status = message;
        }
    }

    pub(crate) fn changed(&mut self, cx: &mut Context<Self>) {
        self.viewport.invalidate();
        self.gallery.invalidate_preview();
        cx.notify();
    }

    /// Trigger a UI redraw without invalidating the cached 3D/2D viewport frames.
    pub(crate) fn ui_changed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    fn confirm_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.exit_walkthrough(cx);
        self.app.editor.end();
        if !self.app.has_dirty() {
            let r = self.app.persist_settings();
            self.report(r);
            return true;
        }
        if self.closing {
            return false;
        }
        self.closing = true;
        let reply = window.prompt(
            PromptLevel::Warning,
            "Save your edited skins before closing?",
            None,
            &["Save all", "Discard changes", "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let answer = reply.await.unwrap_or(2);
            let _ = this.update_in(cx, |this, w, cx| {
                this.closing = false;
                if answer == 0
                    && let Err(e) = this.app.save_all()
                {
                    this.app.status = format!("{e:#}");
                    cx.notify();
                } else if answer <= 1 {
                    let r = this.app.persist_settings();
                    this.report(r);
                    w.remove_window();
                }
            });
        })
        .detach();
        false
    }

    fn persist(&mut self, cx: &mut Context<Self>) {
        let result = self.app.persist_settings();
        self.report(result);
        self.changed(cx);
    }

    pub(crate) fn persist_ui(&mut self, cx: &mut Context<Self>) {
        let result = self.app.persist_settings();
        self.report(result);
        self.ui_changed(cx);
    }

    fn title(&self) -> String {
        self.app
            .skin()
            .and_then(|s| s.path.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "AE Skin 3D".into())
    }

    pub(crate) fn prompt_paths(
        &self,
        options: PathPromptOptions,
        cx: &mut Context<Self>,
        apply: impl FnOnce(&mut Self, Vec<PathBuf>) -> Result<()> + 'static,
    ) {
        let picker = cx.prompt_for_paths(options);
        cx.spawn(async move |this, cx| {
            let result: Result<Option<Vec<PathBuf>>> = async { picker.await? }.await;
            let _ = this.update(cx, |this, cx| {
                let r = result.and_then(|paths| paths.map_or(Ok(()), |p| apply(this, p)));
                this.report(r);
                this.changed(cx);
            });
        })
        .detach();
    }

    fn choose_file(&mut self, import: bool, cx: &mut Context<Self>) {
        self.prompt_paths(
            PathPromptOptions {
                files: true,
                directories: false,
                multiple: true,
                prompt: Some(if import { "Import skins" } else { "Open skins" }.into()),
            },
            cx,
            move |this, paths| {
                for path in paths {
                    let r = if import {
                        this.app.import(&path)
                    } else {
                        this.app.load_path(&path)
                    };
                    this.report(r);
                }
                Ok(())
            },
        );
    }
    fn skin_sidebar(
        &mut self,
        sidebar_px: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let explorer = if self.app.project().is_some() {
            self.project_sidebar(window, cx)
        } else {
            self.explorer(window, cx)
        };
        let colors = self.colors(window, cx);
        let rem = window.rem_size();
        let (color_min_raw, color_full) = self.color_panel_bounds(sidebar_px, window);
        let measured_sidebar_h = self.sidebar_rows.read(cx).container_size();
        let sidebar_h = if measured_sidebar_h > px(0.) {
            measured_sidebar_h
        } else {
            let chrome_h = if cfg!(target_os = "macos") { 26. } else { 58. };
            (window.viewport_size().height - ui_size(chrome_h).to_pixels(rem)).max(px(0.))
        };
        let explorer_min = if self.app.project().is_some() {
            ui_size(302.).to_pixels(rem).min(sidebar_h * 0.45)
        } else {
            ui_size(100.).to_pixels(rem).min(sidebar_h * 0.35)
        };
        let color_max = color_full.min((sidebar_h - explorer_min).max(px(0.)));
        let color_min = color_min_raw.min(color_max);
        let color_px = self
            .color_height
            .map(|h| h.to_pixels(rem))
            .unwrap_or(color_max)
            .clamp(color_min, color_max);
        let zoom = self.app.settings.interface_zoom;
        let resizing_rows = self.sidebar_rows.read(cx).is_resizing();
        if self.sidebar_rows_zoom != zoom
            || (self.color_height.is_none()
                && !resizing_rows
                && self.color_auto_height != Some(color_px))
        {
            self.sidebar_rows_zoom = zoom;
            self.color_auto_height = Some(color_px);
            self.sidebar_rows.update(cx, |s, _| s.clear());
        }
        div()
            .when(self.app.settings.theme == Theme::Gray, |sidebar| {
                sidebar.bg(cx.theme().sidebar)
            })
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .child(
                v_resizable("sidebar-rows")
                    .with_state(&self.sidebar_rows)
                    .on_resize(
                        cx.listener(move |this, state: &Entity<ResizableState>, w, cx| {
                            if let Some(&height) = state.read(cx).sizes().get(1) {
                                let next = if height >= color_max - px(4.) {
                                    // Force the next render to snap the panel to its full height.
                                    this.color_auto_height = None;
                                    None
                                } else {
                                    Some(Rems::from_pixels(height, w))
                                };
                                if this.color_height != next {
                                    this.color_height = next;
                                    cx.notify();
                                }
                            }
                        }),
                    )
                    .child(
                        resizable_panel()
                            .size_range(explorer_min..Pixels::MAX)
                            .child(
                                div()
                                    .id("explorer-panel")
                                    .flex()
                                    .flex_col()
                                    .size_full()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .child(explorer),
                            ),
                    )
                    .child(
                        resizable_panel()
                            .size(color_px)
                            .size_range(color_min..color_max)
                            .fixed()
                            .child(colors),
                    ),
            )
            .into_any_element()
    }
    fn editor_workspace(
        &mut self,
        modal_open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Pixels) {
        let rem = window.rem_size();
        let view = window.viewport_size();
        let compact = view.height < ui_size(560.).to_pixels(rem);
        let mode = self.view_mode();
        let floating = self.app.settings.layout == EditorLayout::Floating;
        // Reserve working room for the canvas on small screens and at high zoom.
        let sidebar_max = ui_size(520.)
            .to_pixels(rem)
            .min((view.width - ui_size(400.).to_pixels(rem)).max(view.width * 0.43));
        let sidebar_min = if self.app.project().is_some() {
            ui_size(256.).to_pixels(rem).min(view.width * 0.39)
        } else {
            ui_size(201.).to_pixels(rem).min(view.width * 0.30)
        };
        let sidebar_px = self
            .sidebar_width
            .to_pixels(rem)
            .clamp(sidebar_min, sidebar_max);
        // The toolbars fold their groups by the room they have, measured in
        // unzoomed interface pixels so the same groups fold at every zoom level.
        let room = f32::from(view.width - sidebar_px) / f32::from(rem) * 16.;
        let mut workspace = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_hidden();
        workspace = workspace.child(match mode {
            ViewMode::Texture => self.pane(viewport::Pane::Sheet, cx),
            ViewMode::Hybrid => self.hybrid_view(cx),
            _ => self.pane(viewport::Pane::Model, cx),
        });
        if floating {
            workspace = workspace.children(self.floating_controls(room, window, modal_open, cx));
        }
        let mut tools = div()
            .id("editor-tool-rows")
            .flex()
            .flex_col()
            .flex_shrink_0()
            .min_w_0()
            .when(compact, |tools| {
                tools.max_h(relative(0.73)).overflow_y_scroll()
            })
            .when(!self.placement_active(), |tools| {
                tools.child(self.tab_bar(floating, cx))
            });
        if !floating {
            tools = tools
                .child(self.toolbar(room, cx))
                .child(self.parameters(room, window, modal_open, cx));
        }
        if self.app.combined && !self.placement_active() {
            tools = tools.child(self.accessories(compact, window, cx));
        }
        let main = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .child(tools)
            .child(workspace);
        let sidebar = if self.placement_active() {
            self.transform_inspector(window, cx)
        } else {
            self.skin_sidebar(sidebar_px, window, cx)
        };
        let layout = div().flex().flex_1().min_h_0().overflow_hidden().child(
            h_resizable((
                "editor-columns",
                usize::from(self.app.settings.interface_zoom),
            ))
            .on_resize(cx.listener(|this, state: &Entity<ResizableState>, w, cx| {
                if let Some(width) = state.read(cx).sizes().first() {
                    this.sidebar_width = Rems::from_pixels(*width, w);
                    cx.notify();
                }
            }))
            .child(
                resizable_panel()
                    .size(sidebar_px)
                    .size_range(sidebar_min..sidebar_max)
                    .fixed()
                    .child(sidebar),
            )
            .child(resizable_panel().child(main.h_full())),
        );
        (layout.into_any_element(), sidebar_px)
    }
}

impl Render for EditorWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_project_ui();
        if self.app.project().is_some()
            && self.project_ui.page != projects::Page::Library
            && self.panels.explorer_focused(window)
        {
            self.focus.focus(window, cx);
        }
        crate::panels::Thumbnail::begin_frame(window, cx);
        self.update_layer_thumbnails(window);
        self.release_hidden_frames(window);
        if self.view_mode() == ViewMode::FirstPerson
            && self.view_supports_first_person() != Some(true)
        {
            self.app.settings.view_mode = ViewMode::Perspective;
            let r = self.app.persist_settings();
            self.report(r);
            self.viewport.invalidate();
        }
        self.sync_parameters(window, cx);
        // A lighting popover hidden with its button must not reopen when the button returns.
        if self.scenes_open || self.gallery_open || !self.lighting_visible() {
            self.lighting_open = false;
        }
        if let Some((id, _)) = &self.app.model_notice
            && self.observed_model_notice != Some(*id)
        {
            let id = *id;
            self.observed_model_notice = Some(id);
            let timeout = cx
                .background_executor()
                .timer(std::time::Duration::from_secs(5));
            cx.spawn(async move |this, cx| {
                timeout.await;
                let _ = this.update(cx, |this, cx| {
                    if this
                        .app
                        .model_notice
                        .as_ref()
                        .is_some_and(|(active, _)| *active == id)
                    {
                        this.app.model_notice = None;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        self.watch.update_roots(&self.app.library);
        let appearance = (self.app.settings.theme, self.app.settings.accent_color);
        if self.applied_appearance != appearance {
            self.applied_appearance = appearance;
            theme::apply_theme(&self.app.settings, Some(window), cx);
            self.gallery.invalidate_preview();
        }
        let dirty = self.app.active.is_some_and(|id| self.app.dirty(id));
        if self.last_window_edited != Some(dirty) {
            self.last_window_edited = Some(dirty);
            window.set_window_edited(dirty);
        }
        let title = if self.app.skin().is_some() {
            format!("{} — AE Skin 3D", self.title())
        } else {
            "AE Skin 3D".into()
        };
        if self.last_window_title != title {
            window.set_window_title(&title);
            self.last_window_title = title;
        }
        #[cfg(target_os = "macos")]
        {
            let menus = self.navigation_sections();
            self.native_menu.sync(menus, &self.app, cx);
        }
        let theme = cx.theme();
        let (bg, fg, border, muted) = (
            theme.background,
            theme.foreground,
            theme.border,
            theme.muted_foreground,
        );
        let mode = self.view_mode();
        let dims = if self.gallery_open {
            self.gallery
                .loaded
                .as_ref()
                .map(|l| format!("{} × {}", l.image.width(), l.image.height()))
                .unwrap_or_default()
        } else {
            self.app
                .image()
                .map(|i| format!("{} × {}", i.width(), i.height()))
                .unwrap_or_default()
        };
        let rem = window.rem_size();
        let view = window.viewport_size();
        let modal_open = self.panels.modal_open()
            || self.shortcuts.open
            || self.model_dialog.is_some()
            || window.has_active_dialog(cx);
        // A dialog opened by a shortcut closes the lighting popover, which would draw above it.
        if modal_open {
            self.lighting_open = false;
        }
        let (content, palette_width) = if self.scenes_open {
            (self.scenes_page(window, cx), None)
        } else if self.gallery_open {
            (self.gallery_page(window, cx), None)
        } else {
            let (workspace, width) = self.editor_workspace(modal_open, window, cx);
            (
                workspace,
                (!modal_open && !self.placement_active()).then_some(width),
            )
        };
        let status = div()
            .when(self.app.settings.theme == Theme::Gray, |bar| {
                bar.bg(cx.theme().status_bar)
            })
            .flex_shrink_0()
            .min_w_0()
            .overflow_hidden()
            .h(ui_size(26.))
            .px_3()
            .gap_3()
            .flex()
            .items_center()
            .border_t_1()
            .border_color(border)
            .text_color(muted)
            .text_size(ui_size(chrome::SMALL_TEXT))
            .when_some(self.app.model_notice.as_ref(), |bar, (_, message)| {
                bar.child(
                    div()
                        .px_2()
                        .bg(cx.theme().accent)
                        .text_color(cx.theme().accent_foreground)
                        .child(message.clone()),
                )
            })
            .when_some(self.updates.download_percent, |bar, percent| {
                let label = if percent == 100 {
                    "Preparing update…".to_owned()
                } else {
                    format!("Downloading update… {percent}%")
                };
                bar.child(
                    Progress::new("update-progress")
                        .accessibility_label("Update progress")
                        .value(f32::from(percent))
                        .loading(percent == 100)
                        .w(ui_size(96.)),
                )
                .child(div().flex_1().truncate().child(label))
            })
            .when(self.updates.download_percent.is_none(), |bar| {
                bar.child(div().flex_1().truncate().child(self.app.status.clone()))
            })
            .when(self.app.settings.render_benchmark, |row| {
                row.child(self.viewport.timing(mode))
            })
            .child(dims);
        let mut root = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(bg)
            .text_color(fg)
            .text_size(ui_size(13.))
            .key_context("SkinEditor")
            .track_focus(&self.focus)
            .on_modifiers_changed(cx.listener(|this, e: &ModifiersChangedEvent, w, cx| {
                if this.walkthrough_active() {
                    return;
                }
                if this.options.shift != e.modifiers.shift {
                    this.options.shift = e.modifiers.shift;
                    cx.notify();
                }
                if !this.scenes_open && !this.gallery_open {
                    this.refresh_brush_modifiers(e.modifiers, w, cx);
                }
            }))
            .capture_key_down(cx.listener(Self::application_shortcut))
            .on_key_down(cx.listener(Self::key_down))
            .capture_key_up(cx.listener(Self::walkthrough_key_up))
            .when(cfg!(not(target_os = "macos")), |root| {
                root.child(self.menu_bar(view.width < ui_size(420.).to_pixels(rem), cx))
            })
            .child(content)
            .child(status)
            .when_some(palette_width, |root, width| {
                root.children(self.palette_drawer(width, window, cx))
            });
        #[cfg(target_os = "macos")]
        {
            root = root.on_action(cx.listener(navigation::dispatch_native));
        }
        if self.menu.is_some() {
            let menu = self.menu_overlay(window, cx);
            root = if self.parts_locked && self.layers_open && !modal_open {
                // The model menu and other commands can overlap the pinned Parts palette.
                root.child(deferred(menu).with_priority(gpui_kit::base::POPUP_PRIORITY + 1))
            } else {
                root.child(menu)
            };
        }
        if let Some(panel) = self.panels_overlay(window, cx) {
            root = root.child(panel);
        }
        if let Some(dialog) = self.model_overlay(cx) {
            root = root.child(dialog);
        }
        if self.shortcuts.open {
            root = root.child(self.shortcut_dialog(cx));
        }
        if self.walkthrough_active() {
            root = root.child(self.walkthrough_overlay(cx));
        }
        #[cfg(windows)]
        if self.screen_drag.is_some() {
            root = root.child(
                canvas(
                    |_, _, _| (),
                    |_, _, w, _| {
                        w.set_window_cursor_style(CursorStyle::Crosshair);
                    },
                )
                .absolute()
                .inset_0(),
            );
        }
        root
    }
}
