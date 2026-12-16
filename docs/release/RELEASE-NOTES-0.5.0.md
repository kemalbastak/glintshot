# Glintshot 0.5.0

This version changes three things you may notice at once: only three shortcuts have a default, lines drawn on a
Retina display are twice as thick for the same setting, and Glintshot reads the text in the pictures of your
clipboard history on your computer. Read "What changes for you" before you update.

## What changes for you

- Shortcuts. The defaults are Command-Shift-D for an area, Option-Shift-3 for the full screen and
  Command-Shift-V for the clipboard history (on Windows Ctrl-Shift-D and Ctrl-Shift-V). At the first start,
  a shortcut that still has its old default is cleared: Option-Shift-4 (Recapture last area), Option-Shift-5
  (Capture text) and Option-Command-V (Paste next from queue). A shortcut that you changed stays. Assign new
  ones in Settings, Shortcuts. The tray menu keeps Recapture last area and Capture text.
- Capture window is gone. Its shortcut (Option-Shift-2), its row in Settings and in the tray menu, and the Space
  key that switched to it are removed. In every area capture the window under the pointer is highlighted while
  nothing is selected: a click picks that window, a drag selects an area, and a click on no window cancels.
- Thicker lines on Retina. Thickness is a slider from 1 to 60 pt in the capture toolbar, in the editor and in
  Settings. Thin, medium and thick become 2, 4 and 7 pt, and one pt is one pixel on a normal display and two on
  a Retina display. The same level gives a line twice as thick on Retina as in 0.4, and the same line on a
  normal display.
- Text in pictures. Glintshot reads the pictures in the history on your computer, one at a time in the
  background, and a search finds their words. Lines that look like a card number, an IBAN or an access key are
  not kept. To switch it off, clear "Make text in images searchable" in Settings, Clipboard.
- Going back to 0.4. Version 0.4 reads the new settings with a warning and takes medium for a thickness it
  cannot read. It does not open the new history and leaves its files as they are: it says the history was made by
  a newer Glintshot. Pressing "Clear all history" in 0.4 then deletes it.

## What is new

- Shutter flash and sounds. Finishing a capture with Done, Copy, Save or Pin flashes the captured area, with a
  switch under Settings, General (on by default; not shown while the system is set to reduce motion). The shutter sound
  starts with the flash. A new switch, "Play a sound when something is copied" in Settings, Clipboard, is off by
  default.
- Start a capture with the keyboard. Arrows move a crosshair (10 px, 100 with Shift, 1 with Option or Alt), Space
  sets the first and the second corner, Tab and Shift-Tab walk through the windows, Enter takes the highlighted
  window and Esc steps back.
- Thickness with a live sample. The sample follows the slider, a selected shape changes with it, and arrow heads
  and the highlighter stay usable at 60 pt.
- Preview. Space on a card opens a large view of the item with its details and, for a picture, "Text in image"
  with a Copy button. The arrow keys move to the next item, Space and Esc close it. With text in the search,
  Space types a space.
- Open in editor. Command-E in the list, E in the preview, or the button in either one opens a picture of the
  history in the editor. The item itself is not changed.
- Sections of your own. Up to 20, named with 1 to 40 characters, created with "+" in the header, renamed, moved
  and deleted from the menu of the tab. Deleting a section keeps its items. Items in a section are not deleted
  for age, for the limit of items or for the budget of images.
- Paste queue. Command-K, or "Add to queue" in the row of actions, adds the selected item to the queue. The same
  key or "Remove from queue" takes it out again. The chip in the header shows the count. "Paste next from queue"
  pastes the first item into the app in front: assign a shortcut, or use the tray row (shown while the queue
  holds items) or the chip menu. The queue holds up to 100 items and is empty after a restart.
- Apple Passwords is left out of the history while "Don't save items copied from password managers" is on.
- Large images (over 50 megapixels) are stored with less memory, and a copy whose text is not valid UTF-8 stays
  listed, previewed and pasteable, with the bad bytes shown as the replacement character.
- English and Turkish texts for all of it.

## How to install

- macOS, dmg: open `Glintshot_0.5.0_aarch64.dmg` and drag Glintshot to Applications. It needs macOS 13 or
  later on an Apple silicon Mac (M1 or newer). There is no Intel build. macOS blocks a build that is not
  notarized the first time: open System Settings, Privacy & Security, and choose "Open Anyway".
- macOS, Homebrew: `brew install --cask kemalbastak/glintshot/glintshot`, from the tap of the project.
- Windows, installer: run `Glintshot_0.5.0_x64-setup.exe`. It installs for the current user and needs no
  administrator rights. If the installer is not signed, SmartScreen shows "Windows protected your PC": choose
  "More info" and "Run anyway". The installer may download the Microsoft WebView2 runtime while it runs; that
  download is made by the Microsoft bootstrapper, outside Glintshot.
- Windows, winget: `winget install Glintshot.Glintshot`, once the package is accepted.

## Your data

The settings, the app state and the history are moved to a new format at the first start, each once. The
history is in the folder `history` of the data folder: `~/Library/Application Support/app.glintshot.Glintshot/history`
on macOS and `%APPDATA%\app.glintshot.Glintshot\history` on Windows (unverified). It is not encrypted. The text
read from pictures is kept in its database, and "Clear all history" removes it. On macOS the folder and its files
are readable by you only. The history makes no network connection.

Moving the app to the Trash does not delete the data folder. To remove everything, quit Glintshot and delete
the data folder. The README has the limits and the privacy rules in full.

## Updates and privacy

Glintshot only contacts GitHub to check for updates; you can turn this off in Settings, About. Reading pictures
and everything else added in 0.5 happens on your computer and makes no connection. The Privacy section of
`README.md` lists what an update check requests and sends. Every update is checked against the public key built
into the app before it is installed.

## Upgrading

- From 0.4: the first start moves the settings and the history to the new format. Copy the data folder first if
  you want to be able to go back. Afterwards Glintshot reads the pictures that are already in the history, newest
  first. A dense full-screen page took about 2 s to read in the measurement. It rests as long as each read took
  and stops while you capture, so a large history needs some time.
- From 0.2.0: 0.2.0 has no updater: install 0.5.0 by hand once. Your settings and captures stay where they
  are. From then on, updates arrive through the app.

## What was verified

- Checked by tests and scripts on macOS: the move of the shortcuts and the thickness values, the window pick
  and the keyboard start with made-up input, line, arrow head and highlighter widths at 1x and 2x, which action
  flashes and sounds, the reading of pictures in a separate process, the check for secret lines, the new history
  format, sections, the paste queue and "Paste next" with mocks, and the key table of the shelf. Measured on
  one Mac: a search over 10,000 items, 2,000 of them with picture text, has a p95 of 11.1 ms, the thickness slider
  at 60 pt on a 5K image with 100 shapes needs 2.0 ms of work per frame in WebKit, and the dmg is 9.58 MB. The
  numbers are in `docs/performance.md`, "Numbers for NFR-M5".
- Not run by a person on macOS: the flash over a full-screen app, the sounds, the preview window, pasting from the
  queue into TextEdit, VoiceOver, the 8-hour idle run, and the time from the shortcut to the overlay and to the
  shelf. The run that measured the app had a locked session, so those numbers are PENDING there. They are rows
  in `docs/performance.md`.
- Not run on Windows: the flash, the sounds, the reading of pictures, the keyboard start, the preview and the paste
  queue. The Rust code type-checks for Windows on the Mac. The checks are listed for a person with a Windows PC.
- Needs the owner: signing, notarization, the update key, publishing and the first run of the release
  workflow. Until then the macOS build is signed ad hoc and the installer is not signed.

## Known limitations

- L-OCR-SECRET-LINES: a line of a picture that looks like a secret is missing from its text, and so is a
  harmless line that looks like one.
- L-OCR-SECRET-SPLIT: a secret that is split over lines in an unusual way can be missed.
- L-QUEUE-RESTART: the paste queue is not kept over a restart.
- L-EDIT-ORIGINAL: the history keeps a capture as you finished it, before any edit in the editor.
- E14.4-3: the restart rule for updates, with the install at a quit still waiting for a manual check.
- L-MOSAIC-STRENGTH: Pixelate and Blur show averaged blocks and large text can stay readable. Use Solid for
  passwords, numbers and anything secret.
- L-UNSIGNED-WIN and L-WIN-UNINSTALLER: the Windows installer is not signed until the owner has a signing
  service, and the uninstaller is not signed even then.
- The other limitations are listed in [known-limitations.md](../known-limitations.md).

## Checksums

<!-- checksums -->
