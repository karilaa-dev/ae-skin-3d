//! The default Java bitmap font, with advances measured from the original masks.
use flate2::read::GzDecoder;
use serde_json::Value as Json;
use std::{collections::HashMap, io::Read, sync::LazyLock};
use valence_nbt::{Compound, List, Value};

#[derive(Clone, Copy)]
pub(super) struct Glyph {
    pub x: u16,
    pub y: u16,
    pub w: u8,
    pub h: u8,
    pub ascent: i8,
}

static GLYPHS: LazyLock<HashMap<char, Glyph>> = LazyLock::new(|| {
    let mut data = Vec::new();
    GzDecoder::new(include_bytes!("../../../assets/world/sign-glyphs.bin.gz").as_slice())
        .read_to_end(&mut data)
        .expect("bundled sign glyphs");
    data.as_chunks::<11>()
        .0
        .iter()
        .map(|v| {
            let c = char::from_u32(u32::from_le_bytes(v[..4].try_into().unwrap())).unwrap();
            (
                c,
                Glyph {
                    x: u16::from_le_bytes([v[4], v[5]]),
                    y: u16::from_le_bytes([v[6], v[7]]),
                    w: v[8],
                    h: v[9],
                    ascent: v[10] as i8,
                },
            )
        })
        .collect()
});

pub(super) fn glyph(c: char) -> Option<Glyph> {
    (c != ' ').then(|| *GLYPHS.get(&c).unwrap_or(&GLYPHS[&'\u{fffd}']))
}

#[derive(Clone, Copy, Default)]
pub(super) struct Style {
    pub color: Option<u32>,
    pub bold: bool,
    pub italic: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Letter {
    pub c: char,
    pub style: Style,
}

impl Letter {
    pub fn advance(self) -> i32 {
        glyph(self.c).map_or(4, |g| i32::from(g.w) + 1) + i32::from(self.style.bold)
    }
}

const CHAT: [u32; 16] = [
    0x000000, 0x0000aa, 0x00aa00, 0x00aaaa, 0xaa0000, 0xaa00aa, 0xffaa00, 0xaaaaaa, 0x555555,
    0x5555ff, 0x55ff55, 0x55ffff, 0xff5555, 0xff55ff, 0xffff55, 0xffffff,
];
const CHAT_NAMES: [&str; 16] = [
    "black",
    "dark_blue",
    "dark_green",
    "dark_aqua",
    "dark_red",
    "dark_purple",
    "gold",
    "gray",
    "dark_gray",
    "blue",
    "green",
    "aqua",
    "red",
    "light_purple",
    "yellow",
    "white",
];

fn span(value: &Json, mut style: Style, out: &mut Vec<Letter>) {
    // A sign's rendered line is at most 90 pixels. Even the narrowest printable
    // character cannot expose more than this many glyphs.
    if out.len() >= 96 {
        return;
    }
    match value {
        Json::String(text) => {
            let mut chars = text.chars();
            while let Some(c) = chars.next() {
                if c == '§' {
                    if let Some(code) = chars.next() {
                        match code.to_ascii_lowercase() {
                            'l' => style.bold = true,
                            'o' => style.italic = true,
                            'r' => style = Style::default(),
                            color if color.is_ascii_hexdigit() => {
                                style = Style {
                                    color: Some(CHAT[color.to_digit(16).unwrap() as usize]),
                                    ..Default::default()
                                }
                            }
                            _ => (),
                        }
                    }
                } else if c != '\u{200c}' {
                    out.push(Letter { c, style });
                    if out.len() == 96 {
                        break;
                    }
                }
            }
        }
        Json::Array(parts) => {
            for part in parts {
                span(part, style, out);
            }
        }
        Json::Object(obj) => {
            if let Some(color) = obj.get("color").and_then(Json::as_str) {
                style.color = color
                    .strip_prefix('#')
                    .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                    .or_else(|| CHAT_NAMES.iter().position(|n| *n == color).map(|i| CHAT[i]));
            }
            let flag = |k, fallback| obj.get(k).map_or(fallback, |v| v == true || v == 1);
            style.bold = flag("bold", style.bold);
            style.italic = flag("italic", style.italic);
            // NBT uses a compound with an empty key when a list mixes types.
            if let Some(content) = obj
                .get("")
                .or_else(|| obj.get("text"))
                .or_else(|| obj.get("fallback"))
                .or_else(|| obj.get("translate"))
                .or_else(|| obj.get("keybind"))
            {
                span(content, style, out);
            }
            if let Some(extra) = obj.get("extra") {
                span(extra, style, out);
            }
        }
        _ => (),
    }
}

pub(super) struct Side<'a> {
    data: &'a Compound,
    legacy: bool,
    pub dye: u32,
    pub glow: bool,
}

impl<'a> Side<'a> {
    pub fn read(tile: &'a Compound, back: bool) -> Option<Self> {
        let (data, legacy) = match tile.get(if back { "back_text" } else { "front_text" }) {
            Some(Value::Compound(c)) => (c, false),
            _ if !back && tile.contains_key("Text1") => (tile, true),
            _ => return None,
        };
        let glow = matches!(data.get(if legacy { "GlowingText" } else { "has_glowing_text" }), Some(Value::Byte(v)) if *v != 0);
        let dye = match data.get(if legacy { "Color" } else { "color" }) {
            Some(Value::String(name)) => dye_color(name),
            _ => 0,
        };
        Some(Self {
            data,
            legacy,
            dye,
            glow,
        })
    }

    pub fn line(&self, index: usize, max_width: i32) -> Vec<Letter> {
        let value = if self.legacy {
            self.data
                .get(["Text1", "Text2", "Text3", "Text4"][index])
                .and_then(|v| serde_json::to_value(v).ok())
        } else if let Some(Value::List(messages)) = self.data.get("messages") {
            match messages {
                List::String(list) => list.get(index).map(|s| Json::String(s.clone())),
                List::Compound(list) => list.get(index).and_then(|c| serde_json::to_value(c).ok()),
                List::List(list) => list.get(index).and_then(|l| serde_json::to_value(l).ok()),
                _ => None,
            }
        } else {
            None
        };
        let mut out = Vec::new();
        if let Some(value) = value {
            let parsed = value
                .as_str()
                .filter(|s| s.trim_start().starts_with(['{', '[', '"']))
                .and_then(|s| serde_json::from_str::<Json>(s).ok());
            span(
                parsed.as_ref().unwrap_or(&value),
                Style::default(),
                &mut out,
            );
        }
        // Java keeps only the first wrapped line of each of the four components.
        let (mut width, mut space) = (0, None);
        for i in 0..out.len() {
            let letter = out[i];
            if letter.c == '\n' {
                out.truncate(i);
                break;
            }
            if letter.c == ' ' {
                space = Some(i);
            }
            width += letter.advance();
            if width > max_width {
                out.truncate(space.filter(|s| *s > 0).unwrap_or(i));
                break;
            }
        }
        out
    }
}

fn dye_color(name: &str) -> u32 {
    match name {
        "white" => 0xffffff,
        "orange" => 0xff681f,
        "magenta" => 0xff00ff,
        "light_blue" => 0x9ac0cd,
        "yellow" => 0xffff00,
        "lime" => 0xbfff00,
        "pink" => 0xff69b4,
        "gray" => 0x808080,
        "light_gray" => 0xd3d3d3,
        "cyan" => 0x00ffff,
        "purple" => 0xa020f0,
        "blue" => 0x0000ff,
        "brown" => 0x8b4513,
        "green" => 0x00ff00,
        "red" => 0xff0000,
        _ => 0,
    }
}
