use gpui_kit::{prelude::*, *};
use mcskin_storage::IconSet;
use std::borrow::Cow;

pub(crate) struct Assets;

#[cfg(not(target_family = "wasm"))]
use gpui_kit::assets::AllAssets as StockIcons;

// The toolkit's default web source loads SVGs from a CDN. Bundle the editor's
// Lucide icons and the toolkit's standard component icons for static hosting.
#[cfg(target_family = "wasm")]
#[rustfmt::skip]
gpui_kit::assets::icon_assets!(StockIcons, [
    ALargeSmall, ArrowDown, ArrowDownAZ, ArrowLeft, ArrowRight, ArrowRightLeft, ArrowUp, ArrowUpZA,
    Asterisk, Ban, Battery, BatteryCharging, BatteryFull, BatteryLow, BatteryMedium, BatteryWarning,
    Bell, BookOpen, Bot, Box, Building2, Calendar, Camera, CaseSensitive, ChartPie, Check, ChevronDown,
    ChevronLeft, ChevronRight, ChevronUp, ChevronsUpDown, Circle, CircleAlert, CircleCheck,
    CircleQuestionMark, CircleUser, CircleX, Close, Contrast, Copy, Cpu, Dash, Delete, Download,
    Ellipsis, EllipsisVertical, Eraser, ExternalLink, Eye, EyeOff, File, FileInput, FileOutput, FilePlus, FileText,
    Flame, Folder, FolderClosed, FolderInput, FolderOpen, FolderPlus, Footprints, Frame,
    GalleryHorizontalEnd, GalleryVerticalEnd, Ghost, Github, Globe, Grid2x2, Grid2x2Check, Hand,
    HardDrive, HardHat, Heart, HeartOff, Image, Inbox, Info, Inspector, Keyboard, Languages, Layers,
    LayoutDashboard, LibraryBig, Loader, LoaderCircle, Lock, LockOpen, LogOut, Map, Maximize,
    MemoryStick, Menu, Mic, Minimize, Minus, Moon, Network, Orbit, PaintBucket, Paintbrush, Palette,
    PanelBottom, PanelBottomOpen, PanelLeft, PanelLeftClose, PanelLeftOpen, PanelRight,
    PanelRightClose, PanelRightOpen, PanelsTopLeft, Pause, Pencil, PersonStanding, Pipette, Play, Plus,
    RectangleVertical, Redo, Redo2, RefreshCw, Replace, ResizeCorner, RotateCcw, RotateCw, Save,
    SaveAll, SavePen, Scaling, Search, Settings, Settings2, Shirt, SlidersHorizontal, SortAscending,
    SortDescending, SprayCan, Sprout, Square, SquareTerminal, Stamp, Star, StarFill, StarOff, Sun,
    TextCursorInput, ThumbsDown, ThumbsUp, Trash, TriangleAlert, Undo, Undo2, User, WindowClose,
    WindowMaximize, WindowMinimize, WindowRestore, X, ZoomIn, ZoomOut,
]);

#[cfg(target_os = "linux")]
const APP_ICON: &[u8] = include_bytes!("../packaging/ae-skin-3d.png");

pub(crate) fn window_options() -> WindowOptions {
    WindowOptions {
        #[cfg(target_os = "linux")]
        icon: Some(std::sync::Arc::new(
            image::load_from_memory(APP_ICON)
                .expect("embedded application icon")
                .into_rgba8(),
        )),
        app_id: Some("org.mcskin3d.editor".into()),
        ..Default::default()
    }
}

macro_rules! originals {
    ($($file:literal),* $(,)?) => {
        const ORIGINALS: &[(&str, &[u8])] = &[$((concat!("original/", $file), include_bytes!(concat!("../assets/icons/original/", $file)))),*];
    }
}

// A semantic action key doubles as the filename stem. Keeping the lookup and the
// embedded asset list together makes every override available in portable builds.
macro_rules! lucid_icons {
    ($($key:literal => $format:literal),* $(,)?) => {
        const LUCID_OVERRIDES: &[(&str, &[u8])] = &[$((
            concat!("lucid/", $key, ".", $format),
            include_bytes!(concat!("../assets/icons/lucid/", $key, ".", $format)),
        )),*];

        fn lucid_override(key: &str) -> Option<&'static str> {
            match key {
                $($key => Some(concat!("lucid/", $key, ".", $format)),)*
                _ => None,
            }
        }
    };
}

lucid_icons!(
    "alex" => "svg",
    "steve" => "svg",
    "parts" => "svg",
    "view-2d" => "svg",
    "hybrid" => "svg",
    "first-person" => "svg",
    "skin-layers" => "svg",
    "lighting" => "svg",
    "skin-cape" => "svg",
    "capes" => "svg",
    "head" => "svg",
    "body" => "svg",
    "right-arm" => "svg",
    "left-arm" => "svg",
    "right-leg" => "svg",
    "left-leg" => "svg",
);

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = ORIGINALS
            .iter()
            .chain(LUCID_OVERRIDES)
            .find(|(name, _)| *name == path)
        {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        StockIcons.load(path)
    }

    fn list(&self, prefix: &str) -> anyhow::Result<Vec<SharedString>> {
        let mut paths = StockIcons.list(prefix)?;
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
    let (key, set) = match key {
        "model-cape" => ("capes", IconSet::Lucid),
        "alex" | "steve" => (key, IconSet::Lucid),
        _ => (key, set),
    };
    if set == IconSet::Lucid
        && let Some(path) = lucid_override(key)
    {
        return path;
    }
    let (vector, classic) = match key {
        "screenshot" => ("icons/camera.svg", Some("original/camera.png")),
        "camera" => ("icons/orbit.svg", Some("original/eye (1).png")),
        "pencil" => ("icons/pencil.svg", Some("original/pen.png")),
        "eraser" => ("icons/eraser.svg", Some("original/erase.png")),
        "dropper" => ("icons/pipette.svg", Some("original/pipette.png")),
        "fill" => ("icons/paint-bucket.svg", Some("original/fill-bucket.png")),
        "dodge-burn" => ("icons/flame.svg", Some("original/dodge.png")),
        "darken-lighten" => ("icons/contrast.svg", Some("original/darkenlighten.png")),
        "noise" => ("icons/spray-can.svg", Some("original/noise.png")),
        "stamp" => ("icons/stamp.svg", Some("original/stamp_pattern.png")),
        "save" => ("icons/save.svg", Some("original/Save.png")),
        "save-all" => ("icons/save-all.svg", Some("original/SaveAllHS.png")),
        "undo" => ("icons/undo-2.svg", Some("original/Edit_UndoHS.png")),
        "redo" => ("icons/redo-2.svg", Some("original/Edit_RedoHS.png")),
        "new" => ("icons/file-plus.svg", Some("original/newskin.png")),
        "open" => (
            "icons/folder-open.svg",
            Some("original/FolderOpen_32x32_72.png"),
        ),
        "import" => (
            "icons/file-input.svg",
            Some("original/112_ArrowCurve_Blue_Left_16x16_72.png"),
        ),
        "download" => ("icons/download.svg", Some("original/import_from_mc.png")),
        #[cfg(target_family = "wasm")]
        "export-skin" => ("icons/file-output.svg", None),
        "folder" => ("icons/folder.svg", Some("original/Folder_32x32.png")),
        "folder-open" => (
            "icons/folder-open.svg",
            Some("original/FolderOpen_32x32_72.png"),
        ),
        "folder-plus" => ("icons/folder-plus.svg", Some("original/NewFolderHS.png")),
        "rename" => ("icons/text-cursor-input.svg", Some("original/Rename.png")),
        "move" => ("icons/folder-input.svg", Some("original/browseto.png")),
        "clone" => ("icons/copy.svg", Some("original/clone.png")),
        "delete" => ("icons/trash.svg", Some("original/delete.png")),
        "search" => ("icons/search.svg", Some("original/filter.png")),
        "refresh" => ("icons/refresh-cw.svg", None),
        "sort-asc" => (
            "icons/arrow-down-a-z.svg",
            Some("original/sort-ascending.png"),
        ),
        "sort-desc" => (
            "icons/arrow-up-z-a.svg",
            Some("original/sort-descending.png"),
        ),
        "zoom-in" => ("icons/zoom-in.svg", Some("original/ZoomInHS.png")),
        "zoom-out" => ("icons/zoom-out.svg", Some("original/ZoomOutHS.png")),
        "view-2d" => ("icons/image.svg", Some("original/image.png")),
        "view-3d" => ("icons/box.svg", Some("original/Video.png")),
        "hybrid" => ("icons/panels-top-left.svg", Some("original/hybrid.png")),
        "first-person" => ("icons/hand.svg", Some("original/first_person.png")),
        "skin-layers" => ("icons/layers.svg", Some("original/skin_layers.png")),
        "lighting" => ("icons/sun.svg", Some("original/minecraft_lighting.png")),
        "skin-cape" => ("icons/shirt.svg", Some("original/show_chest_armor.png")),
        "capes" => (
            "icons/gallery-horizontal-end.svg",
            Some("original/model_pack_update.png"),
        ),
        "save-as" => ("icons/save-pen.svg", None),
        "resize" => ("icons/scaling.svg", None),
        "swap" => ("icons/arrow-right-left.svg", None),
        "checker" => ("icons/grid-2x2-check.svg", None),
        "grass" => ("icons/sprout.svg", None),
        "ghost" => ("icons/ghost.svg", None),
        "keyboard" => ("icons/keyboard.svg", None),
        "languages" => ("icons/languages.svg", None),
        "credits" => ("icons/book-open.svg", None),
        "help" => ("icons/circle-question-mark.svg", None),
        "external" => ("icons/external-link.svg", None),
        "brush" => ("icons/paintbrush.svg", None),
        "quit" => ("icons/log-out.svg", None),
        "settings" => ("icons/settings.svg", None),
        "grid" => ("icons/grid-2x2.svg", None),
        "reset" | "reset-angle" => ("icons/rotate-ccw.svg", Some("original/samesize.png")),
        "chevron-down" => (
            "icons/chevron-down.svg",
            Some("original/arrow_state_grey_expanded.png"),
        ),
        "chevron-right" => (
            "icons/chevron-right.svg",
            Some("original/arrow_state_grey_right.png"),
        ),
        "x" => ("icons/x.svg", None),
        "check" => ("icons/check.svg", None),
        "palette" => ("icons/palette.svg", Some("original/newswatch.png")),
        "image" => ("icons/image.svg", Some("original/image.png")),
        "plus" => (
            "icons/plus.svg",
            Some("original/112_Plus_Green_16x16_72.png"),
        ),
        "minus" => (
            "icons/minus.svg",
            Some("original/112_Minus_Orange_16x16_72.png"),
        ),
        "more" => ("icons/ellipsis.svg", None),
        "square" => ("icons/square.svg", None),
        "circle" => ("icons/circle.svg", None),
        "brightness" => ("icons/sun.svg", None),
        "library" => ("icons/library-big.svg", Some("original/Folder_32x32.png")),
        "controls" => ("icons/sliders-horizontal.svg", None),
        "lock" => ("icons/lock.svg", None),
        "lock-open" => ("icons/lock-open.svg", None),
        "eye" => ("icons/eye.svg", Some("original/eye (1).png")),
        "parts" => ("icons/person-standing.svg", None),
        "arrow-left" => ("icons/arrow-left.svg", None),
        "head" => ("icons/square.svg", Some("original/show_head.png")),
        "body" => (
            "icons/rectangle-vertical.svg",
            Some("original/show_chest.png"),
        ),
        "right-arm" => ("icons/hand.svg", Some("original/show_right_arm.png")),
        "left-arm" => ("icons/hand.svg", Some("original/show_left_arm.png")),
        "right-leg" => ("icons/footprints.svg", Some("original/show_right_leg.png")),
        "left-leg" => ("icons/footprints.svg", Some("original/show_left_leg.png")),
        "hat" => ("icons/hard-hat.svg", Some("original/show_helmet.png")),
        "jacket" => ("icons/shirt.svg", Some("original/show_chest_armor.png")),
        "right-sleeve" => ("icons/hand.svg", Some("original/show_right_arm_armor.png")),
        "left-sleeve" => ("icons/hand.svg", Some("original/show_left_arm_armor.png")),
        "right-trouser" => (
            "icons/footprints.svg",
            Some("original/show_right_leg_armor.png"),
        ),
        "left-trouser" => (
            "icons/footprints.svg",
            Some("original/show_left_leg_armor.png"),
        ),
        _ => ("icons/circle.svg", None),
    };
    match set {
        IconSet::Classic => classic.unwrap_or(vector),
        IconSet::Lucid => vector,
    }
}

pub(crate) fn icon(key: &'static str, set: IconSet, color: Hsla, size: f32) -> AnyElement {
    let path = icon_path(key, set);
    if path.ends_with(".png") {
        return img(path)
            .flex_shrink_0()
            .size(crate::ui::ui_size(size))
            .into_any_element();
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
            let classic = icon_path(key, IconSet::Classic);
            match key {
                "alex" | "steve" => assert_eq!(classic, *path),
                "parts" => assert_eq!(classic, "icons/person-standing.svg"),
                _ => assert!(classic.starts_with("original/")),
            }
            assert!(Assets.load(classic).unwrap().is_some(), "{classic}");
        }
        for set in [IconSet::Classic, IconSet::Lucid] {
            assert_eq!(icon_path("model-cape", set), "lucid/capes.svg");
        }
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
            "reset-angle",
        ] {
            let stock = icon_path(key, IconSet::Lucid);
            assert!(stock.starts_with("icons/"), "{key} resolved to {stock}");
            assert!(Assets.load(stock).unwrap().is_some(), "{stock}");
        }
    }
}

originals!(
    "camera.png",
    "112_ArrowCurve_Blue_Left_16x16_72.png",
    "112_Minus_Orange_16x16_72.png",
    "112_Plus_Green_16x16_72.png",
    "Edit_RedoHS.png",
    "Edit_UndoHS.png",
    "FolderOpen_32x32_72.png",
    "Folder_32x32.png",
    "NewFolderHS.png",
    "Rename.png",
    "Save.png",
    "SaveAllHS.png",
    "ZoomInHS.png",
    "ZoomOutHS.png",
    "arrow_state_grey_expanded.png",
    "arrow_state_grey_right.png",
    "browseto.png",
    "dodge.png",
    "clone.png",
    "Video.png",
    "darkenlighten.png",
    "delete.png",
    "erase.png",
    "eye (1).png",
    "fill-bucket.png",
    "filter.png",
    "first_person.png",
    "hybrid.png",
    "image.png",
    "import_from_mc.png",
    "minecraft_lighting.png",
    "model_pack_update.png",
    "newskin.png",
    "newswatch.png",
    "noise.png",
    "pen.png",
    "pipette.png",
    "samesize.png",
    "show_chest.png",
    "show_chest_armor.png",
    "show_head.png",
    "show_helmet.png",
    "show_left_arm.png",
    "show_left_arm_armor.png",
    "show_left_leg.png",
    "show_left_leg_armor.png",
    "show_right_arm.png",
    "show_right_arm_armor.png",
    "show_right_leg.png",
    "show_right_leg_armor.png",
    "skin_layers.png",
    "sort-ascending.png",
    "sort-descending.png",
    "stamp_pattern.png",
);
