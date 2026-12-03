# AE Skin 3D

A Minecraft skin editor for desktop and web, ported from [karilaa-dev/mcskin3d at e4b5a3b](https://github.com/karilaa-dev/mcskin3d/tree/e4b5a3b59663ed9e8a4b17f7a18eea08c2d55dae). The skin explorer and color picker sit on the left. The workspace offers 3D, texture, hybrid and first-person views.

## Browser version

The website runs the desktop GPUI editor and opens Steve on first launch. Use **File → Open PNG…** to reopen a skin in your browser library or **Import skins…** to add PNGs from your device. The explorer’s **Download player skin** button and **File → Import Minecraft player…** fetch a skin by username. The web version looks up the player through PlayerDB and downloads the PNG from Minecraft’s texture server.

**Save** keeps the skin and its model choice in this browser. **Download skin** in the document toolbar or File menu exports the current PNG, including unsaved edits. Clearing site data removes the browser library.

The browser library uses virtual folders in local storage and imports skins from the earlier IndexedDB library on first launch. Desktop folder selection, file-manager commands and executable updates are hidden in the browser. **Edit → Settings…** opens the editor's usual preferences. GPUI draws the interface with WebGPU or WebGL2, and a software renderer draws the 3D viewport using the shared models, camera and picking code.

To build and serve the static website locally, install stable Rust and run these commands from the repository root. The wasm-bindgen CLI version must match `Cargo.lock`.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
bash packaging/build-web.sh
python3 -m http.server --directory target/web 3000
```

Open [localhost:3000](http://localhost:3000). To deploy, upload the contents of `target/web/` to a static host that serves `.wasm` as `application/wasm`. The site can run at the domain root or under a subdirectory. Pass an output directory to the build script to use a different website root.

## Build and run

Install stable Rust and your platform's native build tools. The lockfile is shared by all four workspace crates and the desktop application.

| Platform | Build tools |
| --- | --- |
| Windows | Visual Studio Build Tools with Desktop development with C++ and the Windows SDK. Use the MSVC Rust toolchain. |
| macOS | Xcode and its command-line tools. Enable Metal development support for your Xcode version. |
| Linux | A C/C++ compiler, pkg-config, fontconfig, X11/XCB, xkbcommon, Wayland, ALSA, SSL development libraries and a Vulkan-capable display driver. The CI workflow lists Ubuntu packages. |

```sh
cargo run --locked --release
cargo run --locked --release -- "/path/to/skin.png"
```

On first launch, click **Add folders…** and select one or more skin folders. Click it again to add folders from another location, then click **Next**. Empty folders work too. On the second page, choose an editor layout and click **Open editor**. On subsequent launches the app opens directly in the editor with your saved folders. **Settings → Library** lets you manage them later. **Import MCSkin3D installation** imports compatible preferences, models, palettes and libraries from a portable C# installation.

**Installing on Apple Silicon.** Open `ae-skin-3d-macos-aarch64.dmg`, drag **AE Skin 3D** onto **Applications** in the disk image, then eject it. Launch AE Skin 3D from Applications. Release builds use Furry LLC’s Developer ID signature and include Apple notarization tickets for the app and disk image. If you installed a version with the former bundle ID (`org.mcskin3d.editor`), install the first signed release from the DMG in Finder. Its updater recognizes the new bundle ID (`org.furryllc.aeskin3d`).

**Installing on Windows.** Download and open the Windows x64 executable.

**Installing on Linux x64.** Download `ae-skin-3d-linux-x86_64.AppImage`, run `chmod +x ae-skin-3d-linux-x86_64.AppImage`, then launch it with `./ae-skin-3d-linux-x86_64.AppImage`. For a nightly, use its full downloaded filename in both commands. If you use the older standalone executable, download the first AppImage from the release page. Keep it in a writable directory for future in-app updates.

## Editing

- The editor has two layouts. **Settings → Appearance → Editor layout** switches between them. **Toolbars**, the default, has a toolbar and an options bar above the canvas. In a narrow window, the toolbar folds its display toggles into a **⋯** menu and then the view modes into a dropdown. The paint tools stay visible. The options bar shows the selected tool's settings on the left. The model, parts and lighting stay on the right, and lighting folds into a popover when space runs out. Reset camera and Copy screenshot are in the corner of the 3D view. **Floating canvas** insets the canvas and puts its controls over it. The model and parts are top left, the view modes top center, and the display toggles on the right edge. The tools and the selected tool's settings sit at the bottom. Save and history move to the tab row.
- Choose **Pencil** or press **P** to paint on the 3D model or texture sheet. The editor shares pixels, brush settings and history between the views. **C** selects the camera. The orientation cube snaps the camera to a face.
- Use the RGB/HSV controls, square or wheel picker, hex field, or palette to select colors. **S** swaps the primary and secondary colors. The palette importer reads MCSkin3D, GIMP, ACT and ACO files.
- **Skin + Cape** has separate document and edit-target selectors. Custom capes and elytra support editing. The **Official capes** gallery contains the 51 read-only reference textures from the fork. Undo and redo follow the order of strokes, resizes, and model changes across documents. Undoing a resize restores the original pixels. Save to write the restored texture to disk.
- Open the model picker from **Skin** or the toolbar. Alex, Steve and Cape appear first, followed by the Minimal, Mobs and Blocks folders. The current model has a checkmark on the right in the editor picker. **Skin → Import custom model…** accepts Techne XML/TCN. The **Parts** toolbar icon opens a compact picker over the canvas. Click a region on the **Base** or **Outer** figure to show or hide it. Other models list their named meshes. Click the lock inside the picker to keep it open while painting or switching tools.
- **Settings → 3D skin layers** controls which outer parts have raised pixels and how far they extend. Raised geometry stays visible at every zoom level. **Settings → Lighting** controls brightness, whether it affects the sky and grass, and the light angle in first-person view. Texture sheets show the original pixel colors.
- Type a value beside a slider and press **Enter** to apply it. Double-click the slider track or thumb to restore its default.
- Press **Ctrl** (Windows/Linux) or **⌘** (macOS) with **+** or **=** to enlarge the interface, **−** to shrink it, or **0** to restore 100%. These commands are also in **View**. The right sleeve and left/right trouser-layer shortcuts now use **Ctrl+Alt** or **⌘⌥** with **0**, **−**, and **=**, respectively.
- Explorer filtering keeps matching ancestors visible. Drop PNGs from a file manager to import them. Drag within the library to move a skin, or hold Ctrl (Option on macOS) to copy it. Holding a dragged skin over a folder expands it. The editor keeps pending edits and history through moves.
- Choose a light or dark theme, accent color, and icon set under **Settings → Appearance**. Choose **Neutral** to restore the default gray accent. The default **Lucid** set pairs stock Lucide tools with custom Minecraft icons. **Classic** uses the fork’s original artwork. [Compare the custom icons](docs/screenshots/icon-set-sheet.png).
- Choose the editor language under **Settings → Appearance**. **Tools → Language editor…** opens the companion catalog editor.
- On macOS, the system menu bar contains **AE Skin 3D → Settings…** (⌘,) and **Keyboard shortcuts…**. ⌘W closes the current window and ⌘Q quits the app. On Windows and Linux, Settings and Keyboard shortcuts are under **Edit** in the app window.

## Model choices and local data

The editor uses platform application-data directories. Preferences are stored in `settings.json`, and `library.sqlite3` records skin identities and model choices. The library watches its roots for filesystem changes and indexes PNGs on a background thread.

The first index or open reads the fork's `Model` and `ModelChecked` tags, including legacy chunks after the PNG end marker. On Windows it also checks the fork's local read-only model-choice cache while the original file path and revision are available. Assigning a model updates SQLite immediately. A normal PNG save writes the edited RGBA texture. A skin still carrying old tags can be imported without modification.

Within a filesystem, the database uses native file identity. For moves across filesystems, it also considers the original encoding and decoded pixel content, including dimensions. Two existing copies can have independent model choices. If several missing, identical files had conflicting assignments, the new path can require a manual selection. To transfer preferences to another machine, back up the database along with your skins.

## Verification

After building the website, run `python3 tests/web/browser.py` with Python Playwright, Pillow and Chromium installed. It opens the site under a URL prefix, imports a PNG, edits it, downloads it and checks saved pixels after reload.

```sh
cargo test --workspace --locked
cargo test --locked -p mcskin-renderer --test viewport -- --ignored
```

The second command needs a graphics adapter. It renders through wgpu and checks framebuffer pixels and picking. Tests cover editor history, skin and cape workflows, legacy PNG/cache migration, model identity, filesystem operations, palette formats, native updater integrity and recovery, and the fork's bundled reference assets.

Desktop checks on Linux exercised painting, saving and undo in real GPUI windows on X11 and Wayland. An X11 check renamed an open PNG outside the editor and confirmed that the next save used its new path and retained its Alex assignment. The Windows x64 test executables and GPU checks have also run under Wine.

The fork’s Windows v2.1.0.0 release (OpenTK under Wine) and the Rust renderer (Vulkan with Mesa lavapipe) produced identical RGB values for all 28,158 visible Steve pixels in one reference frame. To reproduce it, use the built-in Steve texture, front view at the default zoom, a 930 × 575 viewport and the sky-blue background. Set Minecraft lighting to 15, enable surroundings, disable grass, ghosting and 3D layers, and select 100% resolution and helmet transparency. The leftmost 800 columns contain the entire model and exclude the orientation widget. The model also matched exactly with lighting disabled. The SHA-256 of the lit crop over top-to-bottom RGB bytes is `155d11b59a2c8a4d22f70e08be83db202c109dd41bd110b2f337f0987e0e9b3a`. Orbiting 130 pixels right and 48 pixels down with the camera tool produced another exact match across all 29,378 visible model pixels. At 930 × 591, first-person Steve matched all 27,323 visible pixels on the left hand and 27,322 on the right. A striped test skin with 3D layers enabled matched the original across 30,150 model pixels from the front and 31,366 after the same camera drag. The GPU tests include the front, orbit, hand and raised-layer crops. Other models and graphics drivers still need direct comparison.

## Implementation and releases

- GPUI Kit 0.12 uses its default Zed GPUI engine, the pinned `gpui-pre` snapshot. Kit supplies themed controls, inputs and assets.
- The viewport uses wgpu/WGSL, glam and nearest-neighbor atlas sampling. Image processing uses the Rust image and PNG libraries. Networking uses reqwest on a Tokio runtime off the event loop.
- GitHub Actions builds the Linux x64 AppImage on GitHub's standard Ubuntu 24.04 runner and runs the desktop editing tests against the packaged app. Windows x64 and macOS ARM64 build on 8-vCPU Avrea runners. Azure Artifact Signing signs the tested Windows executable for nightlies and version-tag releases. CI verifies its Authenticode signature and timestamp before publishing. Other Windows builds produce an unsigned executable.
- The macOS disk image contains the app and an Applications shortcut. On pushes and manual runs, signing and notarization start as soon as the macOS build passes. Pull requests produce an ad-hoc-signed test build. CI mounts the image, copies the app off the disk, verifies its signature and opens its editor window.
- Each successful build of `main` updates the rolling nightly release. A download such as `ae-skin-3d-windows-x86_64-nightly-83.2-2026-12-01.exe` identifies the platform, build and attempt, and ends with the UTC build date. Older installations that show **Open release page** can use that link to install the current nightly once and resume in-app updates. [Download the nightly build](https://github.com/karilaa-dev/ae-skin-3d/releases/tag/nightly).
- A release tag that matches the version in `Cargo.toml` publishes the tested downloads and SHA-256 checksums to GitHub Releases. For example, `v0.2.0-beta.1` publishes a pre-release and `v0.2.0` publishes a stable release.
- **Settings → Appearance → Update channel** controls startup and manual update checks. **Stable** checks for stable releases, **Pre-release** checks for non-nightly pre-releases, and **Nightly** checks for newer nightly builds. The channel follows the installed build until you explicitly choose one. **Update and restart** verifies the download and replaces the executable or writable macOS app. An early startup failure restores the previous installation. On macOS, read-only installations can save the DMG for installation in Finder.

### Release environment setup

The workflow uses three environments under **Settings → Environments**. [Repository environments](https://github.com/karilaa-dev/ae-skin-3d/settings/environments)

| Environment | Configuration |
| --- | --- |
| `windows` | Set `AZURE_CLIENT_ID` (Entra application's client ID), `AZURE_TENANT_ID` (directory ID) and `AZURE_SUBSCRIPTION_ID` (subscription containing the signing account). Each ID can be an environment variable or secret. Variables take precedence. Under **Deployment branches and tags**, select branch `main` and tag pattern `v[0-9]*`. |
| `macos-signing` | The macOS signing job uses the existing environment and its Apple credentials. |
| `linux` | Leave this environment open to pull requests and branches so the native build and desktop tests can run. It requires no credentials. |

For Windows, create or select a Microsoft Entra app registration. Under **Certificates & secrets → Federated credentials**, add a credential with the following values. Choose **Other issuer** to enter the exact subject for this repository. [GitHub OIDC subject formats](https://docs.github.com/en/actions/reference/security/oidc#immutable-subject-claims)

| Field | Value |
| --- | --- |
| Issuer | `https://token.actions.githubusercontent.com` |
| Subject | `repo:karilaa-dev@27882744/ae-skin-3d@1478838641:environment:windows` |
| Audience | `api://AzureADTokenExchange` |

Grant the app's service principal signing access to `furryllc-production` with the Azure CLI. Use the **Object ID** from **Enterprise applications** for the role assignment. [Profile role assignment](https://learn.microsoft.com/en-us/azure/artifact-signing/tutorial-assign-roles)

```sh
az role assignment create \
  --assignee-object-id '<service-principal-object-id>' \
  --assignee-principal-type ServicePrincipal \
  --role 'Artifact Signing Certificate Profile Signer' \
  --scope '/subscriptions/<subscription-id>/resourceGroups/<resource-group>/providers/Microsoft.CodeSigning/codeSigningAccounts/furryllc-signing/certificateProfiles/furryllc-production'
```

GitHub exchanges its OIDC token for a short-lived Azure credential. The signing key stays in Azure.

AE Skin 3D is distributed under GPL-3.0-or-later. **Help → Licenses and credits** includes the license text, icon notices and artwork credits. [License](LICENSE) · [Credits](assets/CREDITS.txt)
