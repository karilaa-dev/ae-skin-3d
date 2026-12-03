#[cfg(not(target_family = "wasm"))]
use anyhow::{Context, Result};
use image::RgbaImage;
#[cfg(not(target_family = "wasm"))]
use sha2::{Digest, Sha256};
#[cfg(not(target_family = "wasm"))]
use std::{fs, io::ErrorKind, path::Path, time::UNIX_EPOCH};

pub fn model_from_png(bytes: &[u8], pixels: &RgbaImage) -> (String, bool) {
    let (stored, checked) = model_chunks(bytes);
    let classic = if pixels.width() == pixels.height() {
        "Players/Steve"
    } else {
        "Players/Steve (Minimal)"
    };
    let model = stored.as_deref().unwrap_or(classic);
    if !(stored.is_some() && checked)
        && matches!(
            model,
            "Players/Steve" | "Players/Alex" | "Players/Steve (Minimal)" | "Players/Alex (Minimal)"
        )
    {
        if let Some(detected) = detect_player(pixels) {
            return (detected.to_string(), detected != model);
        }
    }
    (model.to_owned(), false)
}

// Old releases append tEXt after IEND, sometimes with a payload-only CRC. PNG decoders
// ordinarily stop at IEND. Walk chunk boundaries independently of pixel decoding here.
fn model_chunks(bytes: &[u8]) -> (Option<String>, bool) {
    let mut chunks = bytes.get(8..).unwrap_or_default();
    let mut model = None;
    let mut checked = false;
    while chunks.len() >= 12 {
        let size = u32::from_be_bytes(chunks[..4].try_into().unwrap()) as usize;
        if size > chunks.len() - 12 {
            break;
        }
        let kind = &chunks[4..8];
        let data = &chunks[8..8 + size];
        chunks = &chunks[12 + size..];
        if kind != b"tEXt" && kind != b"iTXt" {
            continue;
        }
        let Some(sep) = data.iter().position(|&b| b == 0) else {
            continue;
        };
        let key = &data[..sep];
        if key != b"Model" && key != b"ModelChecked" {
            continue;
        }
        let text = &data[sep + 1..];
        let value: String = if kind == b"tEXt" {
            text.iter().map(|&b| char::from(b)).collect()
        } else {
            let Some(fields) = text.strip_prefix(&[0, 0]) else {
                continue;
            };
            let Some(value) = fields.splitn(3, |&b| b == 0).nth(2) else {
                continue;
            };
            let Ok(value) = std::str::from_utf8(value) else {
                continue;
            };
            value.to_owned()
        };
        if key == b"ModelChecked" {
            checked = value == "1";
        } else if !value.is_empty() && !value.contains('\0') {
            model = Some(value);
        }
    }
    (model, checked)
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn model_from_cache(
    directory: &Path,
    path: &Path,
    meta: &fs::Metadata,
) -> Result<Option<String>> {
    if !directory.try_exists()? {
        return Ok(None);
    }
    let Some(name) = path.to_str() else {
        return Ok(None);
    };
    // The C# key uses the full path, length, and DateTime ticks measured from 0001-01-01.
    let modified = meta.modified()?;
    let unix_ticks = match modified.duration_since(UNIX_EPOCH) {
        Ok(after) => (after.as_nanos() / 100) as i128,
        Err(before) => -((before.duration().as_nanos() / 100) as i128),
    };
    let ticks = 621_355_968_000_000_000i128 + unix_ticks;
    // .NET uses simple invariant uppercase, which never expands one character into several.
    let upper: String = name
        .chars()
        .map(|c| {
            let mut chars = c.to_uppercase();
            let first = chars.next().unwrap_or(c);
            if chars.next().is_some() || c == '\u{131}' {
                c
            } else {
                first
            }
        })
        .collect();
    let key = format!("{upper}\n{}\n{ticks}", meta.len());
    let cache_path = directory.join(format!("{:X}", Sha256::digest(key.as_bytes())));
    match fs::read_to_string(&cache_path) {
        Ok(text) => {
            let model = text.trim_start_matches('\u{feff}').trim();
            Ok((!model.is_empty() && !model.contains('\0')).then(|| model.to_owned()))
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => {
            Err(e).with_context(|| format!("Reading legacy model choice {}", cache_path.display()))
        }
    }
}

fn detect_player(pixels: &RgbaImage) -> Option<&'static str> {
    let (width, height) = pixels.dimensions();
    let legacy = u64::from(width) == 2 * u64::from(height);
    if width < 32 || (!legacy && width != height) {
        return None;
    }
    // Scale UV coordinates before sampling, including non-integer HD scale factors.
    let uv = |n: u32| (u64::from(n) * u64::from(width) / 64) as u32;
    let sample = |x, y| {
        let color = pixels.get_pixel(x, y).0;
        if color[3] == 0 { [0; 4] } else { color }
    };
    let all_match = |x, y, w, h, color| {
        (uv(y)..uv(y + h)).all(|py| (uv(x)..uv(x + w)).all(|px| sample(px, py) == color))
    };
    let mut painted = false;
    for &(x, y) in if legacy {
        &[(40, 16)][..]
    } else {
        &[(40, 16), (32, 48)][..]
    } {
        let padding = sample(uv(x + 10), uv(y));
        let background = padding == [0; 4]
            || (matches!(padding, [0, 0, 0, 255] | [255, 255, 255, 255])
                && all_match(x + 12, y, 4, 4, padding));
        if !background
            || !all_match(x + 10, y, 2, 4, padding)
            || !all_match(x + 14, y + 4, 2, 12, padding)
        {
            return Some(if legacy {
                "Players/Steve (Minimal)"
            } else {
                "Players/Steve"
            });
        }
        painted |= !all_match(x, y + 4, 14, 12, padding) || !all_match(x + 4, y, 6, 4, padding);
    }
    painted.then_some(if legacy {
        "Players/Alex (Minimal)"
    } else {
        "Players/Alex"
    })
}
