# SnipRust

A fast, native Windows snipping and screen recording app built in Rust — a lightweight alternative to Windows 11 Snipping Tool with a custom dark interface.

SnipRust captures screenshots and video directly from your desktop with no browser or runtime required. It runs as a single `sniprust.exe`, and an optional installer adds Start Menu shortcuts, an uninstaller, and per-user or all-users installation.

## Features

### Capture
- **Rectangle** — drag to select a region.
- **Freeform** — lasso any shape; pixels outside the outline are made transparent.
- **Window** — hover to highlight a window, click to capture it.
- **Full screen** — captures every display at once (stitched across monitors).
- **Delay timer** — 0, 3, 5, or 10 seconds, with an on-screen countdown you can cancel.
- **After capture** — copy to clipboard, open in the annotation editor, and/or auto-save to PNG (configurable).

### Region video recording
- Record any screen region to **MP4 (H.264 + AAC)**.
- Mixes **microphone** and **system audio** (WASAPI loopback) into a single track.
- **Webcam overlay** - composite your webcam into the recording as a rounded, bordered picture-in-picture bubble. Choose any of the four corners and Small, Medium, or Large size in the **Capture options** popover on the home screen; if no camera is available or it is in use, the recording continues without the bubble and the HUD says why.
- Selectable frame rate: 24, 30, or 60 fps.
- Transparent recording HUD: dimmed area outside the region, red frame with corner brackets, live timer, microphone/speaker level indicators.
- Controls: **Pause / Resume**, **Stop** (saves the video), and **Cancel** (discards and deletes the partial file).
- An auto-hiding toast confirms when recording starts.

### Annotation editor
- Tools: **Pen**, **Highlighter**, **Eraser**, **Crop** (non-destructive), **Text**, and **Shapes** (arrow, rectangle, ellipse, line).
- Color palette (6 colors) and 3 stroke sizes.
- Snapshot-based **Undo / Redo**, zoom in/out/reset.
- **OCR text extraction** — click **OCR** (or press `Ctrl + Shift + O`) to read the text in the current snip (crop and annotations included) with the offline Windows OCR engine. The result appears in an editable, selectable panel with **Copy** / `Ctrl + C`; no network service or bundled model is needed.
- **Copy** to clipboard or **Save** as PNG. Rendering for preview, clipboard, and export uses the same `tiny-skia` pipeline, so the export matches what you see.

### Desktop integration
- **System tray** icon with a menu for every capture mode, opening the snips folder, and quitting.
- **Global hotkeys:**
  - `Win + Shift + S` — snip
  - `Ctrl + Alt + S` — snip
  - `Ctrl + Alt + R` — record
- **Recent snips gallery** on the home screen with thumbnails, dimensions, duration, and quick Edit / Copy / Open / Reveal actions, filterable by Screenshots or Recordings.

## Requirements

- Windows 10 or Windows 11 (x64).
- A stable Rust toolchain (built and tested with Rust 1.100).
- Windows Media Foundation H.264/AAC encoders (included with Windows) for video recording.
- For the webcam overlay: a webcam that delivers video through Media Foundation (any built-in or USB UVC webcam). The overlay is optional; recording still works without a camera.
- OCR uses Windows' built-in OCR engine, so it relies on the OCR language packs installed in Windows (normally present for your display language).

## Build

```powershell
cargo build --release
```

The executable is written to `target\release\sniprust.exe`.

For development:

```powershell
cargo run
```

The release profile uses thin LTO, symbol stripping, and `panic = "abort"` for a small binary.

`build.rs` embeds `assets/sniprust.ico` and version metadata into the executable. MSVC toolchains use `rc.exe` through the `winresource` crate; GNU toolchains use `windres` and a C preprocessor (`cpp` or `gcc` on `PATH`, or set `SNIPRUST_CPP` to the preprocessor executable). If resource embedding is unavailable the build still succeeds with a warning.

## Installer

The Inno Setup script at `installer\SnipRust.iss` packages the release build into `dist\SnipRust-Setup-0.1.0.exe`:

```powershell
cargo build --release
ISCC.exe installer\SnipRust.iss
```

`ISCC.exe` comes with [Inno Setup](https://jrsoftware.org/isinfo.php) 6.3+ / 7.x (for a per-user install on Windows: `%LOCALAPPDATA%\Programs\Inno Setup 7\ISCC.exe`).

The installer:

- Installs per-user by default (`%LOCALAPPDATA%\Programs\SnipRust`, no admin prompt) and lets administrators choose an all-users install.
- Creates a Start Menu shortcut, plus optional Desktop and "Start when I sign in" shortcuts (both off by default).
- Registers an uninstaller in **Settings > Apps** and closes a running SnipRust before replacing or removing files.
- Copies `README.md` alongside the executable. Your settings, saved snips, and recordings are left untouched on uninstall.

## Usage

Launch `sniprust.exe` to open the home screen. Pick a capture card, or use a tray-menu entry or global hotkey from anywhere.

### Overlay controls

| Mode | Action |
| --- | --- |
| Rectangle | Drag to select. `Enter` copies the selection, `Shift+Enter` saves it, drag the handles or move the selection to adjust. Double-click inside to copy. Right-click or `Esc` cancels. |
| Freeform | Draw around the area; release to finish. `Enter` copies, `Shift+Enter` saves. Right-click or `Esc` cancels. |
| Window | Move the pointer to highlight a window, click (or `Enter`) to capture it. `Esc` or right-click cancels. |
| Recording | Drag to choose the region; release to start recording. `Esc` cancels. |

### Editor shortcuts

| Shortcut | Action |
| --- | --- |
| `P` / `H` / `E` / `C` / `T` / `R` | Pen / Highlighter / Eraser / Crop / Text / Shapes |
| `Ctrl + Z` | Undo |
| `Ctrl + Y` or `Ctrl + Shift + Z` | Redo |
| `Ctrl + C` | Copy the snip to clipboard |
| `Ctrl + S` | Save PNG |
| `Ctrl + Shift + O` | Extract text with OCR |
| `Enter` | Commit text annotation |
| `Esc` | Cancel text annotation (while typing) |
| `Space` (hold) | Pan the zoomed canvas |

While the **Extracted text** OCR panel is open: click the text to select/edit it, `Ctrl + C` or **Copy text** copies all of the text, and `Esc`, the **X**, **Close**, or a click outside closes the panel.

### Where files go

| What | Location |
| --- | --- |
| Saved snips | `%USERPROFILE%\Pictures\SnipRust\Snip_<date>_<time>.png` |
| Recordings | `%USERPROFILE%\Videos\SnipRust\Recording_<date>_<time>.mp4` |
| Settings | `%APPDATA%\SnipRust\settings.ini` |
| Thumbnails & recording index | `%APPDATA%\SnipRust\thumbs\`, `%APPDATA%\SnipRust\recordings.ini` |

### Settings

`settings.ini` is updated whenever you change an option in the app:

| Key | Values | Default | Meaning |
| --- | --- | --- | --- |
| `delay` | 0, 3, 5, 10 | 3 | Capture countdown in seconds |
| `mic` | 0, 1 | 1 | Record microphone audio |
| `system_audio` | 0, 1 | 1 | Record system audio (loopback) |
| `webcam` | 0, 1 | 0 | Composite the webcam overlay into video recordings |
| `webcam_pos` | tl, tr, bl, br | bl | Corner of the recording for the webcam bubble |
| `webcam_size` | small, medium, large | medium | Webcam bubble size |
| `open_editor` | 0, 1 | 1 | Open captures in the annotation editor |
| `copy_after` | 0, 1 | 1 | Copy captures to the clipboard |
| `save_after` | 0, 1 | 0 | Save captures automatically |
| `last_mode` | rect, free, window, full | rect | Last used capture mode |
| `fps` | 24, 30, 60 | 30 | Recording frame rate |

## Tech stack

| Area | Crate / API |
| --- | --- |
| Windowing & immediate-mode UI | `eframe` / `egui` 0.31 (glow OpenGL backend, multi-viewport) |
| Screen capture | `xcap` 0.11 |
| Recording | GDI frame grab → NV12 → Media Foundation Sink Writer (H.264/AAC MP4); webcam via Media Foundation Source Reader composited before encoding; WASAPI loopback + microphone via `wasapi` |
| Annotation rendering & export | `tiny-skia`, `ab_glyph`, `image` |
| Clipboard | `arboard` |
| OCR | Offline Windows OCR (`Windows.Media.Ocr` via the `windows` crate) |
| Tray icon & global hotkeys | `tray-icon`, `global-hotkey` |
| Windows integration | `windows` crate (DWM, GDI, Shell, Media Foundation, WinRT OCR, HiDPI) |

The UI is custom-painted with egui's painter; there are no web views or external UI assets at runtime. Fonts are Segoe UI / Consolas from the system.

## Project structure

```
build.rs       Windows resource script: embeds the app icon and version metadata
assets/        Application icon (generated from the procedural in-app logo)
installer/     Inno Setup script for the Windows installer
src/
  main.rs      App controller: phases (countdown, overlay, editor, recording), tray, hotkeys, shutdown
  platform.rs  Win32 helpers: window styling, positioning, transparency, DWM blur-behind HUD windows
  home.rs      Home screen: capture cards, options popovers, gallery, toasts
  overlay.rs   Full-screen capture overlay: region, freeform, and window pickers
  editor.rs    Annotation editor: tools, canvas, toolbar, palette, zoom, OCR panel
  ocr.rs       Offline OCR via Windows.Media.Ocr (image prep, recognition, text copy)
  export.rs    Annotation model and tiny-skia renderer (preview, clipboard, PNG)
  recorder.rs  Recording pipeline: GDI capture, WASAPI audio mixing, Media Foundation MP4 writer
  webcam.rs    Webcam capture via Media Foundation and rounded overlay compositor
  hud.rs       Recording HUD: region frame, control bar, toast
  capture.rs   Monitor discovery, cropping, freeform masking, clipboard, full-screen capture
  gallery.rs   Snip/recording scanning, thumbnails, metadata, recordings index
  config.rs    Settings and path management
  theme.rs     Colors, fonts, spacing, background texture
  widgets.rs   Reusable painted widgets (titlebar, gradients, glows, keyboard chips)
  icons.rs     Vector icon painter
  icon_data.rs Icon path data
```

## Known limitations

- The webcam overlay applies to video recordings, not screenshots, and uses the first webcam that opens. Recordings keep running (without the bubble) if the camera is missing, busy, or disconnects mid-recording.
- Video recording captures the monitor under the pointer at the moment recording starts.
- OCR relies on the Windows OCR language packs; if none are installed the OCR panel shows a message instead of text.
- Global hotkeys that are already claimed by another application are reported in the shortcut tooltip on the home screen.
- Release binaries are currently unsigned, so Windows SmartScreen may show a warning.

## Roadmap

Planned improvements for upcoming releases:

### Capture flow and Home UI

- [ ] **Card selection + New snip** - clicking a capture card selects the mode (saved as `last_mode`) instead of starting immediately. Add a primary **New snip** button, `Enter`/`Space` on Home, double-click or number keys (`1`-`4`) to start immediately, and keep global hotkeys instant using the selected mode.
- [ ] **Capture options and Save As** - group `open_editor`, `copy_after`, and `save_after` under a clearer "After capture" label, add a **Save As...** path in the editor, and decide whether to add an explicit "Always save to Pictures\SnipRust" toggle alongside the current copy-first default.
- [ ] **Button and hit-area polish** - make the `1`-`4` card badges interactive, unify hand-computed hit rectangles with the painted controls so hover/press states stay aligned, and consider custom titlebar snap-layout hints.

### Themes

- [ ] **Dark / Light / System themes** - replace compile-time theme constants with runtime palettes, add a light background texture, verify contrast across Home/Editor (cards, gallery, toolbar, toggles, toasts), read `AppsUseLightTheme` for System, and keep overlays and the recording HUD dark/neutral.

### Default screenshot tool

- [ ] **Opt-in Print Screen and screen-snip handler** - add an explicit Settings toggle with clear consent and a one-click **Restore Snipping Tool** action. Register SnipRust for Print Screen via a low-level keyboard hook when Windows leaves the key free, and register `ms-screenclip:` / `ms-screencast:` handlers under `HKCU\Software\Classes`. Write only HKCU, never enable silently, and document that Windows feature updates may reset the setting.

### Capture reliability and webcam

- [ ] **Webcam recording validation** - verify the overlay end-to-end in recorded MP4 files and posters.
- [ ] **Webcam device picker and mirroring** - currently uses the first available camera without mirroring; add device selection and a mirror option.
- [ ] **Capture compatibility** - detect protected/black captures and report them clearly; evaluate a Windows Graphics Capture (WGC) backend without bypassing DRM.

### Release and trust

- [ ] **Code signing** - choose a signing provider and sign release binaries to remove SmartScreen warnings.
- [ ] **Project license** - add a `LICENSE` file.
