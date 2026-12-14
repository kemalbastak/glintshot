# Glintshot 0.4.0

Glintshot now keeps a clipboard history, and it is on by default: from the first start it saves what you copy
and your captures on your computer. To stop it, switch off "Save clipboard history" in Settings, Clipboard.
To delete what it saved, press "Clear all history" there.

## What is new

- Clipboard history: text, links, colors, images and the paths of copied files, with the app each item came
  from. Duplicates move to the top instead of adding a card. It keeps at most 5,000 items for 30 days (choose
  1, 7, 90 days or forever), and images use at most 2 GB. Pinned items are never deleted for age.
- Shelf: press Command-Shift-V (Ctrl-Shift-V on Windows) or choose "Clipboard history" in the tray menu. It
  opens at the bottom, top, left or right edge of the screen with the cursor, with the sections All, Pinned,
  Screenshots, Links and Code, a search that handles Turkish letters, and keys for paste, plain text, pin and
  delete.
- Paste back: Return on a card pastes it into the app that was in front. The first paste asks for
  Accessibility access on macOS. Without it, in a password field or in an elevated Windows program, the item
  stays on the clipboard and a message tells you to press Command-V yourself.
- Privacy: copies that an app marks as private, and copies from password managers, are not saved. Card
  numbers, IBANs and access keys are shown hidden until you hold Option, and they are not searchable. Add more
  apps under Excluded apps.
- Captures: every capture goes into the history as you finished it, before any edit, see `L-EDIT-ORIGINAL`.
  Switch off Images to stop that.
- Settings, Clipboard tab: position and size of the shelf, how long to keep items, the types to save, the
  privacy switches, the excluded apps and Clear all history.

Everything above for Windows is written but was not run there, see "What was verified".

## How to install

- macOS, dmg: open `Glintshot_0.4.0_aarch64.dmg` and drag Glintshot to Applications. It needs macOS 13 or
  later on an Apple silicon Mac (M1 or newer). There is no Intel build. macOS blocks a build that is not
  notarized the first time: open System Settings, Privacy & Security, and choose "Open Anyway".
- macOS, Homebrew: `brew install --cask kemalbastak/glintshot/glintshot`, from the tap of the project.
- Windows, installer: run `Glintshot_0.4.0_x64-setup.exe`. It installs for the current user and needs no
  administrator rights. If the installer is not signed, SmartScreen shows "Windows protected your PC": choose
  "More info" and "Run anyway". The installer may download the Microsoft WebView2 runtime while it runs; that
  download is made by the Microsoft bootstrapper, outside Glintshot.
- Windows, winget: `winget install Glintshot.Glintshot`, once the package is accepted.

## Your data

The history is in the folder `history` of the data folder: `~/Library/Application Support/app.glintshot.Glintshot/history`
on macOS and `%APPDATA%\app.glintshot.Glintshot\history` on Windows (unverified). It is not encrypted. On macOS
the folder and its files are readable by you only. The history makes no network connection.

Moving the app to the Trash does not delete the data folder. To remove everything, quit Glintshot and delete
the data folder. The README has the limits and the privacy rules in full.

## Updates and privacy

Glintshot only contacts GitHub to check for updates; you can turn this off in Settings, About. The check
asks `github.com` for one small file, `latest.json`, about once a day. A download comes from `github.com` and
from the GitHub release hosts that it redirects to. The requests carry no body, no cookie and no query, and
the only headers are `accept`, `host` and `user-agent`. They contain nothing about you, your captures, your
clipboard or your version of Glintshot; GitHub sees your IP address and which file you download. The names of
the release hosts have not been observed on a real run yet. Every update is checked against the public key
built into the app before it is installed. The Privacy section of `README.md` has the details.

Downloaded updates wait in the folder `<data>/updates/` of the app data folder. The folder is emptied at the
next start. After a crashed install, install the new version by hand with the dmg or the installer; your
settings, captures and clipboard history are not touched.

## Upgrading from 0.2.0

0.2.0 has no updater: install 0.4.0 by hand once. Your settings and captures stay where they are. The history
starts empty at the first start and saves from then on. From 0.4.0 on, updates arrive through the app.

## What was verified

- Checked by tests and scripts on macOS: what the history saves and leaves out, duplicates, limits, search,
  retention, recovery of a damaged history, the placement of the shelf, the order of a paste, the Clipboard
  tab, and the checks for secrets, licences and network use. Measured on one Mac with 5,000 items: the shelf
  opens in 67 ms (p95), a search over 10,000 items takes 9.7 ms (p95), the idle CPU is 0.06 % over 10 minutes,
  and the idle memory is 134 MB. The numbers are in `docs/performance.md`.
- Not run by a person on macOS: the real shortcut, the Dock at each edge, paste into TextEdit after the
  Accessibility grant, copies from password managers, the 8-hour idle run, the memory and start time with the
  real clipboard, the time from the capture shortcut to the overlay with the real capturer, and the
  network check. They are rows in `docs/performance.md`.
- Not run on Windows: the whole history, the shelf next to the taskbar, paste with Ctrl+V, the privacy
  formats, the file lists and the access rights of the folder. The checks are listed for a person with a
  Windows PC. The Rust code type-checks for Windows on the Mac; the C code of SQLite is compiled only on a
  Windows machine.
- Needs the owner: signing, notarization, the update key, publishing and the first run of the release
  workflow. Until then the macOS build is signed ad hoc and the installer is not signed.

## Known limitations

- L-HIST-UNKNOWN-APP: a copy whose app cannot be told is not saved while password managers or other apps
  are excluded.
- E14.3-10: a copy made by a program in the background is filed under the app in front.
- L-EDIT-ORIGINAL: the history keeps a capture as you finished it, before any edit in the editor.
- E14.4-3: the restart rule for updates, with the install at a quit still waiting for a manual check.
- L-MOSAIC-STRENGTH: Pixelate and Blur show averaged blocks and large text can stay readable. Use Solid for
  passwords, numbers and anything secret.
- L-UNSIGNED-WIN and L-WIN-UNINSTALLER: the Windows installer is not signed until the owner has a signing
  service, and the uninstaller is not signed even then.
- The other limitations are listed in [known-limitations.md](../known-limitations.md).

## Checksums

<!-- checksums -->
