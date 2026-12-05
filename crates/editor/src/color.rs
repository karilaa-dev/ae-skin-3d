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
    if dest[3] == 0 || source[3] == 255 {
        return source;
    }
    if source[3] == 0 {
        return dest;
    }
    // OpenTK blends normalized Color4 values, then truncates back to bytes.
    let a = f32::from(source[3]) / 255.;
    let inv_a = 1. - a;
    let mut out = dest;
    for i in 0..3 {
        let src = f32::from(source[i]) / 255.;
        let dst = f32::from(dest[i]) / 255.;
        out[i] = ((src * a + dst * inv_a) * 255.) as u8;
    }
    out[3] = dest[3].saturating_add(source[3]);
    out
}

pub(crate) fn adjust_lightness(color: Color, delta: f32) -> Color {
    // Devcorp's RGBtoHSL stores hue (degrees), saturation and lightness
    // to two decimal places before Darken/Lighten applies its exposure.
    let [r, g, b, _] = color.map(|c| f64::from(c) / 255.);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let chroma = max - min;
    let lightness = (max + min) / 2.;
    let l = (hundredths(lightness) + f64::from(delta)).clamp(0., 1.);
    if chroma == 0. {
        let gray = effect_channel(l);
        return [gray, gray, gray, color[3]];
    }
    let sector = if max == r {
        ((g - b) / chroma).rem_euclid(6.)
    } else if max == g {
        (b - r) / chroma + 2.
    } else {
        (r - g) / chroma + 4.
    };
    let h = hundredths(60. * sector) / 360.;
    let s = hundredths(chroma / (1. - (2. * lightness - 1.).abs()));
    let upper = l + s * l.min(1. - l);
    let lower = 2. * l - upper;
    let channel = |angle: f64| {
        let t = angle.rem_euclid(1.);
        let ramp = (6. * t).min(4. - 6. * t).clamp(0., 1.);
        effect_channel(lower + (upper - lower) * ramp)
    };
    [
        channel(h + 1. / 3.),
        channel(h),
        channel(h - 1. / 3.),
        color[3],
    ]
}

pub(crate) fn adjust_brightness(color: Color, delta: f64) -> Color {
    // Changing only HSV value scales each channel by its ratio to the brightest.
    let max = f64::from(color[0].max(color[1]).max(color[2]));
    let brightness = (max / 255. + delta).clamp(0., 1.);
    let mut out = color;
    for c in &mut out[..3] {
        let ratio = if max == 0. { 1. } else { f64::from(*c) / max };
        *c = effect_channel(brightness * ratio);
    }
    out
}

fn hundredths(value: f64) -> f64 {
    (value * 100.).round_ties_even() / 100.
}

// Devcorp's HSLtoColor and HSBtoColor round to hundredths of a channel
// before converting to an integer with midpoint-to-even rounding.
fn effect_channel(value: f64) -> u8 {
    hundredths(value * 255.).round_ties_even() as u8
}

pub fn parse_hex(input: &str) -> Option<Color> {
    let hex = input.trim().trim_start_matches('#');
    if !hex.is_ascii() || !matches!(hex.len(), 6 | 8) {
        return None;
    }
    let mut color = [255; 4];
    for (i, pair) in hex.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        color[i] = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(color)
}
