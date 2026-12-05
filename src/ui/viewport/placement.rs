//! Editor-only handles. Coordinates used for display and picking come from the
//! same projected geometry; they never become part of a saved viewport image.
use super::*;
use mcskin_renderer::{PlacementGizmo, PlacementHandle, PlacementView};
use std::rc::Rc;

#[derive(Clone)]
pub(super) enum PlacementDrag {
    Surface,
    Handle {
        handle: PlacementHandle,
        view: Rc<PlacementView>,
        feet: [f32; 3],
        rotation: [f32; 3],
    },
}

pub(super) struct Handles {
    gizmo: PlacementGizmo,
    tool: PlacementTool,
    highlighted: Option<PlacementHandle>,
    render_size: [u32; 2],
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
        let gizmo = self.placement_view()?.gizmo(feet, surface.render_scale());
        let highlighted = match self.viewport.drag.as_ref().map(|drag| &drag.gesture) {
            Some(Gesture::Placement(PlacementDrag::Handle { handle, .. })) => Some(*handle),
            None => self.viewport.handle_hover,
            _ => None,
        };
        Some(Handles {
            gizmo,
            tool,
            highlighted,
            render_size: surface.size,
        })
    }

    fn handle_at(&self, view: &PlacementView, at: [f32; 2]) -> Option<PlacementHandle> {
        let tool = self.placement_tool?;
        if tool == PlacementTool::Surface {
            return None;
        }
        let scale = self.viewport.surfaces[0].render_scale();
        view.gizmo(self.placement_transform().0, scale).hit(
            at,
            scale,
            tool == PlacementTool::Rotate,
        )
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
        if pane == Pane::Sheet || event.button == MouseButton::Middle || event.modifiers.shift {
            return Gesture::Pan;
        }
        if event.button != MouseButton::Left || event.modifiers.alt {
            return Gesture::Orbit;
        }
        if self.placement_tool == Some(PlacementTool::Surface) {
            return Gesture::Placement(PlacementDrag::Surface);
        }
        let Some(view) = self.placement_view() else {
            return Gesture::Orbit;
        };
        let Some(handle) = self.handle_at(&view, at) else {
            return Gesture::Orbit;
        };
        let (feet, rotation) = self.placement_transform();
        Gesture::Placement(PlacementDrag::Handle {
            handle,
            view: Rc::new(view),
            feet,
            rotation,
        })
    }

    pub(super) fn place_at(
        &mut self,
        drag: &PlacementDrag,
        start: [f32; 2],
        at: [f32; 2],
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
            } => view.drag_transform(*handle, *feet, *rotation, start, at),
        };
        if let Some((feet, rotation)) = next {
            self.update_placement(feet, rotation, cx);
        }
    }
}

impl Handles {
    pub(super) fn paint(&self, bounds: Bounds<Pixels>, w: &mut Window) {
        let window_point = |p: [f32; 2]| {
            bounds.origin
                + point(
                    bounds.size.width * (p[0] / self.render_size[0] as f32),
                    bounds.size.height * (p[1] / self.render_size[1] as f32),
                )
        };
        // Dark outlines keep each axis legible over both the sky and dark blocks.
        let outline = rgba(0x161b22d9);
        for (axis, color) in [0xf35a59, 0x7cde60, 0x599dff].into_iter().enumerate() {
            let rotating = self.tool == PlacementTool::Rotate;
            let handle = if rotating {
                PlacementHandle::Rotate(axis)
            } else {
                PlacementHandle::Translate(axis)
            };
            let color = rgb(if self.highlighted == Some(handle) {
                0xffdb66
            } else {
                color
            });
            if rotating {
                let ring: Vec<_> = self.gizmo.rings[axis]
                    .iter()
                    .copied()
                    .map(window_point)
                    .collect();
                if ring.len() >= 3 {
                    stroke(w, &ring, true, 4.0, outline);
                    stroke(w, &ring, true, 2.0, color);
                }
            } else if let Some([from, to]) = self.gizmo.arrows[axis] {
                let [start, tip] = [from, to].map(window_point);
                let dx = f32::from(tip.x - start.x);
                let dy = f32::from(tip.y - start.y);
                let length = dx.hypot(dy);
                // A nearly end-on axis is a point target rather than a triangle
                // with an unstable orientation as the user orbits the camera.
                if length < 4. {
                    let r = px(4.);
                    let diamond = [
                        tip - point(r, px(0.)),
                        tip - point(px(0.), r),
                        tip + point(r, px(0.)),
                        tip + point(px(0.), r),
                    ];
                    polygon(w, &diamond, color);
                    stroke(w, &diamond, true, 1., outline);
                    continue;
                }
                let unit = [dx / length, dy / length];
                let head = length.min(12.);
                let neck = tip - point(px(head * unit[0]), px(head * unit[1]));
                let wing = point(px(-unit[1] * 4.75), px(unit[0] * 4.75));
                let triangle = [tip, neck + wing, neck - wing];
                stroke(w, &[start, neck], false, 5., outline);
                stroke(w, &[start, neck], false, 2.5, color);
                polygon(w, &triangle, color);
                stroke(w, &triangle, true, 1., outline);
            }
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
