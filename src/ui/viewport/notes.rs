//! Annotation coordinates follow the atlas, including when the sheet is
//! zoomed or panned. A drag only becomes a history entry on release.
use super::*;
use crate::ui::projects::NoteTool;
use mcskin_editor::project::{Content, Overlay};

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
        let mut moving = None;
        let draft = match self.project_ui.tool {
            NoteTool::Pen => Overlay {
                position,
                scale: 1.,
                visible: true,
                content: Content::Ink {
                    points: Arc::new(vec![[0., 0.]]),
                    color: self.options.color,
                },
            },
            NoteTool::Text => {
                self.new_text_note(position, w, cx);
                return None;
            }
            NoteTool::Move => {
                // References can be grabbed directly. The list also lets the
                // user recover a selected item that's outside the current view.
                let hit = p.overlays.iter().rposition(|note| {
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
                        Content::Ink { points, .. } => points
                            .iter()
                            .any(|pt| (pt[0] - delta[0]).hypot(pt[1] - delta[1]) < 0.02),
                    }
                });
                let index = hit.or(self.project_ui.selected)?;
                let item = p.overlays.get(index).filter(|item| item.visible)?;
                moving = Some(index);
                self.project_ui.selected = moving;
                item.clone()
            }
        };
        self.project_ui.draft = Some(draft);
        self.viewport.clear_hover();
        cx.notify();
        Some(Gesture::Note {
            id: sheet.id,
            revision: self.app.editor.document(sheet.id)?.revision(),
            moving,
        })
    }

    pub(super) fn drag_note(&mut self, drag: &Drag, at: [f32; 2]) {
        let Gesture::Note { id, moving, .. } = drag.gesture else {
            return;
        };
        let Some(sheet) = self.note_sheet().filter(|s| s.id == id) else {
            return;
        };
        let Some(draft) = &mut self.project_ui.draft else {
            return;
        };
        if moving.is_some() {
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
            moving,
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
            || (moving.is_some() && at == drag.start)
        {
            self.changed(cx);
            return;
        }
        self.project_ui.selected = moving.or_else(|| self.app.project().map(|p| p.overlays.len()));
        self.project_edit(cx, |p| {
            if let Some(i) = moving {
                p.overlays[i] = draft;
            } else {
                p.overlays.push(draft);
            }
        });
    }

    fn visible_notes(&self) -> impl Iterator<Item = &Overlay> {
        let moving = self
            .viewport
            .drag
            .as_ref()
            .and_then(|drag| match drag.gesture {
                Gesture::Note { moving, .. } => moving,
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

    /// A reference may partially cover the texture itself. Only its visible
    /// pixels should take priority over the underlying unmodified texel.
    pub(super) fn reference_at(&self, sheet: Sheet, at: [f32; 2]) -> bool {
        self.visible_notes().any(|note| {
            let Content::Reference { image, .. } = &note.content else {
                return false;
            };
            let reference = Sheet {
                rect: sheet.reference_rect(note, image),
                dims: [image.width(), image.height()],
                ..sheet
            };
            reference
                .pixel(at.map(|v| v.floor() + 0.5))
                .and_then(|[x, y]| image.get_pixel_checked(x, y))
                .is_some_and(|pixel| pixel[3] != 0)
        })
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
                    Some((sheet, scale, notes))
                })
            },
            |bounds, frame, w, cx| {
                let Some((sheet, scale, notes)) = frame else {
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
                    match note.content {
                        Content::Ink { points, color } => {
                            let mut path = PathBuilder::stroke(px((unit * 0.006).clamp(1.5, 32.)));
                            path.move_to(origin);
                            for [u, v] in points.iter().skip(1) {
                                path.line_to(origin + point(px(u * unit), px(v * unit)));
                            }
                            if points.len() < 2 {
                                path.line_to(origin + point(px(1.), px(1.)));
                            }
                            if let Ok(path) = path.build() {
                                w.paint_path(path, rgba(u32::from_be_bytes(color)));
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
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }
}
