pub(crate) mod classic;

use gpui_kit::{prelude::*, *};
use mcskin_storage::IconSet;
use std::borrow::Cow;

pub(crate) struct Assets;

#[cfg(target_os = "linux")]
const APP_ICON: &[u8] = include_bytes!("../packaging/ae-skin-3d.png");

gpui_kit::assets::icon_assets!(
    AppIcons,
    [
        ArrowDown,
        ArrowDownAZ,
        Layers,
        LayersArrowDown,
        EyeOff,
        ArrowRightLeft,
        ArrowUpZA,
        Box,
        Camera,
        Circle,
        CircleQuestionMark,
        Contrast,
        Download,
        Eraser,
        FileInput,
        FilePlus,
        Flame,
        FolderInput,
        FolderPlus,
        Footprints,
        Ghost,
        Grid2x2,
        Grid2x2Check,
        Hand,
        HardHat,
        Image,
        Keyboard,
        Languages,
        LayoutGrid,
        LibraryBig,
        LineSquiggle,
        Lock,
        LockOpen,
        Move,
        LogOut,
        Orbit,
        PaintBucket,
        Paintbrush,
        Pause,
        Play,
        Pencil,
        Pin,
        Pipette,
        RotateCcw,
        Save,
        SaveAll,
        SavePen,
        Scaling,
        Shirt,
        SlidersHorizontal,
        SprayCan,
        Sprout,
        Stamp,
        TextCursorInput,
        Trash,
        X,
        ZoomIn,
        ZoomOut,
    ]
);

pub(crate) fn window_options() -> WindowOptions {
    WindowOptions {
        #[cfg(target_os = "linux")]
        icon: Some(std::sync::Arc::new(
            mcskin_editor::decode_png(APP_ICON).expect("embedded application icon"),
        )),
        app_id: Some("org.mcskin3d.editor".into()),
        ..Default::default()
    }
}

// Register each override for both lookup and embedding in portable builds.
macro_rules! icon_overrides {
    ($assets:ident, $lookup:ident, $dir:literal, $($key:literal => $file:literal),* $(,)?) => {
        const $assets: &[(&str, &[u8])] = &[$((
            concat!($dir, "/", $file),
            include_bytes!(concat!("../assets/icons/", $dir, "/", $file)),
        )),*];

        fn $lookup(key: &str) -> Option<&'static str> {
            match key {
                $($key => Some(concat!($dir, "/", $file)),)*
                _ => None,
            }
        }
    };
}

icon_overrides!(
    ORIGINALS, classic_override, "original",
    "camera" => "eye (1).png",
    "pencil" => "pen.png",
    "eraser" => "erase.png",
    "dropper" => "pipette.png",
    "dodge-burn" => "dodge.png",
    "darken-lighten" => "darkenlighten.png",
    "fill" => "fill-bucket.png",
    "noise" => "noise.png",
    "stamp" => "stamp_pattern.png",
    "view-3d" => "Video.png",
    "view-2d" => "image.png",
    "hybrid" => "hybrid.png",
    "first-person" => "first_person.png",
    "skin-layers" => "skin_layers.png",
    "lighting" => "minecraft_lighting.png",
    "skin-cape" => "skin_cape.png",
    "capes" => "capes.png",
);

icon_overrides!(
    LUCID_OVERRIDES, lucid_override, "lucid",
    "alex" => "alex.svg",
    "steve" => "steve.svg",
    "parts" => "parts.svg",
    "view-2d" => "view-2d.svg",
    "hybrid" => "hybrid.svg",
    "first-person" => "first-person.svg",
    "skin-layers" => "skin-layers.svg",
    "lighting" => "lighting.svg",
    "skin-cape" => "skin-cape.svg",
    "capes" => "capes.svg",
    "head" => "head.svg",
    "body" => "body.svg",
    "right-arm" => "right-arm.svg",
    "left-arm" => "left-arm.svg",
    "right-leg" => "right-leg.svg",
    "left-leg" => "left-leg.svg",
);

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if let Some(variant) = path.strip_prefix("outlined/") {
            return Ok(classic::load_outlined(variant)?.map(Cow::Owned));
        }
        if let Some((_, bytes)) = ORIGINALS
            .iter()
            .chain(LUCID_OVERRIDES)
            .find(|(name, _)| *name == path)
        {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        if let Some(bytes) = AppIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, prefix: &str) -> anyhow::Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(prefix)?;
        paths.extend(AppIcons.list(prefix)?);
        paths.extend(
            ORIGINALS
                .iter()
                .chain(LUCID_OVERRIDES)
                .filter(|(name, _)| name.starts_with(prefix))
                .map(|(name, _)| (*name).into()),
        );
        Ok(paths)
    }
}

pub(crate) fn icon_path(key: &str, set: IconSet) -> &'static str {
    if set == IconSet::Classic
        && let Some(path) = classic_override(key)
    {
        return path;
    }
    let key = if key == "model-cape" { "capes" } else { key };
    if let Some(path) = lucid_override(key) {
        return path;
    }
    match key {
        "screenshot" => "icons/camera.svg",
        "camera" => "icons/orbit.svg",
        "pencil" => "icons/pencil.svg",
        "note-ink" => "icons/line-squiggle.svg",
        "eraser" => "icons/eraser.svg",
        "dropper" => "icons/pipette.svg",
        "fill" => "icons/paint-bucket.svg",
        "dodge-burn" => "icons/flame.svg",
        "darken-lighten" => "icons/contrast.svg",
        "noise" => "icons/spray-can.svg",
        "stamp" => "icons/stamp.svg",
        "save" => "icons/save.svg",
        "save-all" => "icons/save-all.svg",
        "undo" => "icons/undo-2.svg",
        "redo" => "icons/redo-2.svg",
        "new" => "icons/file-plus.svg",
        "open" | "folder-open" => "icons/folder-open.svg",
        "import" => "icons/file-input.svg",
        "download" => "icons/download.svg",
        "folder" => "icons/folder.svg",
        "folder-plus" => "icons/folder-plus.svg",
        "rename" => "icons/text-cursor-input.svg",
        "move" => "icons/folder-input.svg",
        "surface" | "walk" => "icons/footprints.svg",
        "move-axis" => "icons/move.svg",
        "rotate-axis" => "icons/rotate-ccw.svg",
        "clone" => "icons/copy.svg",
        "delete" => "icons/trash.svg",
        "search" => "icons/search.svg",
        "refresh" => "icons/refresh-cw.svg",
        "sort-asc" => "icons/arrow-down-a-z.svg",
        "sort-desc" => "icons/arrow-up-z-a.svg",
        "zoom-in" => "icons/zoom-in.svg",
        "zoom-out" => "icons/zoom-out.svg",
        "view-3d" | "model" => "icons/box.svg",
        "save-as" => "icons/save-pen.svg",
        "resize" => "icons/scaling.svg",
        "swap" => "icons/arrow-right-left.svg",
        "checker" => "icons/grid-2x2-check.svg",
        "grass" => "icons/sprout.svg",
        "ghost" => "icons/ghost.svg",
        "keyboard" => "icons/keyboard.svg",
        "languages" => "icons/languages.svg",
        "credits" => "icons/book-open.svg",
        "help" => "icons/circle-question-mark.svg",
        "external" => "icons/external-link.svg",
        "brush" => "icons/paintbrush.svg",
        "quit" => "icons/log-out.svg",
        "settings" => "icons/settings.svg",
        "grid" => "icons/grid-2x2.svg",
        "play" => "icons/play.svg",
        "pause" => "icons/pause.svg",
        "gallery" => "icons/layout-grid.svg",
        "sidebar" => "icons/panel-left.svg",
        "project" => "icons/layers.svg",
        "merge-down" => "icons/layers-arrow-down.svg",
        "eye-off" => "icons/eye-off.svg",
        "arrow-down" => "icons/arrow-down.svg",
        "arrow-up" => "icons/arrow-up.svg",
        "user" => "icons/user.svg",
        "reset" | "reset-angle" => "icons/rotate-ccw.svg",
        "chevron-down" => "icons/chevron-down.svg",
        "chevron-right" => "icons/chevron-right.svg",
        "x" => "icons/x.svg",
        "check" => "icons/check.svg",
        "palette" => "icons/palette.svg",
        "image" => "icons/image.svg",
        "plus" => "icons/plus.svg",
        "minus" => "icons/minus.svg",
        "more" => "icons/ellipsis.svg",
        "square" => "icons/square.svg",
        "circle" => "icons/circle.svg",
        "brightness" => "icons/sun.svg",
        "library" => "icons/library-big.svg",
        "controls" => "icons/sliders-horizontal.svg",
        "lock" => "icons/lock.svg",
        "lock-open" => "icons/lock-open.svg",
        "eye" => "icons/eye.svg",
        "arrow-left" => "icons/arrow-left.svg",
        "arrow-right" => "icons/arrow-right.svg",
        "hat" => "icons/hard-hat.svg",
        "jacket" => "icons/shirt.svg",
        "right-sleeve" | "left-sleeve" => "icons/hand.svg",
        "right-trouser" | "left-trouser" => "icons/footprints.svg",
        _ => "icons/circle.svg",
    }
}

pub(crate) fn icon(key: &'static str, set: IconSet, color: Hsla, size: f32) -> AnyElement {
    let path = icon_path(key, set);
    if path.starts_with("original/") {
        return classic::ClassicIcon { path, size }.into_any_element();
    }
    svg()
        .path(path)
        .text_color(color)
        .flex_shrink_0()
        .size(crate::ui::ui_size(size))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Assets, LUCID_OVERRIDES, icon_path};
    use gpui::AssetSource;
    use mcskin_storage::IconSet;

    #[test]
    fn lucid_embeds_custom_icons_and_uses_stock_icons_for_standard_actions() {
        let files = Assets.list("lucid/").unwrap();
        assert_eq!(files.len(), LUCID_OVERRIDES.len());
        for (path, bytes) in LUCID_OVERRIDES {
            let key = path
                .strip_prefix("lucid/")
                .unwrap()
                .rsplit_once('.')
                .unwrap()
                .0;
            assert_eq!(icon_path(key, IconSet::Lucid), *path);
            assert_eq!(Assets.load(path).unwrap().unwrap().as_ref(), *bytes);
            if !matches!(
                key,
                "view-2d"
                    | "hybrid"
                    | "first-person"
                    | "skin-layers"
                    | "lighting"
                    | "skin-cape"
                    | "capes"
            ) {
                assert_eq!(icon_path(key, IconSet::Classic), *path);
            }
        }
        for set in [IconSet::Classic, IconSet::Lucid] {
            assert_eq!(icon_path("model-cape", set), "lucid/capes.svg");
            assert_eq!(icon_path("model", set), "icons/box.svg");
            assert_eq!(icon_path("chevron-down", set), "icons/chevron-down.svg");
            assert_eq!(icon_path("chevron-right", set), "icons/chevron-right.svg");
        }
        assert_ne!(
            icon_path("skin-cape", IconSet::Classic),
            icon_path("jacket", IconSet::Classic)
        );
        assert_eq!(
            icon_path("darken-lighten", IconSet::Lucid),
            "icons/contrast.svg"
        );
        for key in [
            "camera",
            "dodge-burn",
            "darken-lighten",
            "noise",
            "stamp",
            "view-3d",
            "reset",
            "new",
            "download",
            "hat",
            "jacket",
            "right-sleeve",
            "left-sleeve",
            "right-trouser",
            "left-trouser",
            "save",
            "undo",
            "pencil",
            "folder-plus",
            "gallery",
            "sidebar",
            "arrow-up",
            "user",
            "reset-angle",
        ] {
            let stock = icon_path(key, IconSet::Lucid);
            assert!(stock.starts_with("icons/"), "{key} resolved to {stock}");
            assert!(Assets.load(stock).unwrap().is_some(), "{stock}");
        }
    }

    #[test]
    fn classic_uses_original_artwork_for_tools_view_modes_and_display_toggles() {
        for (key, expected) in [
            ("camera", "original/eye (1).png"),
            ("pencil", "original/pen.png"),
            ("eraser", "original/erase.png"),
            ("dropper", "original/pipette.png"),
            ("fill", "original/fill-bucket.png"),
            ("dodge-burn", "original/dodge.png"),
            ("darken-lighten", "original/darkenlighten.png"),
            ("noise", "original/noise.png"),
            ("stamp", "original/stamp_pattern.png"),
            ("view-2d", "original/image.png"),
            ("view-3d", "original/Video.png"),
            ("hybrid", "original/hybrid.png"),
            ("first-person", "original/first_person.png"),
            ("skin-layers", "original/skin_layers.png"),
            ("lighting", "original/minecraft_lighting.png"),
            ("skin-cape", "original/skin_cape.png"),
            ("capes", "original/capes.png"),
        ] {
            assert_eq!(icon_path(key, IconSet::Classic), expected, "{key}");
            assert!(Assets.load(expected).unwrap().is_some(), "{expected}");
            assert_ne!(icon_path(key, IconSet::Lucid), expected, "{key}");
        }
    }

    #[test]
    fn project_tools_have_distinct_embedded_icons() {
        for set in [IconSet::Classic, IconSet::Lucid] {
            assert_ne!(icon_path("note-ink", set), icon_path("pencil", set));
            for key in ["note-ink", "merge-down"] {
                let path = icon_path(key, set);
                assert!(Assets.load(path).unwrap().is_some(), "{path}");
            }
        }
    }

    #[test]
    fn document_explorer_color_and_navigation_controls_share_their_icons() {
        for key in [
            "save",
            "save-all",
            "save-as",
            "undo",
            "redo",
            "new",
            "open",
            "folder",
            "folder-open",
            "folder-plus",
            "library",
            "import",
            "rename",
            "move",
            "delete",
            "search",
            "sort-asc",
            "palette",
            "plus",
            "minus",
            "swap",
            "model-cape",
            "parts",
            "reset",
            "zoom-in",
            "screenshot",
        ] {
            let path = icon_path(key, IconSet::Lucid);
            assert_eq!(icon_path(key, IconSet::Classic), path, "{key}");
            assert!(path.ends_with(".svg"), "{key} resolved to {path}");
        }
    }
}
