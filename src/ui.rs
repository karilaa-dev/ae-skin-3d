pub(crate) mod chrome;
mod color;
mod controls;
mod cube;
mod floating;
#[cfg(not(target_family = "wasm"))]
mod lifecycle;
#[cfg(not(target_family = "wasm"))]
pub(crate) use lifecycle::request_quit;
#[cfg(target_os = "macos")]
pub(crate) use lifecycle::{CloseWindow, OpenSettings, QuitApplication, startup_menu};
mod model_dialog;
mod model_picker;
mod navigation;
mod parts;
mod sheet;
mod shortcuts;
mod sliders;
mod theme;
pub(crate) use theme::choice_button;
mod viewport;

use crate::{panels::PanelState, session::Session};
use anyhow::Result;
use gpui_kit::component::resizable::{ResizableState, h_resizable, resizable_panel};
use gpui_kit::component::{ActiveTheme, Theme as KitTheme, ThemeMode, WindowExt as _};
use gpui_kit::{prelude::*, *};
use mcskin_editor::{Brush, PaintOptions};
use mcskin_storage::{EditorLayout, Theme, ViewMode};
use std::{collections::BTreeSet, path::PathBuf};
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
    #[cfg(not(target_family = "wasm"))]
    crate::updates::startup_ready();
    cx.activate(true);
    Ok((window, editor.downgrade()))
}

#[derive(Clone, Copy, PartialEq)]
enum Menu {
    #[cfg(target_os = "macos")]
    Application,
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
    #[cfg(not(target_family = "wasm"))]
    watch: crate::watch::LibraryWatch,
    observed_model_notice: Option<i64>,
    viewport: Viewport,
    camera_tool: bool,
    circle: bool,
    parameter_controls: sliders::ParameterControls,
    hidden: BTreeSet<String>,
    #[cfg(target_os = "macos")]
    native_menu: navigation::NativeMenu,
    menu: Option<Menu>,
    model_folder: String,
    menu_anchor: Point<Pixels>,
    menu_index: Option<usize>,
    menu_scroll: ScrollHandle,
    sidebar_width: Rems,
    _zoom_subscription: Subscription,
    closing: bool,
    #[cfg(not(target_family = "wasm"))]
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
        #[cfg(not(target_family = "wasm"))]
        let watch = crate::watch::LibraryWatch::start(&app, cx);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let zoom_listener = cx.listener(Self::interface_zoom_key);
        let zoom_subscription = cx.intercept_keystrokes(zoom_listener);
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |this, cx| this.confirm_close(window, cx))
                .unwrap_or(true)
        });
        let applied_appearance = (app.settings.theme, app.settings.accent_color);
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
        #[cfg(not(target_family = "wasm"))]
        crate::updates::check(false, window, cx);
        Self {
            app,
            panels,
            options,
            focus,
            layers_open: false,
            lighting_open: false,
            parts_locked: false,
            parts_focus: cx.focus_handle(),
            #[cfg(not(target_family = "wasm"))]
            watch,
            observed_model_notice: None,
            viewport: Viewport::new(cx),
            camera_tool: true,
            circle,
            parameter_controls,
            hidden: BTreeSet::new(),
            #[cfg(target_os = "macos")]
            native_menu: Default::default(),
            menu: None,
            model_folder: String::new(),
            menu_anchor: point(px(4.), px(29.)),
            menu_index: None,
            menu_scroll: Default::default(),
            sidebar_width: ui_size(259.),
            _zoom_subscription: zoom_subscription,
            closing: false,
            #[cfg(not(target_family = "wasm"))]
            updates: Default::default(),
            color: Default::default(),
            elytra: false,
            spread: sliders::DEFAULT_SPREAD,
            selected_swatch: None,
            applied_appearance,
            model_dialog: None,
            shortcuts: Default::default(),
        }
    }

    pub(crate) fn report(&mut self, result: Result<()>) {
        if let Err(error) = result {
            self.app.status = format!("{error:#}");
        }
    }

    pub(crate) fn changed(&mut self, cx: &mut Context<Self>) {
        self.viewport.invalidate();
        cx.notify();
    }

    fn confirm_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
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
                if answer == 0 {
                    match this.app.save_all() {
                        Ok(()) => {
                            let r = this.app.persist_settings();
                            this.report(r);
                            w.remove_window()
                        }
                        Err(e) => {
                            this.app.status = format!("{e:#}");
                            cx.notify();
                        }
                    }
                } else if answer == 1 {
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

    fn title(&self) -> String {
        self.app
            .skin()
            .and_then(|s| s.path.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "AE Skin 3D".into())
    }

    fn tab_bar(&self, floating: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let mut tabs = div()
            .id("document-tabs")
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_x_scroll();
        for (&id, doc) in &self.app.documents {
            if doc.read_only {
                continue;
            }
            let selected = self.app.active == Some(id);
            let dirty = self.app.dirty(id);
            let name = doc.path.file_name().unwrap_or_default().to_string_lossy();
            let group = SharedString::from(format!("document-tab-{id}"));
            // An unsaved tab shows a dot that turns into its close button on hover.
            let close = div()
                .id(("close-tab", id))
                .relative()
                .size(ui_size(18.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .cursor_pointer()
                .aria_label(self.app.tr("Close tab"))
                .hover(|button| button.bg(theme.muted))
                .child(
                    div()
                        .flex()
                        .when(dirty, |icon| {
                            icon.invisible()
                                .group_hover(group.clone(), |icon| icon.visible())
                        })
                        .child(crate::assets::icon(
                            "x",
                            self.app.settings.icons,
                            theme.muted_foreground,
                            12.,
                        )),
                )
                .when(dirty, |close| {
                    close.child(
                        div()
                            .absolute()
                            .size(ui_size(7.))
                            .rounded_full()
                            .bg(if selected {
                                theme.foreground
                            } else {
                                theme.muted_foreground
                            })
                            .group_hover(group.clone(), |dot| dot.invisible()),
                    )
                })
                .on_click(cx.listener(move |this, _, w, cx| {
                    cx.stop_propagation();
                    this.close_tab(id, w, cx);
                }));
            tabs = tabs.child(
                div()
                    .id(("tab", id))
                    .group(group)
                    .relative()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .h_full()
                    .cursor_pointer()
                    .pl_3()
                    .pr_2()
                    .border_r_1()
                    .border_color(theme.border)
                    .text_color(if selected {
                        theme.foreground
                    } else {
                        theme.muted_foreground
                    })
                    .when(selected, |tab| {
                        tab.bg(theme.background)
                            .font_weight(FontWeight::MEDIUM)
                            .child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .right_0()
                                    .bottom_0()
                                    .h(px(2.))
                                    .bg(theme.primary),
                            )
                    })
                    .when(!selected, |tab| {
                        tab.hover(|tab| tab.bg(chrome::hover_fill(theme)))
                    })
                    .aria_label(if dirty {
                        format!("{name} ({})", self.app.tr("unsaved changes"))
                    } else {
                        name.to_string()
                    })
                    .child(name.into_owned())
                    .child(close)
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.app.editor.end();
                        let r = this.app.activate(id);
                        this.report(r);
                        this.focus.focus(w, cx);
                        this.changed(cx);
                    })),
            );
        }
        div()
            .flex()
            .items_center()
            .w_full()
            .flex_shrink_0()
            .h(ui_size(36.))
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(tabs)
            .when(floating, |bar| {
                bar.child(
                    div()
                        .flex_shrink_0()
                        .px_2()
                        .child(self.document_actions(cx)),
                )
            })
            .into_any_element()
    }

    fn close_tab(&mut self, id: mcskin_editor::DocId, w: &mut Window, cx: &mut Context<Self>) {
        self.app.editor.end();
        if !self.app.dirty(id) {
            let r = self.app.close_document(id);
            self.report(r);
            self.changed(cx);
            return;
        }
        let file = self.app.documents[&id].path.display().to_string();
        let reply = w.prompt(
            PromptLevel::Warning,
            "Save changes before closing this skin?",
            Some(&file),
            &["Save", "Discard", "Cancel"],
            cx,
        );
        cx.spawn_in(w, async move |this, cx| {
            let choice = reply.await.unwrap_or(2);
            let _ = this.update(cx, |this, cx| {
                let r = match choice {
                    0 => this
                        .app
                        .save_document(id)
                        .and_then(|_| this.app.close_document(id)),
                    1 => this.app.close_document(id),
                    _ => Ok(()),
                };
                this.report(r);
                this.changed(cx);
            });
        })
        .detach();
    }

    #[cfg(target_family = "wasm")]
    fn choose_file(&mut self, import: bool, cx: &mut Context<Self>) {
        if import {
            match self.app.current_folder() {
                Ok(parent) => self.pick_library_paths(Some(parent), cx),
                Err(error) => self.report(Err(error)),
            }
        } else {
            self.open_library_picker(cx);
        }
    }

    #[cfg(target_family = "wasm")]
    pub(crate) fn download_skin(&self) -> Result<()> {
        let (name, bytes) = self.app.export_png()?;
        crate::browser::download(&name, "image/png", &bytes)
    }

    #[cfg(not(target_family = "wasm"))]
    fn choose_file(&mut self, import: bool, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(if import { "Import skins" } else { "Open skins" }.into()),
        });
        cx.spawn(async move |this, cx| {
            let result: Result<Option<Vec<PathBuf>>> = async { Ok(paths.await??) }.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Some(paths)) => {
                        for path in paths {
                            let r = if import {
                                this.app.import(&path)
                            } else {
                                this.app.load_path(&path)
                            };
                            this.report(r);
                        }
                    }
                    Err(e) => this.report(Err(e)),
                    _ => {}
                }
                this.changed(cx);
            });
        })
        .detach();
    }
}

impl Render for EditorWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.app.settings.view_mode == ViewMode::FirstPerson
            && self.view_is_player() != Some(true)
        {
            self.app.settings.view_mode = ViewMode::Perspective;
            let r = self.app.persist_settings();
            self.report(r);
            self.viewport.invalidate();
        }
        self.sync_parameters(window, cx);
        // A lighting popover hidden with its button must not reopen when the button returns.
        if !self.lighting_visible() {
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
        #[cfg(not(target_family = "wasm"))]
        self.watch.update_roots(&self.app.library);
        let appearance = (self.app.settings.theme, self.app.settings.accent_color);
        if self.applied_appearance != appearance {
            self.applied_appearance = appearance;
            theme::apply_theme(&self.app.settings, Some(window), cx);
        }
        let dirty = self.app.active.is_some_and(|id| self.app.dirty(id));
        #[cfg(target_family = "wasm")]
        crate::browser::set_unsaved(self.app.has_dirty());
        window.set_window_edited(dirty);
        if self.app.skin().is_some() {
            window.set_window_title(&format!("{} — AE Skin 3D", self.title()));
        } else {
            window.set_window_title("AE Skin 3D");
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
        let mode = self.app.settings.view_mode;
        let dims = self
            .app
            .image()
            .map(|i| format!("{} × {}", i.width(), i.height()))
            .unwrap_or_default();
        let rem = window.rem_size();
        let view = window.viewport_size();
        let compact = view.height < ui_size(560.).to_pixels(rem);
        let modal_open = self.panels.modal_open()
            || self.shortcuts.open
            || self.model_dialog.is_some()
            || window.has_active_dialog(cx);
        // A dialog opened by a shortcut closes the lighting popover, which would draw above it.
        if modal_open {
            self.lighting_open = false;
        }
        let floating = self.app.settings.layout == EditorLayout::Floating;
        // Reserve working room for the canvas on small screens and at high zoom.
        let sidebar_max = ui_size(520.)
            .to_pixels(rem)
            .min((view.width - ui_size(400.).to_pixels(rem)).max(view.width * 0.43));
        let sidebar_min = ui_size(201.).to_pixels(rem).min(view.width * 0.30);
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
            .overflow_hidden()
            .when(floating, |canvas| {
                canvas
                    .m_2()
                    .rounded(ui_size(10.))
                    .border_1()
                    .border_color(border)
            });
        if mode != ViewMode::Texture {
            workspace = workspace.child(self.pane(viewport::Pane::Model, cx));
        }
        if mode == ViewMode::Texture || mode == ViewMode::Hybrid {
            workspace = workspace.child(self.pane(viewport::Pane::Sheet, cx));
        }
        if floating {
            workspace = workspace.children(self.floating_controls(room, rem, modal_open, cx));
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
            .child(self.tab_bar(floating, cx));
        if !floating {
            tools = tools
                .child(self.toolbar(room, cx))
                .child(self.parameters(room, modal_open, cx));
        }
        if self.app.combined {
            tools = tools.child(self.accessories(compact, cx));
        }
        let main = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .when(floating, |main| main.bg(cx.theme().muted))
            .child(tools)
            .child(workspace);
        let explorer = self.explorer(window, cx);
        let colors = self.colors(window, cx);
        let sidebar = div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .child(
                div()
                    .id("explorer-panel")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(explorer),
            )
            .child(colors);
        let status = div()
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
            .child(div().flex_1().truncate().child(self.app.status.clone()))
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
            .capture_key_down(cx.listener(Self::application_shortcut))
            .on_key_down(cx.listener(Self::key_down))
            .when(cfg!(not(target_os = "macos")), |root| {
                root.child(self.menu_bar(view.width < ui_size(420.).to_pixels(rem), cx))
            })
            .child(
                div().flex().flex_1().min_h_0().overflow_hidden().child(
                    h_resizable((
                        "editor-columns",
                        usize::from(self.app.settings.interface_zoom),
                    ))
                    .on_resize(cx.listener(|this, state: &Entity<ResizableState>, w, cx| {
                        if let Some(width) = state.read(cx).sizes().first() {
                            this.sidebar_width = Rems::from_pixels(*width, w);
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
                ),
            )
            .child(status);
        #[cfg(target_os = "macos")]
        {
            root = root.on_action(cx.listener(navigation::dispatch_native));
        }
        if self.menu.is_some() {
            let menu = self.menu_overlay(cx);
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
        root
    }
}
