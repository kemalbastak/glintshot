# Open question markers

The project rule is that code and tests carry no comments, so the product plan's
`TODO(open-question-N)` markers are not written into the source. This file is the index instead: for
each open question it names the file and the symbol that carries the default, and the default that
is applied in version 0.1.

| Question | Where the default lives                                                                                                                            | Default applied                                                                                                                                                                |
| -------- | -------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 1        | `README.md`, section "License"; `Cargo.toml` `[workspace.package] publish = false`; `package.json` `description`; `deny.toml` `[licenses.private]` | No `LICENSE` file. The README, the package description and the licence checks all say the licence is undecided. Crates are private and are never published.                    |
| 2        | `crates/glintshot-core/src/settings/schema.rs`, `ShortcutPair::win` and `Shortcuts::defaults`                                                      | The Windows shortcut of every command except Capture area and Clipboard history is `None`. Only Capture area (`Ctrl+Shift+D`) and Clipboard history (`Ctrl+Shift+V`) have one. |
| 6        | `src-tauri/tauri.conf.json`, `identifier`; `README.md`, section "Bundle identifier"                                                                | The bundle identifier `app.glintshot.Glintshot` is a placeholder. The data folder name follows it, so changing it later moves the folder.                                      |
| 7        | `src/styles/tokens.css`, `:root` (`color-scheme: dark`)                                                                                            | The app is dark only. Every colour is a CSS custom property on `:root`, so a light theme can be added by overriding them.                                                      |
| 8        | `src-tauri/src/commands/overlay.rs`, `overlay_finish`                                                                                              | The page draws the final image (Konva export) and sends it to Rust as raw bytes over IPC.                                                                                      |

Questions 3, 4 and 5 have no marker in version 0.1.

## Version 0.2

The questions below were asked for version 0.2 (`OQ-M2-n`), and so were the design decisions (`D-M2-n`).
Each default is adopted as written in the version 0.2 requirements. Where a default concerns Windows,
it is adopted as code only: nothing of it has run on Windows (see `L-WIN-RUNTIME` in
`docs/known-limitations.md`).

| Question | Where the default lives                                                         | Default adopted                                                                                                                                      |
| -------- | ------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| OQ-M2-1  | `src-tauri/src/tray.rs`, `MenuAction::OpenRecent`                               | A click on a recent capture in the tray opens the editor, not the quick card.                                                                        |
| OQ-M2-2  | `src/windows/overlay/components/InlineToolbar.vue`                              | The overlay toolbar has Insert image and Pin, and Select as a button. There is no OCR button.                                                        |
| OQ-M2-3  | `src/windows/settings/components/EditorTab.vue`                                 | The options that belong to v0.3 are shown disabled with a "v0.3" hint; stored values are kept. Arrows stay straight. See `L-EDITOR-V03`.             |
| OQ-M2-4  | `src/locales/en.json`, key `tool.mosaic`                                        | One tool id `mosaic`, labelled "Mosaic" everywhere.                                                                                                  |
| OQ-M2-5  | `src/windows/editor/components/EditorToolbar.vue`                               | The editor toolbar has Select first and Crop last, and Insert image after Step.                                                                      |
| OQ-M2-6  | `crates/glintshot-core/src/settings/schema.rs`, `Shortcuts::defaults`           | On Windows the shortcuts for window, full screen and recapture stay unassigned; the tray shows them without an accelerator.                          |
| OQ-M2-7  | `crates/glintshot-platform/src/capture/win_layout.rs`, `WgcSwitch`              | Windows capture uses WGC first and falls back to its own GDI copy after an error. Both are unverified.                                               |
| OQ-M2-8  | `crates/glintshot-core/src/shortcut/reserved.rs`, `is_reserved`                 | A fixed list of combinations that the system reserves warns on both platforms.                                                                       |
| OQ-M2-9  | `src-tauri/src/pin_windows.rs`, `PinWindowConfig` (`focused: false`)            | A pin never takes the focus when it appears; right-click, `Esc` and `⌘W` act only after a click on it.                                               |
| OQ-M2-10 | `crates/glintshot-core/src/capture/driver.rs`, the `CaptureMode::Recapture` arm | Recapture without a stored area falls back to area mode.                                                                                             |
| OQ-M2-11 | `src-tauri/src/window_manager.rs`, `needs_dock` and `sync_dock`                 | The Dock icon goes when the last editor, Settings or welcome window closes.                                                                          |
| D-M2-1   | `crates/glintshot-core/src/capture/driver.rs`, `capture_overlays`               | The window list is read once when the capture starts, not on every pointer move.                                                                     |
| D-M2-2   | `crates/glintshot-core/src/app_state.rs`, `LastArea`                            | The last area is stored as a physical rectangle with its scale, matched by monitor id and then by monitor name and size.                             |
| D-M2-3   | `crates/glintshot-core/src/capture/driver.rs`, `capture_direct`                 | Full screen capture uses the monitor under the cursor and goes straight to the post-capture actions without an overlay.                              |
| D-M2-4   | `src-tauri/capabilities/pin.json`                                               | Pin windows are labelled `pin-<n>` and the capability matches `pin-*`.                                                                               |
| D-M2-5   | `src-tauri/capabilities/editor.json`                                            | Editor windows are labelled `editor-<n>`, several may be open (at most 4, see `L-CAPS`) and each owns its bitmap.                                    |
| D-M2-6   | `src/annotation/style.ts`                                                       | Stroke widths and the palette are those of version 0.1.                                                                                              |
| D-M2-7   | `src/annotation/viewport.ts`, `ZOOM_STEPS`                                      | The editor zoom steps are 10, 25, 50, 100, 200, 400 and 800 %.                                                                                       |
| D-M2-8   | `crates/glintshot-core/src/shortcut.rs`, modifier text                          | Windows shows modifiers as `Ctrl`, `Alt`, `Shift` and `Win`; a combination with the Windows key is a warning that can be accepted with "Use anyway". |
