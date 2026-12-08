use super::{viewport::Pane, walk_pointer::WalkPointer, *};
use ::gpui::CursorHideMode;
use mcskin_renderer::{Camera, WalkController, WalkInput, WalkPerspective, WalkView, WorldMesh};
use mcskin_storage::SceneId;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) struct Walkthrough {
    pointer: WalkPointer,
    player: WalkController,
    mesh: Arc<WorldMesh>,
    document: mcskin_editor::DocId,
    scene: SceneId,
    placement: ([f32; 3], [f32; 3]),
    noclip_key: bool,
    perspective_key: bool,
    input: WalkInput,
    entered: Instant,
    last_frame: Instant,
    hint_until: Instant,
    hint: Option<&'static str>,
    cursor_hide_mode: CursorHideMode,
    _activation: Subscription,
    _release: Subscription,
}

pub(super) struct PausedWalk {
    player: WalkController,
    placement: ([f32; 3], [f32; 3]),
}

impl Walkthrough {
    pub(super) fn pose_model(&self, model: &mut mcskin_renderer::Model) {
        let view = self.player.view();
        if view.perspective != WalkPerspective::FirstPerson {
            model.pose_walk(view.bob_phase, view.bob_amplitude / 0.1);
        }
    }
}

fn movement_key(input: &mut WalkInput, key: &str, pressed: bool) {
    match key {
        "w" => input.forward = pressed,
        "s" => input.back = pressed,
        "a" => input.left = pressed,
        "d" => input.right = pressed,
        "space" | " " => input.jump = pressed,
        _ => {}
    }
}

impl EditorWindow {
    pub(super) fn walkthrough_active(&self) -> bool {
        self.walkthrough.is_some()
    }

    fn walkthrough_mesh(&self) -> Option<&Arc<WorldMesh>> {
        if self.view_mode() != ViewMode::FirstPerson
            || self.view_supports_first_person() != Some(true)
        {
            return None;
        }
        self.scene_assets
            .loaded_custom_mesh(&self.app.settings.active_scene())
    }

    fn paused_walk(&self) -> Option<&PausedWalk> {
        let scene = self.app.settings.active_scene();
        let mesh = self.scene_assets.loaded_custom_mesh(&scene)?;
        let options = self.app.settings.scene_options(&scene);
        let paused = self.paused_walks.get(&(scene, self.main_id()?))?;
        let placement = (options.resolved_position(mesh.spawn()), options.rotation);
        (placement == paused.placement).then_some(paused)
    }

    pub(super) fn paused_walk_view(&self) -> Option<WalkView> {
        if self.walkthrough_active() || self.placement_active() || self.scenes_open {
            return None;
        }
        self.paused_walk().map(|paused| paused.player.view())
    }

    pub(super) fn restore_walk_heading(&mut self) {
        if let Some(paused) = self.paused_walk() {
            let pitch = paused.player.view().pitch;
            self.viewport.camera.set_look(0., pitch);
        }
    }

    pub(crate) fn forget_walk_placement(&mut self, scene: &SceneId) {
        self.paused_walks.retain(|(id, _), _| id != scene);
    }

    pub(super) fn can_walkthrough(&self) -> bool {
        self.walkthrough_mesh().is_some()
    }

    pub(super) fn enter_walkthrough(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.walkthrough_active() || !w.is_window_active() {
            return;
        }
        let Some(document) = self.main_id() else {
            return;
        };
        let Some(mesh) = self.walkthrough_mesh().cloned() else {
            return;
        };
        let (position, rotation) = self.placement_transform();
        let heading = self.viewport.camera.first_person_heading(rotation);
        let (player, placement) = if let Some(paused) = self.paused_walk() {
            let mut player = paused.player.clone();
            player.set_heading(heading);
            (player, paused.placement)
        } else {
            let Some(feet) = mesh.walk_spawn(position.map(f64::from)) else {
                self.app.status = self.app.tr("No room to walk at this position.");
                cx.notify();
                return;
            };
            (
                WalkController::new(feet, heading[0], heading[1]),
                (position, rotation),
            )
        };
        let pointer = match WalkPointer::capture(w, &mut self.walk_pointer_cache) {
            Ok(pointer) => pointer,
            Err(error) => {
                self.report(Err(error));
                cx.notify();
                return;
            }
        };
        self.app.editor.end();
        self.viewport.clear_swing();
        self.viewport.end_placement_gesture();
        self.menu = None;
        self.layers_open = false;
        self.lighting_open = false;
        self.focus.focus(w, cx);
        let now = Instant::now();
        // Native capture owns the invisible cursor. GPUI's independent typing
        // policy would otherwise keep it hidden after releasing the pointer.
        let cursor_hide_mode = cx.cursor_hide_mode();
        cx.set_cursor_hide_mode(CursorHideMode::Never);
        self.walkthrough = Some(Walkthrough {
            pointer,
            player,
            mesh,
            scene: self.app.settings.active_scene(),
            document,
            placement,
            noclip_key: false,
            perspective_key: false,
            input: Default::default(),
            entered: now,
            last_frame: now,
            hint_until: now + Duration::from_secs(3),
            hint: Some("N toggles noclip · F5 changes view · Esc releases the mouse"),
            cursor_hide_mode,
            _activation: cx.observe_window_activation(w, |this, w, cx| {
                if !w.is_window_active() {
                    this.exit_walkthrough(cx);
                }
            }),
            _release: cx.on_release(move |_, cx| cx.set_cursor_hide_mode(cursor_hide_mode)),
        });
        self.viewport.invalidate_pane(Pane::Model);
        cx.notify();
        self.schedule_walk_frame(now, w, cx);
    }

    pub(super) fn exit_walkthrough(&mut self, cx: &mut Context<Self>) {
        if let Some(mut walk) = self.walkthrough.take() {
            walk.player.pause();
            self.viewport.camera.set_look(0., walk.player.view().pitch);
            self.paused_walks
                .retain(|(_, doc), _| self.app.documents.contains_key(doc));
            self.paused_walks.insert(
                (walk.scene, walk.document),
                PausedWalk {
                    placement: walk.placement,
                    player: walk.player,
                },
            );
            self.viewport.clear_swing();
            cx.set_cursor_hide_mode(walk.cursor_hide_mode);
            self.viewport.invalidate_pane(Pane::Model);
            cx.notify();
        }
    }

    fn schedule_walk_frame(&self, entered: Instant, w: &Window, cx: &Context<Self>) {
        let this = cx.weak_entity();
        w.on_next_frame(move |w, cx| {
            let _ = this.update(cx, |this, cx| this.walk_frame(entered, w, cx));
        });
    }

    fn walk_frame(&mut self, entered: Instant, w: &mut Window, cx: &mut Context<Self>) {
        let Some(walk) = &self.walkthrough else {
            return;
        };
        if walk.entered != entered {
            return;
        }
        if !w.is_window_active()
            || !self.focus.is_focused(w)
            || self
                .walkthrough_mesh()
                .is_none_or(|mesh| !Arc::ptr_eq(mesh, &walk.mesh))
            || self.main_id() != Some(walk.document)
            || self.panels.modal_open()
            || self.shortcuts.open
            || self.model_dialog.is_some()
            || w.has_active_dialog(cx)
        {
            self.exit_walkthrough(cx);
            return;
        }
        let walk = self.walkthrough.as_mut().unwrap();
        let now = Instant::now();
        let before = walk.player.view();
        let ([dx, dy], punched) = match walk.pointer.input() {
            Ok(input) => input,
            Err(error) => {
                self.exit_walkthrough(cx);
                self.report(Err(error));
                return;
            }
        };
        walk.player.look_drag(dx, dy);
        walk.input.sprint = w.modifiers().control;
        walk.input.crouch = w.modifiers().shift;
        walk.player
            .advance(now - walk.last_frame, walk.input, &walk.mesh);
        walk.last_frame = now;
        let moved = walk.player.view() != before;
        let hide_hint = walk.hint.is_some() && now >= walk.hint_until;
        if hide_hint {
            walk.hint = None;
        }
        if moved {
            self.viewport.invalidate_pane(Pane::Model);
        }
        if moved || hide_hint {
            cx.notify();
        }
        if punched {
            self.air_punch(w, cx);
        }
        self.schedule_walk_frame(entered, w, cx);
    }

    pub(super) fn render_camera(&self) -> Camera {
        let camera = self.viewport.camera;
        if let Some(walk) = &self.walkthrough {
            return camera.with_walk_view(walk.player.view());
        }
        if self.view_mode() == ViewMode::FirstPerson
            && let Some(mut view) = self.paused_walk_view()
        {
            // Released capture returns editing tools to the hand at the paused location.
            [view.yaw, view.pitch] = camera.first_person_heading([0., -view.yaw.to_degrees(), 0.]);
            view.perspective = WalkPerspective::FirstPerson;
            return camera.with_walk_view(view);
        }
        camera
    }

    /// Runs in GPUI's keystroke interceptor, before keybindings (including native
    /// window shortcuts) can consume Ctrl+W or turn movement keys into edit tools.
    pub(super) fn walkthrough_key_down(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(walk) = &mut self.walkthrough else {
            return false;
        };
        if !self.focus.is_focused(w) {
            return false;
        }
        if key == "escape" {
            self.exit_walkthrough(cx);
        } else if key == "n" || key == "f5" {
            let hint = if key == "n" && !walk.noclip_key {
                walk.noclip_key = true;
                walk.player.toggle_noclip(&walk.mesh);
                Some(if walk.player.noclip() {
                    "Noclip on"
                } else {
                    "Noclip off"
                })
            } else if key == "f5" && !walk.perspective_key {
                walk.perspective_key = true;
                walk.player.cycle_perspective();
                Some(match walk.player.view().perspective {
                    WalkPerspective::FirstPerson => "First person",
                    WalkPerspective::Behind => "Third person (rear)",
                    WalkPerspective::InFront => "Front-facing view",
                })
            } else {
                None
            };
            if let Some(hint) = hint {
                walk.hint = Some(hint);
                walk.hint_until = Instant::now() + Duration::from_secs(2);
                self.viewport.invalidate_pane(Pane::Model);
                cx.notify();
            }
        } else {
            if matches!(key, "space" | " ") && !walk.input.jump {
                walk.player.press_jump();
            }
            movement_key(&mut walk.input, key, true);
        }
        w.prevent_default();
        cx.stop_propagation();
        true
    }

    pub(super) fn walkthrough_key_up(
        &mut self,
        e: &KeyUpEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(walk) = &mut self.walkthrough {
            match e.keystroke.key.as_str() {
                "n" => walk.noclip_key = false,
                "f5" => walk.perspective_key = false,
                key => movement_key(&mut walk.input, key, false),
            }
            w.prevent_default();
            cx.stop_propagation();
        }
    }

    pub(super) fn walkthrough_overlay(&self, cx: &Context<Self>) -> AnyElement {
        // The transparent input shield covers editor chrome as well as the viewport.
        let shield = div()
            .id("walkthrough-input")
            .absolute()
            .inset_0()
            .occlude()
            .on_any_mouse_down(|_, w, cx| {
                w.prevent_default();
                cx.stop_propagation();
            })
            .capture_any_mouse_up(|_, w, cx| {
                w.prevent_default();
                cx.stop_propagation();
            })
            .on_scroll(|_, _, cx| cx.stop_propagation());
        let bounds = self.viewport.canvas_bounds(ViewMode::FirstPerson);
        let painted = self
            .walkthrough
            .as_ref()
            .and_then(|walk| walk.pointer.overlay_paint_signal());
        shield
            .when_some(painted, |shield, signal| {
                shield.child(
                    canvas(|_, _, _| (), move |_, (), _, _| signal.set(true))
                        .absolute()
                        .size(px(1.)),
                )
            })
            .when_some(
                self.walkthrough.as_ref().and_then(|walk| walk.hint),
                |shield, hint| {
                    shield.child(
                        div()
                            .absolute()
                            .top(bounds.top() + px(14.))
                            .left(bounds.left())
                            .w(bounds.size.width)
                            .flex()
                            .justify_center()
                            .child(
                                div()
                                    .bg(cx.theme().background)
                                    .border_1()
                                    .border_color(cx.theme().border)
                                    .rounded_md()
                                    .px_3()
                                    .py_2()
                                    .shadow_md()
                                    .child(self.app.tr(hint)),
                            ),
                    )
                },
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{WalkInput, movement_key};

    #[test]
    fn movement_keys_remain_independent_on_repeat_and_release() {
        let mut input = WalkInput::default();
        for key in ["w", "w", "d", "space", "p"] {
            movement_key(&mut input, key, true);
        }
        movement_key(&mut input, "w", false);
        assert_eq!(
            input,
            WalkInput {
                right: true,
                jump: true,
                ..Default::default()
            }
        );
        movement_key(&mut input, "d", false);
        movement_key(&mut input, "space", false);
        assert_eq!(input, WalkInput::default());
    }
}
