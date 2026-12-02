use super::*;
use std::time::{Duration, Instant};

impl EditorWindow {
    pub(super) fn track_tree_drag<T>(
        &mut self,
        event: &DragMoveEvent<T>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let running = self.panels.drag_position.is_some();
        self.panels.drag_position = Some((event.bounds, event.event.position));
        if running {
            return;
        }
        cx.spawn(async move |this, cx| {
            let mut hover: Option<(PathBuf, Instant)> = None;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(75))
                    .await;
                let active = this.update(cx, |this, cx| {
                    if !cx.has_active_drag() {
                        this.panels.drag_position = None;
                        return false;
                    }
                    if let Some((bounds, point)) = this.panels.drag_position {
                        this.scroll_or_expand(bounds, point, &mut hover, cx);
                    }
                    true
                });
                if !active.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    fn scroll_or_expand(
        &mut self,
        bounds: Bounds<Pixels>,
        point: Point<Pixels>,
        hover: &mut Option<(PathBuf, Instant)>,
        cx: &mut Context<Self>,
    ) {
        if !bounds.contains(&point) {
            *hover = None;
            return;
        }
        let scroll = self.panels.scroll.0.borrow().base_handle.clone();
        let offset = scroll.offset();
        let row =
            ui_size(self.app.settings.explorer_row_height.into()).to_pixels(cx.theme().font_size);
        let delta = if point.y - bounds.top() < px(16.) {
            row
        } else if bounds.bottom() - point.y < px(16.) {
            -row
        } else {
            px(0.)
        };
        let y = (offset.y + delta).clamp(-scroll.max_offset().y, px(0.));
        if offset.y != y {
            scroll.set_offset(gpui::point(offset.x, y));
            *hover = None;
            cx.notify();
            return;
        }
        let index = f32::from(point.y - bounds.top() - y) / f32::from(row);
        let folder = self
            .panels
            .visible
            .get(index.floor() as usize)
            .and_then(|i| self.panels.entries.get(*i))
            .filter(|e| e.is_dir && !self.panels.expanded.contains(&e.path));
        let Some(folder) = folder else {
            *hover = None;
            return;
        };
        if let Some((path, since)) = hover
            && path == &folder.path
        {
            if since.elapsed() >= Duration::from_secs(1) {
                self.panels.expanded.insert(folder.path.clone());
                *hover = None;
                cx.notify();
            }
        } else {
            *hover = Some((folder.path.clone(), Instant::now()));
        }
    }
}
