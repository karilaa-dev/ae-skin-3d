use super::*;
use gpui_kit::component::{
    Selectable,
    button::{Button, ButtonVariants},
};
use mcskin_storage::Settings;

fn contrast(a: Hsla, b: Hsla) -> f32 {
    fn luminance(color: Hsla) -> f32 {
        let c = color.to_rgb();
        let linear = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
    }
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn primary_accent(mode: Theme, custom: Option<[u8; 4]>, background: Hsla) -> Hsla {
    let (neutral, foreground, ink) = match mode {
        Theme::Light => (0x474747, white(), black()),
        Theme::Dark => (0xcacaca, black(), white()),
    };
    let Some(color) = custom else {
        return rgb(neutral).into();
    };
    let chosen = background.blend(rgba(u32::from_be_bytes(color)).into());
    // Keep the chosen RGB wherever possible. Pale or very dark colors need
    // extra contrast for small labels, focus rings and marks on selected rows.
    for step in 0..=20 {
        let color = chosen.blend(ink.opacity(step as f32 / 20.));
        if contrast(color, foreground) >= 5.5 {
            return color;
        }
    }
    ink
}

pub(super) fn apply_theme(settings: &Settings, window: Option<&mut Window>, cx: &mut App) {
    let mode = match settings.theme {
        Theme::Light => ThemeMode::Light,
        Theme::Dark => ThemeMode::Dark,
    };
    if !cx.has_global::<KitTheme>() || cx.theme().mode != mode {
        KitTheme::change(mode, window, cx);
    }
    KitTheme::update(cx, |theme| {
        let tone = |light, dark| Hsla::from(rgb(if mode.is_dark() { dark } else { light }));
        theme.primary = primary_accent(settings.theme, settings.accent_color, theme.background);
        theme.primary_foreground = tone(0xffffff, 0x000000);
        let ink = tone(0x000000, 0xffffff);
        theme.primary_hover = theme.primary.blend(ink.opacity(0.1));
        theme.primary_active = theme.primary.blend(ink.opacity(0.18));
        theme.button_primary = theme.primary;
        theme.button_primary_foreground = theme.primary_foreground;
        theme.button_primary_hover = theme.primary_hover;
        theme.button_primary_active = theme.primary_active;

        theme.accent = theme.background.blend(theme.primary.opacity(0.24));
        theme.accent_foreground = theme.foreground;
        theme.selection = theme.background.blend(theme.primary.opacity(0.38));
        theme.ring = theme.primary;
        theme.drag_border = theme.primary;
        theme.drop_target = theme.primary.opacity(0.22);
        theme.slider_bar = theme.primary;
        theme.slider_thumb = tone(0xffffff, 0xf5f5f5);
        theme.switch = tone(0x808080, 0x777777);
        theme.switch_thumb = theme.primary_foreground;

        theme.input = tone(0xadadad, 0x6c6c6c);
        theme.button = tone(0xf6f6f6, 0x2d2d2d);
        theme.button_hover = tone(0xececec, 0x404040);
        theme.button_active = tone(0xdcdcdc, 0x515151);
    });
    shortcuts::apply_interface_zoom(settings.interface_zoom, cx);
}

/// A mutually exclusive choice or an on/off control, including its announced pressed state.
pub(crate) fn choice_button(id: impl Into<ElementId>, selected: bool) -> Button {
    Button::new(id)
        .when(selected, |button| button.primary())
        .selected(selected)
        .toggled(selected)
}

#[cfg(test)]
mod tests {
    use super::{contrast, primary_accent};
    use gpui_kit::{Hsla, black, rgb, white};
    use mcskin_storage::Theme;

    #[test]
    fn default_accent_is_neutral_and_custom_accents_keep_contrast_in_both_themes() {
        for (mode, text, button) in [
            (Theme::Light, white(), Hsla::from(rgb(0xf6f6f6))),
            (Theme::Dark, black(), Hsla::from(rgb(0x2d2d2d))),
        ] {
            let gray = primary_accent(mode, None, text).to_rgb();
            assert_eq!(gray.r, gray.g);
            assert_eq!(gray.g, gray.b);
            for accent in [
                None,
                Some([255; 4]),
                Some([0, 0, 0, 255]),
                Some([0; 4]),
                Some([255, 255, 0, 120]),
                Some([0, 0, 255, 255]),
            ] {
                let selected = primary_accent(mode, accent, text);
                assert!(contrast(selected, text) >= 4.5);
                assert!(contrast(selected, button) >= 3.);
            }
        }
        let chosen = [0x45, 0x26, 0x91, 255];
        assert_eq!(
            primary_accent(Theme::Light, Some(chosen), white()),
            Hsla::from(rgb(0x452691))
        );
    }
}
