# Glintshot 0.3.0

## What is new

- Text recognition (OCR): choose "Capture text" in the tray menu or press its shortcut and drag over text, or
  press "Copy text" in the toolbar of a selection. The text goes to the clipboard and is read on your computer.
- Redaction: blur and solid fill next to pixelate. A stored mosaic intensity of 1 to 5 now draws larger
  cells than before, so an old setting hides more.
- Arrow styles: the default arrow style becomes curved. Pick another style in the editor or in Settings.
- About tab in Settings: version, project links, the licences of the parts Glintshot is built from and the
  state of updates.
- Updates: Glintshot checks for a new version, downloads it and installs it only after "Restart to update".
  Installing at a quit is built in but still turned off, see E14.4-3 below.
- Installers: a dmg for macOS (Apple Silicon and Intel in one app), a per-user installer for
  Windows, a Homebrew cask and a winget manifest.

## How to install

- macOS, dmg: open `Glintshot_0.3.0_universal.dmg` and drag Glintshot to Applications. It needs macOS 13 or
  later and holds code for Apple Silicon and for Intel; nobody has run it on an Intel Mac. macOS blocks a build that is not notarized the first time:
  open System Settings, Privacy & Security, and choose "Open Anyway".
- macOS, Homebrew: `brew install --cask kemalbastak/glintshot/glintshot`, from the tap of the project.
- Windows, installer: run `Glintshot_0.3.0_x64-setup.exe`. It installs for the current user and needs no
  administrator rights. If the installer is not signed, SmartScreen shows "Windows protected your PC": choose
  "More info" and "Run anyway". The installer may download the Microsoft WebView2 runtime while it runs; that
  download is made by the Microsoft bootstrapper, outside Glintshot.
- Windows, winget: `winget install Glintshot.Glintshot`, once the package is accepted.

## Updates and privacy

Glintshot only contacts GitHub to check for updates; you can turn this off in Settings, About. The check
asks `github.com` for one small file, `latest.json`, about once a day. A download comes from `github.com` and
from the GitHub release hosts that it redirects to. The requests carry no body, no cookie and no query, and
the only headers are `accept`, `host` and `user-agent`. They contain nothing about you, your captures or your
version of Glintshot; GitHub sees your IP address and which file you download. The names of the release hosts
have not been observed on a real run yet. Every update is checked against the public key built into the app
before it is installed. The Privacy section of `README.md` has the details.

Downloaded updates wait in the folder `<data>/updates/` of the app data folder. The folder is emptied at the
next start. After a crashed install, install the new version by hand with the dmg or the installer; your
settings and captures are not touched. Folders named `tauri_current_app*` and `tauri_updated_app*` can stay
behind next to the app or in the temporary folder of the system; you can delete them.

## Upgrading from 0.2.0

0.2.0 has no updater: install 0.3.0 by hand once. Your settings and captures stay where they are. From 0.3.0
on, updates arrive through the app.

## What was verified

- Checked by tests and scripts on macOS: text recognition on fixtures, the three mosaic modes, the arrow
  styles, the update schedule and its rules, the configuration of the installers, the update file, the cask
  and winget files, and the checks for secrets, licences and network use.
- Not run by a person on macOS: the real hotkey and tray paths of text capture, the install at a quit, an
  update from a disk image and from a read-only folder, the universal dmg on an Intel Mac, and notarization.
  They are rows in `docs/performance.md`.
- Not run on Windows: text recognition, the installer, the update on Windows, the link opener and winget
  validation are not verified. They are listed for a person with a Windows PC. The automated tests of
  version 0.2 ran on a GitHub-hosted Windows machine, and the app started there.
- Needs the owner: signing, notarization, the update key, publishing and the first run of the release
  workflow. Until then the macOS build is signed ad hoc and the installer is not signed.

## Known limitations

- E14.4-3: the restart rule for updates, with the install at a quit still waiting for a manual check.
- L-UPDATE-FIRST: 0.2.0 cannot update itself, see "Upgrading from 0.2.0".
- L-MOSAIC-STRENGTH: Pixelate and Blur show averaged blocks and large text can stay readable. Use Solid for
  passwords, numbers and anything secret.
- L-OCR-LANG and L-OCR-ANNOTATIONS: text recognition chooses its languages itself, reads Turkish `İ` at the
  start of a word less well and also reads text you drew.
- L-CG-OBSOLETE: macOS capture uses an interface that Apple has marked obsolete.
- L-UNSIGNED-WIN and L-WIN-UNINSTALLER: the Windows installer is not signed until the owner has a signing
  service, and the uninstaller is not signed even then.
- The other limitations are listed in [known-limitations.md](../known-limitations.md).

## Checksums

<!-- checksums -->
