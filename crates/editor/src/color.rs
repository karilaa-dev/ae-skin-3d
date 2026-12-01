//! The color picker and tools share straight (unpremultiplied) RGBA pixels.
use crate::Color;

/// HSV hue is in degrees; saturation and value are in [0, 1].
pub fn to_hsv(color: Color) -> [f32; 3] {
    let [r, g, b, _] = color.map(|c| c as f32 / 255.0);
    let high = r.max(g).max(b);
    let low = r.min(g).min(b);
    let d = high - low;
    let hue = if d == 0.0 {
        0.0
    } else if high == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if high == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [60.0 * hue, if high == 0.0 { 0.0 } else { d / high }, high]
}

pub fn from_hsv([hue, saturation, value]: [f32; 3], alpha: u8) -> Color {
    let h = hue.rem_euclid(360.0) / 60.0;
    let v = value.clamp(0.0, 1.0);
    let c = v * saturation.clamp(0.0, 1.0);
    let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
    let rgb = match h as u8 {
        0 => [c, x, 0.0],
        1 => [x, c, 0.0],
        2 => [0.0, c, x],
        3 => [0.0, x, c],
        4 => [x, 0.0, c],
        _ => [c, 0.0, x],
    }
    .map(|n| ((n + v - c) * 255.0).round() as u8);
    [rgb[0], rgb[1], rgb[2], alpha]
}

/// The fork blends the RGB channels by source coverage and adds alpha.
pub(crate) fn blend(source: Color, dest: Color) -> Color {
    if source[3] == 0 {
        return dest;
    }
    if dest[3] == 0 {
        return source;
    }
    let a = source[3] as u32;
    let mut out = dest;
    for i in 0..3 {
        out[i] = ((source[i] as u32 * a + dest[i] as u32 * (255 - a) + 127) / 255) as u8;
    }
    out[3] = dest[3].saturating_add(source[3]);
    out
}

pub(crate) fn adjust_lightness(color: Color, delta: f32) -> Color {
    let [h, s, v] = to_hsv(color);
    let lightness = v * (1.0 - s / 2.0);
    let s_hsl = if lightness == 0.0 || lightness == 1.0 {
        0.0
    } else {
        (v - lightness) / lightness.min(1.0 - lightness)
    };
    let l = (lightness + delta).clamp(0.0, 1.0);
    let value = l + s_hsl * l.min(1.0 - l);
    let saturation = if value == 0.0 {
        0.0
    } else {
        2.0 * (1.0 - l / value)
    };
    from_hsv([h, saturation, value], color[3])
}

pub fn parse_hex(input: &str) -> Option<Color> {
    let hex = input.trim().trim_start_matches('#');
    if !hex.is_ascii() || !matches!(hex.len(), 6 | 8) {
        return None;
    }
    let mut color = [255; 4];
    for (i, pair) in hex.as_bytes().chunks_exact(2).enumerate() {
        color[i] = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(color)
}
