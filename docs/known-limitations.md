# Known limitations

Things Glintshot 0.5 does not do, or does differently from what you might expect. Each entry names the
version that is planned to deal with it. `pnpm check:docs` fails if an entry is missing.

## What 0.5 does and does not cover

### L-WIN-RUNTIME — Windows is implemented but unverified

Target: checked by a person with a Windows PC, see the Windows lists in `docs/performance.md`

The code for Windows is written, and it type-checks for `x86_64-pc-windows-msvc` on the development Mac.
On 2026-12-13 the automated tests of version 0.2 ran on a GitHub-hosted Windows machine, and the app started
there: the tray was ready after 53 ms and the first page showed after 2.7 s. No person has used Glintshot on
Windows. The WebDriver smoke script did not reach the app on that run. None of the items below is verified.
Do not rely on any of them until the Windows lists have been run.

- FR-M2-30, capture of monitors: capture with Windows.Graphics.Capture and a GDI fallback, pixel sizes at
  125, 150 and 175 %, monitors with different scales, a monitor to the left of or above the main one.
  The app manifest declares Per-Monitor-V2 awareness.
- FR-M2-31, window list: which windows are offered, their bounds without the invisible border, and their
  order from front to back.
- FR-M2-32, shortcuts and system events: registering `Ctrl+Shift+D`, lock and unlock, sleep and wake,
  display changes.
- FR-M2-33, window policy: overlay over full screen apps, cards and pins that do not take the focus, and
  keeping every window out of captures.
- FR-M2-34, tray and start: tray icon and menu, a second start, launch at login, the name of the app that
  was captured, the capture sound.
- FR-M2-35, clipboard and folders: writing an image to the clipboard, the default save folder, the data
  folder.
- FR-M2-36, page addresses: frames and shots loaded from `http://glintshot.localhost`.
- FR-M2-22, drag out of the quick card: see `L-DRAG-OUT-WIN`.
- FR-M2-37, CI and the WebDriver smoke script: the tests ran on a GitHub-hosted Windows machine, the smoke
  script did not reach the app there. A fix for it is in `.github/workflows/ci.yml` and has not run.
- Text recognition with `Windows.Media.Ocr` (`M3-OCR-WIN`, `M3-MOSAIC-OCR-WIN`): which languages it reads
  depends on the language packs of the PC, see `L-OCR-LANG`. The same six mosaic sheets that Vision reads
  as unreadable were never given to this engine.
- The installer (`M3-INSTALLER-WIN`, `M3-WINGET-WIN`): the per-user installer, the WebView2 bootstrapper,
  the uninstaller (see `L-WIN-UNINSTALLER`) and the winget files were never built or run on Windows. The
  release workflow that builds and signs them has not run.
- The updater on Windows (`M3-UPDATE-WIN`): the passive install of the downloaded installer, the check
  whether the app can replace itself, and what happens when the installer does not start (`E14.4-3`).
- The link opener (`M3-LINKS-WIN`, `M3-ABOUT-WIN`): `ShellExecuteW` opens the project pages in the browser,
  and the About tab under WebView2 was never seen.
- Blur, the arrow styles and the style control under WebView2 (`M3-BLUR-LOOK-WIN`, `M3-ARROW-WIN`).
- The clipboard history (`M4-CLIP-WIN`, `M4-MARKERS-WIN`, `M4-MANAGERS-WIN`, `M4-SHELF-WIN`,
  `M4-PASTE-WIN`, `M4-PASTE-ELEVATED-WIN`, `M4-FILES-WIN`, `M4-ACL-WIN`): the clipboard listener, the
  privacy formats that password managers set, the excluded executables, the shelf next to the taskbar,
  pasting with `Ctrl+V`, and the access rights of the `history` folder were never run on Windows.
- The additions of 0.5 (`M5-FLASH-WIN`, `M5-SOUND-WIN`, `M5-OCR-CHILD-WIN`, `M5-KEYBOARD-WIN`,
  `M5-PASTE-NEXT-WIN`, `M5-SHELF-WIN`): the shutter flash window, the sound of a copy, the child process that
  reads the text of pictures, the keyboard start of a capture, "Paste next" while Alt is held, and the
  preview, sections and paste queue of the shelf were only type checked for Windows. Their decisions are
  tested with fixtures on the Mac.

The decisions inside each item are covered by tests that run on the Mac with fixtures and mocks. They show
that the code is right for the cases that were written down. They do not show that Windows behaves as
the code assumes.

### L-WIN-UNVERIFIED-LIST — The Windows checks are four lists

Target: checked by a person with a Windows PC

Every Windows behaviour that could not be proven on the Mac is a row in one of the four Windows lists in
`docs/performance.md`: "All manual checks for a Windows PC" (version 0.2 and earlier, `W-` ids), "Version
0.3: manual checks for a Windows PC" (`M3-` ids), "Version 0.4: manual checks for a Windows PC" (`M4-` ids)
and "Version 0.5: manual checks for a Windows PC" (`M5-` ids). The most doubtful rows come first. A row stays
unverified until someone has run it on a Windows 10 21H2 or Windows 11 PC and written the result down.
Windows on ARM is not claimed.

### L-WIN-MODES — No private file modes on Windows

Target: not scheduled

On macOS the data folder is made readable by you only (modes 0700 and 0600). Windows has no such modes.
Glintshot relies on the access rights that the user profile already has (`%APPDATA%` is private to the
user, SYSTEM and Administrators), and it does not change them. Unverified on Windows.

### L-HW-QA — Some hardware setups were checked only with test data

Target: checked by the project owner by hand, see the manual checks in `docs/performance.md`

Several monitors, mixed screen scales, a monitor to the left of the main one, unplugging a monitor
during a capture, 5K and 3x4K displays and macOS 13 to 15 were checked with fixtures and
a build, not on real hardware. The development Mac runs macOS 26 on Apple Silicon with one built-in
display and one extra display.

### L-SETTINGS-CMDW — Command-W does not close Settings or the welcome window

Target: not scheduled

The hidden app menu has no Close Window item, and these windows have no permission to close
themselves from a key press. Use the close button in the title bar.

### L-MENU-BAR — The menu bar shows Glintshot and Edit while the Dock icon is visible

Target: not scheduled

The product plan says the app has no app menu. Glintshot installs a small hidden app menu so that copy,
paste, cut, select all and undo work in text fields. While the Dock icon is visible, because an editor,
Settings or the welcome window is open, the macOS menu bar shows `Glintshot` and `Edit`. Pins alone show
no Dock icon.

### L-CAPS — At most 4 editors and 12 pins are open at once

Target: not scheduled

While four editors are open, a fifth is not opened: the oldest editor without unsaved changes is brought
to the front instead, and if all four have unsaved changes, the request is refused. Pinning a 13th capture shows "Close a pin first. Up to
12 can be open." The limits keep the memory of open windows bounded. How much memory
12 open pins use is not measured yet (Spike S13 in `docs/performance.md`).

### L-EDIT-ORIGINAL — Hiding something in the editor does not change copies made before the edit

Target: not scheduled

When you cover something with a mosaic or crop it away in the editor, the image that you then save or copy
from the editor no longer shows it. Copies that were made before the edit still do:

- Recent captures. Glintshot keeps the last 3 captures as they were when you finished them, before any edit
  in the editor. On macOS they are PNG files in
  `~/Library/Application Support/app.glintshot.Glintshot/recents`; on Windows the folder is
  `%APPDATA%\app.glintshot.Glintshot\recents` (unverified). They stay there when you quit, and the
  oldest one is deleted when a fourth capture is made. The app has no button that removes them. To remove
  them yourself, quit Glintshot, delete the PNG files in that folder (in Finder, choose Go › Go to Folder and
  paste the path) and start Glintshot again.
- The clipboard history. While saving is on and Images is one of the types to save (both are the default),
  Glintshot adds every capture to its history as you finished it, before any edit in the editor. The item
  stays in the Screenshots section of the shelf, and pasting it pastes the capture from before the edit,
  until the retention time ends (30 days by default) or you delete the item. To remove it, delete it in the
  shelf (⌘⌫), or use Settings, Clipboard, "Clear all history". Switching Images off, or saving off, stops
  new captures from being added but keeps the ones that are there. Opening such an item in the editor
  (⌘E, or "Open in editor" in the row of actions or the preview) works on a copy: the item stays as it was, and
  so does the text that was read from it (see `L-OCR-SECRET-LINES`).
- The clipboard. With "Copy to clipboard automatically" on, which is the default, or after Copy, the capture
  from before the edit stays on the clipboard until something else is copied. Copy in the editor replaces it
  with the edited image. A clipboard manager, or a clipboard history of the system, can keep the older image
  after that.
- Pins. A pin that is already open shows the capture from before the edit, and Copy and Save in its menu use
  that capture. The editor itself has no Pin and no drag out.
- The quick card. Edit on the card closes it. If you open the editor from Recent captures while the card of
  the same capture is still on the screen, the card still copies, saves and drags the capture from before the
  edit.
- Dragged files. A file that you already dragged out of the card stays where you dropped it. Glintshot's own
  copy in the `drag` folder is removed within a minute after the drag, or at the next start if Glintshot
  crashed before that (see `L-DRAG-FOLDER`).
- Saved files. Save in the editor replaces the last file that was saved from the same capture before the
  editor opened. If there is no such file, or it was changed, moved or deleted in the meantime, Save writes a
  new file. Every other file that you saved from the capture stays as it is, also one that you save from a pin
  or the card while the editor is open. Save as writes to the place you choose.
- The message after a failed save. "Choose folder…" on it saves the capture that failed to save, also when
  you have edited that capture since.
- Text recognition. Copying the text of a selection keeps no copy of the capture: the engine reads the
  exported picture, with mosaics applied and never the frame, and no recent capture or stored frame is
  made for it. The one copy that can outlive the read is the exported picture held by an engine thread
  that never returns from a piece of the picture. It is freed when that piece ends or when Glintshot
  quits, and text capture shows "Text recognition is still busy" until then. The test
  `text_recognition_knows_no_place_that_keeps_a_capture` in `crates/glintshot-core/src/ocr/mod.rs` checks
  that the recognition code names no store for captures. An update archive is not a capture and holds
  none.

A mosaic that you draw in the capture overlay, before you finish the capture, is already part of all of
these.

### L-LAYER-ORDER — Vector shapes are always above images and mosaics

Target: not scheduled

In the editor, inserted images and mosaics form one base layer in the order you made them, and arrows,
rectangles, lines, pen strokes, highlights, text and steps are always drawn above it. You cannot put an
arrow below an inserted image. This is on purpose: a mosaic has to destroy the pixels of an image that
was inserted before it, and an image drawn above a mosaic would show them again.

### L-HANDLE-AREA — The handles of a selection are easy to grab, also while a tool is active

Target: not scheduled

In the capture overlay the handle of a selection can be grabbed from 36 px outside and 9 px inside its
edge while a drawing tool is active (36 px inside when no tool is active). The small inside reach keeps
a click near the edge from moving the selection when you meant to draw. The values are in
`src/windows/overlay/session.ts` (`HANDLE_TARGET_CSS_PX`, `REACH_WHILE_DRAWING_CSS_PX`). Behaviour is
unchanged from 0.1.

### L-RESERVED-KEYS — System shortcuts may not reach the shortcut recorder

Target: checked by the project owner, Spike S14 in `docs/performance.md`

Unverified. While you record a shortcut, Glintshot warns about combinations that macOS keeps for itself,
such as `⌘⇧4` and `⌘Space`, and offers "Use anyway". The warning only appears if macOS hands the key
press to the Settings window. Whether it does has not been tried on a Mac (S14 is `PENDING (manual)`).
If macOS acts on the key first, the warning only shows once the system shortcut is switched off in System
Settings.

### L-TERMINATE-PROMPT — Quit from the Dock and log-out may not ask about unsaved edits

Target: checked by the project owner, Spike S12 in `docs/performance.md`

Unverified. With an editor that has unsaved changes, `⌘Q` and Quit in the tray menu show the quit prompt.
For Quit from the Dock icon and for log-out, Glintshot adds `applicationShouldTerminate:` to the app
delegate at start-up. Whether macOS calls it has not been tried on a Mac (S12 is `PENDING (manual)`). If
it does not, these two paths end the app without the prompt and unsaved edits are lost. If the check shows
that a clean log-out is delayed, the method is removed and this limitation stays.

### L-KEY-PHYSICAL — Shortcuts follow the physical key and show its US name

Target: not scheduled

A recorded shortcut is stored by the position of the key, with the name that key has on a US keyboard. On
a Turkish keyboard the key with `ş` is shown as `;`, and a key that exists only on your layout cannot be
recorded.

### L-KEY-COPY-COMBO — No warning for combinations such as ⌘C

Target: not scheduled

The recorder warns about combinations that the system reserves. It does not warn about combinations that
other apps use for common actions, such as `⌘C`, `⌘V` or `Ctrl+C`. A global shortcut on one of them would
stop that action in every app.

### L-KEY-AZERTY — On an AZERTY keyboard the digits come only from the number pad

Target: not scheduled

The key for a drawing tool is the character that the key types. On an AZERTY keyboard the top row types
symbols (`&`, `é`) and only Shift gives a digit, so a digit as a tool key can only be recorded from the
number pad.

### L-DRAG-OUT-MAC — Dragging a capture out of the card is not proven on macOS

Target: checked by the project owner, Spike S9 in `docs/performance.md`

Dragging the picture on the quick card to Finder, a chat or a browser is implemented, and waiting for the
manual check. It starts the drag with an event that Glintshot makes itself, and whether macOS accepts it
has not been tried (S9 is `PENDING (manual)`). If it fails, the card shows "Couldn't start the drag." and
Copy and Save still work.

### L-DRAG-OUT-WIN — Dragging a capture out of the card is unverified on Windows

Target: checked by a person with a Windows PC

Unverified. On Windows the drag is started through the Shell. Windows chooses the image under the pointer
itself, so it is not the thumbnail of the card. A touch screen or a pen is not promised, because OLE does
not promise it. A drop on a window of Glintshot itself (an editor, a pin or the card) is possible on
Windows; on macOS it is refused. Nothing of this has run on Windows.

### L-DRAG-FOLDER — The drag folder is emptied and a linked one is refused

Target: not scheduled

The files that are dragged out live in the `drag` folder in the data folder. Glintshot empties that
folder when it starts and when it quits, and removes each file within a minute after the drag. Do not keep
anything in it. If the folder is a link (a symbolic link, or a junction on Windows), Glintshot refuses to
drag instead of following it, and the drag does not start.

### L-CG-OBSOLETE — macOS capture uses an interface that Apple has marked obsolete

Target: after v1, with a ScreenCaptureKit capturer

The macOS capturer is `xcap` 0.9.11, which reads the screen with `CGWindowListCreateImage`. Apple has marked
that function obsolete and may remove it in a later macOS. The development Mac runs macOS 26.7.3. The manual
row `S1 capture half` in `docs/performance.md` records the capture on that Mac and is still open.

### L-OCR-ANNOTATIONS — Text recognition also reads what you drew

Target: not scheduled

Copying text reads the picture you see, so it also reads text that you typed with the Text tool in the
overlay, and it reads text that a mosaic left readable. This is on purpose. The manual row `M3-OCR` in
`docs/performance.md` covers both. The history reads the pictures it stores the same way: a screenshot is
read as you finished it, with what you drew on it, so text from the Text tool is searchable.

### L-OCR-LANG — Text recognition picks its languages itself and reads some texts less well

Target: not scheduled

There is no language setting. Which languages are read depends on the system:

- macOS: Vision reads the languages its own list offers for your macOS version, and Turkish is confirmed on
  macOS 26 only. A capital `İ` or `I` at the start of a word is often misread: `İstanbul` comes out as
  `Istanbul` and `Isparta` as `isparta`. The check is the manual row `M3-OCR-TURKISH` and the measurement
  in Spike S16 in `docs/performance.md`.
- Windows: the languages of your user profile are tried first. A language needs its language pack in
  Windows settings; without one the toast says that text recognition isn't available. Unverified: row
  `M3-OCR-WIN`.
- The text of pictures in the history is read with the same engines and languages. On Windows the reading in a
  child process is unverified: row `M5-OCR-CHILD-WIN`.
- A selection that is large enough to be read in pieces can lose or double a character where two pieces
  meet. In 61 of 706 wide Japanese and Chinese lines on 12 generated pages one character was lost or
  doubled. Right-to-left text is kept in reading order only if the engine returns its words in text
  order, and lines without words can come out twice. Losing text counts as worse than doubling it, so the
  merge keeps a line when in doubt. Spike S23 in `docs/performance.md` measures Latin and Turkish pages.

### L-OCR-SECRET-LINES — Lines that look like a secret are missing from the text of a picture

Target: not scheduled

The text that Glintshot reads from a picture in the history goes through the same check for card numbers,
IBANs and access keys as copied text. A line with a finding is removed before the text is stored or indexed:
search does not find it, the preview does not show it, and nothing says that a line is missing. If the text is a
private key, or no line is left, the preview says "Hidden: it looks like a secret" and nothing is stored. The
check also removes a harmless line that looks like a key or a card number, such as a long product code. The
picture itself is saved as it is, and pasting it pastes the whole picture. Switch off "Make text in images
searchable" in Settings, Clipboard, to stop new reads.

Test: `crates/glintshot-core/src/history/pictures.rs` `keeps_the_text_without_its_secret_lines`; `crates/glintshot-core/src/sensitive/tests.rs` `a_secret_inside_its_line_drops_the_line`; `crates/glintshot-core/tests/history_store/pictures.rs` `the_text_of_a_sensitive_picture_is_not_stored`.

### L-OCR-SECRET-SPLIT — A secret split over lines can be missed

Target: not scheduled

The check also looks at lines next to each other. A card number split over four lines, an IBAN in a table cell
or a key wrapped at the end of a line hides the whole text of the picture. It stops where it would make tables
unreadable: a card number counts only when the run of digits around it, with spaces, dashes and line ends, has
at most 24 digits, and a key counts only when every piece but the last has a letter and a digit. A split
secret outside these rules is missed, for example a card number with other text between its pieces or one
inside a longer table of numbers. When a line holds a finding and also the start of a second secret that
continues on the next line, the line is dropped and the next line is kept: in a probe, 22 of the 26 characters
of an IBAN stayed. Its text is then stored and searchable. It stays on this computer, and on
macOS in files that only you can read. Switch off "Make text in images searchable" if that is not enough.

Test: `crates/glintshot-core/src/sensitive/tests.rs` `a_secret_over_a_line_end_spans`, `tables_and_lists_are_clean`.

### L-UPDATE-FIRST — 0.2.0 cannot update itself

Target: not scheduled

Version 0.2.0 has no updater. Install 0.5.0 by hand once; from then on updates arrive through the app. The
release notes say so, and `tests/config/release.test.ts` checks that they do.

### L-UNSIGNED-WIN — The Windows installer is unsigned until a certificate exists

Target: after the owner has a signing service, see `docs/release/OWNER-STEPS.md`, OS-8

Windows shows SmartScreen ("Windows protected your PC") for an installer without a signature: choose
"More info" and "Run anyway". The release workflow signs the installer only with the secrets of SignPath or
Azure Trusted Signing, which the owner has not set up. The manual row `M3-INSTALLER-WIN` covers the
SmartScreen text. Unverified.

### L-MOSAIC-STRENGTH — Pixelate and Blur show averaged blocks, Solid hides fully

Target: not scheduled

Pixelate and Blur show averaged blocks. Large text can stay readable, and short numbers in a known font can
be worked out by trying every possibility. Solid hides fully. Use it for passwords, numbers and anything
secret.

What was measured (Spike S17 in `docs/performance.md`): Vision reads no character of 16 px and 24 px text
under any mode at any intensity from 1 to 10, with cells of 10 to 30 px at scale 1. Larger text is another
matter: at intensity 1 a whole word is read from 40 px text on, and at the default intensity 6 from 80 px on.

Where several Pixelate mosaics overlap with no Blur or Solid between them, each one takes its averages from
the original picture (`withoutImages` in `src/annotation/base-layer.ts`). A mosaic with smaller cells drawn
over one with larger cells therefore shows more than the larger one did. Draw Solid over a secret instead.
The tests are `tests/unit/annotation/mosaic-sheets.test.ts` and the manual row `M3-MOSAIC`.

### L-WIN-UNINSTALLER — The Windows uninstaller is not signed

Target: checked by a person with a Windows PC

With SignPath the program and the installer are signed and the uninstaller is not. Windows may warn when
you remove Glintshot. Unverified: row `M3-INSTALLER-WIN`.

### E14.1-3 — Selection across monitors

Target: after v1

One selection stays on one monitor. A selection that is dragged past the edge is clamped to the monitor
where it started. Stitching a capture across monitors is not planned for v1.

### E14.4-1 — Starting a second copy with command-line arguments

Target: after v1

A second start of the app opens Settings in the running copy. Arguments given to the second start are
not passed on, because the app has no command line interface yet.

### E14.4-3 — Restart rule for updates

Target: v0.3

Glintshot never installs an update or restarts unasked. A downloaded update is installed after "Restart to
update", or when you quit with ⌘Q or from the tray while both update switches are on. If an editor has
unsaved changes, the quit prompt comes first, and Cancel keeps both the app and the update. Nothing is
installed during a capture, and a quit that cancels a capture installs nothing.

- The install at a quit is still turned off, and a copy without a team in its signature does not update
  itself at all. Both wait for spike S20 in [performance.md](performance.md). Until then an update is
  installed with "Restart to update" only.
- Quit from the Dock and a log-out end Glintshot without installing. The next start deletes the downloaded
  update and downloads it again. If an editor has unsaved changes, both lead to the quit prompt instead, and
  quitting from there follows the rule for ⌘Q. While an update is being installed, Glintshot refuses both.
- Glintshot looks for unsaved editor changes before it replaces the app and does not look again. The
  exchange took 1.1 s in spike S20, and the restart that follows asks nothing. An edit that you start in an
  editor that was clean within that time is lost.
- Windows: if the installer does not start, Glintshot ends without a message. The next start offers the
  version again. **PENDING (Windows)**.
- A crash during an install can leave folders named `tauri_current_app*` and `tauri_updated_app*` in the
  temporary folder of the system or next to the app. On Windows the installer stays in `%TEMP%`, also after
  a successful update. Glintshot does not delete folders that it did not make.

### E14.4-5 — Low disk space

Target: handled in 0.4

When the disk is full, the capture is still saved or shown as before, and the clipboard history stops saving
images. Text is still saved. Glintshot shows one message ("Disk space is low. New images aren't saved to
clipboard history. Text still is.") and shows it again only after an image was saved in between. If the disk
is so full that the history file itself cannot be written, the copied text is not saved either, and the
log gets one error line without a message on the screen.

Test: `crates/glintshot-core/tests/history_store.rs` `disk_full`; `crates/glintshot-core/tests/history_recorder.rs` `notices_once`, `text_lost_to_a_full_disk_is_logged_as_an_error`.

## Clipboard history

Each entry below says what the history does in 0.4 and names the test that shows it. Entries that need a
Windows PC name the row of the Windows list in `docs/performance.md` that has to be run.

### E14.3-1 — Duplicate clipboard items

Target: handled in 0.4

Copying the same content again does not add an item. The item moves to the top of the list and its last-used
time is updated. Text that differs only in line endings (`\r\n` or `\n`) is one item; a difference in
capital letters or spaces makes a new item. An image copied as PNG and as TIFF is one item.

Test: `crates/glintshot-core/tests/history_store.rs` `dedup_bumps`; `crates/glintshot-core/tests/history_recorder.rs` `png_and_tiff_of_one_picture_are_one_row`; `crates/glintshot-core/src/history/content.rs` `hash_reads_the_primary_content_only`.

### E14.3-2 — Rapid clipboard changes

Target: handled in 0.4

Glintshot reads the clipboard once it has been still for 50 ms, so the last content of a quick series wins.
A copy that the next one replaces within 50 ms is usually not saved (6 and 7 of 1,200 copies in the
measurement of NFR-M4-8 in `docs/performance.md`). Copies with a pause between them each give an item.

Test: `crates/glintshot-core/tests/history_recorder.rs` `settle_last_wins`, `ten_changes_ten_passes`, `burst_60s`.

### E14.3-3 — Text over 1 MB

Target: handled in 0.4

Text over 1 MB (1,048,576 bytes) is saved cut at that size, at a whole character. The card says "First 1 MB
saved", and pasting it shows "Only the first 1 MB was saved" once per paste. The formatted versions (HTML and
RTF) of a copy are saved only up to 256 KB each; a larger one is left out and the plain text stays. The text
read from a picture is kept up to 256 KB, and the preview shows the first 20,000 characters of it without saying
that there is more.

Test: `crates/glintshot-core/tests/history_store.rs` `limits_flags`; `crates/glintshot-core/tests/history_flow.rs` `a_shortened_text_is_announced_once_per_paste`; `crates/glintshot-core/src/history/classify.rs` `alternates_kept`; `tests/unit/windows/shelf/shelf-card.test.ts` `truncated text`.

### E14.3-4 — Images over 50 megapixels

Target: handled in 0.4

An image over 50 megapixels is saved reduced to 50 megapixels, and the card marks it as reduced. An image of
more than 200 megapixels, or one that the other app hands over as more than 512 MB of data, is not saved;
text that was copied with it is. Images count against a budget of 2 GB: when it is full, the oldest unpinned
images are removed first and text is never removed for it. If pinned images alone fill the budget, new images
are not saved and Glintshot says so once. While such an image is reduced and stored, Glintshot holds at most
2.2 times its uncompressed size in memory at the peak.

Test: `crates/glintshot-core/tests/history_recorder.rs` `an_image_above_50_megapixels_is_stored_reduced`, `image_limits`, `pinned_images_that_fill_the_budget_are_told_once`; `crates/glintshot-core/tests/history_store.rs` `images_above_50_megapixels_are_reduced`, `image_budget`; `crates/glintshot-core/tests/peak_memory.rs` `a_large_image_is_reduced_and_stored_within_two_more_buffers`.

### E14.3-5 — Copied files that no longer exist

Target: handled in 0.4

The history keeps the path of a copied file, not the file. When the file is gone, its card shows "Missing"
and the item stays until you delete it. Glintshot looks at the first 20 paths of at most 50 visible items.
What pasting such an item does in other apps is up to the app that receives it.

Test: `src-tauri/tests/commands/shelf.rs` `the_file_status_looks_at_20_paths_of_at_most_50_items`; `tests/unit/windows/shelf/shelf-card.test.ts` `missing file`.

### E14.3-6 — Several copied files

Target: handled in 0.4

Several files copied at once are one item with all their paths (up to 1,000), and no file content is copied
into the history. If files and text or an image are copied together, the item is a file item.

Test: `crates/glintshot-core/src/history/classify.rs` `files`; `crates/glintshot-core/tests/history_store.rs` `limits_flags`; `crates/glintshot-core/src/history/content.rs` `file_list`.

### E14.3-7 — Lazily provided clipboard content

Target: handled in 0.4

If an app announces content and then fails to hand it over, Glintshot skips that copy without a message and
saves the next one. This was tested with mock errors. No app that provides content late was tried.

Test: `crates/glintshot-core/tests/history_recorder.rs` `read_errors`, `a_failed_sample_after_settle_is_retried_once`.

### E14.3-8 — Glintshot's own clipboard writes

Target: handled in 0.4

What Glintshot writes to the clipboard itself is not saved again: pasting from the shelf, copying text
recognised from a capture, and copying from the editor leave no new item. A capture that goes to the clipboard
is saved once, as a screenshot item. Copying the same content in another app counts as a copy and moves the
item to the top.

Test: `crates/glintshot-core/tests/history_recorder.rs` `own_write_skipped`, `a_capture_copied_to_the_clipboard_is_one_screenshot_row`; `crates/glintshot-core/src/history/own_writes.rs` `own_write_is_known_and_a_copy_of_another_app_is_not`.

### E14.3-9 — Cleared clipboard

Target: handled in 0.4

A clipboard that another app emptied, or that holds only spaces and line breaks, is not saved and gives no
message. Items already in the history stay.

Test: `crates/glintshot-core/tests/history_recorder.rs` `nothing_to_store_is_no_row`.

### E14.3-10 — Copies from background processes

Target: not scheduled

macOS does not say which program wrote to the clipboard. Glintshot notes the app in front around the moment
of the change and files the copy under it. A copy made by a program in the background is shown with the name
of the app in front, and the exclusion lists check that app. If the app in front cannot be told, see
`L-HIST-UNKNOWN-APP`.

Test: `crates/glintshot-core/tests/history_recorder.rs` `trail_three_positions`.

### E14.3-11 — Windows clipboard lock

Target: handled in 0.4, unverified on Windows (row `M4-CLIP-WIN`)

When another Windows app holds the clipboard open, Glintshot tries to open it 5 times, waiting 10, 20, 40 and
80 ms in between. Then it skips that copy without a message and saves the next one. The writing side works
the same way and then reports that the copy failed. Neither side has run on Windows. **PENDING (Windows)**,
see also `L-WIN-RUNTIME`.

Test: `crates/glintshot-platform/src/clipboard/win_read.rs` `a_busy_clipboard_is_opened_five_times`; `crates/glintshot-platform/src/clipboard/win_write.rs` `a_clipboard_that_another_app_holds_is_opened_again_and_then_reported_busy`; `crates/glintshot-core/tests/history_recorder.rs` `read_errors`.

### E14.3-12 — The Windows clipboard history shortcut

Target: handled in 0.4, unverified on Windows (row `M4-SHELF-WIN`)

The shelf opens with Ctrl+Shift+V on Windows (Command-Shift-V on macOS), not with the Windows key and V.
Glintshot does not read or change the clipboard history of Windows, and the two run side by side. Windows
key and V is not on the list of combinations that the Shortcuts tab refuses, so what happens when you assign
it is not known. **PENDING (Windows)**.

Test: `crates/glintshot-core/src/shortcut.rs` `register_shortcuts_takes_the_assigned_shortcuts`.

### E14.3-13 — Pasting into elevated or secure-input fields

Target: handled in 0.4, unverified for Windows (row `M4-PASTE-ELEVATED-WIN`)

Glintshot pastes by sending Command-V (Ctrl+V on Windows) to the app that was in front. If macOS has not
given Accessibility access, a password field has secure input on, the target is an elevated Windows program,
or the app has quit, no key is sent. The item stays on the clipboard, a message tells you to press ⌘V (Ctrl+V
on Windows), and you paste yourself. Glintshot asks for Accessibility access once, at the first paste.

Test: `crates/glintshot-core/tests/history_flow.rs` `every_failure_leaves_the_item_on_the_clipboard_or_the_shelf_open`, `no_key_is_pressed_when_the_permission_or_the_app_in_front_is_unknown`, `the_permission_is_asked_for_once_and_offered_in_every_toast`.

### E14.3-14 — The app you copied from has quit

Target: handled in 0.4

An item keeps the name of the app it came from, so the card still shows it after that app has quit. An item
without a known app shows only its age. The app that a paste goes to is the one in front when the shelf
opens, not the source of the item.

Test: `tests/unit/windows/shelf/shelf-card.test.ts` `pinned text of an unknown app`; `crates/glintshot-core/src/history/shelf/tests.rs` `the_target_is_the_app_in_front_but_never_this_app`.

### E14.3-15 — Damaged history database

Target: handled in 0.4

If the history file cannot be read, Glintshot copies the items that are still readable into a new file. If
that fails, it moves the file to `history.db.corrupt-<time>` in the `history` folder, starts a new history and
tells you once. Settings, Clipboard, "Clear all history" also deletes the old file. A history written by a
newer Glintshot is not opened, and the message says to update or to clear it.

Test: `crates/glintshot-core/tests/history_store/recovery.rs` `index_page_damage`, `corrupt_file`, `a_second_damaged_file_does_not_replace_the_first`, `clear_all_modes`; `crates/glintshot-core/tests/history_recorder.rs` `a_reset_or_newer_history_is_told_once`.

### E14.3-16 — Changing how long history is kept

Target: handled in 0.4

Keep history for 1, 7, 30 (default) or 90 days, or forever. Items older than that are deleted when Glintshot
starts and then every hour; pinned items are never deleted by time. Choosing a shorter time asks first
("Delete older items?") and then deletes at once. Choosing a longer time deletes nothing.

Test: `crates/glintshot-core/tests/history_store.rs` `retention_options`; `crates/glintshot-core/tests/history_recorder.rs` `cleanup_removes_what_is_older_than_the_retention`; `tests/unit/windows/settings-clipboard.test.ts` `asks before it is shortened`.

### E14.3-17 — Shelf size limits

Target: handled in 0.4

The shelf stays inside the usable area of the screen. At the bottom or top its height is between 220 px and
60 % of the screen height, at the left or right its width is between 300 px and 50 % of the screen width,
and both are limited further by a small screen. A size saved on a large screen is reduced on a smaller one.
The height (bottom, top) and the width (left, right) are saved separately.

Test: `crates/glintshot-core/src/geometry/shelf.rs` `range_limits`, `frame_clamps`; `crates/glintshot-core/src/history/shelf/tests.rs` `a_size_stored_for_a_large_monitor_is_limited_on_a_small_one`.

### E14.3-18 — Dock or taskbar at a screen edge

Target: handled in 0.4, real Dock and taskbar unchecked (rows `M4-SHELF-DOCKS`, `M4-SHELF-WIN`)

The shelf is placed in the usable area that the system reports for the screen that the cursor is on, which
leaves out the menu bar, the Dock and the taskbar. The placement is tested with fixed areas for all four positions. The Dock at each
edge and the Windows taskbar were not tried. **PENDING (Windows)** for the taskbar.

Test: `crates/glintshot-core/src/geometry/shelf.rs` `frame_four_docks`.

### E14.3-19 — Dock moved while the shelf is open

Target: handled in 0.4, real Dock unchecked (row `M4-SHELF-DOCKS`)

When the screens change while the shelf is open (display layout, wake), the shelf is placed again in the new
area, and it closes if its screen is gone. Whether macOS reports a moved or hidden Dock as such a change was
not checked. If it does not, the shelf keeps its place until you open it again.

Test: `crates/glintshot-core/src/history/shelf/tests.rs` `a_shelf_whose_monitor_is_gone_closes_and_gives_no_focus_away`.

### E14.3-20 — Very narrow shelf

Target: handled in 0.4

The shelf cannot be made narrower than its limits (see `E14.3-17`), and on a small screen the limits shrink:
on a screen 500 px wide, a shelf at the left or right is 250 px wide. Cards and rows are laid out from the
size they get, and the list draws only the cards that are in view (at most 60 of 5,000).

Test: `crates/glintshot-core/src/geometry/shelf.rs` `range_limits`; `tests/unit/windows/shelf/shelf-list.test.ts` `renders more cards when it becomes wider`.

### E14.3-21 — Turkish search

Target: handled in 0.4

Search ignores capital letters and the difference between `İ`, `I`, `i` and `ı`: `İstanbul`, `istanbul` and
`ISTANBUL` find each other, and so do `ısparta`, `Isparta` and `ISPARTA`. It looks at the text, at the name of
the source app and at the text that was read from a picture, so `istanbul` finds a picture with `İstanbul` in
it. Items are not folded together by spelling: text that differs in capital letters or spaces is a separate
item (see `E14.3-1`).

Test: `crates/glintshot-core/tests/history_store.rs` `search_turkish`; `crates/glintshot-core/src/history/fold.rs` `fold_turkish`; `crates/glintshot-core/tests/history_store/pictures.rs` `picture_text_is_found_next_to_the_words_of_the_row`.

### L-HIST-UNKNOWN-APP — Copies from an unknown app are not saved while an exclusion is on

Target: not scheduled

The history skips a copy whose source app Glintshot cannot name, or when the readings of the app in front are
missing for more than 1 second around the change, as long as password managers are excluded (the default) or
the list of excluded apps is not empty. The exclusion cannot be checked for such a copy, so it is not
saved. Turn off "Don't save items copied from password managers" and empty the list to save these copies.

Glintshot reads the app in front on every change and every 5 seconds. If macOS loses the message that another
app came to the front, the old app can count as the source for up to 5 seconds. A copy in an excluded app
followed by a switch to another app within one 250 ms poll can then be saved.

Test: `crates/glintshot-core/src/history/filter.rs` `filter_unknown_source`; `crates/glintshot-core/tests/history_recorder.rs` `trail_incomplete`, `a_copy_of_an_excluded_app_during_a_pass_is_never_stored`.

### L-QUEUE-RESTART — The paste queue is not kept over a restart

Target: not scheduled

The paste queue lives in memory and holds at most 100 items. It is empty after Glintshot quits and starts again,
and after Glintshot sets a damaged history aside. An item that leaves the history, because you delete it or
because of its age or a limit, leaves the queue too. Queue the items again with ⌘K or "Add to queue".

Test: `crates/glintshot-core/src/history/queue.rs` `a_full_queue_takes_no_item_but_gives_one_back`; `crates/glintshot-core/tests/history_flow/queue.rs` `a_history_that_starts_over_empties_the_queue`, `missing_items_are_skipped_and_leave_the_queue`; `src-tauri/tests/app_state/history.rs` `an_item_the_history_let_go_leaves_the_queue`.
