use crate::{Color, color::from_hsv};
use std::io::{self, Error, ErrorKind, Read};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Swatch {
    pub name: String,
    pub color: Color,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Palette {
    pub name: String,
    pub colors: Vec<Swatch>,
}

fn invalid(msg: &'static str) -> Error {
    Error::new(ErrorKind::InvalidData, msg)
}

impl Palette {
    pub fn quick_picks() -> Self {
        Self {
            name: "Quick Picks".into(),
            ..Self::decode("swtch", include_bytes!("../assets/Quick Picks.swtch"))
                .expect("bundled palette")
        }
    }

    pub fn decode(extension: &str, bytes: &[u8]) -> io::Result<Self> {
        let extension = extension.trim_start_matches('.').to_ascii_lowercase();
        let mut palette = Self::default();
        match extension.as_str() {
            "act" => {
                // Photoshop's optional four-byte trailer contains the palette
                // size and the transparent entry. Older MCSkin3D files omit it.
                let (data, transparent) = if bytes.len() == 772 {
                    let count = usize::from(u16::from_be_bytes([bytes[768], bytes[769]]));
                    let count = if count == 0 { 256 } else { count };
                    let end = count * 3;
                    if end > 768 {
                        return Err(invalid("Invalid ACT size"));
                    }
                    (
                        &bytes[..end],
                        usize::from(u16::from_be_bytes([bytes[770], bytes[771]])),
                    )
                } else {
                    (bytes, usize::MAX)
                };
                if data.len() % 3 != 0 {
                    return Err(invalid("Incomplete ACT swatch"));
                }
                palette.colors = data
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .enumerate()
                    .map(|(i, c)| Swatch {
                        color: [c[0], c[1], c[2], if i == transparent { 0 } else { 255 }],
                        name: String::new(),
                    })
                    .collect();
            }
            "aco" => palette.colors = decode_aco(bytes)?,
            "swtch" | "gimp" | "gpl" => {
                let text =
                    std::str::from_utf8(bytes).map_err(|_| invalid("Invalid palette text"))?;
                let mut lines = text.trim_start_matches('\u{feff}').lines();
                let gimp = extension != "swtch";
                if gimp && lines.next().map(str::trim_end) != Some("GIMP Palette") {
                    return Err(invalid("Missing GIMP Palette header"));
                }
                for line in lines.map(str::trim) {
                    if line.is_empty() || line.starts_with('#') {
                        continue;
                    }
                    if gimp && !line.starts_with(|c: char| c.is_ascii_digit()) {
                        if let Some(name) = line.strip_prefix("Name:") {
                            palette.name = name.trim().into();
                        }
                        continue;
                    }
                    let mut fields = line.split_whitespace();
                    let mut color = [255; 4];
                    for channel in &mut color[..if gimp { 3 } else { 4 }] {
                        *channel = fields
                            .next()
                            .and_then(|n| n.parse().ok())
                            .ok_or_else(|| invalid("Expected a color channel between 0 and 255"))?;
                    }
                    palette.colors.push(Swatch {
                        name: fields.collect::<Vec<_>>().join(" "),
                        color,
                    });
                }
            }
            _ => return Err(invalid("Unsupported palette format")),
        }
        Ok(palette)
    }

    pub fn encode(&self, extension: &str) -> io::Result<Vec<u8>> {
        match extension
            .trim_start_matches('.')
            .to_ascii_lowercase()
            .as_str()
        {
            "act" => Ok(self
                .colors
                .iter()
                .flat_map(|s| s.color[..3].iter().copied())
                .collect()),
            "aco" => {
                let mut bytes = 2u16.to_be_bytes().to_vec();
                let count = u16::try_from(self.colors.len())
                    .map_err(|_| invalid("Too many ACO entries"))?;
                bytes.extend(count.to_be_bytes());
                for swatch in &self.colors {
                    bytes.extend(0u16.to_be_bytes());
                    for &channel in &swatch.color[..3] {
                        bytes.extend((u16::from(channel) * 257).to_be_bytes());
                    }
                    bytes.extend(0u16.to_be_bytes());
                    let name: Vec<_> = swatch
                        .name
                        .encode_utf16()
                        .chain(std::iter::once(0))
                        .collect();
                    let size =
                        u32::try_from(name.len()).map_err(|_| invalid("ACO name too long"))?;
                    bytes.extend(size.to_be_bytes());
                    for unit in name {
                        bytes.extend(unit.to_be_bytes());
                    }
                }
                Ok(bytes)
            }
            ext @ ("swtch" | "gpl" | "gimp") => {
                use std::fmt::Write as _;
                let gimp = ext != "swtch";
                let mut text = String::with_capacity(self.colors.len() * 24 + 48);
                if gimp {
                    let _ = writeln!(
                        text,
                        "GIMP Palette\nName: {}\n#",
                        self.name.replace(['\n', '\r'], " ")
                    );
                }
                for swatch in &self.colors {
                    let [r, g, b, a] = swatch.color;
                    let _ = write!(text, "{r} {g} {b}");
                    if !gimp {
                        let _ = write!(text, " {a}");
                    }
                    if !swatch.name.is_empty() {
                        text.push('\t');
                        text.push_str(&swatch.name.replace(['\r', '\n'], " "));
                    }
                    text.push('\n');
                }
                Ok(text.into_bytes())
            }
            _ => Err(invalid("Unsupported palette format")),
        }
    }
}

fn read_u16(stream: &mut &[u8]) -> io::Result<u16> {
    let mut b = [0; 2];
    stream.read_exact(&mut b)?;
    Ok(u16::from_be_bytes(b))
}

fn decode_aco(mut bytes: &[u8]) -> io::Result<Vec<Swatch>> {
    if bytes.is_empty() {
        return Err(invalid("Empty ACO palette"));
    }
    let mut colors = Vec::new();
    // Most ACO files contain a version 1 section followed by version 2 with names.
    while !bytes.is_empty() {
        let version = read_u16(&mut bytes)?;
        if !matches!(version, 1 | 2) {
            return Err(invalid("Unsupported ACO version"));
        }
        let count = read_u16(&mut bytes)?;
        colors.clear();
        for _ in 0..count {
            let space = read_u16(&mut bytes)?;
            let a = read_u16(&mut bytes)?;
            let b = read_u16(&mut bytes)?;
            let c = read_u16(&mut bytes)?;
            let d = read_u16(&mut bytes)?;
            let name = if version == 2 {
                let n = ((u32::from(read_u16(&mut bytes)?) << 16)
                    | u32::from(read_u16(&mut bytes)?)) as usize;
                let size = n
                    .checked_mul(2)
                    .ok_or_else(|| invalid("ACO name too long"))?;
                let data = bytes
                    .get(..size)
                    .ok_or_else(|| invalid("Truncated ACO name"))?;
                bytes = &bytes[size..];
                let units: Vec<_> = data
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&b| u16::from_be_bytes(b))
                    .collect();
                String::from_utf16_lossy(units.strip_suffix(&[0]).unwrap_or(&units))
            } else {
                String::new()
            };
            let unit = |v: u16| f32::from(v) / 65535.0;
            let as_byte = |v: f32| (v * 255.0).round() as u8;
            let color = match space {
                0 => [as_byte(unit(a)), as_byte(unit(b)), as_byte(unit(c)), 255],
                1 => from_hsv([unit(a) * 360.0, unit(b), unit(c)], 255),
                2 => [
                    as_byte(unit(a) * unit(d)),
                    as_byte(unit(b) * unit(d)),
                    as_byte(unit(c) * unit(d)),
                    255,
                ],
                7 => lab_color(
                    a as f32 / 100.0,
                    b as i16 as f32 / 100.0,
                    c as i16 as f32 / 100.0,
                ),
                8 => {
                    let g = as_byte(f32::from(a) / 10000.0);
                    [g, g, g, 255]
                }
                _ => continue,
            };
            colors.push(Swatch { name, color });
        }
    }
    Ok(colors)
}

// Photoshop Lab swatches use the D50 reference white. The matrix includes
// chromatic adaptation to the D65 white point of sRGB.
fn lab_color(l: f32, a: f32, b: f32) -> Color {
    let f = (l + 16.0) / 116.0;
    let inverse = |x: f32| {
        if x > 6.0 / 29.0 {
            x * x * x
        } else {
            3.0 * (6.0f32 / 29.0).powi(2) * (x - 4.0 / 29.0)
        }
    };
    let x = 0.96422 * inverse(f + a / 500.0);
    let y = inverse(f);
    let z = 0.82521 * inverse(f - b / 200.0);
    let gamma = |v: f32| {
        let encoded = if v <= 0.0031308 {
            12.92 * v
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (255.0 * encoded.clamp(0.0, 1.0)).round() as u8
    };
    [
        gamma(3.133856 * x - 1.616867 * y - 0.490615 * z),
        gamma(-0.978768 * x + 1.916142 * y + 0.033454 * z),
        gamma(0.071945 * x - 0.228991 * y + 1.405243 * z),
        255,
    ]
}
