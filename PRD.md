# Glintshot — Product Requirements Document

> **Status:** Draft v1.0 · **Date:** 2026-12-10 · **Owner:** Kemal
> **Audience:** This document is written to be consumed by Claude Code (and human contributors) as the single source of truth for building Glintshot. Where something is decided, it is stated as a requirement (MUST / SHOULD / MAY). Where something is still open, it is listed in [§17 Open Questions](#17-open-questions) — do not silently decide those; leave a `TODO(open-question-N)` and continue.

---

## 0. TL;DR

Glintshot is a **free, open-source, local-only desktop utility** that combines:

1. **Screenshot capture + instant annotation** (iScreenshooter / Flameshot / CleanShot-style): hotkey → freeze screen → select region → draw on it right there → copy / save / pin / edit.
2. **Clipboard history manager** (Kopi / Maccy / CopyQ-style): hotkey → a shelf slides up from the bottom of the screen showing everything you copied (text, images, links, files, colors, code) → search → paste.

The two modules share one background process, one tray/menu-bar icon, one settings window, one design language. Screenshots automatically land in clipboard history; any image in clipboard history can be opened in the annotation editor.

- **Platforms (v1):** macOS and Windows. **Linux is explicitly deferred** (architecture must keep it addable).
- **Stack:** Tauri 2 + Rust core + Vue 3 / TypeScript frontend + Konva.js for the annotation canvas + SQLite for clipboard history.
- **No accounts, no sign-up, no email, no telemetry, no cloud.** Everything stays on the user's machine.

---

## 1. Product Vision & Principles

| Principle | What it means in practice |
|---|---|
| **Instant** | Hotkey-to-visible overlay must feel immediate (< 150 ms target). Never block the UI thread. |
| **Keyboard-first** | Every action reachable by keyboard. Mouse is optional. |
| **Private by default** | No network except the signed auto-updater. No telemetry. No account. Clipboard content never leaves the machine and never appears in logs. |
| **Lightweight** | Runs all day in the background. Low idle RAM/CPU. Small installer. |
| **Open source & contributor-friendly** | Clean module boundaries, translations as plain JSON files, good docs, CI on both platforms. |
| **No surprises** | Respect password managers, respect OS privacy markers, ask for permissions with clear explanations. |

### 1.1 Goals (v1)
- Replace the user's current separate screenshot tool and clipboard manager with one app.
- Ship macOS first, Windows second, with feature parity by v1.0.
- Be a credible open-source project (good README, CONTRIBUTING, CI, signed releases).

### 1.2 Non-Goals (v1)
- Linux support (deferred; see §15).
- Accounts, sync, cloud upload, sharing links, team features.
- Screen **video** recording / GIF recording.
- Scrolling (long) screenshots.
- Any monetization, paywall, license keys.
- Mobile apps.

---

## 2. Name, Branding & Visual Language

- **Name:** `Glintshot` (checked: no conflicting app/package found at time of writing). Lowercase identifier: `glintshot`.
- **Bundle IDs:** macOS `app.glintshot.Glintshot` (TBD if a domain is acquired), Windows AppUserModelID `Glintshot.Glintshot`.
- **Logo mark:** a four-point sparkle / glint (SVG path used in design: `M12 2 L14 10 L22 12 L14 14 L12 22 L10 14 L2 12 L10 10 Z`).
- **Visual style (from design):**
  - Dark UI by default (follow OS light/dark in a later version; v1 MAY ship dark-only).
  - Accent: **`#F2B544`** (warm gold). Text on accent: `#16171B`.
  - Surfaces: `#1B1C21` (chrome/sidebars), `#1F2026` (panels), `#2C2E36` (controls), `#33353D` (selected/hover), borders `#3A3C44` / `#2E3038`.
  - Text: primary `#ECECEF`, secondary `#B8B9C0`/`#C9CAD0`, muted `#9A9BA3`.
  - Annotation palette: gold `#F2B544`, red `#FF5A5F`, blue `#4C9AFF`, green `#3DD68C`, black `#111214` + custom color picker.
  - Font: Inter (UI), JetBrains Mono (code/hex/monospace). Bundle fonts locally — **no Google Fonts network requests at runtime**.
  - Icons: stroke SVG icons (1.8px stroke, 24px grid). No emoji in UI.
  - Minimum hit target 36–44 px; visible focus rings; WCAG AA contrast.

---

## 3. Design Reference

**Design canvas (Claude artifact):** https://claude.ai/artifact/Lj4HPQAvqDBaiTNePAj8zv

> ⚠️ The link is private to the owner unless shared. If Claude Code cannot open it, rely on the textual screen specs in §7 and §8 — they are written to be complete on their own.

| # | Artboard | Direct link |
|---|---|---|
| 1 | Menu bar / tray menu | https://claude.ai/artifact/Lj4HPQAvqDBaiTNePAj8zv#artboard-Main |
| 2 | Region selection + inline annotation toolbar | https://claude.ai/artifact/Lj4HPQAvqDBaiTNePAj8zv#artboard-Capture |
| 3 | Post-capture quick actions card | https://claude.ai/artifact/Lj4HPQAvqDBaiTNePAj8zv#artboard-QuickActions |
| 4 | Editor window | https://claude.ai/artifact/Lj4HPQAvqDBaiTNePAj8zv#artboard-Editor |
| 5 | Settings — General | https://claude.ai/artifact/Lj4HPQAvqDBaiTNePAj8zv#artboard-Preferences |
| 6 | Settings — Shortcuts | https://claude.ai/artifact/Lj4HPQAvqDBaiTNePAj8zv#artboard-Shortcuts |
| 7 | Settings — Editor | https://claude.ai/artifact/Lj4HPQAvqDBaiTNePAj8zv#artboard-EditorSettings |
| 8 | Settings — About | https://claude.ai/artifact/Lj4HPQAvqDBaiTNePAj8zv#artboard-About |
| 9 | Clipboard history shelf | https://claude.ai/artifact/Lj4HPQAvqDBaiTNePAj8zv#artboard-Clipboard |
| 10 | Clipboard item preview | https://claude.ai/artifact/Lj4HPQAvqDBaiTNePAj8zv#artboard-ClipboardPreview |
| 11 | Settings — Clipboard | https://claude.ai/artifact/Lj4HPQAvqDBaiTNePAj8zv#artboard-ClipboardSettings |
| 12 | Clipboard history docked to the right (vertical layout) | https://claude.ai/artifact/Lj4HPQAvqDBaiTNePAj8zv#artboard-ClipboardSide |

Note: the "Hesap ayarları / E-posta" form visible inside the Editor artboard is **sample screenshot content being annotated**, not a Glintshot feature. Glintshot has no account or email anywhere.

Design copy is in Turkish; the shipped app MUST be fully localized (English is the fallback/source language, see §10).

---

## 4. Target Platforms

| Platform | v1 support | Minimum version | Notes |
|---|---|---|---|
| macOS (Apple silicon only) | ✅ Primary | macOS 13 Ventura | `aarch64-apple-darwin` build, no Intel and no universal build. ScreenCaptureKit-capable OS. |
| Windows 10/11 x64 | ✅ | Windows 10 21H2 | WebView2 runtime (bootstrapper in installer). |
| Windows on ARM64 | SHOULD | Windows 11 | Build if CI cost is low. |
| Linux (X11/Wayland) | ❌ Deferred | — | Keep platform code isolated so Linux = new module. |

---

## 5. Tech Stack

### 5.1 Decision summary

**Chosen:** Tauri 2 + Rust + Vue 3 (TypeScript) + Konva.js.

Rationale (cost & fit, not familiarity):
- The most expensive part of this product is the **annotation editor** (shapes, selection, transform handles, undo/redo, text editing, mosaic, export). Mature web canvas libraries (Konva) make this dramatically cheaper than writing it in Qt/C++ or a pure-Rust GUI.
- Tauri gives a small, low-RAM background app (vs Electron), Rust for native/perf-critical work, and official plugins for tray, global shortcuts, clipboard, autostart, updater.
- Alternatives considered: Qt/C++ (proven by Flameshot, but much higher dev cost), pure Rust GUI (egui/iced/Slint — editor from scratch), Electron (too heavy for an always-on utility), Flutter desktop (weak capture/hotkey ecosystem), native per-OS (3× cost).

### 5.2 Rust side

| Concern | Choice | Notes |
|---|---|---|
| App framework | `tauri` 2.x (latest stable) | Use capabilities/ACL; see §12. |
| Screen capture | `xcap` (0.9.x) | Monitor + window capture on macOS & Windows. Wrap behind a `Capturer` trait so it can be swapped for direct ScreenCaptureKit / Windows.Graphics.Capture if needed. |
| Image ops | `image`, optionally `fast_image_resize` | Crop, encode PNG/JPEG/WebP, thumbnails. |
| Clipboard read/write | `tauri-plugin-clipboard-manager` + native code | Images, text, HTML/RTF, file lists. |
| Clipboard **monitoring** | Native per platform | macOS: poll `NSPasteboard.changeCount` (cheap; 250 ms) via `objc2-app-kit`. Windows: `AddClipboardFormatListener` + `WM_CLIPBOARDUPDATE` via `windows` crate. |
| Global hotkeys | `tauri-plugin-global-shortcut` | Must surface registration failures (conflicts). |
| Storage (history) | `rusqlite` (bundled SQLite) + FTS5 | Single DB file in app data dir. |
| Settings | `tauri-plugin-store` (JSON) | Versioned schema + migrations. |
| Autostart | `tauri-plugin-autostart` | |
| Updates | `tauri-plugin-updater` | Signed updates from GitHub Releases. |
| Single instance | `tauri-plugin-single-instance` | Second launch focuses existing instance / forwards CLI args. |
| OS info / locale | `sys-locale` (+ `tauri-plugin-os` if needed) | System language detection. |
| Dialogs / FS | `tauri-plugin-dialog`, `tauri-plugin-fs` (scoped) | Save-as, choose folder. |
| OCR | macOS: Apple Vision (`VNRecognizeTextRequest`) via `objc2` bindings. Windows: `Windows.Media.Ocr` via `windows` crate. | On-device only. Behind an `OcrEngine` trait. |
| Synthetic paste | macOS: `CGEvent` ⌘V (requires Accessibility permission). Windows: `SendInput` Ctrl+V. | Used to paste into previously focused app. |
| Logging | `tracing` + rolling file appender | **Never log clipboard/screenshot content.** |
| Errors | `thiserror` (libs), `anyhow` (app edges) | |

### 5.3 Frontend

| Concern | Choice |
|---|---|
| Framework | Vue 3 + `<script setup>` + TypeScript (strict) |
| Build | Vite |
| State | Pinia |
| i18n | `vue-i18n` (JSON message files) |
| Canvas | Konva.js via `vue-konva` |
| Styling | Plain CSS with design tokens as CSS custom properties (no heavy UI kit) |
| Tests | Vitest (+ @vue/test-utils) |
| Lint/format | ESLint + Prettier |

Package manager: **pnpm**. Rust toolchain: stable, pinned via `rust-toolchain.toml`.

### 5.4 Tooling & CI
- GitHub Actions matrix: `macos-latest` (`aarch64-apple-darwin`), `windows-latest` (x64).
- `tauri-apps/tauri-action` for build + release artifacts.
- `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`, `cargo deny check`, `cargo audit`, `pnpm lint`, `pnpm typecheck`, `pnpm test`.
- Conventional Commits + `release-please` for changelog and versioning.
- Dependabot for Cargo, npm, GitHub Actions.

---

## 6. Architecture

### 6.1 Repository layout

```
glintshot/
├── Cargo.toml                      # workspace
├── rust-toolchain.toml
├── crates/
│   ├── glintshot-core/             # pure logic, no Tauri dependency, heavily unit-tested
│   │   ├── geometry.rs             # rects, monitor layouts, DPI scaling, coordinate transforms
│   │   ├── capture/                # Capturer trait + platform impls (macos.rs, windows.rs)
│   │   ├── image_ops.rs            # crop, encode, thumbnails, mosaic/pixelate helpers
│   │   ├── clipboard/              # ClipboardItem model, classifier, dedup hashing
│   │   ├── sensitive.rs            # card (Luhn), IBAN (mod-97), API key/token detectors
│   │   ├── store/                  # SQLite schema, migrations, queries, FTS
│   │   ├── ocr/                    # OcrEngine trait + platform impls
│   │   ├── filename.rs             # filename pattern rendering + sanitization
│   │   └── settings.rs             # typed settings + defaults + migrations
│   └── glintshot-platform/         # (optional split) OS glue: clipboard watcher, paste injection, permissions, frontmost app
├── src-tauri/
│   ├── src/
│   │   ├── main.rs
│   │   ├── commands/               # #[tauri::command] handlers (thin; delegate to core)
│   │   ├── windows.rs              # window lifecycle: overlays, shelf, editor, settings, pins, quick card
│   │   ├── hotkeys.rs
│   │   ├── tray.rs
│   │   ├── protocol.rs             # custom URI scheme serving frames/thumbnails from memory/disk
│   │   └── updater.rs
│   ├── capabilities/               # Tauri ACL per window
│   └── tauri.conf.json
├── src/                            # Vue app (multi-entry: one entry per window type)
│   ├── windows/
│   │   ├── overlay/                # region select + inline annotation
│   │   ├── quick-card/
│   │   ├── editor/
│   │   ├── shelf/                  # clipboard history
│   │   ├── preview/
│   │   ├── pin/
│   │   └── settings/
│   ├── annotation/                 # shared Konva tool engine (used by overlay AND editor)
│   ├── components/
│   ├── stores/                     # Pinia
│   ├── locales/                    # en.json (source), tr.json, ...
│   └── styles/tokens.css
├── docs/
├── .github/workflows/
└── README.md, CONTRIBUTING.md, SECURITY.md, LICENSE
```

**Rule:** Platform-specific code lives only in `*/macos.rs`, `*/windows.rs` (and later `*/linux.rs`) behind traits. Adding Linux later MUST NOT require changes outside those modules + CI.

### 6.2 Process & window model

One Tauri process. Windows:

| Window | Created | Behavior |
|---|---|---|
| Tray / menu bar | At startup | macOS menu bar extra; Windows notification-area icon. |
| Overlay (one per monitor) | **Pre-created hidden at startup** and on display-change | Borderless, always-on-top (above fullscreen apps), covers exactly one monitor. Shown on capture hotkey. |
| Quick actions card | Pre-created hidden | Small floating card, bottom-right of the monitor where capture happened. |
| Editor | On demand | Normal window. Multiple allowed (one per image). |
| Shelf (clipboard) | **Pre-created hidden** | Borderless panel at bottom of the active monitor. Must not steal app activation permanently (see §8.2). |
| Preview | Inside shelf window (modal layer) | Not a separate OS window. |
| Pin | On demand | Borderless always-on-top image window. Many allowed. |
| Settings | On demand, singleton | Normal window. |

Pre-creating overlay & shelf webviews is required to hit latency targets. Re-create overlays on monitor hot-plug / resolution / scale change.

### 6.3 Capture pipeline ("freeze-frame")

1. Hotkey fires (Rust).
2. Rust captures **all monitors** immediately (parallel per monitor) into memory as RGBA at native (physical) resolution.
3. Frames are registered in an in-memory cache keyed by `capture_id` and served to webviews via a **custom URI scheme** (`glintshot://frame/<capture_id>/<monitor_id>`), NOT via base64 over IPC.
4. Each monitor's overlay window is shown with its frozen frame as the background → user sees a "frozen" screen.
5. User selects a region and optionally annotates (Konva layer above the frame).
6. On confirm: frontend exports the annotation layer composited with the cropped frame at **device pixel ratio** (physical pixels), sends bytes to Rust via raw binary IPC (`ArrayBuffer`, not JSON array), OR sends the shape list and Rust composites (decide during implementation; prefer frontend composite for WYSIWYG).
7. Rust performs: copy to clipboard and/or save to disk and/or open quick card / editor / pin; inserts a `screenshot` item into clipboard history (if enabled).
8. Frames are dropped from memory as soon as the overlay closes (unless the editor was opened, which takes ownership).

Why freeze-frame: consistent cross-platform behavior, no transparent-window hacks, the frozen image doubles as the annotation canvas background, and content can't change under the cursor.

### 6.4 Clipboard pipeline

1. Watcher detects change (macOS changeCount poll every 250 ms; Windows `WM_CLIPBOARDUPDATE`).
2. Debounce 50 ms (apps often write multiple formats in sequence).
3. Identify the **source app** (frontmost app at change time; macOS `NSWorkspace.frontmostApplication`, Windows `GetForegroundWindow` → process path).
4. Apply filters in order: history disabled → skip; source app excluded → skip; OS privacy markers present (§12.3) → skip; item produced by Glintshot itself (self-write token) → skip unless it is a new screenshot.
5. Read available formats; classify into one primary `kind` (§9.1) while keeping useful alternates (plain text + HTML/RTF).
6. Hash normalized content (SHA-256). If an identical item exists: bump `last_used_at`, move to top; do not duplicate.
7. Run sensitive detection on text (§12.4). Mark `is_sensitive`.
8. Persist: metadata + text in SQLite; images/files-content as files in the app data dir; generate thumbnail asynchronously.
9. Mark images unread. A background reader (one picture at a time, newest first, low priority, cancellable) reads them later in a child process and stores the text (§12.4).
10. Emit event to shelf webview if visible.
11. Run retention cleanup lazily (on startup + hourly).

---

## 7. Feature Spec — Screenshot Module

### 7.1 Tray / menu bar menu (Artboard 1)
Items (with default shortcuts shown right-aligned):
- **Capture area** — macOS `⌘⇧D` · Windows `Ctrl+Shift+D`
- **Capture full screen** — macOS `⌥⇧3` · Windows: unassigned
- **Recapture last area** — unassigned by default (see §11.2)
- **Capture text** — unassigned by default
- **Clipboard history** — macOS `⌘⇧V` · Windows `Ctrl+Shift+V`
- **Paste next from queue (n)** — only while the paste queue (§8.5) is not empty; the shortcut is assignable and unassigned by default
- Section **Recent captures**: 3 most recent screenshot thumbnails + time; click opens in editor; "Show all" opens shelf filtered to Screenshots.
- **Settings…** (`⌘,` on macOS while menu open)
- **Quit Glintshot** (`⌘Q`)
- Header shows app name + version.
- If a global shortcut failed to register → show a warning row "Some shortcuts couldn't be registered" linking to Settings › Shortcuts.
- If Screen Recording permission is missing (macOS) → show a warning row linking to the permission flow.

### 7.2 Capture modes
| Mode | Behavior |
|---|---|
| Area | Freeze all monitors → while nothing is selected, the window under the cursor is highlighted (from the window list with z-order): a click selects that window, a drag of at least 2 px selects a rectangle, a click on no window cancels. There is no separate window mode. The keyboard can start the same selection (§7.3). |
| Full screen | Capture the monitor under the cursor (not all monitors) → straight to post-capture action. |
| Recapture last area | Reuse last area rect (same monitor id + logical rect). If that monitor no longer exists → fall back to Area mode. |
| OCR capture (v0.3+) | Area select (same window pick) → recognize text → copy text to clipboard → toast "Text copied". No default shortcut; assignable, and in the tray menu. |

### 7.3 Region selection overlay (Artboard 2)
- Dimmed frozen screen (`rgba(10,11,14,0.55)`), selected rect shown undimmed with 1.5 px accent outline.
- 8 handles (4 corners + 4 edge midpoints) for resizing; drag inside to move.
- Size label above selection: `W × H px` in **physical** pixels.
- Magnifier loupe near cursor while dragging (pixel grid + crosshair + `x, y` coords). Hidden once selection is finished.
- Hint pill bottom-center (contextual):
  - While selecting: `Click: select window · Drag: select area · Shift: keep ratio · Arrows: start with the keyboard · Esc: cancel`
  - After selection: `Enter: done · ⌘Z: undo · ⌘C: copy & close · Esc: cancel`
- Keyboard with a selection: arrows nudge selection 1 px; Shift+arrows 10 px; Alt+arrows resize; `Enter` confirm; `Esc` cancel (first Esc deselects tool / clears selection, second closes).
- Keyboard start, without a selection and without the mouse: arrows move a crosshair 10 px (Shift 100 px, Alt 1 px); `Space` sets the first corner and then the second; `Tab` / `Shift+Tab` walk through the windows from the front and move the crosshair to the highlighted one; `Enter` takes the highlighted window, or finishes the rectangle when a corner is set; `Esc` steps back (drops the corner, then closes). The selection then behaves as above.
- **Inline annotation toolbar** appears directly below the selection (flips above if not enough space; clamps to monitor bounds). Items, left → right:
  1. Cancel (×)
  2. Rectangle · Ellipse · Line · Arrow · Pen · Highlighter · Mosaic · Text · Step number · Insert image
  3. Color + thickness popover
  4. Undo
  5. OCR copy text · Pin to screen · Save · Copy to clipboard
  6. **Done** (primary, accent) — performs the default post-capture action (§7.5)
- Selection remains adjustable while annotating; annotations are stored in **image coordinates** so they stay put when the selection moves (clip to selection on export).

### 7.4 Annotation engine (shared by overlay and editor)
One TypeScript module used by both the overlay and the editor window.

| Tool | Key | Details |
|---|---|---|
| Select/move | `V` | Select, move, resize, rotate (no rotate needed v1), delete (`Backspace`/`Delete`). |
| Arrow | `A` | Straight or curved (setting), filled head, thickness scales head. |
| Rectangle | `R` | Outline; Shift = square; optional fill later. |
| Ellipse | `E` | Shift = circle. |
| Line | `L` | Shift = snap to 15°. |
| Pen | `P` | Freehand with smoothing. |
| Highlighter | `H` | Semi-transparent (45%) wide stroke, multiply blend. |
| Mosaic | `M` | Region. Modes: Pixelate / Blur / Solid. Intensity 1–10. **Must irreversibly destroy the underlying pixels in the exported image** (never just an overlay that could be removed from a layered file). |
| Text | `T` | Click to place, inline editing, font size from settings, background pill option. |
| Step number | `N` | Auto-incrementing numbered badges (1, 2, 3…). Renumber on delete. |
| Crop | `C` | Editor window only. |
| Insert image | `I` | Paste/drag an image as a movable layer. |

- Colors: palette (gold, red, blue, green, black) + custom picker.
- Thickness: a slider from 1 to 60 pt (step 1, value shown with its unit, arrow keys change it) with a live sample, in the capture toolbar popover, the editor toolbar and Settings. One pt is one pixel at scale 1 and `scale` pixels on a Retina image, so a line looks equally thick on a Retina and on a normal display. It applies to rectangle, ellipse, line, arrow, pen and highlighter; a selected shape of these kinds changes with the slider (one undo step per drag). Above 7 pt the arrow head and the highlighter grow slower than the line, so both stay usable at 60 pt. The last value is remembered.
- Undo/redo: `⌘Z` / `⇧⌘Z` (Windows `Ctrl+Z` / `Ctrl+Y` and `Ctrl+Shift+Z`). Unlimited within a session (cap memory at ~200 steps).
- Single-key tool shortcuts are active only when no text field is focused.
- Remember last tool + color (setting, default on).
- Export at native resolution. Retina/HiDPI: if "Save at 2× on Retina" is OFF, downscale by device scale factor.

### 7.5 Post-capture behavior & quick actions card (Artboard 3)
On **Done** (also for full-screen capture and recapture), right after the capture is accepted and before the picture is encoded:
1. If "Show shutter animation" (default ON) and the system does not reduce motion → a white flash covers the captured area (the monitor for a full-screen capture) for 180 ms. The flash ignores clicks, never takes the keyboard focus and is never in a picture.
2. Optional shutter sound (default OFF), started with the flash. A failing flash or sound never stops the capture.
3. If "Copy to clipboard automatically" (default ON) → copy PNG to clipboard.
4. If "Show preview card" (default ON) → show quick card at bottom-right of that monitor.
5. Insert into clipboard history as `screenshot` (if history enabled) — exactly once (self-write dedup).

Copy, Save and Pin flash and play the shutter sound in the same way. Copy text does not flash; it plays the shutter sound once the text is copied.

Quick card:
- Thumbnail, close (×), status line "Copied to clipboard ✓" + dimensions.
- Buttons: **Edit** (primary) · Save · Copy · Pin.
- Auto-dismiss after 6 s; hover pauses timer; drag thumbnail out to drop the PNG into other apps (SHOULD, v0.2).
- Never steals keyboard focus from the user's current app.

### 7.6 Editor window (Artboard 4)
- Title: filename. Toolbar: all tools from §7.4 + color swatches + thickness slider + undo/redo.
- Canvas: dark backdrop, image centered, zoom (fit / 100% / ⌘+ / ⌘−), pan with Space-drag.
- Bottom bar: `W × H · zoom%` · **Copy ⌘C** · **Save as…** · **Save ⌘S** (primary).
- Close with unsaved changes → confirm dialog.
- Opening sources: quick card "Edit", tray recent captures, clipboard shelf (`⌘E` or the button in the list, `E` or the button in the preview) on an image item, drag & drop an image file onto the tray icon (MAY).

### 7.7 Pin to screen
- Borderless always-on-top window with the image at 1:1 logical size.
- Drag to move; scroll/pinch to scale; `⌥`+scroll changes opacity; double-click → open in editor; `Esc` or ⌘W closes; right-click menu: Copy, Save, Edit, Close.

### 7.8 Saving
- Default folder: macOS `~/Pictures/Glintshot`, Windows `%USERPROFILE%\Pictures\Glintshot` (create if missing).
- Formats: PNG (default), JPG (quality 90), WebP (lossless default).
- Filename pattern (default `Glintshot {date} {time}`), tokens: `{date}` (YYYY-MM-DD), `{time}` (HH.mm.ss), `{n}` (counter), `{app}` (frontmost app name, sanitized).
- Collision → append ` (2)`, ` (3)`…
- See §12.6 for sanitization rules.

---

## 8. Feature Spec — Clipboard Module

### 8.1 Item kinds
`text`, `rich_text` (has HTML/RTF alt), `link` (single URL), `image`, `screenshot` (image produced by Glintshot), `file` (one or more file paths), `color` (hex/rgb/hsl string), `code` (heuristic: multi-line with code-ish tokens, or source app is a terminal/IDE).

Classification is heuristic and MUST be covered by unit tests with fixtures.

### 8.2 Shelf (Artboards 9 & 12)
- Opened by `⌘⇧V` / `Ctrl+Shift+V` on the **monitor containing the mouse cursor**.
- **Dock position is user-configurable:** `bottom` (default) · `top` · `left` · `right`.
  - `bottom` / `top`: full monitor width minus 24 px margins; cards laid out **horizontally** (200×200 cards, horizontal scroll, ←/→ navigation). Slides in from that edge.
  - `left` / `right`: full monitor height minus 16 px margins; items laid out as a **vertical list** of compact rows (thumbnail/icon + title + meta, ↑/↓ navigation). Section tabs wrap to multiple lines. Slides in from that edge.
  - Position can be changed in Settings › Clipboard › Appearance and via a quick "change position" icon button in the shelf header (cycles bottom → top → left → right, or opens a small 4-option popover).
- **Resizable:** the edge facing the screen center has a drag handle (grip bar; cursor `ns-resize` for top/bottom, `ew-resize` for left/right).
  - Bottom/top: height adjustable, min 220 px, max 60% of monitor height, default 300 px.
  - Left/right: width adjustable, min 300 px, max 50% of monitor width, default 380 px.
  - Size also adjustable via the "Panel size" slider in settings (maps to the same value).
  - Size is **remembered separately per dock position** (a horizontal height and a vertical width), in logical px, and clamped to the current monitor on every open (a size saved on a 4K monitor must not overflow a laptop screen).
  - Card size in horizontal mode scales with panel height (cards stay square; 160–280 px); vertical mode shows more rows when taller and wraps text when wider.
  - Resizing is live (no flicker): resize the native window and let CSS reflow; throttle IPC to animation frames; persist on pointer-up.
- Remember the previously frontmost app before showing (needed to paste back).
- macOS: use a non-activating panel behavior where possible so the previous app stays "frontmost" for pasting; at minimum, re-activate the previous app before synthetic paste.
- Header row: search field (placeholder "Search… (start typing)") · section tabs **All / Pinned / Screenshots / Links / Code**, then the user sections, and **+ new section** · paste-queue counter chip (hidden while the queue is empty).
- Cards row (horizontal, virtualized): 200×200 cards, each with type label + source app + relative time. Kind-specific body:
  - text: first ~5 lines + char count
  - image/screenshot: thumbnail + dimensions (+ glint badge for screenshots)
  - link: icon, title (if cheaply available from clipboard HTML; **do NOT fetch the URL**), URL
  - color: large swatch + value
  - file: file-type badge, name, size (show "missing" if path no longer exists)
  - code: monospace preview
  - sensitive: masked value + lock icon + "Sensitive data hidden" + "Hold ⌥ to reveal"
- Typing anywhere focuses search (instant, FTS5, includes the text read from images). A focused button or text field keeps its own Space and Enter.
- Footer hint row with keybindings.

Keyboard:
| Key | Action |
|---|---|
| ← / → (bottom/top) · ↑ / ↓ (left/right) | Move selection |
| ↵ | Paste selected into previous app |
| ⇧↵ | Paste as plain text |
| Space | Open preview (types a space while the search holds text) |
| ⌘P | Pin/unpin (Pinned section) |
| ⌘K | Add to the paste queue, or remove it again |
| ⌘E | Open image in editor |
| ⌘S | Section menu of the selected item |
| ⌘⌫ | Delete item |
| ⌘1…⌘9 | Paste nth item directly |
| Tab / ⇧Tab | Next/previous section |
| Esc | Close (first Esc clears search if non-empty) |
(Windows: ⌘ → Ctrl, ⌥ → Alt.)

Paste behavior: write item to system clipboard (with self-write marker) → hide shelf → re-activate previous app → wait ~50–80 ms → synthesize ⌘V/Ctrl+V. If synthetic paste is unavailable (no Accessibility permission on macOS, or target is elevated on Windows) → leave the item on the clipboard and show a toast "Copied — press ⌘V to paste".

### 8.3 Preview (Artboard 10)
- Opens on Space for the selected item when the search is empty or not focused; the shelf window grows inward for it and the docked edge stays where it is. Large picture or text (first 20,000 characters) with a details panel: kind, source app, time, size, dimensions and format. When the shelf is narrower than 720 px the details go below the content.
- For images: a **"Text in image"** block (text read on this computer) with Copy. Its states: reading, no text found, could not be read, reading is off (with a link to Settings), hidden (the text looked like a secret, §12.4). A pending picture that is opened is read first.
- A masked item stays masked in the preview until `⌥` / `Alt` is held.
- Text is not editable in the preview.
- Actions: **Open in editor** (primary, images) · Paste · Copy text · Pin · Delete.
- Keys: ← / → move to the next or previous item on every dock position, `E` or `⌘E` opens the editor, `Space` or `Esc` closes. The item is never changed by the editor (§7.6).

### 8.4 Sections
- Built-in: All, Pinned, Screenshots, Links, Code (filters).
- User sections: created with **+**, renamed, moved and deleted from the menu of their tab. At most 20; a name has 1 to 40 characters and is unique ignoring case. An item belongs to at most one user section (`⌘S`). Deleting a section keeps its items.
- Items in user sections and pinned items are **exempt from retention cleanup**, from the 5,000-item cap and from the 2 GB image budget. "Clear all history" offers to keep them ("Keep pinned items and sections").

### 8.5 Paste queue
- `⌘K`, or **Add to queue** / **Remove from queue** in the row of actions, adds the selected item to a queue and removes it again; the chip in the header shows the count and queued cards show their place. At most 100 items. The queue lives in memory and is empty after a restart.
- **Paste next from queue** pastes the first item into the app in front and removes it. It is an assignable global shortcut (no default), a tray row (only while the queue is not empty) and an entry of the chip menu, which also has Clear queue.
- A missing item is skipped. A clipboard error keeps the item queued. An item that was only copied ("press ⌘V") counts as done. Two presses at once never paste one item twice.

### 8.6 Retention & limits
- Retention: 1 / 7 / **30 (default)** / 90 days / forever.
- Max items soft cap: 5,000 (oldest evicted first, never a pinned item or one in a user section).
- Max single text item stored: 1 MB (truncate with flag; keep full text only if ≤ 1 MB).
- Max single image stored: 50 MP; larger → store downscaled copy + flag.
- File items store **paths only**, never file contents.

---

## 9. Data Model

### 9.1 SQLite schema (v2)

```sql
CREATE TABLE sections (
  id          INTEGER PRIMARY KEY,
  name        TEXT NOT NULL,
  sort_order  INTEGER NOT NULL DEFAULT 0,
  created_at  INTEGER NOT NULL
);

CREATE TABLE items (
  id              INTEGER PRIMARY KEY,
  kind            TEXT NOT NULL CHECK (kind IN ('text','rich_text','link','image','screenshot','file','color','code')),
  created_at      INTEGER NOT NULL,          -- unix ms
  last_used_at    INTEGER NOT NULL,
  source_app_id   TEXT,                      -- bundle id (mac) / exe path (win)
  source_app_name TEXT,
  content_hash    TEXT NOT NULL UNIQUE,      -- sha256 of normalized primary content
  text            TEXT,                      -- plain text (or URL, color value, joined file paths)
  html            TEXT,                      -- optional rich alt
  rtf             BLOB,                      -- optional rich alt
  image_path      TEXT,                      -- relative to data dir
  thumb_path      TEXT,
  width           INTEGER,
  height          INTEGER,
  byte_size       INTEGER NOT NULL DEFAULT 0,
  ocr_text        TEXT,
  ocr_status      TEXT NOT NULL DEFAULT 'none' CHECK (ocr_status IN ('none','pending','done','failed','skipped')),
  is_sensitive    INTEGER NOT NULL DEFAULT 0,
  sensitive_kind  TEXT,                      -- 'card' | 'iban' | 'api_key' | 'jwt' | 'private_key' | ...
  is_pinned       INTEGER NOT NULL DEFAULT 0,
  section_id      INTEGER REFERENCES sections(id) ON DELETE SET NULL,
  truncated       INTEGER NOT NULL DEFAULT 0,
  scale           REAL                       -- v2: pixel scale of a screenshot
);

CREATE INDEX idx_items_last_used ON items(last_used_at DESC);
CREATE INDEX idx_items_kind ON items(kind);

CREATE VIRTUAL TABLE items_fts USING fts5(
  text, ocr_text, source_app_name,
  content='items', content_rowid='id',
  tokenize='unicode61 remove_diacritics 2'
);
-- + triggers to keep items_fts in sync
-- v2: partial indexes idx_items_section (section_id) and idx_items_unread (ocr_status = 'pending')
```

- Migrations: numbered SQL files, `PRAGMA user_version`. Version 2 adds `items.scale` and the two indexes, and marks pictures that were never read as `pending`. A database of a newer version is not opened and not changed.
- `ocr_text` holds the text read from a picture after lines with a secret were removed (§12.4); `skipped` means the whole text was dropped.
- `PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;`
- Sensitive items: `text` stored (needed to paste), but **excluded from FTS** (do not index secrets) and never rendered unmasked except on explicit reveal.

### 9.2 Settings (JSON, versioned)

```jsonc
{
  "version": 2,
  "general": {
    "language": "system",            // "system" | "en" | "tr" | ...
    "launchAtLogin": true,
    "afterCapture": { "copyToClipboard": true, "showQuickCard": true, "playSound": false, "shutterEffect": true },
    "save": { "folder": "<platform default>", "format": "png", "filenamePattern": "Glintshot {date} {time}" }
  },
  "shortcuts": {
    "captureArea":      { "mac": "Cmd+Shift+D", "win": "Ctrl+Shift+D" },
    "captureFull":      { "mac": "Alt+Shift+3", "win": null },
    "recaptureLast":    { "mac": null,          "win": null },
    "captureText":      { "mac": null,          "win": null },
    "clipboardHistory": { "mac": "Cmd+Shift+V", "win": "Ctrl+Shift+V" },
    "openRecent":       { "mac": null,          "win": null },
    "pasteNextQueued":  { "mac": null,          "win": null },
    "tools": { "arrow": "A", "rect": "R", "ellipse": "E", "line": "L", "pen": "P", "text": "T", "mosaic": "M", "highlight": "H", "step": "N", "crop": "C", "select": "V", "image": "I" }
  },
  "editor": {
    "defaultColor": "#F2B544", "strokeWidth": 4,   // pt, 1 to 60 "fontSizePt": 18, "arrowStyle": "curved",
    "mosaic": { "mode": "pixelate", "intensity": 6 },
    "rememberLastTool": true, "closeAfterSave": true, "saveRetina2x": true
  },
  "clipboard": {
    "enabled": true, "retentionDays": 30,
    "shelf": {
      "position": "bottom",          // "bottom" | "top" | "left" | "right"
      "horizontalHeight": 300,       // logical px, used for bottom/top
      "verticalWidth": 380           // logical px, used for left/right
    },
    "types": { "text": true, "image": true, "link": true, "file": true, "color": true },
    "ocrImages": true, "copySound": false, "maskSensitive": true, "skipPasswordManagers": true,
    "excludedApps": []               // [{ "id": "<bundle id or exe path>", "name": "..." }]
  },
  "updates": { "autoDownload": true }
}
```

Unknown keys are preserved; invalid values fall back to defaults with a logged warning (no crash).

Version 1 → 2 (first start of v0.5): `captureWindow` is removed; `recaptureLast`, `captureText` and `pasteNextQueued` are cleared on macOS when they still hold their old default (`Alt+Shift+4`, `Alt+Shift+5`, `Alt+Cmd+V`), a changed one is kept; `strokeWidth` `thin`, `medium` and `thick` become 2, 4 and 7. The app state (`lastTool.stroke`) is converted the same way (state version 3 → 4). Version 0.4 reads a version 2 file with a warning and takes `medium` for a number.

---

## 10. Internationalization

- Source language: **English** (`en.json`). Ship **English + Turkish** in v1; others via community PRs.
- Default `language: "system"`:
  1. Read OS UI language (`sys-locale`), e.g. `tr-TR`.
  2. Match exact tag, then base language (`tr`).
  3. If unsupported → **English**.
- Settings › General › Language dropdown: "System language (<resolved name>)", then each supported language in its own name (English, Türkçe, Deutsch, …).
- Language change applies **without restart**: frontend via `vue-i18n` locale switch broadcast to all windows; Rust-built menus (tray) MUST be rebuilt.
- `vue-i18n` `fallbackLocale: 'en'`; missing keys fall back to English, never show raw keys in release builds. CI check (`pnpm i18n:check`) fails on keys missing from `en.json` and warns for other locales.
- Use ICU plural/format rules; dates/times via `Intl` with the active locale.
- **Turkish casing edge case:** search and normalization MUST NOT use naive `toLowerCase()` — Turkish `I/ı` and `İ/i`. Use locale-independent Unicode case folding for search keys (and SQLite FTS `unicode61 remove_diacritics 2`), and `toLocaleLowerCase(activeLocale)` only for display.
- Keyboard shortcut labels rendered per platform (⌘⇧D vs Ctrl+Shift+D) and per keyboard layout where possible.
- Layout must tolerate ~40% longer strings (German); no fixed-width text containers.
- RTL: not in v1, but avoid hard-coded `left/right` in new CSS (use logical properties).

---

## 11. Settings Screens (Artboards 5–8, 11)

Settings window: left sidebar tabs **General · Shortcuts · Editor · Clipboard · About**.

### 11.1 General
- **After capture:** Copy to clipboard automatically (on) · Show preview card (on) · Show shutter animation (on; the help text says it is not shown while the system reduces motion) · Play shutter sound (off)
- **Saving:** Location (path + "Change…") · File format (PNG/JPG/WebP) · File name pattern (text field with token help)
- **Language:** App language (System default → fallback English; helper text explains fallback; applies without restart)
- **System:** Launch at login (on) · Screen recording permission status (macOS: Granted ✓ / Not granted → "Open System Settings")

### 11.2 Shortcuts
- **Global shortcuts** (work while app is in background): Capture area · Capture full screen · Recapture last area · Capture text (OCR) · Clipboard history · Open recent captures · Paste next from queue. Only Capture area (`⌘⇧D`), Capture full screen (macOS `⌥⇧3`) and Clipboard history (`⌘⇧V`) have a default; the others are unassigned.
- Click a shortcut button → recording state (accent border, live keys shown, × cancels, Esc cancels, Backspace clears).
- Validation on record:
  - Must include at least one modifier (⌘/Ctrl/⌥/Alt) for global shortcuts (Shift alone is not enough).
  - Duplicate within Glintshot → inline error, not saved.
  - Known OS-reserved combos (e.g. macOS `⌘⇧3/4/5`, Windows `Win+…`) → orange warning "Conflicts with the system screenshot shortcut" + "Use anyway".
  - Registration failure at OS level (taken by another app) → inline error "Already in use by another app".
- **Drawing tools** single-key shortcuts (2-column grid), editable, must be unique, single key without modifiers.
- "Reset to defaults" button.
- **Default rationale:** macOS defaults are the owner's own habits (`⌘⇧D`, `⌥⇧3`, `⌘⇧V`). On Windows only the two primary actions get defaults (`Ctrl+Shift+D`, `Ctrl+Shift+V`); the other actions are unassigned because `Alt+Shift` switches keyboard layouts on Windows and `Ctrl+Alt` equals AltGr on many European (incl. Turkish) layouts. Recapture, Capture text and Paste next stay in the tray menu. Users customize later.
- Known trade-off (accepted): `⌘⇧V` / `Ctrl+Shift+V` overrides "paste and match style / paste as plain text" in some apps. Glintshot's shelf offers ⇧↵ plain-text paste as a replacement.

### 11.3 Editor
- **Default drawing style:** Color (palette + custom) · Thickness (slider, 1 to 60 pt) · Font size (14/18/24/32 pt) · Arrow style (Straight/Curved/Double-headed)
- **Redaction:** Mosaic type (Pixelate/Blur/Solid) · Intensity slider
- **Behavior:** Remember last tool & color (on) · Close editor after saving (on) · Save at 2× on Retina (on)

### 11.4 Clipboard
- **Appearance:** Panel position (segmented: Bottom / Top / Left / Right, each with a small layout icon; default Bottom) · Panel size (slider) · helper text "You can also resize the panel by dragging its edge. The last size is remembered for each position."
- **History:** Save clipboard history (on) · Keep history (1/7/30/90 days/forever; default 30) · Types to save (Text, Images, Links, Files, Colors) · Make text in images searchable — on-device (on; off stops new reads) · Play a sound when something is copied (off)
- **Privacy:** Hide card numbers, IBANs and access keys (on) · Don't save items copied from password managers (on) · Excluded apps (list with remove ×, "+ Add app" opens an app picker: running apps + file chooser for .app/.exe)
- Footer: "History is stored only on this computer." · **Clear all history** (destructive, confirm dialog; also deletes image files; offers a "Keep pinned items and sections" checkbox)

### 11.5 About
- Logo, name, version, tagline "Open-source screenshot and clipboard history tool."
- Update status + "Check for updates" · Auto-download updates (on)
- Privacy note: "Glintshot doesn't require an account and collects no data. Your screenshots and clipboard stay on your computer."
- Links: Source code · Report a bug · Help translate (GitHub)
- License line: `[LICENSE] · Open-source components` (see Q1)

---

## 12. Security & Privacy

### 12.1 Principles
- **Zero telemetry, zero analytics, zero crash upload.** No third-party SDKs that phone home.
- **Only allowed network traffic:** the updater (HTTPS to GitHub Releases / configured endpoint). Everything else (fonts, icons, link titles) is local. Enforce via CSP and by not enabling HTTP plugins.
- Clipboard and screenshot content MUST NEVER be written to logs, panic messages, or error toasts. Log IDs, kinds and sizes only.

### 12.2 Tauri hardening
- Strict CSP: `default-src 'self'; img-src 'self' glintshot: blob: data:; style-src 'self' 'unsafe-inline'; script-src 'self'; connect-src 'self' ipc: http://ipc.localhost; font-src 'self'`. No remote origins.
- Capabilities per window (least privilege): e.g. the shelf window cannot call `fs` write; the settings window cannot read clipboard history raw bytes it doesn't need; pins have read-only access to their own image.
- `fs` plugin scoped to: app data dir, save folder chosen by user.
- Disable devtools in release builds.
- Validate every IPC input in Rust (IDs are integers, paths canonicalized and checked against allowed roots, sizes bounded).
- The custom `glintshot://` protocol only serves IDs that exist in in-memory caches / DB; no path parameters → no traversal.
- Never use `dangerouslySetInnerHTML`/`v-html` with clipboard content. Rich text preview (HTML) rendered as **sanitized** (DOMPurify, strip scripts/styles/remote images) or as plain text in v1.

### 12.3 Respecting OS privacy markers (MUST)
- **macOS pasteboard types** — skip the item entirely if any present:
  `org.nspasteboard.ConcealedType`, `org.nspasteboard.TransientType`, `org.nspasteboard.AutoGeneratedType` (see nspasteboard.org conventions). Also skip `com.agilebits.onepassword` style private markers if detected.
- **Windows clipboard formats** — skip if any registered format present:
  `ExcludeClipboardContentFromMonitorProcessing`, or `CanIncludeInClipboardHistory` set to 0, or `Clipboard Viewer Ignore`.
- "Don't save items copied from password managers" additionally excludes a built-in list of known password-manager app IDs (1Password, Bitwarden, KeePassXC, Dashlane, LastPass, Keychain Access, Proton Pass, Enpass, Apple Passwords) — list lives in code and is overridable via excluded apps.
- Glintshot's own clipboard writes for synthetic paste SHOULD set the transient/exclude markers so other clipboard managers don't record them twice, **except** screenshots (users may want those in other tools too).

### 12.4 Sensitive data detection & masking
Detectors in `glintshot-core::sensitive` (pure functions, unit-tested with positive and negative fixtures):
- Payment card: 13–19 digits (spaces/dashes allowed) **and** Luhn valid.
- IBAN: country code + check digits, length per country, **mod-97 == 1**.
- API keys / tokens: AWS (`AKIA[0-9A-Z]{16}`), GitHub (`ghp_`, `gho_`, `github_pat_`), Slack (`xox[abpr]-`), Stripe (`sk_live_`, `rk_live_`), OpenAI/Anthropic style (`sk-…`, `sk-ant-…`), Google API (`AIza…`), JWT (three base64url segments with valid JSON header), PEM private keys (`-----BEGIN … PRIVATE KEY-----`), generic high-entropy strings ≥ 32 chars (Shannon entropy threshold) — generic detector flagged lower confidence.
- Behavior when `maskSensitive` is on: display masked (keep last 2–4 chars), exclude from FTS, require ⌥/Alt hold or explicit "Reveal" to show; paste works normally.
- False positives are acceptable over false negatives, but phone numbers / order IDs must not trip the card detector (Luhn + length + context).
- Text read from pictures (v0.5) goes through the same detectors line by line before it is stored or indexed. A line with a finding is dropped. A private key, or a secret that runs over line ends (wrapped keys, a card number over several lines, an IBAN in a cell), drops the whole text (`ocr_status = 'skipped'`, the preview says it is hidden). Rules for stacked lines are tuned so that tables stay readable, so an unusual split can be missed. The picture itself is stored as it is. "Make text in images searchable" off stops new reads.

### 12.5 Storage
- Data dir: macOS `~/Library/Application Support/app.glintshot.Glintshot/`, Windows `%APPDATA%\Glintshot\`.
- Files created with user-only permissions (macOS/Unix `0600` files, `0700` dirs; Windows default per-user ACL in `%APPDATA%`).
- Encryption at rest: **not in v1** (relies on OS account + full-disk encryption). Design the storage layer so SQLCipher + OS keychain key can be added later (see Q3).
- "Clear all history" must delete DB rows **and** image/thumbnail files, then `VACUUM`.
- Uninstall instructions in README for removing data dir.

### 12.6 File system safety
- Filename sanitization: strip `/ \ : * ? " < > |` and control chars; trim trailing dots/spaces (Windows); avoid reserved names (`CON`, `PRN`, `AUX`, `NUL`, `COM1-9`, `LPT1-9`); max 200 chars; Unicode NFC.
- Save folder: canonicalize; if missing or not writable → fall back to default and notify.
- Never overwrite an existing file silently.

### 12.7 Supply chain & releases
- macOS: Developer ID signed, hardened runtime, notarized, stapled. Entitlements minimal (no network server, no camera/mic).
- Windows: Authenticode signing (SignPath Foundation for OSS or Azure Trusted Signing). Until signed, document SmartScreen warning.
- Updater artifacts signed with Tauri updater key (private key in GitHub Actions secret, never in repo). Update channel over HTTPS only.
- `cargo deny` (licenses + advisories + bans), `cargo audit`, `pnpm audit`, Dependabot. Lockfiles committed.
- `SECURITY.md` with private disclosure process.

### 12.8 Permissions UX
- **macOS Screen Recording:** check on first capture attempt (`CGPreflightScreenCaptureAccess`); if missing, show an onboarding window explaining why, with "Open System Settings" (`CGRequestScreenCaptureAccess` / deep link). App must detect grant without crashing; restart may be required on some macOS versions — tell the user.
- **macOS Accessibility** (only for synthetic paste): request lazily the first time the user pastes from the shelf; if denied, fall back to copy-only + toast.
- **Windows:** no special permissions; note that hotkeys don't fire and synthetic paste is blocked while an elevated (admin) window is focused unless Glintshot is elevated (it MUST NOT run elevated by default).

---

## 13. Performance Requirements

| Metric | Target (release build, mid-range 2023 laptop) |
|---|---|
| Hotkey → frozen overlay visible | ≤ 150 ms (p95), ≤ 250 ms worst on 3× 4K monitors |
| Capture of one 5K monitor to memory | ≤ 80 ms |
| Region confirm → PNG on clipboard (1920×1080 selection) | ≤ 200 ms |
| Clipboard hotkey → shelf visible with items | ≤ 120 ms |
| Search 10,000 items (FTS) | ≤ 30 ms query, results rendered next frame |
| New clipboard item recorded (text) | ≤ 50 ms after change detected |
| Idle CPU | ~0% (polling ≤ 0.1% on macOS) |
| Idle RAM (all hidden windows, history of 5k items) | ≤ 150 MB total incl. WebView processes; Rust core ≤ 40 MB |
| Cold start to tray ready | ≤ 1 s |
| Installer size | ≤ 15 MB |

Added in v0.5 (measured values: `docs/performance.md`, "Numbers for NFR-M5"):

| Metric | Target |
|---|---|
| Finish → first frame of the shutter flash | ≤ 50 ms; flash gone ≤ 250 ms; flash and sound add ≤ 2 ms to the finish |
| Space → preview with its picture (3024×1964) | ≤ 200 ms (p95), also for a change of the item |
| Search 10,000 items, 2,000 with 2 KB of picture text | ≤ 30 ms (p95) |
| Background reading of pictures | ≤ 50 % of wall time, none running 100 ms after a capture starts, never on the main thread |
| Idle for 8 hours | ≤ +10 MB, CPU ≤ 0.1 % |
| Thickness slider at 60 pt on a 5K image with 100 shapes | frame ≤ 16 ms (p95) |

Implementation rules:
- Never send large images as JSON/base64 over IPC. Use the custom protocol for Rust → webview and raw binary IPC for webview → Rust.
- Capture, encoding, thumbnailing, hashing, OCR and DB writes run off the main thread (`tokio`/`rayon` worker pools). OCR queue has concurrency 1 and low priority; cancel on item deletion.
- Shelf cards list is virtualized; thumbnails lazy-loaded (256 px longest side, WebP/PNG cached on disk).
- Free frozen frames immediately after overlay closes; cap in-memory capture cache to 2 captures.
- Konva: use separate layers for background frame (cached, `listening(false)`) and annotations; throttle pointer moves to animation frames.
- Measure: add `tracing` spans around each pipeline stage; dev-only perf overlay; CI benchmark for core functions (criterion) on image ops & sensitive detection.

---

## 14. Edge Cases (MUST be handled or explicitly logged as known limitations)

### 14.1 Displays & capture
- Multiple monitors with **different scale factors** (e.g. 2× Retina + 1× external). All internal rects stored as `{monitor_id, physical_rect}`; convert carefully between logical (webview CSS px) and physical px per monitor.
- Monitors positioned **left/above** the primary → negative global coordinates.
- Selection **across monitors**: v1 restricts a selection to a single monitor (drag clamps at monitor edge). Cross-monitor stitch is post-v1.
- Monitor **hot-plug / resolution change / scale change** while idle → rebuild overlay windows. While overlay is open → cancel capture gracefully with a toast.
- macOS **Spaces & fullscreen apps**: overlay and shelf must appear above fullscreen apps on the current Space (window level above main menu / screen saver as needed; collection behavior `canJoinAllSpaces` + `fullScreenAuxiliary`).
- macOS **notch** / menu bar area must be capturable.
- **Protected content** (DRM video, Windows `SetWindowDisplayAffinity`, macOS secure input fields) captures as black — expected; do not crash or retry loops.
- Screen Recording permission **revoked while running** → next capture shows permission flow.
- **Color profiles**: macOS displays may be Display P3; convert to **sRGB** on export (or embed the ICC profile) so colors don't shift when pasted elsewhere.
- Very large captures (e.g. 3× 6K) → memory pressure: process per monitor, avoid full-canvas copies; refuse/warn above 200 MP total.
- Window capture: minimized/off-screen windows excluded; windows with zero size ignored; Glintshot's own windows excluded from window list and from captures.
- Recapture last area when last monitor disconnected → fallback to area mode.
- Hotkey pressed **while overlay already open** → ignore (or toggle mode), never open a second overlay.
- Hotkey pressed while **screen is locked / screensaver / login window** → do nothing.
- Rapid repeated hotkey presses → debounce (300 ms).
- System **sleep/wake** → re-register hotkeys if OS dropped them; re-validate monitors.

### 14.2 Annotation & export
- Text tool with IME input (Turkish, CJK) and emoji must work (use a real DOM textarea overlay while editing).
- Undo after selection resize keeps annotations aligned (image coordinates).
- Mosaic over areas partially outside selection → clip correctly.
- Export when selection is 0×0 or < 2 px → treat as click: in area mode select the window under cursor; otherwise cancel.
- Save failure (disk full, permission denied, folder deleted) → keep image on clipboard, show error with "Choose folder…".
- Editor closed with unsaved changes → confirm; app quit with unsaved editors → confirm.

### 14.3 Clipboard
- Same content copied repeatedly → dedup (hash), bump to top.
- Apps writing many formats / multiple rapid changes → debounce, take final state.
- Huge text (> 1 MB) → store truncated + flag; paste of truncated item warns ("Only the first 1 MB was saved").
- Images > 50 MP → downscaled storage + flag.
- File copies where files are later moved/deleted → show "missing"; paste still pastes the paths if the target accepts; never crash.
- Multiple files copied at once → single `file` item with list.
- Clipboard owned by an app that **lazily provides data** (promises) and then quits → read fails → skip silently.
- Glintshot's **own writes** must not create duplicate entries (self-write token: record hash + timestamp of own writes, ignore matching change within 1 s).
- Clipboard cleared by another app → do nothing.
- Excluded app is frontmost but copy originated from a background process → best effort (document limitation).
- Windows: clipboard locked by another process (`OpenClipboard` fails) → retry with backoff up to 5× (10–100 ms), then skip.
- Windows Clipboard History (Win+V) coexistence: no interference.
- Paste target is elevated (Windows) or secure input is active (macOS) → synthetic paste fails → copy-only fallback + toast.
- Previous app quit while shelf open → paste just leaves item on clipboard.
- DB corruption → move corrupt DB aside (`history.db.corrupt-<ts>`), create fresh DB, notify user once.
- Retention change from "forever" to 1 day → confirm, then purge in background.
- Shelf size saved on a large monitor, opened on a smaller one → clamp to min/max for that monitor; never extend off-screen.
- Left/right dock on a monitor where the macOS Dock or Windows taskbar sits on the same edge → use the monitor's **work area** (exclude Dock/taskbar), not the full frame. Same for top dock vs macOS menu bar.
- Changing dock position while the shelf is open → animate out and reopen at the new edge, keeping selection and search query.
- Very narrow vertical panel (min width) → truncate titles with ellipsis, hide secondary meta, keep the keyboard hints row wrapping.
- Search input with Turkish characters (`İstanbul` vs `istanbul`, `ı`) must match as users expect, also for text read from pictures.
- A secret in a picture: its lines are not stored or indexed (§12.4); the preview says "Hidden" when the whole text was dropped.
- Paste queue: an item deleted while queued leaves the queue; a queue that outgrows 100 refuses the next item with a message; the queue is empty after a restart or when the history is set aside.

### 14.4 App lifecycle
- Second instance launched → focus existing (single-instance plugin); CLI args forwarded (e.g. future `glintshot capture --area`).
- Settings JSON corrupt → back up and reset to defaults, notify.
- Updater: never auto-restart while overlay/editor has unsaved work; install on quit or prompt.
- Launch at login toggled while app lacks permission (macOS login items) → surface error.
- Low disk space → stop saving image history (keep text), warn once.

---

## 15. Linux (Deferred) — Constraints to Keep in Mind
Not in v1. Keep these in mind so the architecture doesn't block it:
- Wayland restricts global shortcuts (needs `org.freedesktop.portal.GlobalShortcuts`) and background clipboard monitoring; screenshots go through portals (`xcap` already supports X11 + Wayland).
- Plan a CLI (`glintshot capture --area|--full|--window`, `glintshot clipboard`) so Linux users can bind DE shortcuts.
- WebKitGTK performance must be benchmarked for the canvas.
- Packaging: AppImage, .deb, Flathub.

---

## 16. Roadmap & Milestones

Each milestone ends with: all CI green on both platforms, updated docs, manual QA checklist (§19) passed.

### v0.1 — macOS MVP (screenshot core)
- Workspace + CI skeleton (macOS + Windows build jobs, Windows may be "builds only").
- Tray/menu bar with menu (§7.1).
- Global shortcut `⌘⇧D` → freeze-frame overlay on all monitors → area selection (handles, size label, loupe, keyboard nudge).
- Inline toolbar with: rectangle, ellipse, line, arrow, pen, highlighter, mosaic (pixelate), text, step number, color, stroke, undo, copy, save, done.
- Post-capture: copy to clipboard + quick card (Edit = disabled placeholder OK, Save, Copy).
- Settings window: General tab (after capture, save location/format/pattern, language, launch at login, permission status).
- i18n: en + tr; system language detection with English fallback.
- Screen Recording permission onboarding.

### v0.2 — Windows parity + editor
- Windows implementation of everything in v0.1 (DPI-aware, multi-monitor).
- Window capture mode, full-screen capture, recapture last area.
- Editor window (§7.6) incl. crop, zoom/pan, insert image.
- Pin to screen.
- Shortcuts tab with recording, validation, conflict warnings, tool keys, reset.
- Editor settings tab.
- Quick card drag-out.

### v0.3 — Release-ready capture
- OCR capture (macOS Vision, Windows.Media.Ocr).
- Mosaic blur/solid modes, arrow styles.
- Signed + notarized builds, auto-updater, About tab.
- Homebrew cask, winget manifest.
- Public v0.3 release.

### v0.4 — Clipboard history
- Watchers (macOS/Windows), classifier, dedup, SQLite + FTS5, retention.
- Privacy markers, password-manager skip, excluded apps, sensitive detection & masking.
- Shelf UI (§8.2) with configurable dock position (bottom/top/left/right) and resizing, sections All/Pinned/Screenshots/Links/Code, search, paste-back (Accessibility flow on macOS), plain-text paste, ⌘1–9.
- Screenshots auto-inserted into history.
- Clipboard settings tab, Clear all history.
- Tray "Clipboard history" item, `⌘⇧V` default.

### v0.5 — Integration & polish (built; the checks that need a person or a Windows PC are still open, see `docs/performance.md`)
- Preview (Space) with the text of a picture, open image in editor from shelf.
- Text in clipboard images is searchable: read on this computer, secret lines left out.
- User sections, paste queue and "Paste next".
- Shutter flash and sounds, window pick inside area capture (no window mode), start from the keyboard, three default shortcuts, thickness slider from 1 to 60 pt.
- Performance pass against §13 targets; accessibility pass.

### v1.0
- Bug bash, docs site/README polish, translations from community, stable release.

### Post-v1 (candidates)
Linux, scrolling capture, screen recording/GIF, cross-monitor selection, light theme, SQLCipher encryption, CLI, plugin/custom upload targets (opt-in only).

---

## 17. Open Questions
| # | Question | Default until decided |
|---|---|---|
| Q1 | License: MIT vs GPL-3.0 (vs Apache-2.0)? | Leave `[LICENSE]` placeholder; do not add a LICENSE file until decided. |
| Q2 | Windows defaults for secondary capture shortcuts? | Unassigned. |
| Q3 | Encrypt history at rest (SQLCipher + keychain) in v1? | No (post-v1), keep storage layer swappable. |
| Q4 | Paste queue UX: dedicated "paste next" hotkey vs. auto-advance on each ⌘V? | Decided in v0.5: a dedicated "Paste next from queue" action with an assignable shortcut (none by default), a tray row and a chip menu entry. |
| Q5 | Should detected-sensitive items auto-expire faster (e.g. 24 h)? | No; masked only. Add setting later if requested. |
| Q6 | Bundle identifier / domain (glintshot.app vs glintshot.dev)? | `app.glintshot.Glintshot` placeholder. |
| Q7 | Light theme in v1? | Dark only. |
| Q8 | Composite on frontend (Konva export) vs Rust? | Frontend composite; revisit if perf/quality issues. |

---

## 18. Testing Strategy
- **Rust unit tests** (`glintshot-core`): geometry/DPI conversions (multi-monitor fixtures incl. negative coords & mixed scales), filename rendering/sanitization (incl. Windows reserved names), clipboard classifier, sensitive detectors (positive/negative fixtures; Luhn/IBAN edge cases), dedup hashing, settings migrations, retention queries, FTS search with Turkish characters.
- **Property tests** (`proptest`) for coordinate transforms and filename sanitization.
- **Frontend unit tests** (Vitest): annotation engine (shape creation, undo/redo stack, step renumbering, image-coordinate math), i18n fallback logic, shortcut validation, shelf keyboard navigation.
- **Integration**: Tauri command tests with a mock capturer/clipboard; DB migration tests from each prior schema version.
- **E2E smoke** (Windows via `tauri-driver` + WebDriver): open settings, change language, record shortcut.
- **Benchmarks** (`criterion`): crop+encode 4K/5K, thumbnail, sensitive scan of 1 MB text.
- **Manual QA checklist** per release (macOS + Windows), see §19.

## 19. Manual QA Checklist (abridged)
- [ ] Capture area on single, dual (mixed DPI), and triple monitor setups; monitor left of primary.
- [ ] Capture over a fullscreen app / different Space (macOS).
- [ ] Annotate with every tool; undo/redo; mosaic pixels destroyed in exported PNG (verify by inspecting file).
- [ ] Copy → paste into Slack/Word/Figma/browser: correct size (Retina 2× setting respected) and colors.
- [ ] Save with each format; filename collision; unwritable folder.
- [ ] Revoke Screen Recording permission → graceful flow.
- [ ] Change language (system/en/tr) without restart; tray menu updates; unsupported system language → English.
- [ ] Shortcut recording: conflicts, duplicates, OS-reserved, reset.
- [ ] Clipboard: copy from 1Password/Bitwarden → not recorded; excluded app → not recorded; card/IBAN/API key → masked.
- [ ] Shelf paste into previous app; no Accessibility permission → copy-only toast; elevated target on Windows.
- [ ] Shelf in each dock position (bottom/top/left/right) on each monitor; resize by drag and by slider; size remembered per position; Dock/taskbar on the same edge.
- [ ] Search Turkish text (`İ/ı`), OCR text in screenshots.
- [ ] v0.5: shutter flash and sound over a full-screen app, window pick and keyboard start, preview, sections, paste queue and "Paste next" into TextEdit, VoiceOver (rows `M5-*` in `docs/performance.md`).
- [ ] Clear all history removes files on disk.
- [ ] Sleep/wake, monitor unplug during idle and during capture.
- [ ] Idle CPU/RAM within §13 after 8 hours.
- [ ] No network requests except updater (verify with Little Snitch / Windows firewall log).
- [ ] Logs contain no clipboard/screenshot content.

---

## 20. Guidance for Claude Code (implementation rules)

1. **Work milestone by milestone** (§16). Do not start v0.4 clipboard work before v0.1–v0.3 capture is solid, but keep the core crate structure ready for it from day one.
2. **Keep `glintshot-core` free of Tauri** and UI concerns; put all OS calls behind traits with `macos`/`windows` implementations and a `mock` implementation for tests.
3. **No network code** besides the updater plugin. Do not add analytics, crash reporters, remote fonts, CDN scripts, or URL unfurling.
4. **Never log user content** (clipboard text, OCR text, image bytes, file paths of copied files). Use IDs/kinds/sizes.
5. **No large payloads over JSON IPC**: custom protocol for images to webview, raw binary IPC back.
6. **All user-visible strings via i18n keys** in `src/locales/en.json` (+ `tr.json`). No hard-coded UI text in components or Rust menus.
7. **Accessibility**: real `<button>`, `<input>`, `<label>`; `aria-label` on icon-only buttons; full keyboard operation; visible focus.
8. **Tests accompany logic**: every detector, classifier, geometry helper, and migration gets unit tests in the same PR.
9. **Follow the design tokens** in §2; build a small component set (Button, IconButton, Toggle(checkbox), Select, Segmented, KeyChip, Card, Section, Toast) and reuse it.
10. **Edge cases in §14 are requirements**, not nice-to-haves. If one is deferred, add it to `docs/known-limitations.md`.
11. **Open questions (§17)**: don't decide them silently; use the listed default and leave `TODO(open-question-N)`.
12. Conventional Commits; small PRs; update `CHANGELOG` via release-please; update this PRD when a decision changes.

---

## 21. Glossary
- **Freeze-frame overlay:** full-screen borderless windows displaying a just-captured image of each monitor, used for selection and annotation.
- **Shelf:** the clipboard history panel that slides up from the bottom of the screen.
- **Quick card:** small post-capture floating card with Edit/Save/Copy/Pin.
- **Pin:** always-on-top floating image window.
- **Self-write token:** record of Glintshot's own clipboard writes used to avoid re-recording them.
- **Physical vs logical pixels:** physical = actual device pixels; logical = OS/CSS points (physical ÷ scale factor).
