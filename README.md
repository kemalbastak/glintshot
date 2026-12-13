# Glintshot

Glintshot is a screenshot tool that lives in the menu bar of macOS. A Windows version is written but has
not been run yet (see "What is verified"). Press a shortcut, drag over the part of the screen you want, mark it up, and the result goes to the
clipboard and a small preview card.

It is version 0.2. In it: capture of an area, of a window, of the full screen and of the last area
again, the drawing tools, saving, the quick card (with Edit, Pin and drag out), the editor, pinned
captures, Settings (General, Shortcuts and Editor tabs) and the welcome window. The clipboard history and
text capture come in later versions. See `docs/known-limitations.md` for what is missing.

The default capture shortcuts on macOS are Command-Shift-D for an area, Option-Shift-2 for a window,
Option-Shift-3 for the full screen and Option-Shift-4 for the last area again. On Windows only Capture
area has a default, Ctrl-Shift-D, unverified. You can change them in the Shortcuts tab of Settings.

## What is verified

| Platform | State                                                                                                                                                                                                                                                                                                                 |
| -------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| macOS    | Built and tested on one Mac (Apple Silicon, macOS 26). The automated tests pass. The checks that need a person, the Screen Recording permission or other hardware are listed in `docs/performance.md` and have not been run. Dragging a capture out of the card (S9) is implemented and waiting for its manual check. |
| Windows  | Implemented, not verified. The code type-checks for `x86_64-pc-windows-msvc` on the Mac and its decisions are covered by tests that run on the Mac. It has never run on Windows. A Windows list for a person with a Windows 10 21H2 or Windows 11 PC is in `docs/performance.md`.                                     |

The CI workflow in `.github/workflows/ci.yml` has never run, because nothing was pushed. The Windows job
and the WebDriver smoke job (`e2e/windows-smoke.mjs`, non-blocking) are written but have not run either.
See `L-WIN-RUNTIME` in `docs/known-limitations.md` for the Windows items one by one.

## Build and run on macOS

Run these two lines in every terminal that builds the app:

```sh
. "$HOME/.cargo/env"
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
```

`DEVELOPER_DIR` is needed because the Command Line Tools linker does not match the newest macOS SDK, so
linking fails without it. Pointing at the full Xcode app fixes that. The alternative is to keep the
Command Line Tools and set `SDKROOT` to an older SDK, for example
`export SDKROOT=/Library/Developer/CommandLineTools/SDKs/MacOSX26.sdk`.

Then:

```sh
pnpm install
pnpm tauri dev
```

You need Node 24 (see `.node-version`), pnpm 10.6.2 and the Rust toolchain in `rust-toolchain.toml`
(installed by rustup on first use).

Other commands:

| Command                                               | What it does                                                                   |
| ----------------------------------------------------- | ------------------------------------------------------------------------------ |
| `pnpm build`                                          | Builds the web pages into `dist/`. Run it before any `cargo` command.          |
| `pnpm test`                                           | Unit tests (Vitest). It also needs `cargo` on the path.                        |
| `pnpm test:canvas`                                    | Drawing tests in WebKit. Run `pnpm exec playwright install webkit` once first. |
| `pnpm lint`, `pnpm typecheck`                         | Lint and type check.                                                           |
| `pnpm check:arch`                                     | Architecture checks. It also needs `cargo` on the path.                        |
| `pnpm check:docs`                                     | Checks that `docs/known-limitations.md` has every entry.                       |
| `cargo test -p glintshot-core --features mock`        | Core tests. Without `--features mock` the pipeline tests do not run.           |
| `cargo test -p glintshot-platform`                    | Platform tests.                                                                |
| `cargo test -p glintshot-app --features test-harness` | App tests.                                                                     |

### Build an installable app

```sh
pnpm tauri build --bundles app,dmg
```

The result is in `target/release/bundle/`. The build is signed ad hoc (`signingIdentity` is `-`), so it
needs no secrets. Two things that can go wrong on a Mac:

- If bundling stops with `option -r not recognized`, a Python `xattr` is shadowing the system one. Run
  `export PATH="/usr/bin:$PATH"` in that terminal and build again.
- Making the dmg asks Finder for permission through AppleScript. In a terminal where you cannot answer
  that prompt, set `CI=true` for the build; the dmg is then built without Finder.

To test the permission flow with a stable signature, build with your own Apple Development identity:

```sh
APPLE_SIGNING_IDENTITY="<your Apple Development identity>" pnpm tauri build --debug
```

## Screen Recording permission

macOS only lets an app capture the screen after you allow it under System Settings, Privacy and
Security, Screen Recording. Glintshot asks the first time you capture. If you refuse, the welcome window
explains how to turn it on and shows the status once you have. When you run from source, macOS attaches
the permission to the program that started it (your terminal or the built app), and a rebuild can ask
again.

## Privacy

Glintshot only contacts GitHub to check for updates; you can turn this off. About once a day it asks for
one file that names the newest version, and downloads that version if it is newer than yours. The requests
contain neither your version of Glintshot nor anything that identifies you, but GitHub sees your IP address
and which file you download. An update is only accepted if its signature matches. A build without an update key, such as one
you build from source, makes no connection at all. There are no analytics and no remote content: fonts and
icons are bundled, and the page security policy allows no remote address. The log files in
`~/Library/Application Support/app.glintshot.Glintshot/logs` record identifiers, kinds, sizes and
timings only, never image bytes, file contents or capture paths. The data folder is readable by you
only (on macOS; Windows has no such modes, see `L-WIN-MODES` in `docs/known-limitations.md`). The captures you save go only where you choose, by default to a `Glintshot` folder in your Pictures
folder.

Glintshot also keeps the last 3 captures for Recent captures in the tray menu, as PNG files in
`~/Library/Application Support/app.glintshot.Glintshot/recents`. Hiding something in the editor changes
what you then save or copy from the editor. It does not change the recent capture, which stays as it was
before the edit, or what was copied to the clipboard when you captured, which stays there until something
replaces it. Open pins, and files that you dragged out or saved before the edit, can also still show it. A
fourth capture deletes the oldest recent one. To remove them all, quit Glintshot and delete the PNG files in
that folder. See `L-EDIT-ORIGINAL` in `docs/known-limitations.md` for the details and the folder on Windows.

## Menu bar and Dock

The product plan calls for no Dock icon and no app menu. Glintshot installs a small hidden app menu so
that copy, paste, cut, select all and undo work in text fields. While the Dock icon is visible, because
an editor, Settings or the welcome window is open, the macOS menu bar shows `Glintshot` and `Edit`. Pins
alone show no Dock icon. Command-W closes an editor, after asking when it has unsaved changes, and a pin.
It does not close Settings or the welcome window; use the close button in the title bar.

## Bundle identifier

The bundle identifier `app.glintshot.Glintshot` (`src-tauri/tauri.conf.json`) is a placeholder, and the
final one is not decided yet (open question 6). The data folder name above follows it.

## License

The license is undecided. There is no `LICENSE` file yet, and the crates are not published. See
`docs/open-question-markers.md`.

## More

- `CONTRIBUTING.md`: how to work on the project.
- `SECURITY.md`: how to report a security problem.
- `docs/known-limitations.md`: what 0.2 does not do.
- `docs/performance.md`: measurements and the manual checks that are still open.
