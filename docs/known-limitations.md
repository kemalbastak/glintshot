# Known limitations

Things Glintshot 0.1 does not do, or does differently from what you might expect. Each entry names the
version that is planned to deal with it. `pnpm check:docs` fails if an entry is missing.

## What 0.1 does and does not cover

### L-WIN-RUNTIME — Windows only compiles

Target: v0.2

The workspace builds on Windows in CI, but nothing has been run or tested there. Do not expect capture,
shortcuts, the tray or the clipboard to work on Windows in 0.1.

### L-HW-QA — Some hardware setups were checked only with test data

Target: checked by the project owner by hand, see the manual checks in `docs/performance.md`

Several monitors, mixed screen scales, a monitor to the left of the main one, unplugging a monitor
during a capture, 5K and 3x4K displays, Intel Macs and macOS 13 to 15 were checked with fixtures and
a build, not on real hardware. The development Mac runs macOS 26 on Apple Silicon with one built-in
display and one extra display.

### L-R-M1-11 — A capture cannot be started from the keyboard alone

Target: M5

You press the shortcut and then drag the selection with the mouse. Moving the selection start with the
keyboard is not available yet.

### L-SETTINGS-CMDW — Command-W does not close Settings or the welcome window

Target: not scheduled

The hidden app menu has no Close Window item, and these windows have no permission to close
themselves from a key press. Use the close button in the title bar.

### L-MENU-BAR — The menu bar shows Glintshot and Edit while Settings is open

Target: not scheduled

The product plan says the app has no app menu. Glintshot installs a small hidden app menu so that copy,
paste, cut, select all and undo work in text fields. While the Dock icon is visible, because Settings or
the welcome window is open, the macOS menu bar shows `Glintshot` and `Edit`.

### L-MENU-EDIT — The Edit menu title is not translated

Target: not scheduled

The menu is built before the language is known, so its title stays `Edit` in every language. The
items inside it are provided by macOS.

## Capture

### E14.1-3 — Selection across monitors

Target: after v1

One selection stays on one monitor. A selection that is dragged past the edge is clamped to the monitor
where it started. Stitching a capture across monitors is not planned for v1.

### E14.1-11 — Window capture and what it excludes

Target: v0.2

Window capture does not exist in 0.1, so the rules for what a window capture excludes are not defined
yet.

### E14.1-12 — Capture the last area again when its monitor is gone

Target: v0.2

Capturing the last area again is not in 0.1.

### E14.2-4 — A click without a drag does not pick the window under the cursor

Target: v0.2

A click with less than 2 px of movement cancels the capture. Picking the window under the cursor
arrives with window capture.

### E14.2-6 — Unsaved changes when quitting

Target: v0.2

There is no separate editor window in 0.1, so there is no unsaved-changes prompt.

### E14.4-1 — Starting a second copy with command-line arguments

Target: after v1

A second start of the app opens Settings in the running copy. Arguments given to the second start are
not passed on, because the app has no command line interface yet.

### E14.4-3 — Restart rule for updates

Target: v0.3

0.1 has no updater, so there is no restart rule yet.

### E14.4-5 — Low disk space

Target: v0.4

Saving a capture to a full disk shows the save-failed message. Handling low disk space for the image
history arrives with the history in v0.4.

## Clipboard history

The clipboard history is not part of 0.1. Each edge case below is handled when the feature is built.

### E14.3-1 — Duplicate clipboard items

Target: v0.4

Detecting the same content copied twice.

### E14.3-2 — Rapid clipboard changes

Target: v0.4

Debouncing many clipboard changes in a short time.

### E14.3-3 — Text over 1 MB

Target: v0.4

Very large text items.

### E14.3-4 — Images over 50 megapixels

Target: v0.4

Very large image items.

### E14.3-5 — Copied files that no longer exist

Target: v0.4

A file reference whose file was deleted.

### E14.3-6 — Several copied files

Target: v0.4

Copying more than one file at once.

### E14.3-7 — Lazily provided clipboard content

Target: v0.4

Apps that offer content only when it is pasted.

### E14.3-8 — Glintshot's own clipboard writes

Target: v0.4

Telling Glintshot's own writes apart from other copies.

### E14.3-9 — Cleared clipboard

Target: v0.4

The clipboard being emptied by another app.

### E14.3-10 — Copies from background processes

Target: v0.4

Content copied by an app that is not in front.

### E14.3-11 — Windows clipboard lock

Target: v0.4

Another Windows app holding the clipboard open.

### E14.3-12 — The Windows clipboard history shortcut

Target: v0.4

Interaction with the Windows key and V shortcut.

### E14.3-13 — Pasting into elevated or secure-input fields

Target: v0.4

Fields where the system blocks pasting from another app.

### E14.3-14 — The app you copied from has quit

Target: v0.4

An item whose source app is gone.

### E14.3-15 — Damaged history database

Target: v0.4

Recovering when the stored history cannot be read.

### E14.3-16 — Changing how long history is kept

Target: v0.4

What happens to old items when the retention setting changes.

### E14.3-17 — Shelf size limits

Target: v0.4

Keeping the clipboard shelf inside the screen.

### E14.3-18 — Dock or taskbar at a screen edge

Target: v0.4

Placing the shelf next to the Dock or taskbar.

### E14.3-19 — Dock moved while the shelf is open

Target: v0.4

Re-placing the shelf when the Dock changes.

### E14.3-20 — Very narrow shelf

Target: v0.4

Layout when the shelf is squeezed.

### E14.3-21 — Turkish search

Target: v0.4

Searching history with Turkish letters, such as the dotted and dotless i. This entry also covers
folding similar items together in the list.
