use super::{controls::Action, *};
use std::path::Path;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Preset {
    Pixel,
    Circle(u32),
    Square(u32),
}

impl Preset {
    fn list() -> impl Iterator<Item = Self> {
        std::iter::once(Self::Pixel)
            .chain((3..=15).step_by(2).map(Self::Circle))
            .chain((2..=16).map(Self::Square))
    }

    pub(super) fn size(self) -> u32 {
        match self {
            Self::Pixel => 1,
            Self::Circle(size) | Self::Square(size) => size,
        }
    }

    pub(super) fn is_circle(self) -> bool {
        matches!(self, Self::Circle(_))
    }
}

impl EditorWindow {
    pub(super) fn brush_presets(&self) -> Vec<(String, Action)> {
        let built_in = Preset::list().map(|preset| {
            let label = match preset {
                Preset::Pixel => self.app.tr("Pixel"),
                Preset::Circle(n) => format!("{} ({n})", self.app.tr("Circle")),
                Preset::Square(n) => format!("{} ({n})", self.app.tr("Square")),
            };
            (label, Action::BrushPreset(preset))
        });
        let mut files = self.app.asset_files("Brushes");
        if let Some(path) = &self.custom_brush
            && !files.iter().any(|(_, p)| p == path)
        {
            files.push((
                path.file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                path.clone(),
            ));
        }
        built_in
            .chain(
                files
                    .into_iter()
                    .map(|(name, path)| (name, Action::SavedBrush(path))),
            )
            .chain(std::iter::once((
                self.app.tr("Load brush PNG…"),
                Action::BrushFile,
            )))
            .collect()
    }

    pub(super) fn preset_selected(&self, preset: Preset) -> bool {
        self.custom_brush.is_none()
            && self.options.brush.width() == preset.size()
            && (preset == Preset::Pixel || self.circle == preset.is_circle())
    }

    pub(super) fn load_brush(&mut self, path: &Path) -> Result<()> {
        self.options.brush = Brush::from_png(&std::fs::read(path)?)?;
        self.custom_brush = Some(path.to_owned());
        Ok(())
    }

    pub(super) fn brush_menu_icon(
        &self,
        action: &Action,
        key: &'static str,
        color: Hsla,
    ) -> AnyElement {
        match action {
            Action::BrushPreset(preset) => {
                let preset = *preset;
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let pixel = bounds.size.width / 16.;
                        let side = preset.size();
                        let left = bounds.center().x - pixel * (side as f32 / 2.);
                        let top = bounds.center().y - pixel * (side as f32 / 2.);
                        if !preset.is_circle() {
                            let span = pixel * side as f32;
                            window.paint_quad(fill(
                                Bounds::new(point(left, top), size(span, span)),
                                color,
                            ));
                            return;
                        }
                        let brush = Brush::circle(side);
                        let w = brush.width() as usize;
                        for (y, row) in brush.alpha().chunks_exact(w).enumerate() {
                            if let (Some(start), Some(end)) = (
                                row.iter().position(|&a| a != 0),
                                row.iter().rposition(|&a| a != 0),
                            ) {
                                let origin =
                                    point(left + pixel * start as f32, top + pixel * y as f32);
                                window.paint_quad(fill(
                                    Bounds::new(
                                        origin,
                                        size(pixel * (end - start + 1) as f32, pixel),
                                    ),
                                    color,
                                ));
                            }
                        }
                    },
                )
                .size(ui_size(16.))
                .flex_shrink_0()
                .into_any_element()
            }
            Action::SavedBrush(path) => div()
                .size(ui_size(16.))
                .flex_shrink_0()
                .rounded(ui_size(2.))
                .bg(rgb(0xbdbdbd))
                .child(img(path.clone()).size_full().object_fit(ObjectFit::Contain))
                .into_any_element(),
            _ => self.glyph(key, color, chrome::LABEL_ICON),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Preset;

    #[test]
    fn original_brush_menu_has_pixel_odd_circles_and_every_square() {
        let entries: Vec<_> = Preset::list().collect();
        assert!(matches!(entries[0], Preset::Pixel));
        assert_eq!(entries.len(), 23);
        for n in 2..=16 {
            assert!(entries.contains(&Preset::Square(n)));
            assert_eq!(entries.contains(&Preset::Circle(n)), n % 2 == 1);
        }
    }
}
