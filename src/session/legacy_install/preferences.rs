use super::*;
use mcskin_storage::Transparency;

pub(super) struct Legacy<'a>(BTreeMap<&'a str, &'a str>);

impl<'a> Legacy<'a> {
    pub fn parse(text: &'a str) -> Self {
        let mut prefs = BTreeMap::new();
        let mut global = false;
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                global = line.eq_ignore_ascii_case("[GlobalSettings]");
                continue;
            }
            if global && let Some((key, value)) = line.split_once('=') {
                let key = key.trim();
                if matches!(
                    key,
                    "SkinDirectories"
                        | "LastSkin"
                        | "LanguageFile"
                        | "LastBackground"
                        | "Grass"
                        | "Ghost"
                        | "AutoUpdate"
                        | "GridEnabled"
                        | "TextureOverlay"
                        | "AlphaCheckerboard"
                        | "UseTextureBases"
                        | "UseSquareColorPicker"
                        | "SkinLayers3D"
                        | "SkinLayerFastRender"
                        | "MinecraftLighting"
                        | "PreviewLightSurroundings"
                        | "FirstPersonLeftHand"
                        | "RenderBenchmark"
                        | "InfiniteMouse"
                        | "PencilIncremental"
                        | "DodgeBurnIncremental"
                        | "DarkenLightenIncremental"
                        | "NoiseSaturation"
                        | "FloodFillThreshold"
                        | "DodgeBurnExposure"
                        | "DarkenLightenExposure"
                        | "SkinLayerPixelSize"
                        | "SkinLayerHeadSize"
                        | "SkinLayerBodyWidth"
                        | "SkinLayerDistance"
                        | "SkinLayerParts"
                        | "PreviewResolution"
                        | "PreviewLightLevel"
                        | "PreviewLightAngle"
                        | "Multisamples"
                        | "BackgroundColor"
                        | "DynamicOverlayLineColor"
                        | "DynamicOverlayTextColor"
                        | "DynamicOverlayGridColor"
                        | "DynamicOverlayLineSize"
                        | "DynamicOverlayTextSize"
                        | "ShortcutKeys"
                        | "TreeViewHeight"
                        | "Transparency"
                ) {
                    prefs.insert(key, value.trim());
                }
            }
        }
        Self(prefs)
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).copied()
    }

    fn number(&self, key: &str) -> Option<i32> {
        self.get(key)?.parse().ok()
    }

    pub fn apply(&self, next: &mut Settings, languages: &Languages) {
        let default = Settings::default();
        macro_rules! merge {
            ($field:ident, $source:expr) => {
                if next.$field == default.$field
                    && let Some(value) = $source
                {
                    next.$field = value;
                }
            };
        }
        macro_rules! flags {
            ($( $field:ident : $key:literal ),* $(,)?) => {$(
                merge!($field, self.get($key).and_then(|raw| raw.to_ascii_lowercase().parse::<bool>().ok()));
            )*};
        }
        flags!(render_benchmark:"RenderBenchmark", infinite_mouse:"InfiniteMouse", pencil_incremental:"PencilIncremental", dodge_burn_incremental:"DodgeBurnIncremental", darken_lighten_incremental:"DarkenLightenIncremental", grass:"Grass", ghost:"Ghost", auto_update:"AutoUpdate",grid:"GridEnabled",
            texture_overlay:"TextureOverlay", checkerboard:"AlphaCheckerboard", use_texture_bases:"UseTextureBases",
            square_color_picker:"UseSquareColorPicker", skin_layers_3d:"SkinLayers3D", layer_fast_render:"SkinLayerFastRender",
            minecraft_lighting:"MinecraftLighting", light_surroundings:"PreviewLightSurroundings",
            first_person_left_hand:"FirstPersonLeftHand");
        merge!(
            explorer_row_height,
            self.number("TreeViewHeight")
                .map(|n| n.clamp(12, 32766) as u16)
        );
        let unit = |key| {
            self.get(key)?
                .replace(',', ".")
                .parse::<f32>()
                .ok()
                .filter(|n| n.is_finite())
                .map(|n| n.clamp(0.0, 1.0))
        };
        merge!(noise_saturation, unit("NoiseSaturation"));
        merge!(flood_fill_threshold, unit("FloodFillThreshold"));
        merge!(dodge_burn_exposure, unit("DodgeBurnExposure"));
        merge!(darken_lighten_exposure, unit("DarkenLightenExposure"));
        let scale = |key, max| {
            self.get(key)?
                .replace(',', ".")
                .parse::<f32>()
                .ok()
                .filter(|x| x.is_finite())
                .map(|x| x.clamp(1.001, max))
        };
        merge!(pixel_scale, scale("SkinLayerPixelSize", 1.4));
        merge!(head_scale, scale("SkinLayerHeadSize", 1.25));
        merge!(body_width, scale("SkinLayerBodyWidth", 1.4));
        merge!(
            layer_distance,
            self.number("SkinLayerDistance")
                .map(|x| x.clamp(5, 40) as u8)
        );
        merge!(
            layer_parts,
            self.number("SkinLayerParts").map(|x| (x & 63) as u8)
        );
        merge!(
            preview_resolution,
            self.number("PreviewResolution")
                .map(|x| x.clamp(50, 200) as u16)
        );
        merge!(
            light_level,
            self.number("PreviewLightLevel")
                .map(|x| x.clamp(0, 15) as u8)
        );
        merge!(
            light_angle,
            self.number("PreviewLightAngle").map(|x| match x % 180 {
                n if n > 90 => n - 180,
                n if n < -90 => n + 180,
                n => n,
            } as i16)
        );
        merge!(
            multisamples,
            self.number("Multisamples").map(|x| match x {
                2..4 => 2,
                4..8 => 4,
                8.. => 8,
                _ => 0,
            })
        );
        merge!(
            transparency,
            self.get("Transparency").and_then(|x| match x {
                "0" | "Off" => Some(Transparency::Off),
                "1" | "Helmet" => Some(Transparency::Helmet),
                "2" | "All" => Some(Transparency::All),
                _ => None,
            })
        );
        let color = |key| {
            self.get(key)?
                .split_whitespace()
                .map(str::parse::<u8>)
                .collect::<Result<Vec<_>, _>>()
                .ok()?
                .try_into()
                .ok()
        };
        merge!(background_color, color("BackgroundColor"));
        merge!(grid_color, color("DynamicOverlayGridColor"));
        merge!(guide_line_color, color("DynamicOverlayLineColor"));
        merge!(guide_text_color, color("DynamicOverlayTextColor"));
        merge!(
            guide_line_size,
            self.number("DynamicOverlayLineSize")
                .map(|n| n.clamp(1, 16) as u8)
        );
        merge!(
            guide_text_size,
            self.number("DynamicOverlayTextSize")
                .map(|n| n.clamp(1, 16) as u8)
        );
        merge!(
            language,
            self.get("LanguageFile")
                .and_then(|culture| languages.for_culture(culture))
        );
        if next.overlay.is_none()
            && let Some(name) = self
                .get("LastBackground")
                .filter(|n| !n.is_empty() && *n != "Dynamic")
        {
            let normalized = name.replace('\\', "/");
            next.overlay = Path::new(&normalized)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned());
        }
        if let Some(shortcuts) = self.get("ShortcutKeys") {
            for binding in shortcuts.split('|') {
                if let Some((key, chord)) = binding.split_once('=')
                    && let Some(name) = action(key)
                    && let Some(chord) = parse_chord(chord)
                {
                    next.shortcuts.entry(name.to_owned()).or_insert(chord);
                }
            }
        }
    }
}

fn parse_chord(text: &str) -> Option<String> {
    if text == "None" {
        return Some(String::new());
    }
    let mut fields = text.split('+');
    let raw_key = fields.next()?.to_lowercase();
    let modifiers: Vec<_> = fields.flat_map(|s| s.split(',')).map(str::trim).collect();
    let mut chord = String::new();
    for (name, token) in [("Control", "mod-"), ("Alt", "alt-"), ("Shift", "shift-")] {
        if modifiers.contains(&name) {
            chord.push_str(token);
        }
    }
    let key = match raw_key.as_str() {
        "oemminus" => "-",
        "oemplus" => "=",
        "oemcomma" => ",",
        "oemperiod" => ".",
        "oemopenbrackets" => "[",
        "oemclosebrackets" => "]",
        "oemsemicolon" => ";",
        "oemquotes" => "'",
        "oemquestion" | "oem2" => "/",
        "oem5" | "oempipe" => "\\",
        "return" => "enter",
        "back" => "backspace",
        "prior" => "pageup",
        "next" => "pagedown",
        n if n.len() == 2 && n.as_bytes()[0] == b'd' && n.as_bytes()[1].is_ascii_digit() => &n[1..],
        n if n.chars().all(|c| c.is_ascii_alphanumeric()) => n,
        _ => return None,
    };
    chord.push_str(key);
    Some(chord)
}

fn action(key: &str) -> Option<&'static str> {
    Some(match key {
        "M_UNDO" => "Undo",
        "M_REDO" => "Redo",
        "M_PERSPECTIVE" => "3D view",
        "M_TEXTURE" => "2D view",
        "M_HYBRID" => "Hybrid view",
        "M_GRASS" => "Grass",
        "M_GHOST" => "Ghost hidden parts",
        "M_ALPHACHECKER" => "Checkerboard",
        "M_ENABLEOVERLAY" => "Texture overlay",
        "M_OFF" => "Opaque",
        "M_HELMETONLY" => "Helmet transparency",
        "M_ALL" => "All transparency",
        "M_HEAD" => "Head",
        "M_HELMET" => "Hat",
        "M_CHEST" => "Torso",
        "M_LEFTARM" => "Left arm",
        "M_RIGHTARM" => "Right arm",
        "M_LEFTLEG" => "Left leg",
        "M_RIGHTLEG" => "Right leg",
        "M_CHESTARMOR" => "Jacket",
        "M_LEFTARMARMOR" => "Left sleeve",
        "M_RIGHTARMARMOR" => "Right sleeve",
        "M_LEFTLEGARMOR" => "Left trouser layer",
        "M_RIGHTLEGARMOR" => "Right trouser layer",
        "M_SAVE" => "Save",
        "M_SAVEAS" => "Save as",
        "M_SAVEALL" => "Save all",
        "T_TOOL_CAMERA" => "Camera",
        "T_TOOL_PENCIL" => "Pencil",
        "T_TOOL_ERASER" => "Eraser",
        "T_TOOL_DROPPER" => "Eyedropper",
        "T_TOOL_DODGEBURN" => "Dodge / Burn",
        "T_TOOL_DARKENLIGHTEN" => "Darken / Lighten",
        "T_TOOL_BUCKET" => "Fill",
        "T_TOOL_NOISE" => "Noise",
        "T_TOOL_STAMP" => "Stamp",
        "S_TOGGLETRANS" => "Cycle transparency",
        "S_TOGGLEVIEW" => "Cycle view",
        "S_SCREENSHOT_CLIP" => "Copy screenshot",
        "S_SCREENSHOT_SAVE" => "Save screenshot",
        "S_DELETE" => "Delete selection",
        "S_CLONE" => "Duplicate skin",
        "S_RENAME" => "Rename selection",
        "T_TREE_IMPORTHERE" => "Import skins",
        "T_TREE_NEWFOLDER" => "New folder",
        "M_NEWSKIN_HERE" => "New skin",
        "S_COLORSWAP" => "Swap colors",
        "S_TREEVIEW_ZOOMIN" => "Increase explorer row size",
        "S_TREEVIEW_ZOOMOUT" => "Decrease explorer row size",
        "T_DECRES" => "Halve resolution",
        "T_INCRES" => "Double resolution",
        "T_RESETCAMERA" => "Reset camera",
        "T_SWATCHEDIT" => "Edit swatches",
        "S_SWATCH_ZOOMIN" => "Increase swatch size",
        "S_SWATCH_ZOOMOUT" => "Decrease swatch size",
        "T_ADDSWATCH" => "Add swatch",
        "T_DELETESWATCH" => "Remove swatch",
        _ => return None,
    })
}
