<p align="center">
  <img src="packaging/ae-skin-3d.png" width="80" height="80" alt="AE Skin 3D icon" />
</p>

<h1 align="center">AE Skin 3D</h1>

<p align="center">
  A fast, native desktop Minecraft skin editor for Windows, macOS, and Linux.<br />
  Built in Rust as a modern port of <a href="https://github.com/karilaa-dev/mcskin3d/tree/e4b5a3b59663ed9e8a4b17f7a18eea08c2d55dae">MCSkin3D</a>.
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

1. Download `ae-skin-3d-macos-aarch64.dmg` (or the nightly `.dmg`).
2. Open the disk image, drag **AE Skin 3D** into **Applications**, and eject the disk image.
3. Launch **AE Skin 3D** from **Applications**.

Release builds are signed with Furry LLC's Developer ID certificate and notarized by Apple.

> [!NOTE]
> If you previously installed a build using the former bundle ID (`org.mcskin3d.editor`), install the first signed release from the DMG in Finder. Its updater recognizes the current bundle ID (`org.furryllc.aeskin3d`).

### Linux (x64)

1. Download `ae-skin-3d-linux-x86_64.AppImage` (for a nightly, use its full downloaded filename).
2. Make it executable and launch it:

```sh
chmod +x ae-skin-3d-linux-x86_64.AppImage
./ae-skin-3d-linux-x86_64.AppImage
```

### Updating AE Skin 3D

AE Skin 3D can check for updates at startup or manually via **Help → Check for updates**.

Choose **Stable**, **Pre-release**, or **Nightly** under **Settings → Appearance → Update channel**. By default, the channel follows the build you installed. Stable and pre-release prompts show release notes when available. Nightly prompts show the new build number.

- **macOS** — Choose **Update and restart** to download and verify the update. A progress bar stays visible while the updater replaces the app in its current location and relaunches it. If the app is on a read-only disk image, install the updated DMG manually in Finder.
- **Windows** — Choose **Update and restart** to download and launch the new executable in the same folder as the running one. The updater moves the previous executable into the `old` subfolder.
- **Linux** — Open the release page from the update prompt, download the new AppImage, and make it executable as described above.

If the new build fails to start on macOS or Windows, the updater restores and relaunches the previous version.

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

---

## Using the editor

### Views and workspace layouts

The skin explorer and color picker sit on the left, while the main canvas lets you switch freely between **3D**, **2D texture**, **Hybrid**, and **First-person** views. Pixels, brushes, and undo history stay in sync across all views.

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

- **Primary & Secondary colors**: Click either the **Primary** or **Secondary** tile to edit it directly in the picker. Click the swap button between them (or press **S**) to swap the two colors. Drag the divider above the Color panel to resize it.
- **Color inputs**: Switch between **RGB** and **HSV** sliders, enter 6-digit RGB or 8-digit RGBA hex codes, and choose a **Square** or **Wheel** picker in **Settings → Canvas**.
- **Saved colors**: Click **Saved colors** to open a floating palette beside the picker.
  - Drag its upper-right grip to resize it, or click the lock icon to keep swatches visible while painting or switching skins.
  - Click **New palette** to create a named palette, then **Add primary** to save the current color.
  - Import or export palettes via **Edit → Import palette… / Export palette…** (supports MCSkin3D, GIMP, ACT, and ACO formats).

### Models, body parts, and capes

- **Models**: Open the model picker from **Skin** or the toolbar. **Alex**, **Steve**, and **Cape** appear first, followed by the **Minimal**, **Mobs**, and **Blocks** folders (the active model shows a checkmark on the right). Import Techne XML/TCN models with **Skin → Import custom model…**.
- **Visible parts**: Click the **Parts** icon to toggle body parts on the **Base** player silhouette or **Outer** iron-armor silhouette (other models list their named meshes). Click the lock inside the picker to keep it open while painting or switching tools.
- **3D layers, lighting & guides**:
  - **Settings → 3D skin layers** selects which outer parts render raised in 3D and how far they extend (visible at every zoom level).
  - **Settings → Lighting** adjusts Minecraft light level, whether lighting affects the sky and grass, and the light angle in first-person view. Texture sheets always show original pixel colors.
  - **Settings → Canvas** customizes background, grid, guide, and transparent-pixel checkerboard colors.
- **Skin + Cape & Official capes**:
  - Toggle **Skin + Cape** to preview and edit custom capes and elytra alongside a skin using separate document and edit-target selectors.
  - Open **Official capes** to browse 51 built-in read-only reference capes.
- **Unified history**: Undo and redo track strokes, texture resizes, and model changes in order across documents. Undoing a resize restores the original pixels; save to write the restored texture to disk.

### Skin explorer and tabs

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

Install [stable Rust](https://www.rust-lang.org/tools/install) and your platform's native build tools. A single workspace lockfile is shared by all four crates and the desktop application.

| Platform | Prerequisites |
| --- | --- |
| **Windows** | Visual Studio Build Tools (*Desktop development with C++* and the Windows SDK) with the MSVC Rust toolchain. |
| **macOS** | Xcode and its command-line tools, with Metal development support enabled. |
| **Linux** | A C/C++ compiler, `pkg-config`, `fontconfig`, X11/XCB, `xkbcommon`, Wayland, ALSA, OpenSSL dev libraries, and a Vulkan-capable driver. See [`.github/actions/build-desktop/action.yml`](.github/actions/build-desktop/action.yml) for the exact Ubuntu package list. |

Run the editor:

```sh
cargo run --locked --release
cargo run --locked --release -- "/path/to/skin.png"
```

Run the test suite:

```sh
cargo test --workspace --locked
# GPU viewport & picking tests (requires a graphics adapter):
cargo test --locked -p mcskin-renderer --test viewport -- --ignored
```

---

## Technical & maintainer notes

<details>
<summary>Local data, model tracking, and MCSkin3D compatibility</summary>

AE Skin 3D stores preferences and metadata in standard platform application-data directories:

- `settings.json` stores editor preferences.
- `library.sqlite3` tracks skin identities and assigned models.
- Configured skin folders are watched for filesystem changes and indexed on a background thread.

**Legacy MCSkin3D compatibility**: On first index or open, the editor reads MCSkin3D's `Model` and `ModelChecked` tags, including legacy chunks appended after the PNG `IEND` marker. On Windows it also reads the fork's local read-only model-choice cache while the original file path and revision are available. Assigning a model updates SQLite immediately without rewriting the file; saving writes a clean RGBA PNG. Existing skins with legacy tags can be imported unmodified.

**File identity & backups**: Within a filesystem, the database tracks skins by native file identity. Across filesystems, it matches using the original encoding and decoded pixel content (including dimensions). Two existing copies can have independent model assignments; if multiple missing, identical files had conflicting assignments, a newly discovered path may require choosing the model manually. To move your preferences and model assignments to another machine, back up `settings.json` and `library.sqlite3` alongside your skin folders.

</details>

<details>
<summary>Architecture, testing, and rendering verification</summary>

**Tech stack**:

- **UI**: GPUI Kit 0.12 on Zed's GPUI engine (pinned `gpui-pre` snapshot), supplying themed controls, inputs, and assets.
- **Rendering & imaging**: `wgpu`/WGSL and `glam` with nearest-neighbor atlas sampling; Rust `image` and `png` crates for texture I/O.
- **Networking**: `reqwest` on a dedicated Tokio runtime off the UI event loop.

**Test coverage**: Automated tests cover editor history, skin and cape workflows, legacy PNG/cache migration, model identity, filesystem operations, palette formats, native updater integrity and recovery, bundled reference assets, and wgpu framebuffer/picking rendering. Desktop integration checks exercise painting, saving, and undo in live GPUI windows on Linux (X11 and Wayland), including external rename tracking while open, and Windows x64 test executables and GPU checks have been verified under Wine.

**Rendering parity with MCSkin3D v2.1.0.0**: The fork's Windows v2.1.0.0 release (OpenTK under Wine) and the Rust renderer (Vulkan with Mesa lavapipe) produced identical RGB values for all 28,158 visible Steve pixels in the front-view reference frame (built-in Steve texture, default zoom, 930 × 575 viewport, sky-blue background, Minecraft lighting at 15, surroundings enabled, grass/ghosting/3D layers disabled, 100% resolution, helmet transparency). The leftmost 800 columns contain the entire model and exclude the orientation cube; the lit crop's SHA-256 over top-to-bottom RGB bytes is `155d11b59a2c8a4d22f70e08be83db202c109dd41bd110b2f337f0987e0e9b3a`. Exact matches were also verified with lighting disabled, after orbiting 130 px right and 48 px down (29,378 model pixels), in 930 × 591 first-person view (27,323 left-hand / 27,322 right-hand pixels), and on a striped test skin with 3D layers enabled (30,150 front / 31,366 orbited pixels). The ignored GPU viewport tests enforce the front, orbit, hand, and raised-layer crops. Other models and graphics drivers still need direct comparison.

</details>

<details>
<summary>CI pipelines, releases, and signing environment setup</summary>

**Builds & releases**:

- **Linux x64**: Built as an AppImage on GitHub's Ubuntu 24.04 runner with desktop editing tests executed against the packaged app.
- **Windows x64** builds run on GitHub's `windows-2025` runner. Nightlies and version-tag releases are signed via Azure Artifact Signing, and CI verifies the Authenticode signature and timestamp before publishing. Other builds produce an unsigned executable.
- **macOS ARM64** builds run on GitHub's `macos-26` runner and produce a DMG with an Applications shortcut. Pushes and manual runs sign and notarize the app and DMG immediately after the build passes. Pull requests produce ad-hoc-signed test builds. CI mounts the DMG, copies the app out, verifies its signature, and opens the editor window.
- **Rolling nightlies**: Each successful build of `main` updates the `nightly` release (e.g., `ae-skin-3d-windows-x86_64-nightly-83.2-2026-12-01.exe` encoding platform, run, attempt, and UTC date).
- **Versioned releases**: Pushing a tag matching the version in `Cargo.toml` publishes tested downloads and SHA-256 checksums (e.g., `v0.2.0-beta.1` as a pre-release, `v0.2.0` as a stable release).

**GitHub Actions environment setup** ([Repository environments](https://github.com/karilaa-dev/ae-skin-3d/settings/environments)):

| Environment | Configuration |
| --- | --- |
| `windows` | Set `AZURE_CLIENT_ID` (Entra application's client ID), `AZURE_TENANT_ID` (directory ID), and `AZURE_SUBSCRIPTION_ID` (subscription containing the signing account) as environment variables or secrets (variables take precedence). Under **Deployment branches and tags**, restrict to branch `main` and tag pattern `v[0-9]*`. |
| `macos-signing` | Uses the existing environment with its Apple signing and notarization credentials. |
| `linux` | Leave open to pull requests and branches so native builds and desktop tests can run (no credentials required). |

**Windows Azure Artifact Signing (OIDC)**:

In Microsoft Entra, add a federated credential under **Certificates & secrets → Federated credentials** using **Other issuer** ([GitHub OIDC subject formats](https://docs.github.com/en/actions/reference/security/oidc#immutable-subject-claims)):

| Field | Value |
| --- | --- |
| Issuer | `https://token.actions.githubusercontent.com` |
| Subject | `repo:karilaa-dev@27882744/ae-skin-3d@1478838641:environment:windows` |
| Audience | `api://AzureADTokenExchange` |

Grant the service principal signing access to `furryllc-production` using the **Object ID** from **Enterprise applications** ([Profile role assignment](https://learn.microsoft.com/en-us/azure/artifact-signing/tutorial-assign-roles)):

```sh
az role assignment create \
  --assignee-object-id '<service-principal-object-id>' \
  --assignee-principal-type ServicePrincipal \
  --role 'Artifact Signing Certificate Profile Signer' \
  --scope '/subscriptions/<subscription-id>/resourceGroups/<resource-group>/providers/Microsoft.CodeSigning/codeSigningAccounts/furryllc-signing/certificateProfiles/furryllc-production'
```

GitHub exchanges its OIDC token for a short-lived Azure credential while the signing key remains in Azure.

</details>

---

## License and credits

AE Skin 3D is licensed under [GPL-3.0-or-later](LICENSE). Open **Help → Licenses and credits** in the app for the full license text, icon notices, and artwork credits.

[License](LICENSE) · [Credits](assets/CREDITS.txt)
