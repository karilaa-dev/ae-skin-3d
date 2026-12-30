<p align="center">
  <img src="packaging/ae-skin-3d.png" width="80" height="80" alt="AE Skin 3D icon" />
</p>

<h1 align="center">AE Skin 3D</h1>

<p align="center">
  A fast, native desktop Minecraft skin editor for Windows, macOS, and Linux.<br />
  Built in <a href="https://github.com/anomalyco/blood">Blood</a> as a modern port of <a href="https://github.com/karilaa-dev/mcskin3d/tree/e4b5a3b59663ed9e8a4b17f7a18eea08c2d55dae">MCSkin3D</a>.
</p>

<p align="center">
  <a href="#download-and-install">Download</a> ·
  <a href="#getting-started">Getting Started</a> ·
  <a href="#using-the-editor">Using the Editor</a> ·
  <a href="#keyboard-shortcuts">Shortcuts</a> ·
  <a href="#customization">Customization</a> ·
  <a href="#build-from-source">Build from Source</a>
</p>

---

## Highlights

- **3D, 2D, Hybrid, and First-Person views** — Paint directly on the 3D model or flat texture sheet with shared brush settings and unified undo/redo.
- **Complete pixel-art toolset** — Pencil, Eraser, Eyedropper, Dodge/Burn, Darken/Lighten, Fill, Noise, and Stamp, plus built-in pixel, circle, square, and custom PNG brushes.
- **Body part toggles & 3D outer layers** — Show or hide individual base and outer parts with an interactive silhouette picker, and customize raised 3D skin layers and Minecraft lighting.
- **Models, capes & elytra** — Switch between Alex, Steve, Cape, mobs, blocks, and imported Techne (XML/TCN) models. Edit custom capes and elytra alongside skins in **Skin + Cape** mode, or browse 51 built-in **Official capes**.
- **Color picker & palettes** — Edit Primary and Secondary colors directly with RGB/HSV sliders, hex inputs, Square or Wheel pickers, and importable palettes (MCSkin3D, GIMP, ACT, ACO).
- **Organized skin library** — Manage multiple skin folders with live folder watching, instant filtering, drag-and-drop import/organization, player skin downloads by username, and preview/pinned tabs.
- **Customizable workspace** — Light, Dark, and Gray themes with custom accents, **Toolbars** or **Floating canvas** layouts, **Lucid** or **Classic** icons, UI zoom, and editable keyboard shortcuts.

---

## Download and install

Download prebuilt releases from [GitHub Releases](https://github.com/karilaa-dev/ae-skin-3d/releases), or grab the latest development build from the rolling [Nightly release](https://github.com/karilaa-dev/ae-skin-3d/releases/tag/nightly).

### Windows (x64)

1. Download `ae-skin-3d-windows-x86_64.exe` (or the nightly `.exe`).
2. Open the executable to launch AE Skin 3D.

Nightly and version-tag releases are Authenticode-signed and timestamped with Azure Artifact Signing.

### macOS (Apple Silicon)

1. Download `ae-skin-3d-macos-arm64.dmg` (or the nightly `.dmg`).
2. Open the disk image, drag **AE Skin 3D** into **Applications**, and eject the disk image.
3. Launch **AE Skin 3D** from **Applications**.

Release builds are signed with Furry LLC's Developer ID certificate and notarized by Apple.

> [!NOTE]
> **Upgrading from a pre-Sparkle Mac build?** Install the first Sparkle build from the DMG in Finder once. The previous updater rejects the symbolic links in a standard macOS framework. The new download name lets it offer **Open release page** instead. Your library and settings stay in place. This also applies to builds with the former bundle ID (`org.mcskin3d.editor`).

### Linux (x64)

1. Download `ae-skin-3d-linux-x86_64.AppImage` (for a nightly, use its full downloaded filename).
2. Make it executable and launch it:

```sh
chmod +x ae-skin-3d-linux-x86_64.AppImage
./ae-skin-3d-linux-x86_64.AppImage
```

### Updating AE Skin 3D

AE Skin 3D can check for updates at startup or manually via **Help → Check for updates**.

Choose **Stable**, **Pre-release**, or **Nightly** under **Settings → Appearance → Update channel**. By default, the channel follows the build you installed. Stable and pre-release prompts show release notes when available.

**Nightly** compares the UTC build time of the download with your installed build. A newer build can arrive on the same day, even if its run number is lower. **Skip this version** skips only that build. For older nightlies that list just a date, the editor uses the run number to break same-day ties.

- **macOS** — Sparkle shows the standard macOS update window and handles installation and relaunch. Install the editor in Applications first. Sparkle verifies the signed feed and disk image before extraction. The app is signed with Developer ID and notarized by Apple.
- **Windows** — WinSparkle offers **Install update**, **Remind me later** and **Skip this version**. You can cancel the download. The editor checks the WinSparkle signature, GitHub SHA-256 digest and Authenticode publisher. It replaces the portable EXE under its existing name, keeping a temporary rollback copy until the new editor opens. Existing `old` folders remain untouched.
- **Linux** — Open the release page from the update prompt, download the new AppImage, and make it executable as described above.

If you have unsaved edits, macOS and Windows ask before saving all open skins and restarting. A save failure leaves the editor open. On macOS, use **Check for updates** again to resume a postponed restart.

If an older Windows or macOS build only offers **Open release page**, install the current release manually once to resume in-app updates.

---

## Getting started

### First launch

1. **Choose your skin folders** — Click **Add folders…** and pick one or more folders where you store your Minecraft skins (empty folders work too). Click **Add folders…** again to include folders from other locations, then click **Next**.
2. **Pick a layout** — Choose between **Toolbars** and **Floating canvas**, then click **Open editor**.

On future launches, AE Skin 3D opens straight into your library. You can add or remove skin folders anytime under **Settings → Library**, or launch directly into a specific file from the terminal:

```sh
ae-skin-3d "/path/to/skin.png"
```

### Migrating from MCSkin3D

Already have a portable C# MCSkin3D setup? Open **Settings → Library** and click **Import MCSkin3D installation…** (select the folder containing `settings.ini`) to bring over compatible preferences, models, palettes, and skin libraries.

The editor reads model assignments from legacy PNGs and, on Windows, the original MCSkin3D model cache. Import skins before moving them if you rely on that cache. If you move several identical skins with different models at once, you may need to reselect their models.

To back up your library or move it to another machine, quit the editor and copy your skin folders, `settings.json` from its configuration directory, and `library.sqlite3` from its application-data directory.

---

## Using the editor

### Views and workspace layouts

The skin explorer and color picker sit on the left, while the main canvas lets you switch freely between **3D**, **2D texture**, **Hybrid**, and **First-person** views. Pixels, brushes, and undo history stay in sync across all views.

- **Arrange the panes** by clicking the active **Hybrid** button, its arrow in the compact toolbar, or **View → 3D preview layout…**. Choose the top, bottom, left or right edge for 3D. Drag the divider to resize the panes, press **Esc** during a drag to cancel, or double-click for an even split. The editor remembers the 3D pane’s share when you change sides.
- **Reset the layout** with **Default** at the top of the menu. This puts 3D above the texture and gives each pane half the space.
- Choose **Open 3D preview window** in **Hybrid** or **View** to give the full editor canvas to the texture sheet. The preview follows the active skin, including unsaved strokes and layer changes. Drag the model to orbit, Shift-drag to pan, scroll to zoom or double-click to reset the camera. Close the preview or press **Esc** in it to restore the previous view. You can also assign a shortcut to **Toggle 3D preview window**.
- **Navigate the canvas**: With a painting tool active, left-drag to paint, right-drag to orbit (3D) or pan (2D), **Shift + right-drag** to pan in 3D, and scroll to zoom. Switch to the **Camera** tool (**C**) to orbit/pan with left-drag, or click any face on the orientation cube to snap the camera.
- **Two editor layouts** (**Settings → Appearance → Editor layout**):
  - **Toolbars** *(default)* places a toolbar and tool-options bar above the canvas, with **Reset camera** and **Copy screenshot** in the corner of the 3D view. In narrow windows, display toggles fold into a **⋯** menu, view modes fold into a dropdown, and lighting folds into a popover while keeping paint tools visible.
  - **Floating canvas** renders the canvas edge to edge below the tab row, with floating controls for model/parts (top left), view modes (top center), display toggles (right edge), and paint tools/options (bottom). Save and history move to the tab row.

### Painting tools and brushes

- **Brushes**: Click the brush size readout between **−** and **+** (or use **Tools → Brush presets…**) to choose **Pixel**, square and circle presets, or custom PNG brushes.
- **Incremental strokes**: Enable **Incremental** to let paint or shading effects build up when a single stroke crosses the same pixel again.
- **Shading tools**: For **Lighten / Darken** (**L**) and **Dodge / Burn** (**B**), pick your mode before painting and hold **Shift** to temporarily apply the opposite effect.
- **Stamp (`M`)**: **Shift-click** to sample an area, hover anywhere to preview the sample, and click to apply it. Your sampled stamp stays available even when you switch skins.
- **Exact slider values**: Every slider has an editable number field beside it — type a value (such as whole percentages like `7%`) and press **Enter** to apply, or double-click a slider's track or thumb to reset it to its default.

### Colors and saved palettes

- **Eyedropper** (**D**) reads the original pixel color from a skin or a visible project reference. Clicking the background, scenery or an empty area leaves the color unchanged. Click or drag in the editor or the separate 3D preview. Hold **Shift** for the secondary color.
- **Pick a screen color** from the Eyedropper settings. On macOS and Windows, click **Pick from screen** once, then click anywhere on a display. This picks the displayed color, including lighting and scenery inside the editor. Hold **Shift** when starting for the secondary color. Press **Esc** to cancel. Neither option requests screen recording permission.
- **Primary & Secondary colors**: Click either the **Primary** or **Secondary** tile to edit it directly in the picker. Click the swap button between them (or press **S**) to swap the two colors. Drag the divider above the Color panel to resize it.
- **Color inputs**: Switch between **RGB** and **HSV** sliders, enter 6-digit RGB or 8-digit RGBA hex codes, and choose a **Square** or **Wheel** picker in **Settings → Canvas**.
- **Saved colors**: Click **Saved colors** to open a floating palette beside the picker.
  - Drag its upper-right grip to resize it, or click the lock icon to keep swatches visible while painting or switching skins.
  - Click **New palette** to create a named palette, then **Add primary** to save the current color.
  - Import or export palettes via **Edit → Import palette… / Export palette…** (supports MCSkin3D, GIMP, ACT, and ACO formats).

### Models, body parts, and capes

- **Models**: Open the model picker from **Skin** or the toolbar. **Alex**, **Steve**, and **Cape** appear first, followed by the **Minimal**, **Mobs**, and **Blocks** folders (the active model shows a checkmark on the right). Import Techne XML/TCN models with **Skin → Import custom model…**.
- **Visible parts**: Click the **Parts** icon to toggle body parts on the **Base** player silhouette or **Outer** iron-armor silhouette (other models list their named meshes). Click the lock inside the picker to keep it open while painting or switching tools.
- Use the **Scenes** menu to switch directly to a built-in or imported scene. Choose **Open Scenes…** to browse **Classic editor**, **Superflat**, and **Vanilla plains** alongside your imported scenes. Use **Load Litematica…** to add a schematic. Open a custom scene’s **Scene settings**, edit **Scene name**, and choose **Done** to rename it. The trash button removes a scene from the catalog. Both actions preserve the original schematic file. Select a scene to preview it or open its settings to make changes while another scene is active.
- Imported scenes display text on both sides of standing, wall, and hanging signs, including dyed and glowing text. Supported entities appear in their saved positions, including common mobs, boats, minecarts, posed armor stands, and vanilla paintings. Entity rendering is a static preview.
- On the **Scenes** page, select an imported Litematica scene and choose **Place skin…** to position the skin. **Surface** places its feet where you click or drag. **Move** shifts the skin along the red X, green Y, or blue Z arrow. **Rotate** turns it around the matching ring. Hold **Shift** while dragging either handle for finer adjustments. The camera stays steady during a turn and frames the skin’s front when you release the ring or commit an angle. The **Transform** panel and **Scene settings** accept coordinates in blocks and angles in degrees. In the placement **Transform** panel, use **Reset coordinates** to return to the schematic spawn or **Reset orientation** to clear all three angles. Double-click a coordinate to reset that axis to its schematic spawn value, or double-click an angle to reset it to 0°. Right-drag to orbit, middle-drag to pan, and scroll to zoom. Select **Done** to frame the player and return to editing.
- Each imported scene remembers the skin's position and rotation. Superflat and Vanilla plains also remember rotations set in **Scene settings**. Enable **Minecraft lighting** to show the clock in Superflat, Vanilla plains, and imported scenes. **Tools → Time of day…**, scene settings, and the lighting quick settings share that clock. Set a tick value or choose **Day** (0 ticks, 06:00), **Noon** (6,000), **Night** (13,000), or **Midnight** (18,000).
- **3D layers, lighting & guides**:
  - **Settings → Mods** lets you enable or disable 3D Skin Layers and links to the original mod. Disabling it turns off raised layers and hides their controls. When enabled, **Settings → 3D skin layers** selects which outer parts render raised and how far they extend.
  - In a timed scene, enabling **Minecraft lighting** locks the skin to the scene's light. Turn off **Lock lighting to scene** in the lighting quick settings or **Settings → Lighting** to adjust the skin's brightness independently. Minecraft uses fixed directional shading for both flat and raised skin layers. **Smooth lighting** blends light across block faces and shades corners where blocks meet. Texture sheets always show original pixel colors.
  - In **First-person**, drag with the camera tool or right-drag while painting to look around. **Reset camera** centers your view. Set the vertical field of view beside the hand selector or in **Settings → Canvas**. The world uses 30°–110° (default 70°), and the hand keeps its Minecraft projection.
  - In a custom scene, the footprints button beside **Reset camera** and **Copy screenshot** lets you walk around in first person. Look with the mouse, move with **WASD**, sprint forward with **Ctrl**, crouch with **Shift**, and jump with **Space**. Double-tap **Space** to toggle creative flight. While flying, hold **Space** to rise or **Shift** to descend. Left-click while walking to swing the selected hand in any of the three camera views. Press **N** to toggle noclip and fly through blocks. **F5** cycles through first person, a rear view, and a front-facing view. Switching apps pauses movement and frees the mouse. Returning to the editor resumes the same camera without another click. **Esc** releases the mouse where you stop. **3D**, **Hybrid**, and the detached preview show the player at that position, facing the direction you left them. You can switch skins or scenes and resume the walk during the same session. Walking leaves the scene’s saved placement unchanged.
  - **Settings → Canvas** customizes background, grid, guide, and transparent-pixel checkerboard colors.
- **Skin + Cape & Official capes**:
  - Toggle **Skin + Cape** to preview and edit custom capes and elytra alongside a skin using separate document and edit-target selectors.
  - Open **Official capes** to browse 51 built-in read-only reference capes.
- **Unified history**: Undo and redo track strokes, texture resizes, and model changes in order across documents. Undoing a resize restores the original pixels; save to write the restored texture to disk.

### Layered skin projects

To start a project from scratch, right-click empty space in the gallery and choose **New project**. Choose a model and a template, then name the project. The editor creates a folder with one base layer in the current directory.

To start from an existing skin, right-click a PNG in the explorer, gallery, or an editor tab and choose **Create project from skin**. The editor copies the current texture, including unsaved work, into a new project folder beside the original. Skins opened outside your libraries get a project in the first library. The original PNG stays in place.

- In **Layers**, click **+** to add a transparent texture. Select its row to paint on it in 2D or 3D. Drag a row to reorder it. The thumbnail follows the pointer and a line shows where the layer will land. Press **Esc** to cancel. Double-click to rename, and use the eye to toggle visibility. The top row draws last. Erasing on that layer reveals the layers below.
- Right-click a layer to rename, hide or show, duplicate, move, merge or delete it. The project icon in tabs and the explorer uses the head from the bottom layer, even when hidden.
- **Ctrl-click** (**Cmd-click** on macOS) to select individual layers or **Shift-click** for a range. Choose **Merge** in the toolbar or **Merge selected layers** in the context menu. Select at least two visible layers. The result takes the lowest selected position, so any layers in between stay separate above it. If a preset needs the originals separately or in a different order, the editor keeps them hidden and creates a merged copy. The confirmation explains which layers will change.
- Drop one or more PNGs onto a project in the explorer, gallery, tab bar, or **Layers** panel. Each PNG must match the project dimensions. Use the folder icon to switch back to **Skin explorer** or the grid icon beside it to open **Skin gallery**.
- In **Presets**, choose **Save as preset…** to remember the layer order and visibility for an outfit. Click a preset to restore both. Layers added later stay in their current positions and become hidden. To include them, make them visible and use the save icon beside the preset. Presets share pixels, so editing the base changes every outfit that uses it.
- Opening **Notes** brings the texture sheet forward. Choose a view to leave the sheet, or switch projects to return to your saved view. Draw with the primary color. Strokes go into one drawing layer until you select another or click **+** beside **Annotations**. Undo removes the last stroke, and the note eraser removes a stroke you click. Double-click a drawing layer to rename it or a text note to edit it.
- Click with the text tool to place a label, or drop an image onto the sheet to add a reference. Use **Move** to drag an entire drawing, label or reference. Drag the lower-right corner of a selected reference to resize it proportionally. You can also select a row and use **−** or **+** beside the percentage. Right-drag to pan and scroll to zoom. The eye beside the tabs hides all notes and references. Switch to a skin painting tool to draw alongside your references.
- The editor asks before deleting a layer, preset, drawing, text note or reference, and before replacing a preset. The layer deletion dialog lists affected presets. Undo and redo also cover these edits and merges.
- **Save** writes the project and generates a complete skin PNG for each saved preset in `presets/` using that preset's own order and visibility.
- **Save As…** or the download button exports the current visible layers to a single PNG. The dialog starts in `export/` and lets you choose another location. Exporting leaves the project open and keeps unsaved edits. Notes and references stay out of both kinds of PNG.

#### Inside a project folder

The top level contains `skin-project.json` and one standalone PNG per layer. The editor creates `presets/` and `export/` with the project, and `references/` when you save the first reference.

```text
Hero Project/
├── skin-project.json
├── layer-001-b9c2b15adc8068a6.png
├── layer-002-f1ade27b686ded0b.png
├── export/
│   └── Hero Project.png
├── presets/
│   ├── With scarf.png
│   └── Without scarf.png
└── references/
    └── Reference-004-48afeda634a82380.png
```

The JSON stores the model ID, layer order, visibility, presets and notes. Its `files` table maps layer and reference IDs to relative paths. Leave these files in place and copy individual PNGs out for use elsewhere. Reference filenames include the source image name and a unique ID.

- **presets/** contains generated copies. The editor can recreate missing PNGs from the layers on the next save. It uses the hashes in `preset_files` to update or remove its own copies when a preset changes, is renamed or is deleted. If a filename is taken or a PNG was edited externally, the editor preserves that file and uses a numbered name.
- **export/** holds your manual exports. The editor ignores its contents when opening, saving or indexing the project. You can freely rename, replace or remove these files. A folder called `export` outside a project works like any other library folder.

To move a project, copy the entire folder into another library or open its `skin-project.json` with **File → Open**. Install any custom models on the other machine too.

The editor opens version 1 and 2 projects and upgrades them to **version 3** on the next **Save**. It recovers the saved order of visible layers and uses the positions of hidden layers at opening time. Older strokes are grouped into separate visible and hidden drawings. Keep a copy of the original folder if you also use an older editor.

### Skin explorer and tabs

- In **View → Skin gallery**, right-click empty space to create a folder, skin or project, import skins or download a player's skin. Right-clicking a card opens actions for that item.
- Click the model name under a skin or project title (**Classic** or **Slim** for player models), or use the **Model** menu below the preview, to change its model. This saves the model choice without resizing the image or writing unsaved brush strokes. If a tab has an unsaved resize, its model is saved with the resized texture.
- For projects with presets, open the layers menu at the top left of the preview. Choose a preset to try it in any view or **Current skin** to return to the project's current layer combination. Previewing a preset leaves the editor and saved layer order unchanged.
- Open **View → Skin gallery** and use its **View** menu to choose a card size or show 2D skin maps. Larger folder cards preview more heads. Use the model filter to narrow the gallery and the name sort to reverse alphabetical order. Select a skin and drag the preview divider to give it more room. In **Full body**, play the walk cycle or pause to return to the standing pose. The lighting icon toggles Minecraft lighting in both 3D views. In **Skin map**, scroll to zoom at the pointer, drag to pan, and enable **Grid and guides** to see individual pixels with the configured texture overlay or labeled model faces. **Reset** fits the complete map again.
- **Preview & pinned tabs**: Single-clicking a skin previews it in a reusable tab; double-click, edit, or pin it to keep it open. Right-click any tab for pinning and close actions. You can disable single-click previews in **Settings → Library**.
- **Organizing files**:
  - Filter skins in the search box while keeping matching parent folders visible.
  - Drag PNG files from your file manager into the explorer to import them.
  - Drag skins within the explorer to move them, or hold **Ctrl** (**Option** on macOS) while dragging to copy. Hovering a dragged skin over a folder expands it automatically. Unsaved edits and undo history are preserved through moves.
- **Download player skins**: Use **File → Import Minecraft player…** (or the explorer's download button) to fetch a Minecraft player's skin by username.

---

## Keyboard shortcuts

All shortcuts can be viewed and customized in **Keyboard shortcuts…** (**AE Skin 3D → Keyboard shortcuts…** on macOS; **Edit → Keyboard shortcuts…** on Windows and Linux).

| Action | Windows / Linux | macOS |
| --- | --- | --- |
| **Tools** | | |
| Camera / Pencil / Eraser | `C` / `P` / `E` | `C` / `P` / `E` |
| Eyedropper / Fill / Noise / Stamp | `D` / `F` / `N` / `M` | `D` / `F` / `N` / `M` |
| Dodge & Burn / Darken & Lighten | `B` / `L` | `B` / `L` |
| Smaller / Larger brush | `[` / `]` | `[` / `]` |
| Swap primary & secondary colors | `S` | `S` |
| **Editing & Files** | | |
| Save / Save As / Save All | `Ctrl+S` / `Ctrl+Shift+S` / `Ctrl+Shift+A` | `⌘S` / `⌘⇧S` / `⌘⇧A` |
| Undo / Redo | `Ctrl+Z` / `Ctrl+Y` *(or `Ctrl+Shift+Z`)* | `⌘Z` / `⌘Y` *(or `⌘⇧Z`)* |
| New skin / Import skins | `Ctrl+Shift+M` / `Ctrl+I` | `⌘⇧M` / `⌘I` |
| Double / Halve texture resolution | `Ctrl+Shift+I` / `Ctrl+Shift+D` | `⌘⇧I` / `⌘⇧D` |
| **Views & Interface** | | |
| 3D / 2D / Hybrid / Cycle view | `Alt+1` / `Alt+2` / `Ctrl+H` / `Ctrl+V` | `⌥1` / `⌥2` / `⌘H` / `⌘V` |
| Reset camera | `Ctrl+Shift+R` | `⌘⇧R` |
| Copy / Save screenshot | `Ctrl+B` / `Ctrl+Shift+B` | `⌘B` / `⌘⇧B` |
| Zoom interface in / out / reset | `Ctrl++` (or `=`) / `Ctrl+−` / `Ctrl+0` | `⌘+` (or `=`) / `⌘−` / `⌘0` |
| **Body Parts** | | |
| Toggle Head / Torso / Arms / Legs | `Ctrl+1` – `Ctrl+6` | `⌘1` – `⌘6` |
| Toggle Hat / Jacket / Left sleeve | `Ctrl+7` – `Ctrl+9` | `⌘7` – `⌘9` |
| Toggle Right sleeve / Left & Right trousers | `Ctrl+Alt+0` / `Ctrl+Alt+−` / `Ctrl+Alt+=` | `⌘⌥0` / `⌘⌥−` / `⌘⌥=` |
| **App & Settings** | | |
| Open Settings | `Ctrl+,` | `⌘,` |
| Close window / Quit | `Ctrl+W` / `Ctrl+Q` | `⌘W` / `⌘Q` |

> [!TIP]
> On **macOS**, **Settings…** (`⌘,`) and **Keyboard shortcuts…** live in the **AE Skin 3D** system menu. On **Windows and Linux**, **Settings** sits directly in the menu bar between **Tools** and **Help**, and **Keyboard shortcuts…** is under **Edit**.

---

## Customization

- **Themes & accent color** (**Settings → Appearance**): Choose **Light**, **Dark**, or **Gray** (Discord-inspired charcoal surfaces and blue-violet accent). Override the accent with the color picker, or click **Default** (Gray) / **Neutral** (Light or Dark) to restore it.
- **Icon sets** (**Settings → Appearance**):
  - **Lucid** *(default)* pairs Lucide icons with custom Minecraft controls ([browse the custom Lucid icons](assets/icons/lucid)).
  - **Classic** uses the original MCSkin3D artwork for editing tools, view modes, and the four display controls (Raised outer layer, Minecraft lighting, Skin + Cape, and Official capes), outlined in Dark and Gray themes. Other controls use Lucid icons.
- **Languages** (**Settings → Appearance**): Select your interface language, or create and edit translation catalogs with **Tools → Language editor…**.
- **Interface scaling**: Adjust UI zoom anytime from the **View** menu or with `Ctrl`/`⌘` + `+`, `−`, and `0`.

---

## Build from source

Install [Blood 0.0.28](https://github.com/anomalyco/blood/releases/tag/v0.0.28), the version pinned in [package.blood](package.blood). The editor uses Blood UI for controls and SDL3 for windows and rendering. Text uses the macOS system font through Core Text on Mac and SDL3_ttf on Windows and Linux.

| Platform | Prerequisites |
| --- | --- |
| **Windows x64** | Visual Studio with *Desktop development with C++*, the Windows SDK, LLVM (including LLD and `llvm-rc`), CMake and Python 3.13. Run `python packaging/dependencies.py sdl` to build the static libraries. |
| **macOS 15+ on Apple Silicon** | Xcode Command Line Tools and Python 3.13. Run `python3 packaging/dependencies.py sdl` to prepare the arm64 libraries. |
| **Linux x64** | Clang, GTK 3, Wayland, SDL3 and SDL3_ttf development packages, and a supported system font such as DejaVu Sans. The [desktop action](.github/actions/build-desktop/action.yml) includes the Ubuntu 24.04 dependencies and installation steps for the pinned SDL builds. |

On Windows, run this script from the checkout root in PowerShell before the Blood commands. It selects the x64 SDK headers used by Blood UI for this shell.

```powershell
./tools/blood-ui-win.ps1
```

On all platforms, fetch the locked dependencies and initialize the workspace once. The first fetch includes the pinned AWS-LC archive for Blood’s HTTPS client. Run the checks and start the editor with an optional skin path.

```sh
blood pkg fetch
blood load .
blood --frozen check
blood --frozen test
blood --frozen run --release
blood --frozen run --release -- "/path/to/skin.png"
blood --frozen run --release -- "/path/to/scene.litematic"
```

After editing source, use `blood check`, `blood test` and `blood run --release` to pick up changes. Development builds use the checkout's `assets/` directory. Set `AE_SKIN_ASSETS` to the checkout root when running a standalone development binary elsewhere.

After editing GLSL in `assets/shaders/`, run `tools/compile-preview-shaders` with `glslc`, `spirv-val` and `spirv-cross` on your path. Commit the generated SPIR-V and Metal files alongside the source.

### Testing downloads

The [desktop workflow](.github/workflows/desktop.yml) builds each pull request for all three platforms. Windows tests launch the portable editor, check that WinSparkle loads from embedded resources, exercise its dialogs and signed download against a local feed, reject unsigned and wrong-publisher downloads and check replacement and relaunch on signed builds. macOS tests check the embedded framework and helpers, exercise signing and verification using an ephemeral test key, launch the installed editor with automatic checks off and check that Sparkle loaded. Signed builds also verify the Developer ID team, notarization and production update signatures. Before publishing, test an upgrade between two signed builds on a Mac, including Skip, manual recheck, unsaved edits, postponed restart and failed saves. The Linux tests extract the AppImage and use Xvfb to exercise first launch, editing and the viewport with Vulkan, OpenGL and SDL software rendering.

To repeat the Linux package tests on a machine with the [CI dependencies](.github/actions/build-desktop/action.yml), run the following from the checkout root.

```sh
mkdir -p target/release
blood build --release -o target/release/ae-skin-3d
bash packaging/package-appimage.sh target/release/ae-skin-3d dist/ae-skin-3d-linux-x86_64.AppImage
bash tests/linux_package.sh dist/ae-skin-3d-linux-x86_64.AppImage
```

To time orbiting, hovering and painting, run the viewport benchmark under X11 with Pillow, python-xlib and xdotool. It generates the two Litematica scenes in a temporary folder and waits for terrain to appear before timing. The larger scene contains 365,083 non-air blocks. Keep the display and graphics driver the same when comparing builds. To check the software fallback, set `SDL_RENDER_DRIVER=software`.

```sh
xvfb-run -a -s "-screen 0 1600x1000x24" python3 tests/viewport_perf.py target/release/ae-skin-3d \
  --scene plains meadow192 meadow320 --scenario orbit hover paint --rounds 3
```

For an app version bump, edit `version` in [package.blood](package.blood) and run `python3 packaging/build_info.py` to refresh the development defaults. Release tags must match that version with a leading `v`. CI stamps all three downloads with a single UTC build time and includes the same time in the rolling nightly release notes.

To upgrade Blood, change `toolchain` in [package.blood](package.blood) and update the compiler and Windows installer checksums in [packaging/dependencies.py](packaging/dependencies.py). Run `blood pkg update` with the new compiler, commit `package.lock` and repeat the frozen checks above.

---

## Release signing setup

The updater requires the [Apple Developer ID team](packaging/sign-macos.sh) and the [Azure Artifact Signing profile](src/storage/update_windows.blood) used by Furry LLC. The Windows check uses the [profile-specific EKU](https://learn.microsoft.com/en-us/azure/artifact-signing/concept-certificate-management) so routine certificate renewal keeps working. Before changing teams or profiles, ship a transition build signed by the existing publisher that accepts the new identity. Otherwise users will need to install the new version manually.

In the repository's [deployment environments](https://github.com/karilaa-dev/ae-skin-3d/settings/environments), restrict `windows` to branch `main` and tags matching `v[0-9]*`. Set `AZURE_CLIENT_ID`, `AZURE_TENANT_ID`, and `AZURE_SUBSCRIPTION_ID` there. Store Apple signing credentials in `macos-signing` and allow all branches and pull requests in `linux`. The [desktop workflow](.github/workflows/desktop.yml) defines the required variables and secrets.

### Update keys

Store one `SPARKLE_PRIVATE_KEY` secret in each GitHub environment. Use different Ed25519 seeds for `macos-signing` and `windows`. Each seed is 32 random bytes encoded in base64. Transfer it by private stdin and preserve the original in the signing credential store. A key change needs a transition plan for installed clients.

[The build](packaging/update-key.mjs) derives `SPARKLE_PUBLIC_KEY` in memory and passes it to later steps through the job environment. No public-key repository variable is required. The app embeds the verification key. Only key derivation and signing steps receive the private seed. Unsigned test builds use disposable keys.

### macOS updates

Keep the existing Apple signing and notarization credentials for team `2N5KR68546` and bundle ID `org.furryllc.aeskin3d`. [Sparkle 2.11.2](https://github.com/sparkle-project/Sparkle/releases/tag/2.11.2) checks updates against the derived `SUPublicEDKey`.

[Packaging](packaging/package.py) embeds the checksum-pinned framework, signs nested code before the app and staples both the app and DMG. [Sparkle signing](packaging/sparkle.py) checks the key pair, signs the stapled DMG and appcast via `sign_update` over stdin, and verifies both before upload. Missing or mismatched keys block publication. Pull requests use a disposable in-memory signing key and cannot install production updates.

Blood selects the GitHub release using the existing channel, skipped build and startup preferences. Sparkle’s independent scheduler is disabled. Tagged releases attach `appcast.xml`. The rolling nightly attaches a feed and DMG named for the published run, attempt and date, so clients only see a matching pair. The bundle and feed share a numeric build version derived from UTC seconds. The new Mac filename deliberately avoids recognition by the pre-Sparkle installer. Windows and Linux names stay unchanged.

### Windows signing

[WinSparkle 0.9.4](https://github.com/vslavik/winsparkle/releases/tag/v0.9.4) is checksum-pinned. The portable EXE embeds the x64 DLL, notices and public key. The editor loads the DLL from its private temporary resource directory. Blood selects the release and initiates one check. WinSparkle handles the dialog, download and Ed25519 verification. Its install callback passes the file to the portable helper after the editor has verified the digest and publisher and saved any changes.

After Azure signing and timestamping, [the Windows packaging step](packaging/winsparkle.py) signs the final EXE, verifies the signature and writes a separate `windows-appcast.xml` for tagged builds. Nightly feed and EXE names include the run, attempt and UTC date. Older clients can still install the same EXE. If an earlier release lacks a WinSparkle feed, open its GitHub release page to download manually. To test the bridge on Windows with Node.js installed, run `python tests/windows_updater.py` in the build shell.

For a new Windows signing identity, set `AZURE_CLIENT_ID` to the Entra application ID, `AZURE_SUBSCRIPTION_ID` to the signing subscription, and `RESOURCE_GROUP` to the signing account's resource group. Run these commands from the repository root with an Azure CLI account authorized to configure the application and role assignment.

```sh
az ad app federated-credential create --id "$AZURE_CLIENT_ID" \
  --parameters @packaging/windows-signing-credential.json
az role assignment create \
  --assignee-object-id "$(az ad sp show --id "$AZURE_CLIENT_ID" --query id -o tsv)" \
  --assignee-principal-type ServicePrincipal \
  --role 'Artifact Signing Certificate Profile Signer' \
  --scope "/subscriptions/$AZURE_SUBSCRIPTION_ID/resourceGroups/$RESOURCE_GROUP/providers/Microsoft.CodeSigning/codeSigningAccounts/furryllc-signing/certificateProfiles/furryllc-production"
```

---

## License and credits

AE Skin 3D is licensed under [GPL-3.0-or-later](LICENSE). Open **Help → Licenses and credits** in the app for the full license text, icon notices, and artwork credits.

[License](LICENSE) · [Credits](assets/CREDITS.txt)
