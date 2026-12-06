//! Clear-weather lighting for a Java Edition 26.3 Overworld plains scene.
//! The time markers, colors and sun orbit follow the vanilla day timeline;
//! block and sky light combine as in the client's lightmap fragment shader.

use std::f32::consts::TAU;

const DAY: u16 = 24_000;
const NOON: u16 = 6_000;

/// Scene terrain fades out at eight chunks. The client uses that same render
/// distance to choose the atmospheric fog color and the end of sky fog.
pub(crate) const FOG_END_BLOCKS: f32 = 128.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverworldLight {
    /// Plains sky at the zenith and Overworld fog at the horizon, in sRGB.
    pub sky: [f32; 3],
    pub horizon: [f32; 3],
    /// Directional sunrise/sunset tint; the fourth component is its opacity.
    pub sunset: [f32; 4],
    /// Direction toward the sun, in Minecraft coordinates (+Y up, +X east).
    pub sun_direction: [f32; 3],
    pub stars: f32,
    /// Outdoor gameplay light level. Midnight has level 4, noon has level 15.
    pub sky_level: u8,
    /// Full skylight with no local light sources, at the editor's bright gamma.
    pub light_color: [f32; 3],
    sky_radiance: [f32; 3],
}

impl OverworldLight {
    pub fn at(ticks: u16) -> Self {
        let ticks = ticks % DAY;
        // Clear-weather tracks are symmetric around noon. Sky and fog change
        // on a different interval than the visual light falling on objects.
        let from_noon = f32::from(ticks.abs_diff(NOON).min(DAY - ticks.abs_diff(NOON)));
        let day = ((7670.0 - from_noon) / (7670.0 - 5867.0)).clamp(0.0, 1.0);
        let sky_light = ((7140.0 - from_noon) / (7140.0 - 5270.0)).clamp(0.0, 1.0);
        let sky_factor = 0.24 + 0.76 * sky_light;
        let red_green = (122.0 + 133.0 * sky_light) / 255.0;
        let phase = f32::from((ticks + DAY - NOON) % DAY) / f32::from(DAY);
        let (sin, cos) = (TAU * sun_orbit(phase)).sin_cos();
        let (start, end, fraction) = segment(ticks, SUNSET);
        let sunset_from = rgba(start);
        let sunset_to = rgba(end);
        let (stars_from, stars_to, stars_fraction) = segment(ticks, STARS);
        let mut result = Self {
            sky: [120.0, 167.0, 255.0].map(|channel| channel * day / 255.0),
            horizon: std::array::from_fn(|i| {
                let night = [15.0, 15.0, 22.0][i] / 255.0;
                [192.0, 216.0, 255.0][i] / 255.0 * (night + (1.0 - night) * day)
            }),
            sunset: std::array::from_fn(|i| {
                sunset_from[i] + (sunset_to[i] - sunset_from[i]) * fraction
            }),
            sun_direction: [-sin, cos, 0.0],
            stars: stars_from + (stars_to - stars_from) * stars_fraction,
            // Level.updateSkyBrightness truncates sky *darkness* to an integer.
            sky_level: 15 - ((1.0 - day) * 11.0) as u8,
            light_color: [0.0; 3],
            sky_radiance: [red_green * sky_factor, red_green * sky_factor, sky_factor],
        };
        result.light_color = result.lightmap(15, 0);
        result
    }

    /// Clear-weather AtmosphericFogEnvironment color at our render distance.
    /// The camera's horizontal alignment with sunrise or sunset tints even
    /// distant terrain, while the separate sunrise fan only covers the sky.
    pub(crate) fn fog_color(&self, camera_forward_x: f32) -> [f32; 3] {
        let toward_sun = (camera_forward_x * self.sun_direction[0].signum()).max(0.0);
        let tint = toward_sun * self.sunset[3];
        let fog_weight = (0.25 + 0.75 * FOG_END_BLOCKS / 512.0).powf(0.25);
        std::array::from_fn(|i| {
            let fog = self.horizon[i] + tint * (self.sunset[i] - self.horizon[i]);
            self.sky[i] + fog_weight * (fog - self.sky[i])
        })
    }

    /// The vanilla lightmap at the given raw sky and block light levels.
    /// Fixed torch strength uses the mean of the client's torch flicker.
    pub fn lightmap(&self, sky_level: u8, block_level: u8) -> [f32; 3] {
        let sky = f32::from(sky_level.min(15)) / 15.0;
        let block = f32::from(block_level.min(15)) / 15.0;
        let sky_brightness = sky / (4.0 - 3.0 * sky);
        let block_brightness = 1.4 * block / (4.0 - 3.0 * block);
        let whiten = 0.9 * (2.0 * block - 1.0).powi(2);
        let tint = [255.0, 216.0, 140.0].map(|channel| channel / 255.0);
        let color: [f32; 3] = std::array::from_fn(|i| {
            let torch_tint = tint[i] + (1.0 - tint[i]) * whiten;
            (10.0 / 255.0 + self.sky_radiance[i] * sky_brightness + torch_tint * block_brightness)
                .min(1.0)
        });
        // Vanilla's brightness option scales all three channels by the same
        // factor, retaining the blue of moonlight and the warmth of torches.
        let peak = color[0].max(color[1]).max(color[2]);
        let gain = (1.0 - (1.0 - peak).powi(4)) / peak;
        color.map(|channel| (channel * gain * 255.0).round() / 255.0)
    }
}

fn sun_orbit(phase: f32) -> f32 {
    // The orbit uses a cubic Bézier timing function with X controls .362,
    // .638 and Y controls .241, .759. Invert X to obtain the curve parameter.
    let sample = |t: f32, first: f32| {
        let s = 1.0 - t;
        3.0 * s * s * t * first + 3.0 * s * t * t * (1.0 - first) + t * t * t
    };
    let mut t = phase;
    for _ in 0..4 {
        let slope = 3.0 * (0.362 + 2.0 * t * (1.0 - t) * (1.0 - 3.0 * 0.362));
        t -= (sample(t, 0.362) - phase) / slope;
    }
    sample(t, 0.241)
}

fn rgba(argb: u32) -> [f32; 4] {
    let [a, r, g, b] = argb.to_be_bytes();
    [r, g, b, a].map(|channel| f32::from(channel) / 255.0)
}

// Interpolate across midnight just as across any other pair of keyframes.
fn segment<T: Copy>(ticks: u16, keys: &[(u16, T)]) -> (T, T, f32) {
    let next = keys.partition_point(|&(at, _)| at <= ticks) % keys.len();
    let (from, a) = keys[(next + keys.len() - 1) % keys.len()];
    let (to, b) = keys[next];
    let duration = (to + DAY - from) % DAY;
    let elapsed = (ticks + DAY - from) % DAY;
    (a, b, f32::from(elapsed) / f32::from(duration))
}

const STARS: &[(u16, f32)] = &[
    (92, 0.037),
    (627, 0.0),
    (11373, 0.0),
    (11732, 0.016),
    (11959, 0.044),
    (12399, 0.143),
    (12729, 0.258),
    (13228, 0.5),
    (22772, 0.5),
    (23032, 0.364),
    (23356, 0.225),
    (23758, 0.101),
];

const SUNSET: &[(u16, u32)] = &[
    (71, 0x5fefa333),
    (310, 0x29f5ba33),
    (565, 0x06fbd433),
    (730, 0x00ffe533),
    (11270, 0x00ffe533),
    (11397, 0x04fcd833),
    (11522, 0x0ff9cb33),
    (11690, 0x29f5ba33),
    (11929, 0x5fefa333),
    (12243, 0xb1e78733),
    (12358, 0xcce47e33),
    (12512, 0xe9e07233),
    (12613, 0xf6dd6b33),
    (12732, 0xfeda6333),
    (12841, 0xfed75c33),
    (13035, 0xecd25133),
    (13252, 0xc1cc4733),
    (13775, 0x36be3733),
    (13888, 0x1fbb3533),
    (14039, 0x09b73333),
    (14192, 0x00b33333),
    (21807, 0x00b23333),
    (21961, 0x09b73333),
    (22112, 0x1fbb3533),
    (22225, 0x36be3733),
    (22748, 0xc1cc4733),
    (22965, 0xecd25133),
    (23159, 0xfed75c33),
    (23272, 0xfeda6333),
    (23488, 0xe9e07233),
    (23642, 0xcce47e33),
    (23757, 0xb1e78733),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_morning_sun_rises_as_the_clear_weather_lightmap_reaches_full_brightness() {
        let dawn = OverworldLight::at(0);
        let day = OverworldLight::at(1000);
        let noon = OverworldLight::at(6000);
        assert!((dawn.sun_direction[1].asin().to_degrees() - 12.3711).abs() < 0.0001);
        assert!(dawn.sky[2] < day.sky[2]);
        assert!(dawn.lightmap(15, 0)[0] < day.lightmap(15, 0)[0]);
        // day.json holds the sky color from tick 133 through 11867 and the
        // lightmap color/factor from 730 through 11270.
        assert_eq!(day.sky, noon.sky);
        assert_eq!(day.fog_color(1.0), noon.fog_color(1.0));
        assert_eq!(day.sky_level, 15);
        assert_eq!((day.sunset[3], day.stars), (0.0, 0.0));
        for sky in 0..=15 {
            for block in 0..=15 {
                assert_eq!(day.lightmap(sky, block), noon.lightmap(sky, block));
            }
        }
        // The vanilla cubic orbit reaches 297.54568 degrees at tick 1000.
        assert!((day.sun_direction[0] - 0.886642).abs() < 0.00001);
        assert!((day.sun_direction[1] - 0.462456).abs() < 0.00001);
        assert_eq!(day.sun_direction[2], 0.0);
        assert_eq!(noon.sun_direction, [0.0, 1.0, 0.0]);
    }

    #[test]
    fn clear_weather_fog_uses_view_distance_and_sunset_facing() {
        let noon = OverworldLight::at(6000);
        let rgb = noon.fog_color(0.0).map(|v| (v * 255.0).round() as u8);
        assert_eq!(rgb, [179, 207, 255]);
        let dusk = OverworldLight::at(12732);
        let west = dusk.fog_color(-1.0);
        let east = dusk.fog_color(1.0);
        assert!(west[0] > east[0] && west[2] < east[2]);
    }

    #[test]
    fn changes_sky_light_and_orbit_at_vanilla_times() {
        let noon = OverworldLight::at(6000);
        let midnight = OverworldLight::at(18000);
        assert_eq!(noon.sky, [120.0 / 255.0, 167.0 / 255.0, 1.0]);
        assert_eq!(noon.light_color, [1.0; 3]);
        assert_eq!(noon.sky_level, 15);
        assert_eq!(noon.sun_direction, [0.0, 1.0, 0.0]);
        assert_eq!(midnight.sky, [0.0; 3]);
        assert_eq!(midnight.stars, 0.5);
        assert_eq!(midnight.sky_level, 4);
        assert!(midnight.light_color[2] > midnight.light_color[0]);
        assert!(midnight.sun_direction[1] < -0.999);
        assert!(OverworldLight::at(0).sun_direction[0] > 0.9);
        assert!(OverworldLight::at(12000).sun_direction[0] < -0.9);
        assert_eq!(OverworldLight::at(0), OverworldLight::at(24000));
    }

    #[test]
    fn twilight_interpolates_continuously_and_wraps_at_dawn() {
        let start = OverworldLight::at(11867);
        let dusk = OverworldLight::at(12768);
        let end = OverworldLight::at(13670);
        assert!(start.sky[2] > dusk.sky[2] && dusk.sky[2] > end.sky[2]);
        assert!((dusk.sky[2] - 0.5).abs() < 0.001);
        assert!(
            start.light_color[0] > dusk.light_color[0] && dusk.light_color[0] > end.light_color[0]
        );
        assert!(dusk.sunset[3] > 0.99);
        assert_eq!(OverworldLight::at(22330).sky_level, 4);
        assert_eq!(OverworldLight::at(133).sky_level, 15);
        let last = OverworldLight::at(23999);
        let dawn = OverworldLight::at(0);
        assert!((last.sunset[3] - dawn.sunset[3]).abs() < 0.005);
        assert!((last.light_color[0] - dawn.light_color[0]).abs() < 0.005);
    }

    #[test]
    fn combines_raw_skylight_and_warm_local_light() {
        let night = OverworldLight::at(18000);
        assert_eq!(night.lightmap(0, 0), [38.0 / 255.0; 3]);
        assert_eq!(night.light_color, night.lightmap(15, 0));
        let torch = night.lightmap(0, 10);
        assert!(torch[0] > torch[1] && torch[1] > torch[2]);
        assert!(night.lightmap(15, 10)[2] > torch[2]);
        assert_eq!(night.lightmap(15, 15), night.lightmap(255, 255));
    }
}
