//! The saved colors panel is anchored above the status bar, beside the sidebar.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct PaletteResize {
    start: Point<Pixels>,
    size: Size<Pixels>,
}

fn fit_size(preferred: Size<Pixels>, available: Size<Pixels>, rem: Pixels) -> Size<Pixels> {
    let fit = |value: Pixels, minimum, max: Pixels| {
        value.clamp(ui_size(minimum).to_pixels(rem).min(max), max)
    };
    size(
        fit(preferred.width, 240., available.width),
        fit(preferred.height, 212., available.height),
    )
}

impl EditorWindow {
    pub(super) fn setup_palette_focus(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let focus = cx.focus_handle();
        self.color
            .subscriptions
            .push(cx.on_focus_out(&focus, w, |this, _, w, cx| {
                if !w.has_active_prompt() {
                    this.dismiss_unlocked_palette(cx);
                }
            }));
        self.color
            .subscriptions
            .push(cx.observe_window_activation(w, |this, w, cx| {
                if !w.is_window_active() {
                    this.color.resize = None;
                    if !w.has_active_prompt() {
                        this.dismiss_unlocked_palette(cx);
                    }
                }
            }));
        self.color.palette_focus = Some(focus);
    }

    pub(in crate::ui) fn palette_contains_focus(&self, w: &Window, cx: &App) -> bool {
        self.color.palette_open
            && self
                .color
                .palette_focus
                .as_ref()
                .is_some_and(|f| f.contains_focused(w, cx))
    }

    fn hide_palette(&mut self, cx: &mut Context<Self>) {
        self.color.palette_open = false;
        self.color.name_form = None;
        self.color.show_palette_list = false;
        self.color.resize = None;
        cx.notify();
    }

    fn dismiss_unlocked_palette(&mut self, cx: &mut Context<Self>) {
        if self.color.palette_open && !self.color.palette_locked {
            self.hide_palette(cx);
        }
    }

    pub(in crate::ui) fn close_palette(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.color.palette_open {
            self.hide_palette(cx);
            self.focus.focus(w, cx);
        }
    }

    fn toggle_palette(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.color.palette_open {
            self.close_palette(w, cx);
        } else {
            self.color.palette_open = true;
            self.focus_swatches(w, cx);
            cx.notify();
        }
    }

    pub(super) fn palette_trigger(&self, cx: &Context<Self>) -> impl IntoElement {
        let bounds = self.color.palette_trigger_bounds.clone();
        div()
            .flex_shrink_0()
            .on_children_prepainted(move |children, _, _| {
                if let Some(rect) = children.first() {
                    bounds.set(*rect);
                }
            })
            .capture_any_mouse_down(cx.listener(|this, e: &MouseDownEvent, w, cx| {
                if e.button == MouseButton::Left {
                    // Toggling on press keeps focus on the panel through the pointer release.
                    w.prevent_default();
                    this.toggle_palette(w, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                chrome::button(
                    "color-palette",
                    Look::Outline,
                    self.color.palette_open,
                    false,
                    cx,
                )
                .px(ui_size(8.))
                .aria_expanded(self.color.palette_open)
                .accessibility_label(self.app.tr("Saved colors"))
                .child(self.glyph("palette", cx.theme().foreground, chrome::LABEL_ICON))
                .child(self.app.tr("Saved colors"))
                .on_click(cx.listener(|this, e: &ClickEvent, w, cx| {
                    if e.is_keyboard() {
                        this.toggle_palette(w, cx);
                    }
                })),
            )
    }

    fn set_palette_size(
        &mut self,
        preferred: Size<Pixels>,
        available: Size<Pixels>,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        let fitted = fit_size(preferred, available, w.rem_size());
        self.color.palette_size = Some(size(
            Rems::from_pixels(fitted.width, w),
            Rems::from_pixels(fitted.height, w),
        ));
        cx.notify();
    }

    fn resize_palette_to(
        &mut self,
        position: Point<Pixels>,
        available: Size<Pixels>,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(drag) = self.color.resize {
            self.set_palette_size(
                size(
                    drag.size.width + (position.x - drag.start.x),
                    drag.size.height - (position.y - drag.start.y),
                ),
                available,
                w,
                cx,
            );
        }
    }

    fn palette_grip(
        &self,
        panel_size: Size<Pixels>,
        available: Size<Pixels>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let ink = cx.theme().muted_foreground;
        let (hover, ring) = (chrome::hover_fill(cx.theme()), cx.theme().ring);
        div()
            .id("palette-resize")
            .role(Role::Splitter)
            .aria_label(self.app.tr("Resize palette"))
            .tab_index(0)
            .flex_shrink_0()
            .size(ui_size(chrome::CONTROL))
            .rounded(ui_size(chrome::RADIUS))
            .cursor(CursorStyle::ResizeUpRightDownLeft)
            .hover(move |s| s.bg(hover))
            .focus_visible(move |s| s.shadow(chrome::focus_ring(ring)))
            .tooltip(chrome::tip(
                self.app
                    .tr("Drag to resize palette. Use arrow keys when focused.")
                    .into(),
            ))
            .child(
                canvas(
                    |_, _, _| {},
                    move |b, _, w, _| {
                        let dot = ui_size(2.).to_pixels(w.rem_size());
                        let step = dot * 2.;
                        let center = b.center();
                        for row in 0..3 {
                            for col in row..3 {
                                let p = point(
                                    center.x + step * (col as f32 - 1.),
                                    center.y + step * (row as f32 - 1.),
                                );
                                w.paint_quad(fill(Bounds::centered_at(p, size(dot, dot)), ink));
                            }
                        }
                    },
                )
                .size_full(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                    this.focus_swatches(w, cx);
                    this.color.resize = Some(PaletteResize {
                        start: e.position,
                        size: panel_size,
                    });
                    w.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
                let step = ui_size(if e.keystroke.modifiers.shift { 32. } else { 8. })
                    .to_pixels(w.rem_size());
                let mut preferred = panel_size;
                match e.keystroke.key.as_str() {
                    "left" => preferred.width -= step,
                    "right" => preferred.width += step,
                    "up" => preferred.height += step,
                    "down" => preferred.height -= step,
                    _ => return,
                }
                this.set_palette_size(preferred, available, w, cx);
                cx.stop_propagation();
            }))
    }

    pub(in crate::ui) fn palette_drawer(
        &self,
        sidebar_width: Pixels,
        w: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if !self.color.palette_open {
            return None;
        }
        let rem = w.rem_size();
        let gap = ui_size(6.).to_pixels(rem);
        let left = sidebar_width + gap;
        let bottom = ui_size(32.).to_pixels(rem);
        let available = size(
            (w.viewport_size().width - left - gap).max(px(0.)),
            (w.viewport_size().height - bottom - ui_size(34.).to_pixels(rem)).max(px(0.)),
        );
        let preferred = self
            .color
            .palette_size
            .unwrap_or(size(ui_size(326.), ui_size(432.)));
        let panel_size = fit_size(
            size(
                preferred.width.to_pixels(rem),
                preferred.height.to_pixels(rem),
            ),
            available,
            rem,
        );
        let locked = self.color.palette_locked;
        let label = if locked {
            "Unlock palette"
        } else {
            "Lock palette open"
        };
        let trigger = self.color.palette_trigger_bounds.clone();
        let panel = div()
            .id("saved-colors-panel")
            .role(Role::Group)
            .aria_label(self.app.tr("Saved colors panel"))
            .track_focus(self.color.palette_focus.as_ref().unwrap())
            .tab_group()
            .absolute()
            .left(left)
            .bottom(bottom)
            .w(panel_size.width)
            .h(panel_size.height)
            .flex()
            .flex_col()
            .overflow_hidden()
            .occlude()
            .bg(cx.theme().background)
            .border_1()
            .border_color(cx.theme().border)
            .rounded(ui_size(8.))
            .shadow_lg()
            .on_mouse_down_out(cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                if e.button != MouseButton::Left || !trigger.get().contains(&e.position) {
                    this.dismiss_unlocked_palette(cx);
                }
            }))
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" {
                    this.close_palette(w, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .pl(ui_size(12.))
                    .pr(ui_size(6.))
                    .py(ui_size(4.))
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.app.tr("Saved colors")),
                    )
                    .gap(px(2.))
                    .child(
                        self.panel_icon_button(
                            "lock-palette",
                            if locked { "lock" } else { "lock-open" },
                            label,
                            locked,
                            false,
                            cx,
                        )
                        .aria_toggled(chrome::toggled(locked))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.color.palette_locked = !this.color.palette_locked;
                            cx.notify();
                        })),
                    )
                    .child(
                        self.panel_icon_button(
                            "close-palette",
                            "x",
                            "Close palette",
                            false,
                            false,
                            cx,
                        )
                        .on_click(cx.listener(|this, _, w, cx| this.close_palette(w, cx))),
                    )
                    .child(self.palette_grip(panel_size, available, cx)),
            )
            .child(self.swatches_panel(panel_size, w, cx));
        Some(
            panel
                .when(self.color.resize.is_some(), |panel| {
                    // During a resize the pointer can leave the panel in a single event.
                    // Capture window events through release, without placing a hit target over the canvas.
                    let move_grip = cx.listener(move |this, e: &MouseMoveEvent, w, cx| {
                        if e.pressed_button == Some(MouseButton::Left) {
                            this.resize_palette_to(e.position, available, w, cx);
                            cx.stop_propagation();
                        } else {
                            this.color.resize = None;
                            cx.notify();
                        }
                    });
                    let release = cx.listener(move |this, e: &MouseUpEvent, w, cx| {
                        if e.button == MouseButton::Left {
                            this.resize_palette_to(e.position, available, w, cx);
                            this.color.resize = None;
                            cx.stop_propagation();
                            cx.notify();
                        }
                    });
                    panel.child(
                        canvas(
                            |_, _, _| {},
                            move |_, _, w, _| {
                                w.on_mouse_event(move |e, phase, w, cx| {
                                    if phase == DispatchPhase::Capture {
                                        move_grip(e, w, cx);
                                    }
                                });
                                w.on_mouse_event(move |e, phase, w, cx| {
                                    if phase == DispatchPhase::Capture {
                                        release(e, w, cx);
                                    }
                                });
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
                })
                .into_any_element(),
        )
    }
}
