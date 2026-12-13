# Glintshot 0.3.0

## What is new

- Text recognition (OCR): copy the text of a capture from the quick card and the editor.
- Redaction: blur and solid fill next to pixelate. A stored mosaic intensity of 1 to 5 now draws larger
  cells than before, so an old setting hides more.
- Arrow styles: the default arrow style becomes curved. Pick another style in the editor or in Settings.
- About tab in Settings: version, project links, the licences of the parts Glintshot is built from and the
  state of updates.
- Updates: Glintshot checks for a new version, downloads it and installs it only after "Restart to update"
  or at a quit while both update switches are on.
- Installers: a signed-ready dmg for macOS (Apple Silicon and Intel in one app), a per-user installer for
  Windows, a Homebrew cask and a winget manifest.

## How to install

- macOS, dmg: open the dmg and drag Glintshot to Applications. A build that is not notarized needs a
  right-click on the app and "Open" the first time.
- macOS, Homebrew: `brew install --cask <owner>/glintshot/glintshot`, from the tap of the project.
- Windows, installer: run `Glintshot_0.3.0_x64-setup.exe`. It installs for the current user and needs no
  administrator rights. If the installer is not signed, SmartScreen shows "Windows protected your PC": choose
  "More info" and "Run anyway". The installer may download the Microsoft WebView2 runtime while it runs; that
  download is made by the Microsoft bootstrapper, outside Glintshot.
- Windows, winget: `winget install Glintshot.Glintshot`, once the package is accepted.

## Updates and privacy

Glintshot only contacts GitHub to check for updates; you can turn this off in Settings. The check asks
`github.com` for one small file, `latest.json`. A download comes from `github.com` and from the download
hosts of GitHub under `githubusercontent.com` that it redirects to. Nothing else is sent, and nothing about
your captures. Every update is checked against the public key built into the app before it is installed.

Downloaded updates wait in the folder `<data>/updates/` of the app data folder. The folder is emptied at the
next start. If an install ends in a crashed install, nothing is lost: start the old version again, or
install the new version by hand with the dmg or the installer; the next start removes the leftovers.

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
