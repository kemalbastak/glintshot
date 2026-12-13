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
