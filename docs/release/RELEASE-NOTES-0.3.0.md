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

- macOS, dmg: open the dmg and drag Glintshot to Applications. macOS blocks a build that is
  not notarized the first time: open System Settings, Privacy & Security, and choose "Open Anyway".
- macOS, Homebrew: `brew install --cask kemalbastak/glintshot/glintshot`, from the tap of the project.
- Windows, installer: run `Glintshot_0.3.0_x64-setup.exe`. It installs for the current user and needs no
  administrator rights. If the installer is not signed, SmartScreen shows "Windows protected your PC": choose
  "More info" and "Run anyway". The installer may download the Microsoft WebView2 runtime while it runs; that
  download is made by the Microsoft bootstrapper, outside Glintshot.
- Windows, winget: `winget install Glintshot.Glintshot`, once the package is accepted.

## Updates and privacy

Glintshot only contacts GitHub to check for updates; you can turn this off in Settings. The check asks
`github.com` for one small file, `latest.json`. A download comes from `github.com` and from the GitHub
release hosts that it redirects to. The requests contain nothing about you or your captures; GitHub sees your
IP address and which file you download. Every update is checked against the public key built into the app
before it is installed.

Downloaded updates wait in the folder `<data>/updates/` of the app data folder. The folder is emptied at the
next start. After a crashed install, install the new version by hand with the dmg or the installer; your
settings and captures are not touched. Folders named `tauri_current_app*` and `tauri_updated_app*` can stay
behind next to the app or in the temporary folder of the system; you can delete them.

## Upgrading from 0.2.0

0.2.0 has no updater: install 0.3.0 by hand once. Your settings and captures stay where they are. From 0.3.0
on, updates arrive through the app.

## What was verified

- Checked by tests and scripts on macOS: the configuration of the installers, the update file, the cask and
  winget files, and the checks for secrets, licences and network use.
- Not run on Windows: the installer, the update on Windows and winget validation are not verified. They are
  listed for a person with a Windows PC.
- Needs the owner: signing, notarization, the update key, publishing and the first run of the release
  workflow. Until then the macOS build is signed ad hoc and the installer is not signed.

## Known limitations

- E14.4-3: the restart rule for updates, with the install at a quit still waiting for a manual check.
- The other limitations are listed in [known-limitations.md](../known-limitations.md).

## Checksums

<!-- checksums -->
