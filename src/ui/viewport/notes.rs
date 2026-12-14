//! Annotation coordinates follow the atlas, including when the sheet is
//! zoomed or panned. A drag only becomes a history entry on release.
use super::*;
use crate::ui::projects::NoteTool;
use mcskin_editor::project::{Content, Overlay};

#[derive(Clone, Copy)]
pub(super) enum Action {
    Draw(Option<usize>),
    Move(usize),
    Resize(usize),
}

const HANDLE_RADIUS: f32 = 6.;

// Project the drag onto the original diagonal. This keeps the top left
// fixed and avoids accumulating rounding errors or sticking at the limits.
fn resized_scale(scale: f32, [w, h]: [f32; 2], [dx, dy]: [f32; 2]) -> f32 {
    (scale * (1. + (dx * w + dy * h) / (w * w + h * h))).clamp(0.1, 10.)
}

fn reference_pixel<'a>(
    sheet: Sheet,
    notes: impl DoubleEndedIterator<Item = &'a Overlay>,
    at: [f32; 2],
) -> Option<[u8; 4]> {
    notes.rev().find_map(|note| {
        let Content::Reference { image, .. } = &note.content else {
            return None;
        };
        let reference = Sheet {
            rect: sheet.reference_rect(note, image),
            dims: [image.width(), image.height()],
            ..sheet
        };
        let [x, y] = reference.pixel(at)?;
        let pixel = image.get_pixel_checked(x, y)?;
        (pixel[3] != 0).then_some(pixel.0)
    })
}

fn hits_path(points: &[[f32; 2]], at: [f32; 2], radius: f32) -> bool {
    let Some(mut a) = points.first().copied() else {
        return false;
    };
    if (at[0] - a[0]).hypot(at[1] - a[1]) <= radius {
        return true;
    }
    // Mouse events can be far apart, especially on quick straight lines.
    for &b in &points[1..] {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let (x, y) = (at[0] - a[0], at[1] - a[1]);
        let len2 = dx * dx + dy * dy;
        if len2 > 0. {
            let t = ((x * dx + y * dy) / len2).clamp(0., 1.);
            if (x - dx * t).hypot(y - dy * t) <= radius {
                return true;
            }
        }
        a = b;
    }
    false
}

fn stroke_at(note: &Overlay, position: [f32; 2], tolerance: f32) -> Option<usize> {
    let Content::Drawing { strokes, .. } = &note.content else {
        return None;
    };
    let at = std::array::from_fn(|i| (position[i] - note.position[i]) / note.scale);
    strokes
        .iter()
        .rposition(|s| hits_path(&s.points, at, tolerance / note.scale + s.width * 0.003))
}

impl Sheet {
    fn note_position(self, at: [f32; 2]) -> [f32; 2] {
        let [x, y, w, _] = self.rect;
        [(at[0] - x) / w, (at[1] - y) / w]
    }

    fn reference_rect(self, note: &Overlay, image: &RgbaImage) -> [f32; 4] {
        let [x, y, w, _] = self.rect;
        let scale = w * 0.48 * note.scale / image.width().max(image.height()) as f32;
        [
            x + w * note.position[0],
            y + w * note.position[1],
            image.width() as f32 * scale,
            image.height() as f32 * scale,
        ]
    }
}

impl EditorWindow {
    fn note_sheet(&self) -> Option<Sheet> {
        let size = self.viewport.surfaces[Pane::Sheet.index()].size;
        self.sheets(size)
            .into_iter()
            .find(|s| Some(s.id) == self.app.active)
    }

    fn selected_reference(&self, sheet: Sheet) -> Option<(usize, [f32; 4])> {
        if !self.notes_mode() || self.project_ui.tool != NoteTool::Move {
            return None;
        }
        let project = self.app.project()?;
        let index = self.project_ui.selected?;
        let item = self
            .project_ui
            .draft
            .as_ref()
            .or_else(|| project.overlays.get(index))?;
        let Content::Reference { image, .. } = &item.content else {
            return None;
        };
        (project.show_overlays && item.visible).then(|| (index, sheet.reference_rect(item, image)))
    }

    pub(super) fn start_note(
        &mut self,
        at: [f32; 2],
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Gesture> {
        let sheet = self.note_sheet()?;
        let position = sheet.note_position(at);
        let p = self.app.project()?;
        if !p.show_overlays {
            self.app.status = self.app.tr("Show notes and references to edit them");
            cx.notify();
            return None;
        }
        let tolerance =
            5. * self.viewport.surfaces[Pane::Sheet.index()].render_scale() / sheet.rect[2];
        let (action, draft) = match self.project_ui.tool {
            NoteTool::Pen | NoteTool::Erase => {
                let target = self.drawing_target(p);
                if target.is_some_and(|i| !p.overlays[i].visible) {
                    self.app.status = self.app.tr("Show the selected drawing layer to edit it");
                    cx.notify();
                    return None;
                }
                if self.project_ui.tool == NoteTool::Erase {
                    let i = target?;
                    let stroke = stroke_at(&p.overlays[i], position, tolerance)?;
                    self.project_edit(cx, |p| {
                        if let Content::Drawing { strokes, .. } = &mut p.overlays[i].content {
                            Arc::make_mut(strokes).remove(stroke);
                        }
                    });
                    return None;
                }
                (
                    Action::Draw(target),
                    Overlay {
                        position,
                        scale: 1.,
                        visible: true,
                        content: Content::Ink {
                            points: Arc::new(vec![[0., 0.]]),
                            color: self.options.color,
                        },
                    },
                )
            }
            NoteTool::Text => {
                self.new_text_note(position, w, cx);
                return None;
            }
            NoteTool::Move
                if let Some((index, [x, y, width, height])) = self.selected_reference(sheet)
                    && (at[0] - x - width).abs().max((at[1] - y - height).abs())
                        <= HANDLE_RADIUS
                            * self.viewport.surfaces[Pane::Sheet.index()].render_scale() =>
            {
                (Action::Resize(index), p.overlays[index].clone())
            }
            NoteTool::Move => {
                // Ink and labels are painted on top of references, even when
                // the reference was added later.
                let hit = |note: &Overlay| {
                    if !note.visible {
                        return false;
                    }
                    let delta: [f32; 2] =
                        std::array::from_fn(|i| (position[i] - note.position[i]) / note.scale);
                    match &note.content {
                        Content::Reference { image, .. } => {
                            let [x, y, w, h] = sheet.reference_rect(note, image);
                            (x..=x + w).contains(&at[0]) && (y..=y + h).contains(&at[1])
                        }
                        Content::Text { text, .. } => {
                            (-0.02..=text.chars().count() as f32 * 0.025).contains(&delta[0])
                                && (-0.02..=0.06).contains(&delta[1])
                        }
                        _ => stroke_at(note, position, tolerance).is_some(),
                    }
                };
                let index = p
                    .overlays
                    .iter()
                    .rposition(|o| !matches!(o.content, Content::Reference { .. }) && hit(o))
                    .or_else(|| {
                        p.overlays
                            .iter()
                            .rposition(|o| matches!(o.content, Content::Reference { .. }) && hit(o))
                    })?;
                self.project_ui.selected = Some(index);
                (Action::Move(index), p.overlays[index].clone())
            }
        };
        self.project_ui.draft = Some(draft);
        self.viewport.clear_hover();
        cx.notify();
        Some(Gesture::Note {
            id: sheet.id,
            revision: self.app.editor.document(sheet.id)?.revision(),
            action,
        })
    }

    pub(super) fn drag_note(&mut self, drag: &Drag, at: [f32; 2]) {
        let Gesture::Note { id, action, .. } = drag.gesture else {
            return;
        };
        let Some(sheet) = self.note_sheet().filter(|s| s.id == id) else {
            return;
        };
        let Some(draft) = &mut self.project_ui.draft else {
            return;
        };
        if let Action::Resize(i) = action {
            let Some(original) = self.app.project().and_then(|p| p.overlays.get(i)) else {
                return;
            };
            if let Content::Reference { image, .. } = &original.content {
                let [_, _, width, height] = sheet.reference_rect(original, image);
                let delta = std::array::from_fn(|axis| at[axis] - drag.start[axis]);
                draft.scale = resized_scale(original.scale, [width, height], delta);
            }
        } else if matches!(action, Action::Move(_)) {
            for axis in 0..2 {
                draft.position[axis] += (at[axis] - drag.last[axis]) / sheet.rect[2];
            }
        } else if let Content::Ink { points, .. } = &mut draft.content {
            let position = sheet.note_position(at);
            let point = std::array::from_fn(|i| position[i] - draft.position[i]);
            if points.last() != Some(&point) {
                Arc::make_mut(points).push(point);
            }
        }
    }

    pub(super) fn finish_note(&mut self, drag: &Drag, at: [f32; 2], cx: &mut Context<Self>) {
        let Gesture::Note {
            id,
            revision,
            action,
        } = drag.gesture
        else {
            return;
        };
        self.drag_note(drag, at);
        let Some(draft) = self.project_ui.draft.take() else {
            return;
        };
        if self.app.active != Some(id)
            || !self.notes_mode()
            || !self
                .app
                .editor
                .document(id)
                .is_some_and(|d| d.revision() == revision)
            || (matches!(action, Action::Move(_) | Action::Resize(_)) && at == drag.start)
            || matches!(action, Action::Resize(i) if self.app.project().is_some_and(|p| p.overlays[i].scale == draft.scale))
        {
            self.changed(cx);
            return;
        }
        match action {
            Action::Move(i) | Action::Resize(i) => self.project_edit(cx, |p| p.overlays[i] = draft),
            Action::Draw(Some(i)) => {
                self.project_ui.selected = Some(i);
                self.project_edit(cx, |p| p.overlays[i].append_ink(draft));
            }
            Action::Draw(None) => {
                let p = self.app.project().unwrap();
                let mut drawing = Overlay::drawing(self.drawing_name(p));
                drawing.append_ink(draft);
                self.project_ui.selected = Some(p.overlays.len());
                self.project_edit(cx, |p| p.overlays.push(drawing));
            }
        }
    }

    fn visible_notes(&self) -> impl DoubleEndedIterator<Item = &Overlay> {
        let moving = self
            .viewport
            .drag
            .as_ref()
            .and_then(|drag| match drag.gesture {
                Gesture::Note {
                    action: Action::Move(i) | Action::Resize(i),
                    ..
                } => Some(i),
                _ => None,
            });
        self.app
            .project()
            .filter(|p| p.show_overlays)
            .into_iter()
            .flat_map(|p| p.overlays.iter().enumerate())
            .filter(move |(index, note)| note.visible && Some(*index) != moving)
            .map(|(_, note)| note)
            .chain(self.project_ui.draft.as_ref())
    }

    pub(super) fn reference_color(&self, sheet: Sheet, at: [f32; 2]) -> Option<[u8; 4]> {
        reference_pixel(sheet, self.visible_notes(), at)
    }

    pub(super) fn draw_references(&self, pixels: &mut RgbaImage, sheet: Sheet) {
        for note in self.visible_notes() {
            if let Content::Reference { image, .. } = &note.content {
                let rect = sheet.reference_rect(note, image);
                sheet::composite_bgra(pixels, rect, image, None);
            }
        }
    }

    pub(super) fn note_canvas(&self, cx: &Context<Self>) -> AnyElement {
        let weak = cx.weak_entity();
        canvas(
            move |_, _, cx| {
                weak.upgrade().and_then(|editor| {
                    let this = editor.read(cx);
                    let sheet = this.note_sheet()?;
                    let scale = this.viewport.surfaces[Pane::Sheet.index()].render_scale();
                    let notes = this
                        .visible_notes()
                        .filter(|n| !matches!(n.content, Content::Reference { .. }))
                        .cloned()
                        .collect::<Vec<_>>();
                    Some((sheet, scale, notes, this.selected_reference(sheet)))
                })
            },
            |bounds, frame, w, cx| {
                let Some((sheet, scale, notes, selection)) = frame else {
                    return;
                };
                let [x, y, width, _] = sheet.rect;
                for note in notes {
                    let origin = bounds.origin
                        + point(
                            px((x + note.position[0] * width) / scale),
                            px((y + note.position[1] * width) / scale),
                        );
                    let unit = width * note.scale / scale;
                    let mut draw = |points: &[[f32; 2]], color, thickness: f32| {
                        let Some(([u, v], rest)) = points.split_first() else {
                            return;
                        };
                        let start = origin + point(px(u * unit), px(v * unit));
                        let mut path =
                            PathBuilder::stroke(px((unit * thickness * 0.006).clamp(1.5, 32.)));
                        path.move_to(start);
                        for [u, v] in rest {
                            path.line_to(origin + point(px(u * unit), px(v * unit)));
                        }
                        if rest.is_empty() {
                            path.line_to(start + point(px(1.), px(1.)));
                        }
                        if let Ok(path) = path.build() {
                            w.paint_path(path, rgba(u32::from_be_bytes(color)));
                        }
                    };
                    match note.content {
                        Content::Ink { points, color } => draw(&points, color, 1.),
                        Content::Drawing { strokes, .. } => {
                            for stroke in strokes.iter() {
                                draw(&stroke.points, stroke.color, stroke.width);
                            }
                        }
                        Content::Text { text, color } => {
                            let mut run = w.text_style().to_run(text.len());
                            run.color = rgba(u32::from_be_bytes(color)).into();
                            let size = px((unit * 0.044).clamp(8., 160.));
                            let line = w.text_system().shape_line(text.into(), size, &[run], None);
                            let height = size * 1.35;
                            let contrast =
                                if u32::from(color[0]) + u32::from(color[1]) + u32::from(color[2])
                                    > 380
                                {
                                    rgba(0x111827df)
                                } else {
                                    rgba(0xffffffe6)
                                };
                            w.paint_quad(
                                fill(
                                    Bounds::new(
                                        origin - point(px(4.), px(0.)),
                                        gpui::size(line.width + px(8.), height),
                                    ),
                                    contrast,
                                )
                                .corner_radii(px(4.)),
                            );
                            let _ = line.paint(origin, height, TextAlign::Left, None, w, cx);
                        }
                        _ => {}
                    }
                }
                if let Some((_, [x, y, width, height])) = selection {
                    let rect = Bounds::new(
                        bounds.origin + point(px(x / scale), px(y / scale)),
                        size(px(width / scale), px(height / scale)),
                    );
                    let accent = cx.theme().primary;
                    w.paint_quad(gpui::outline(rect, accent, Default::default()));
                    let r = px(HANDLE_RADIUS);
                    let handle = Bounds::centered_at(rect.bottom_right(), size(r * 2., r * 2.));
                    w.paint_quad(fill(handle, accent).corner_radii(px(2.)));
                    w.paint_quad(
                        gpui::outline(handle, cx.theme().primary_foreground, Default::default())
                            .corner_radii(px(2.)),
                    );
                    if handle.contains(&w.mouse_position()) {
                        w.set_window_cursor_style(CursorStyle::ResizeUpLeftDownRight);
                    }
                }
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Arc, Content, Overlay, RgbaImage, Sheet, hits_path, reference_pixel, resized_scale,
        stroke_at,
    };

    #[test]
    fn dragging_a_corner_scales_from_the_original_size_and_stops_at_project_limits() {
        let scale = |delta| resized_scale(2., [160., 80.], delta);
        assert_eq!(scale([0., 0.]), 2.);
        assert_eq!(scale([80., 40.]), 3.);
        assert_eq!(scale([-80., -40.]), 1.);
        assert_eq!(scale([-300., -200.]), 0.1);
        assert_eq!(scale([1000., 500.]), 10.);
    }

    #[test]
    fn dropper_reads_top_reference_pixels_outside_the_sheet_and_through_clear_areas() {
        let sheet = Sheet {
            id: 1,
            rect: [20., 30., 100., 100.],
            dims: [64, 64],
        };
        let red = [220, 10, 20, 255];
        let blue = [10, 20, 180, 128];
        let reference = |id, left| {
            let mut image = RgbaImage::from_pixel(2, 1, image::Rgba(red));
            image.put_pixel(0, 0, image::Rgba(left));
            Overlay {
                visible: true,
                position: [1.1, 0.],
                scale: 2.,
                content: Content::Reference {
                    id,
                    name: String::new(),
                    image: Arc::new(image),
                },
            }
        };
        let mut notes = [reference(2, red), reference(3, blue)];
        let at = [164.5, 42.5];
        assert_eq!(sheet.pixel(at), None);
        assert_eq!(reference_pixel(sheet, notes.iter(), at), Some(blue));
        assert_eq!(
            reference_pixel(sheet, notes.iter(), [184.5, 42.5]),
            Some(red)
        );
        assert_eq!(reference_pixel(sheet, notes.iter(), [164.5, 79.5]), None);
        notes[1] = reference(3, [0; 4]);
        assert_eq!(reference_pixel(sheet, notes.iter(), at), Some(red));
        notes[0].scale = 0.5;
        assert_eq!(reference_pixel(sheet, notes.iter(), at), None);
    }

    #[test]
    fn ink_hit_test_follows_segments_dots_and_transformed_layers() {
        assert!(hits_path(&[[0., 0.]], [0.01, 0.], 0.02));
        assert!(!hits_path(&[[0., 0.], [0., 0.]], [0., 0.1], 0.02));
        let mut layer = Overlay::drawing("Arrows".into());
        layer.append_ink(Overlay {
            visible: true,
            position: [0., 0.],
            scale: 1.,
            content: Content::Ink {
                points: Arc::new(vec![[0., 0.], [1., 1.]]),
                color: [255; 4],
            },
        });
        layer.scale = 2.;
        layer.position = [-1., 1.];
        assert_eq!(stroke_at(&layer, [0., 2.], 0.01), Some(0));
        assert_eq!(stroke_at(&layer, [0., 2.1], 0.01), None);
        assert_eq!(stroke_at(&layer, [1.2, 3.2], 0.01), None);
    }
}
