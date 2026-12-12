//! A second native window on the live document. It owns only its render
//! resources and camera gestures, never a second editing session.
use super::*;

impl EditorWindow {
    pub(in crate::ui) fn preview_window_label(&self) -> &'static str {
        if self.detached.is_some() {
            "Return 3D to editor"
        } else {
            "Open 3D preview window"
        }
    }

    pub(in crate::ui) fn open_preview(&mut self, w: &Window, cx: &mut Context<Self>) {
        let editor = cx.weak_entity();
        let display = w.display(cx);
        // Window creation may render immediately. Release the editor borrow first.
        App::defer(cx, move |cx| {
            let Some(editor) = editor.upgrade() else {
                return;
            };
            if editor.read(cx).detached.is_some() {
                return;
            }
            let title = editor.read(cx).app.tr("3D preview");
            let mut bounds = Bounds::centered(None, size(px(410.), px(560.)), cx);
            if let Some(display) = &display {
                let area = display.visible_bounds();
                bounds.size.width = bounds.size.width.min(area.size.width * 0.31);
                bounds.size.height = bounds.size.height.min(area.size.height * 0.8);
                bounds.origin.x = area.right() - bounds.size.width - px(20.);
                bounds.origin.y = area.top() + (area.size.height - bounds.size.height) * 0.5;
            }
            let options = WindowOptions {
                kind: WindowKind::Floating,
                display_id: display.map(|d| d.id()),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(190.), px(220.))),
                titlebar: Some(TitlebarOptions {
                    title: Some(title.into()),
                    ..Default::default()
                }),
                ..crate::assets::window_options()
            };
            let result = gpui_kit::open_window(options, cx, |w, cx| {
                cx.new(|cx| Preview::new(&editor, w, cx))
            });
            editor.update(cx, |this, cx| {
                match result {
                    Ok((window, preview)) => {
                        this.detached = Some(window);
                        cx.observe_release(&preview, move |this, preview, cx| {
                            if let Some(renderer) = preview.renderer.take() {
                                retire_renderer(renderer, cx.background_executor());
                            }
                            if this.detached == Some(window) {
                                this.detached = None;
                                this.changed(cx);
                            }
                        })
                        .detach();
                    }
                    Err(e) => this.report(Err(e)),
                }
                this.changed(cx);
            });
        });
    }

    pub(in crate::ui) fn dock_preview(&mut self, cx: &mut Context<Self>) {
        if let Some(window) = self.detached.take() {
            App::defer(cx, move |cx| {
                let _ = window.update(cx, |_, w, _| w.remove_window());
            });
        }
    }
}

// Destroying a preview's device and waiting for its last GPU work can stall
// the editor, even after the floating window is gone.
fn retire_renderer(renderer: Renderer, executor: &BackgroundExecutor) {
    executor
        .spawn(async move {
            drop(renderer);
            scene_assets::release_unused_pages();
        })
        .detach();
}

#[derive(PartialEq)]
struct FrameKey {
    document: Option<DocId>,
    scene_generation: u64,
    generation: u64,
    hover: Option<u64>,
    size: [u32; 2],
}

struct Preview {
    editor: WeakEntity<EditorWindow>,
    _changes: Subscription,
    _close: Subscription,
    focus: FocusHandle,
    title: String,
    drag: Option<(MouseButton, Point<Pixels>)>,
    renderer: Option<Renderer>,
    requested: Option<FrameKey>,
    surface: Surface,
    error: Option<String>,
}

impl Preview {
    fn new(editor: &Entity<EditorWindow>, w: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(w, cx);
        let init = cx
            .background_executor()
            .spawn(async { Renderer::new().await });
        cx.spawn(async move |this, cx| {
            let result = init.await;
            if this.upgrade().is_none() {
                if let Ok(renderer) = result {
                    retire_renderer(renderer, cx.background_executor());
                }
                return;
            }
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(renderer) => this.renderer = Some(renderer),
                    Err(e) => this.error = Some(format!("{e:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        Self {
            editor: editor.downgrade(),
            _changes: cx.observe(editor, |_, _, cx| cx.notify()),
            _close: w.observe_release(editor, cx, |_, w, _| w.remove_window()),
            focus,
            title: String::new(),
            drag: None,
            renderer: None,
            requested: None,
            surface: Surface::default(),
            error: None,
        }
    }

    // Limit the GPU queue to one frame. A redraw on completion picks up the
    // latest document, brush preview and size even during a continuous stroke.
    fn refresh(&mut self, owner: &Entity<EditorWindow>, w: &mut Window, cx: &mut Context<Self>) {
        let editor = owner.read(cx);
        self.surface.bounds = Bounds::new(Point::default(), w.viewport_size());
        let size = self.surface.bounds.size;
        let size = [size.width, size.height]
            .map(|n| (f32::from(n) * w.scale_factor()).round().clamp(1., 8192.) as u32);
        self.surface.size = size;
        let vp = &editor.viewport;
        let scene_generation = vp.scene_generation;
        let key = FrameKey {
            document: editor.main_id(),
            scene_generation,
            generation: vp.generations[0],
            hover: vp.hover_image.as_ref().map(|_| vp.hover_generation),
            size,
        };
        if self.renderer.is_none() || self.requested.as_ref() == Some(&key) {
            return;
        }
        let hover = key.hover.is_some();
        self.requested = Some(key);
        let job = match editor.model_job(hover, true) {
            Ok(job) => job,
            Err(error) => {
                self.renderer.as_mut().unwrap().release_viewport();
                self.surface.clear(w);
                self.error = Some(format!("{error:#}"));
                return;
            }
        };
        let mut renderer = self.renderer.take().unwrap();
        let task = cx.background_executor().spawn(async move {
            let image = job(&mut renderer, size);
            (renderer, image)
        });
        cx.spawn_in(w, async move |this, cx| {
            let (mut renderer, image) = task.await;
            if this.upgrade().is_none() {
                retire_renderer(renderer, cx.background_executor());
                return;
            }
            let _ = this.update_in(cx, |this, w, cx| {
                if this.editor.upgrade().is_none_or(|owner| {
                    owner.read(cx).viewport.scene_generation != scene_generation
                }) {
                    renderer.clear_world();
                    this.renderer = Some(renderer);
                    cx.notify();
                    return;
                }
                this.renderer = Some(renderer);
                match image {
                    Ok(image) => {
                        this.error = None;
                        this.surface.replace_bgra(image, 0, false, w);
                    }
                    Err(e) => this.error = Some(format!("{e:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn sample(&self, pos: Point<Pixels>, secondary: bool, cx: &mut Context<Self>) {
        let at = self.surface.local(pos);
        let _ = self.editor.update(cx, |editor, cx| {
            if let Some(color) = editor.sampled_color(Pane::Model, &self.surface, at) {
                editor.picked(color, secondary);
                cx.notify();
            }
        });
    }

    fn camera(&self, cx: &mut Context<Self>, change: impl FnOnce(&mut Camera)) {
        let _ = self.editor.update(cx, |editor, cx| {
            change(&mut editor.viewport.camera);
            editor.viewport.invalidate_pane(Pane::Model);
            cx.notify();
        });
    }
}

impl Render for Preview {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(owner) = self.editor.upgrade() else {
            return div().into_any_element();
        };
        let editor = owner.read(cx);
        let title = format!("{} — {}", editor.title(), editor.app.tr("3D preview"));
        if title != self.title {
            w.set_window_title(&title);
            self.title = title;
        }
        let bg = rgba(u32::from_be_bytes(editor.app.settings.background_color));
        let dropper = editor.dropper_active();
        let loading = editor.app.tr("Loading 3D preview…");
        self.refresh(&owner, w, cx);
        let mut panel = div()
            .id("detached-3d-preview")
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(bg)
            .cursor(if dropper {
                CursorStyle::Crosshair
            } else {
                CursorStyle::OpenHand
            })
            .track_focus(&self.focus)
            .on_key_down(|e, w, cx| {
                let key = &e.keystroke;
                let command = key.modifiers.platform || key.modifiers.control;
                if key.key == "escape" || (command && key.key == "w") {
                    w.remove_window();
                } else if command && key.key == "q" {
                    super::super::request_quit(cx);
                }
            })
            .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
                let steps = match e.delta {
                    ScrollDelta::Lines(p) => p.y,
                    ScrollDelta::Pixels(p) => f32::from(p.y) / 36.,
                };
                this.camera(cx, |camera| camera.zoom(steps));
            }))
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, w, cx| {
                let Some((button, previous)) = this.drag else {
                    return;
                };
                if e.pressed_button != Some(button) {
                    this.drag = None;
                    return;
                }
                let delta = e.position - previous;
                this.drag = Some((button, e.position));
                if button == MouseButton::Left && dropper {
                    this.sample(e.position, e.modifiers.shift, cx);
                    return;
                }
                let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
                this.camera(cx, |camera| {
                    if button == MouseButton::Middle || e.modifiers.shift {
                        camera.pan(dx, dy);
                    } else if button == MouseButton::Right {
                        camera.zoom(-dy / 16.);
                    } else {
                        camera.orbit_drag(w.viewport_size().width.into(), dx, dy);
                    }
                });
            }));
        for button in [MouseButton::Left, MouseButton::Middle, MouseButton::Right] {
            panel = panel
                .on_mouse_down(
                    button,
                    cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                        if button == MouseButton::Left && dropper {
                            this.drag = Some((button, e.position));
                            this.sample(e.position, e.modifiers.shift, cx);
                        } else if button == MouseButton::Left && e.click_count == 2 {
                            let _ = this.editor.update(cx, |editor, cx| {
                                editor.frame_scene_player();
                                editor.viewport.invalidate_pane(Pane::Model);
                                cx.notify();
                            });
                        } else {
                            this.drag = Some((button, e.position));
                        }
                    }),
                )
                .on_mouse_up(button, cx.listener(|this, _, _, _| this.drag = None))
                .on_mouse_up_out(button, cx.listener(|this, _, _, _| this.drag = None));
        }
        if self.error.is_none()
            && let Some(image) = self.surface.image.clone()
        {
            panel = panel.child(
                canvas(
                    |_, _, _| (),
                    move |b, _, w, _| {
                        let _ = w.paint_image(b, b, Corners::default(), image, 0, false);
                    },
                )
                .size_full(),
            );
        } else {
            panel = panel.child(
                div()
                    .bg(cx.theme().background)
                    .p_2()
                    .rounded_sm()
                    .child(self.error.clone().unwrap_or(loading)),
            );
        }
        panel.into_any_element()
    }
}
