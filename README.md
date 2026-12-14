# Glintshot

Glintshot is a screenshot tool that lives in the menu bar of macOS. Press a shortcut, drag over the part of
the screen you want, mark it up or copy the text in it, and the result goes to the clipboard and a small
preview card. It also keeps a history of what you copy. A Windows version is written, but nobody has used it
on Windows yet (see "What is verified").

It is version 0.4. In it: capture of an area, of a window, of the full screen and of the last area again;
text capture, which reads the text in a selection and copies it; the drawing tools with straight, curved and
double-headed arrows; Pixelate, Blur and Solid mosaics; saving; the quick card (with Edit, Pin and drag out);
the editor; pinned captures; Settings (General, Shortcuts, Editor, Clipboard and About tabs) and the welcome
window. The clipboard history saves what you copy, and your captures, and shows it in a shelf that opens with
Command-Shift-V (Ctrl-Shift-V on Windows) or from the tray menu: search, pin, and paste an item back into the
app you came from. It is on by default, see "What stays on your disk" for what it saves and how to switch it
off. Glintshot looks for new versions on GitHub and installs one when you press "Restart to update", see
"Privacy". See `docs/known-limitations.md` for what is missing.

The default capture shortcuts on macOS are Command-Shift-D for an area, Option-Shift-2 for a window,
Option-Shift-3 for the full screen, Option-Shift-4 for the last area again and Option-Shift-5 for text. On
Windows only Capture area has a default, Ctrl-Shift-D, unverified. You can change them in the Shortcuts tab
of Settings.

## Install

Releases are on https://github.com/kemalbastak/glintshot/releases. Version 0.4.0 is not published yet: the
owner signs and publishes it, see `docs/release/OWNER-STEPS.md`. Until then, build it from source (below).

- macOS, dmg: open `Glintshot_0.4.0_aarch64.dmg` and drag Glintshot to Applications. It is built for macOS 13
  or later and for Apple silicon (M1 and newer) only. Intel Macs are not supported: there is no Intel build.
  A build that is not notarized is blocked the first time: open System Settings,
  Privacy & Security, and choose "Open Anyway".
- macOS, Homebrew: `brew install --cask kemalbastak/glintshot/glintshot`, once the owner has published the
  tap `kemalbastak/homebrew-glintshot`.
- Windows, installer: run `Glintshot_0.4.0_x64-setup.exe`. It installs for the current user and needs no
  administrator rights. If the installer is not signed, SmartScreen shows "Windows protected your PC":
  choose "More info" and "Run anyway". If WebView2 is missing, the installer starts the Microsoft
  bootstrapper, which downloads the WebView2 runtime from Microsoft. Glintshot does not make that
  download.
- Windows, winget: `winget install Glintshot.Glintshot`, once the manifest is accepted by winget-pkgs.

None of the commands above was run: nothing is published to install from yet.

Version 0.2.0 has no updater. Install 0.4.0 by hand once; later versions arrive through the app.

## What is verified

| Platform | State                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| macOS    | Built and tested on one Mac (Apple Silicon, macOS 26). The automated tests pass. The checks that need a person, the Screen Recording permission or other hardware are listed in `docs/performance.md` and have not been run. Dragging a capture out of the card (S9) is implemented and waiting for its manual check, as are the install at a quit (S20).                                                                                        |
| Windows  | Implemented, not verified. The code type-checks for `x86_64-pc-windows-msvc` on the Mac, its decisions are covered by tests that run on the Mac, and the automated tests ran on a GitHub-hosted Windows machine. The app started there. Nobody has used it on Windows, and text capture, the installer, updates and the link opener were never run. The lists for a person with a Windows 10 21H2 or Windows 11 PC are in `docs/performance.md`. |

The CI workflow in `.github/workflows/ci.yml` ran on 2026-12-13 for the code of version 0.2: every step was
green on a GitHub-hosted macOS machine and on a Windows machine. The WebDriver smoke job
(`e2e/windows-smoke.mjs`, non-blocking) did not reach the app on that run. A fix is in the workflow and has
not run. The release workflow (`.github/workflows/release.yml`) has not run. Signing, notarization and
publishing need the owner. See `L-WIN-RUNTIME` in `docs/known-limitations.md` for the Windows items one by
one.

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
| `pnpm check:licenses`, `pnpm check:secrets`           | Checks the licence list against the dependencies, and scans for keys.          |
| `pnpm release:check`                                  | Checks the release files. With `--build` it also builds the app and the dmg.   |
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

Glintshot only contacts GitHub to check for updates; you can turn this off. There are no analytics, no
account and no remote content: fonts and icons are bundled, and the page security policy allows no remote
address. Text capture reads the picture on your computer and sends nothing. The log files in
`~/Library/Application Support/app.glintshot.Glintshot/logs` record identifiers, kinds, sizes and timings
only, never image bytes, file contents, recognised text or capture paths. The data folder is readable by you
only (on macOS; Windows has no such modes, see `L-WIN-MODES` in `docs/known-limitations.md`). The captures
you save go only where you choose, by default to a `Glintshot` folder in your Pictures folder. The clipboard history stays on your computer too,
see "What stays on your disk".

### What is requested, and when

- A check is one HTTPS request for the file `latest.json` on `github.com`. Automatic checks run about once a
  day, the earliest one a minute after Glintshot starts. You can also press "Check for updates" in Settings,
  About. After a failed check Glintshot tries again after one hour and after six hours.
- A download is one HTTPS request for the update file that `latest.json` names. It happens only when a check
  found a newer version and "Download updates automatically" is on, or when you press "Download".

Both requests have no body, no cookie, no account and no installation id, and the address carries no query.
Your version of Glintshot, your system and your processor are not sent. GitHub sees your IP address, the
time, the file you ask for and the headers below. A redirect to an address that is not `https` is refused.

### Headers of a request

| Header       | Content                                                                             |
| ------------ | ----------------------------------------------------------------------------------- |
| `accept`     | The media types the client takes.                                                   |
| `host`       | The server the request goes to.                                                     |
| `user-agent` | `tauri-plugin-updater/2.14.1`, the version of the update library, not of Glintshot. |

No other header is sent: no `cookie`, no `authorization`, no `referer`. A test in `src-tauri/tests/updater.rs`
records the headers of both requests on a local server and fails if one is added.

### GitHub release hosts

The check goes to `github.com`. The files are held by GitHub's release hosts, which `github.com` redirects
to. Their names have not been observed on a real run, so they are not listed here. The manual row
`M3-NETWORK` in `docs/performance.md` records them with Little Snitch or `nettop`, and this section names
them after that run.

### Turn it off

In Settings, About, switch off "Check for updates automatically": Glintshot then sends no request until you
press "Check for updates". Switch off "Download updates automatically" to be told about a new version and
download it yourself. A build without an update key and address, such as one you build from source, makes no
connection at all.

An update is accepted only if its signature matches the key in the app, and it is installed only when you
press "Restart to update". Installing at a quit is built in but turned off until a manual check has passed,
see `E14.4-3` in `docs/known-limitations.md`.

### What stays on your disk

Glintshot also keeps the last 3 captures for Recent captures in the tray menu, as PNG files in
`~/Library/Application Support/app.glintshot.Glintshot/recents`. Hiding something in the editor changes
what you then save or copy from the editor. It does not change the recent capture, which stays as it was
before the edit, or what was copied to the clipboard when you captured, which stays there until something
replaces it. Open pins, and files that you dragged out or saved before the edit, can also still show it. A
fourth capture deletes the oldest recent one. To remove them all, quit Glintshot and delete the PNG files in
that folder. See `L-EDIT-ORIGINAL` in `docs/known-limitations.md` for the details and the folder on Windows.

#### Clipboard history

The clipboard history is on by default. It saves what you copy (text, links, colors, images, and the paths
of copied files, not the files), your captures, and the name of the app each item came from. It lives in
the folder `history` of the data folder: `~/Library/Application Support/app.glintshot.Glintshot/history` on
macOS and `%APPDATA%\app.glintshot.Glintshot\history` on Windows (unverified). The file `history.db` holds the
text, and the folders `images` and `thumbs` hold the pictures. Nothing in it is encrypted, so anyone who can
read your files or a backup of them can read what you copied. On macOS the folder and its files are readable
by you only. The history makes no network connection, and the log never holds copied content.

It keeps at most 5,000 items. It deletes items older than 30 days (you can choose 1, 7, 90 days or forever)
and never deletes pinned items for age. Images may take up to 2 GB, and the oldest unpinned images go first.
Text over 1 MB is cut at 1 MB and an image over 50 megapixels is saved reduced.

It leaves out copies that an app marks as private, copies from password managers (1Password, Bitwarden,
KeePassXC, Dashlane, LastPass, Keychain Access, Proton Pass and Enpass, while "Don't save items copied from
password managers" is on), and copies from the apps you add under Settings, Clipboard, Excluded apps. A copy
whose app cannot be told is left out while an exclusion is on, see `L-HIST-UNKNOWN-APP` in
`docs/known-limitations.md`. Card numbers, IBANs and access keys are shown hidden until you hold Option, and
they are not searchable. They are still saved in the file and paste in full.

To stop saving, switch off "Save clipboard history" in Settings, Clipboard. What is saved stays. To delete
it, press "Clear all history" in the same tab, with or without keeping pinned items. To remove everything
when you uninstall, quit Glintshot and delete the data folder. Moving the app to the Trash does not delete it,
and the Homebrew cask lists the macOS data folder under `zap`. On Windows delete `%APPDATA%\app.glintshot.Glintshot`
after you uninstall (unverified).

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
- `docs/known-limitations.md`: what 0.4 does not do.
- `docs/performance.md`: measurements and the manual checks that are still open.
- `docs/release/RELEASE-NOTES-0.4.0.md` and `docs/release/OWNER-STEPS.md`: the notes of the release and what the
  owner does to publish it.
