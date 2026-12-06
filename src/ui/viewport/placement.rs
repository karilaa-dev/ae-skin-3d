//! Editor-only handles. Coordinates used for display and picking come from the
//! same projected geometry; they never become part of a saved viewport image.
use super::*;
use mcskin_renderer::{PlacementGizmo, PlacementHandle, PlacementView};
use std::{cell::Cell, rc::Rc};

#[derive(Clone)]
pub(super) enum PlacementDrag {
    Surface,
    Handle {
        handle: PlacementHandle,
        view: Rc<PlacementView>,
        feet: [f32; 3],
        rotation: [f32; 3],
        scale: f32,
        progress: Rc<Cell<(f32, f32)>>,
    },
}

pub(super) struct Handles {
    gizmo: PlacementGizmo,
    tool: PlacementTool,
    highlighted: Option<PlacementHandle>,
    render_size: [u32; 2],
    dragging: bool,
    pointer: Option<([f32; 2], [f32; 2])>,
}

impl EditorWindow {
    pub(in crate::ui) fn placement_camera_anchor(&self) -> Option<[f32; 3]> {
        self.with_scene(|scene| scene.camera_anchor())
    }

    fn placement_view(&self) -> Option<PlacementView> {
        let size = self.viewport.surfaces[0].size;
        (size[0] > 0 && size[1] > 0)
            .then(|| self.with_scene(|scene| scene.placement_view(size)))
            .flatten()
    }

    pub(super) fn placement_handles(&self) -> Option<Handles> {
        let tool = self.placement_tool?;
        if tool == PlacementTool::Surface {
            return None;
        }
        let surface = &self.viewport.surfaces[0];
        let (feet, _) = self.placement_transform();
        let view = self.placement_view()?;
        let gizmo = if tool == PlacementTool::Move {
            view.move_gizmo(feet, surface.render_scale())
        } else {
            view.gizmo(feet, surface.render_scale())
        };
        let highlighted = match self.viewport.drag.as_ref().map(|drag| &drag.gesture) {
            Some(Gesture::Placement(PlacementDrag::Handle { handle, .. })) => Some(*handle),
            None => self.viewport.handle_hover,
            _ => None,
        };
        let pointer = self
            .viewport
            .drag
            .as_ref()
            .filter(|drag| {
                matches!(
                    drag.gesture,
                    Gesture::Placement(PlacementDrag::Handle { .. })
                )
            })
            .map(|drag| (drag.start, drag.last));
        Some(Handles {
            gizmo,
            tool,
            highlighted,
            render_size: surface.size,
            dragging: pointer.is_some(),
            pointer,
        })
    }

    fn handle_at(&self, view: &PlacementView, at: [f32; 2]) -> Option<PlacementHandle> {
        let tool = self.placement_tool?;
        if tool == PlacementTool::Surface {
            return None;
        }
        let scale = self.viewport.surfaces[0].render_scale();
        let feet = self.placement_transform().0;
        if tool == PlacementTool::Move {
            view.move_gizmo(feet, scale).hit(at, scale, false)
        } else {
            view.gizmo(feet, scale).hit(at, scale, true)
        }
    }

    pub(super) fn hover_handle(&self, at: [f32; 2]) -> Option<PlacementHandle> {
        if self.placement_tool == Some(PlacementTool::Surface) {
            return None;
        }
        self.handle_at(&self.placement_view()?, at)
    }

    pub(super) fn placement_gesture(
        &self,
        pane: Pane,
        event: &MouseDownEvent,
        at: [f32; 2],
    ) -> Gesture {
        if pane == Pane::Sheet || event.button == MouseButton::Middle {
            return Gesture::Pan;
        }
        if event.button != MouseButton::Left || event.modifiers.alt {
            return Gesture::Orbit;
        }
        if self.placement_tool == Some(PlacementTool::Surface) {
            return if event.modifiers.shift {
                Gesture::Pan
            } else {
                Gesture::Placement(PlacementDrag::Surface)
            };
        }
        let Some(view) = self.placement_view() else {
            return Gesture::Orbit;
        };
        let Some(handle) = self.handle_at(&view, at) else {
            return if event.modifiers.shift {
                Gesture::Pan
            } else {
                Gesture::Orbit
            };
        };
        let (feet, rotation) = self.placement_transform();
        Gesture::Placement(PlacementDrag::Handle {
            handle,
            view: Rc::new(view),
            feet,
            rotation,
            scale: self.viewport.surfaces[0].render_scale(),
            progress: Default::default(),
        })
    }

    pub(super) fn place_at(
        &mut self,
        drag: &PlacementDrag,
        start: [f32; 2],
        at: [f32; 2],
        fine: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.placement_active() {
            return;
        }
        let next = match drag {
            PlacementDrag::Surface => {
                let size = self.viewport.surfaces[0].size;
                self.with_scene(|scene| scene.pick_surface(size, at))
                    .flatten()
                    .map(|hit| (hit.position, self.placement_transform().1))
            }
            PlacementDrag::Handle {
                handle,
                view,
                feet,
                rotation,
                scale,
                progress,
            } => view
                .drag_motion(*handle, *feet, start, at, *scale)
                .map(|motion| {
                    let next = motion.accumulated(progress.get(), fine);
                    progress.set(next);
                    handle.apply(*feet, *rotation, next.1)
                }),
        };
        if let Some((feet, rotation)) = next {
            self.update_placement(feet, rotation, cx);
        }
    }
}

impl Handles {
    pub(super) fn paint(&self, bounds: Bounds<Pixels>, w: &mut Window) {
        let win = |p: [f32; 2]| {
            bounds.origin
                + point(
                    bounds.size.width * (p[0] / self.render_size[0] as f32),
                    bounds.size.height * (p[1] / self.render_size[1] as f32),
                )
        };
        let Some([pivot, _]) = self.gizmo.arrows.iter().flatten().next() else {
            return;
        };
        let pivot = win(*pivot);
        let outline = rgba(0x172129e8);
        let rotating = self.tool == PlacementTool::Rotate;
        let colors = [0xf35a59, 0x7cde60, 0x599dff];
        let active_axis = self.highlighted.map(|h| match h {
            PlacementHandle::Translate(i) | PlacementHandle::Rotate(i) => i,
        });
        let ink = |i: usize, alpha: u8| {
            let rgb = if active_axis == Some(i) {
                if self.dragging { 0xffc840 } else { 0xffe58f }
            } else {
                colors[i]
            };
            let a = if self.dragging && active_axis != Some(i) {
                alpha.saturating_sub(65)
            } else {
                alpha
            };
            rgba((rgb << 8) | u32::from(a))
        };
        let mut order = self.gizmo.arrow_order;
        if let Some(axis) = active_axis {
            order.sort_by_key(|i| *i == axis);
        }
        if rotating {
            for front in [false, true] {
                for i in order {
                    let bright = Some(i) == active_axis;
                    let points: Vec<_> = self.gizmo.rings[i].iter().copied().map(win).collect();
                    let painted =
                        |n: usize| self.gizmo.front[i][n] == front && (front || n % 3 != 2);
                    let width = if front {
                        if bright { 4.25 } else { 3.25 }
                    } else {
                        1.75
                    };
                    for (width, color) in [
                        (width + 1.8, if front { outline } else { rgba(0x17212985) }),
                        (width, ink(i, if front { 255 } else { 148 })),
                    ] {
                        let mut path = PathBuilder::stroke(px(width));
                        let mut any = false;
                        for (n, pair) in points.windows(2).enumerate() {
                            if !painted(n) {
                                continue;
                            }
                            if n == 0 || !painted(n - 1) {
                                path.move_to(pair[0]);
                            }
                            path.line_to(pair[1]);
                            any = true;
                        }
                        if any && let Ok(path) = path.build() {
                            w.paint_path(path, color);
                        }
                    }
                }
            }
            if let (Some(axis), Some((start, now))) = (active_axis, self.pointer) {
                stroke(w, &[pivot, win(start)], false, 1.1, rgba(0xffffff90));
                stroke(w, &[pivot, win(now)], false, 1.65, ink(axis, 210));
            }
            for i in order {
                if let Some(grip) = self.gizmo.grips[i] {
                    let at = win(grip);
                    let r = if Some(i) == active_axis { 9.4 } else { 8.1 };
                    disk(w, at, r + 1.1, outline);
                    disk(w, at, r, ink(i, 255));
                    disk(w, at, r - 1.8, rgba(0x26303aff));
                    axis_letter(w, at, i, rgb(0xffffff));
                }
            }
        } else {
            for i in order {
                let Some([_, tip]) = self.gizmo.arrows[i] else {
                    continue;
                };
                let tip = win(tip);
                let (dx, dy) = (f32::from(tip.x - pivot.x), f32::from(tip.y - pivot.y));
                let length = dx.hypot(dy);
                if length < 1. {
                    continue;
                }
                let along = point(px(dx / length), px(dy / length));
                let across = point(-along.y, along.x);
                let selected = active_axis == Some(i);
                let extent = if selected { 19. } else { 17. };
                let half = if selected { 7.8 } else { 6.5 };
                let neck = tip - along * extent;
                stroke(
                    w,
                    &[pivot + along * 6., neck],
                    false,
                    if selected { 7. } else { 6. },
                    outline,
                );
                stroke(
                    w,
                    &[pivot + along * 6., neck],
                    false,
                    if selected { 4.8 } else { 3.8 },
                    ink(i, 255),
                );
                let base_l = neck + across * half;
                let base_r = neck - across * half;
                polygon(w, &[tip, base_l, base_r], ink(i, 255));
                polygon(w, &[tip, neck, base_r], rgba(0x12203244));
                stroke(w, &[tip, base_l, base_r], true, 1.15, outline);
                let label = tip + along * 8.;
                axis_letter(w, label, i, ink(i, 255));
            }
        }
        disk(w, pivot, 5., outline);
        disk(
            w,
            pivot,
            3.2,
            if self.dragging {
                rgb(0xffcf58)
            } else {
                rgb(0xe6ebef)
            },
        );
    }
}

fn disk(w: &mut Window, at: Point<Pixels>, radius: f32, color: Rgba) {
    let r = px(radius);
    w.paint_quad(fill(Bounds::centered_at(at, size(r * 2., r * 2.)), color).corner_radii(r));
}

// Compact stroked axis markers remain recognizable against a textured schematic.
fn axis_letter(w: &mut Window, at: Point<Pixels>, axis: usize, color: Rgba) {
    let segments = match axis {
        0 => &[[-2.7, -3.5, 2.7, 3.5], [2.7, -3.5, -2.7, 3.5]][..],
        1 => &[[-3., -3.5, 0., 0.], [3., -3.5, 0., 0.], [0., 0., 0., 3.8]][..],
        _ => &[
            [-2.9, -3.2, 2.9, -3.2],
            [2.9, -3.2, -2.9, 3.2],
            [-2.9, 3.2, 2.9, 3.2],
        ][..],
    };
    for (width, ink) in [(3.2, rgba(0x172129f0)), (1.65, color)] {
        let mut path = PathBuilder::stroke(px(width));
        for &[x, y, u, v] in segments {
            path.move_to(at + point(px(x), px(y)));
            path.line_to(at + point(px(u), px(v)));
        }
        if let Ok(path) = path.build() {
            w.paint_path(path, ink);
        }
    }
}

fn stroke(w: &mut Window, points: &[Point<Pixels>], closed: bool, width: f32, color: Rgba) {
    let mut path = PathBuilder::stroke(px(width));
    path.add_polygon(points, closed);
    if let Ok(path) = path.build() {
        w.paint_path(path, color);
    }
}

fn polygon(w: &mut Window, points: &[Point<Pixels>], color: Rgba) {
    let mut path = PathBuilder::fill();
    path.add_polygon(points, true);
    if let Ok(path) = path.build() {
        w.paint_path(path, color);
    }
}
