# Performance

## Spike S1: xcap pixel size, latency and colour space on the dev Mac

Status: **pending (manual)**. The capture half of S1 needs the Screen Recording permission for the
terminal that runs the contract tests. On 2026-12-11 the run returned `CaptureError::PermissionDenied`
(`CGPreflightScreenCaptureAccess` is false for the test binary), so no capture timing or frame size
exists yet. The colour-space half and the conversion cost need no permission and are recorded below.

Defaults kept until S1 is complete (technical design): `XcapCapturer` (xcap `=0.9.11`) behind
`Capturer`; colour rule sRGB → none, named Display P3 → LUT fast path, anything else (including a
`NULL` name) → generic ColorSync conversion, CG failure on a wide-gamut display → P3 fast path.

### How to finish S1

1. System Settings › Privacy & Security › Screen Recording: enable the terminal app that runs cargo,
   then restart that terminal.
2. Run (release numbers are the representative ones; the app ships a release build):

   ```sh
   . "$HOME/.cargo/env" && export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer && cargo test --release -p glintshot-platform --features contract --test macos --locked -- --ignored --nocapture --test-threads=1
   ```

   The gate command from the plan (debug build) is the same without `--release`.

3. Copy the `S1 layout`, `S1 size`, `S1 run` and `S1 timing` lines into the tables below and apply
   the decision rule.

Decision rule (technical design, Spikes): a frame size mismatch → stop, NEEDS-DECISION (default: pull
the ScreenCaptureKit capturer forward). Target p95 ≤ 42 ms per capture of the dev display, including the
colour conversion actually taken. If the generic ColorSync path pushes p95 over 42 ms, switch
`Unknown { wide_gamut: true }` to the P3 fast path (one match arm in `capture/mod.rs::color_path`) only
if the manual swatch check M-SWATCH still passes with it; otherwise keep ColorSync and record the
overrun against NFR-M1-2.

### Machine

| Item                            | Value                                                          |
| ------------------------------- | -------------------------------------------------------------- |
| Date                            | 2026-12-11                                                     |
| OS / HW                         | macOS 26.7.3, arm64                                            |
| Displays at the time of the run | built-in Retina (id 1, primary) and an external display (id 5) |

### Monitor layout (`XcapCapturer::monitors`, no permission needed)

| Monitor | Primary | Logical (pt) | Origin      | Scale | Expected pixels |
| ------- | ------- | ------------ | ----------- | ----- | --------------- |
| 1       | yes     | 1728 × 1117  | 0, 0        | 2     | 3456 × 2234     |
| 5       | no      | 2560 × 1440  | -2560, -215 | 1     | 2560 × 1440     |

### Colour space per display (`display_color_space_recorded`)

The ICC description comes from the `desc` tag of `CGColorSpaceCopyICCData` (carry-over N3;
`CGColorSpaceCopyICCProfileDescription` does not exist).

| Monitor | `CGColorSpaceCopyName` | ICC `desc` | ICC bytes | `CGColorSpaceIsWideGamutRGB` | `ColorProfile`                  | Path              |
| ------- | ---------------------- | ---------- | --------- | ---------------------------- | ------------------------------- | ----------------- |
| 1       | `NULL`                 | Display    | 4064      | true                         | `Unknown { wide_gamut: true }`  | generic ColorSync |
| 5       | `NULL`                 | R27qe      | 512       | false                        | `Unknown { wide_gamut: false }` | generic ColorSync |

### Colour conversion cost on a synthetic frame of the display's size (no permission needed)

`convert_display_pixels` with each display's own colour space, 20 runs, Apple Silicon dev Mac.

| Monitor | Pixels      | Path              | Build   | p95 ms | Median ms |
| ------- | ----------- | ----------------- | ------- | ------ | --------- |
| 1       | 3456 × 2234 | generic ColorSync | release | 17.4   | 16.3      |
| 5       | 2560 × 1440 | generic ColorSync | release | 7.0    | 6.7       |
| 1       | 3456 × 2234 | generic ColorSync | debug   | 132.5  | 128.0     |
| 5       | 2560 × 1440 | generic ColorSync | debug   | 61.8   | 59.6      |

The generic path alone uses about 41 % of the 42 ms budget on the dev display in release; the
remaining 25 ms are for xcap's capture and copies, which S1 still has to measure.

### Capture (pending)

| Monitor | Frame pixels | Matches `round(logical × scale)` | Capture p95 ms | Convert p95 ms | Total p95 ms (50 runs) |
| ------- | ------------ | -------------------------------- | -------------- | -------------- | ---------------------- |
| 1       | pending      | pending                          | pending        | pending        | pending                |
| 5       | pending      | pending                          | pending        | pending        | pending                |

### Contract tests run on 2026-12-11

| Test                              | Result                                                                           |
| --------------------------------- | -------------------------------------------------------------------------------- |
| `clipboard_write_readback_dims`   | pass (37 × 23 PNG read back from `NSPasteboard` as 37 × 23)                      |
| `monitor_frame_sizes_match_scale` | `PermissionDenied`                                                               |
| `display_color_space_recorded`    | colour spaces and synthetic conversion recorded; capture loop `PermissionDenied` |

## Spike S6: 5K canvas export in WebKit

Status: **pass (canvas test)**; the manual check in the real WKWebView overlay follows with task 11.
Decision rule (technical design, Spikes): failure → tile export rows (TD change). No failure, so
`exportSelection` keeps the single-stage path.

Method: `tests/canvas/large-export.test.ts` (`pnpm test:canvas`), Vitest browser mode with
Playwright WebKit (UA `Version/27.2 Safari/605.1.15`), `deviceScaleFactor: 2` so Konva runs at
`pixelRatio` 2 as in the Retina overlay. Frame 5120 × 2880 RGBA noise; document with a mosaic
(1200 × 700, block 36), a rect, a highlighter, an arrow, a text and a step badge; selection = the whole
frame. The export layer canvas is set to `pixelRatio` 1, so no 2× backing store (10240 × 5760) is
allocated.

| Date       | Output                             | Result                                      | Time (3 runs, ms) |
| ---------- | ---------------------------------- | ------------------------------------------- | ----------------- |
| 2026-12-11 | 5120 × 2880 (2×)                   | exact size, frame pixel, mosaic block, rect | 89, 93, 88        |
| 2026-12-11 | 2560 × 1440 (`saveRetina2x=false`) | exact size after high-quality downscale     | 105, 87, 87       |

## Spike S7: capability `windows` glob `overlay-*`

Status: **pass** (build part and call from a real overlay webview).
Decision rule (technical design, Spikes): glob rejected → drop `overlay.json` and add the overlay
capability at runtime per label with `Manager::add_capability`. The glob is accepted, so
`src-tauri/capabilities/overlay.json` keeps `"windows": ["overlay-*"]` and no fallback is applied.

Method (2026-12-12, tauri 2.13.0, tauri-build 2.8.0): `build.rs` calls
`tauri_build::try_build` with `AppManifest::new().commands(&COMMANDS)` for the 21 commands that existed
then (24 now: `quick_card_ready`, `quick_card_hide` and `insert_image_pick` were added), and
`tauri.conf.json` enables the four capability files through `app.security.capabilities`.

| Check                                                                                                | Result                                                                                                  |
| ---------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------- |
| `cargo build` with the four capability files                                                         | accepted; every listed permission resolves                                                              |
| `src-tauri/gen/schemas/acl-manifests.json` › `__app-acl__`                                           | 42 identifiers then, 48 now: `allow-<command-with-dashes>` and `deny-<command-with-dashes>` per command |
| `src-tauri/gen/schemas/capabilities.json` › `overlay.windows`                                        | `["overlay-*"]`                                                                                         |
| Runtime authority from `generate_context!(test = true)` under the mock runtime (`tests/commands.rs`) | `overlay-1` and `overlay-2` reach exactly the overlay commands; an unlisted label reaches none          |
| Real WKWebView, `overlay-1` (overlay harness below)                                                  | `app_info`, `overlay_ready`, `overlay_painted` and `overlay_finish` accepted                            |
| Real WKWebView, `overlay-1`: `settings_get`, `quick_card_action`, `onboarding_close`                 | rejected, `Command … not allowed by ACL`                                                                |

## Overlay harness for S2, S3, S4 and S7 (2026-12-12)

The Screen Recording permission was not granted, so S2, S3, S4 and the runtime part of S7 ran in a
temporary harness that is not in the repository. It was a release build of this app with the real
`WindowManager`, driver, `glintshot://` protocol, commands, capabilities and bundled overlay page, on
the two displays listed under S1. These parts were replaced: the capturer (synthetic frames with text
and a noisy gradient, at each display's pixel size), permission, clipboard, sound, autostart and
hotkey registration. The trigger was a direct `ControllerEvent::Trigger`.

The numbers therefore leave out the hotkey delivery, the xcap capture and the colour conversion.

## Spike S2: frame transport, raw RGBA or PNG-Fast

Status: **measured, raw RGBA kept** (`FrameEncoding::Rgba8`). Decision rule: raw unless its p95 is more
than 60 ms over the p95 of PNG-Fast. Raw is about 66 ms faster.

Time from trigger to overlay reveal, both displays per capture, 100 captures per run after 3 warm-up
captures, `AlphaFade`:

| Encoding | Run | First reveal p50 ms | First reveal p95 ms | Last reveal p50 ms | Last reveal p95 ms | Last reveal max ms |
| -------- | --- | ------------------- | ------------------- | ------------------ | ------------------ | ------------------ |
| raw RGBA | 1   | 46.2                | 53.2                | 49.8               | 63.8               | 94.4               |
| raw RGBA | 2   | 45.0                | 51.2                | 49.4               | 57.8               | 89.6               |
| PNG-Fast | 1   | 108.2               | 119.6               | 123.8              | 135.8              | 176.0              |
| PNG-Fast | 2   | 108.5               | 118.8               | 123.4              | 133.1              | 145.0              |

Another harness process ran during part of PNG-Fast run 2; run 1 was undisturbed.

## Spike S3: reveal strategy and cost of the single content layer

### Reveal strategy

Status: **measured, `AlphaFade` kept**; the check for a visible flash is pending (manual).

| Strategy         | Result                                                                                                  |
| ---------------- | ------------------------------------------------------------------------------------------------------- |
| `AlphaFade`      | the alpha-0 webview paints and acknowledges; every S2 capture was revealed                              |
| `ShowAfterPaint` | the first capture ends with `PaintTimeout` (3 of 3 runs): the hidden webview never acknowledges a paint |

### Drawing cost (DEV-15)

Status: **measured, one content layer kept, against the letter of the rule on display 1**. Decision
rule: keep it if the p95 frame time while drawing is at most 16 ms. Display 1 measured 18 ms, but it
measured the same 18 ms with nothing being drawn, so this metric shows the webview's frame pacing and
cannot pass there. The time a frame needs was therefore measured as well, and it stays under 16 ms.

A stroke of 2 000 points over a selection that covers almost the whole frame, 4 points per animation
frame (500 frames). "Frame work" is the time from the start of the animation frame until the canvas is
flushed with `getImageData`, over 120 frames at the end of the stroke. WebKit rounds to 1 ms.

| Display         | Tool        | Interval idle p95 ms | Interval drawing p50 ms | Interval drawing p95 ms | Interval max ms | Frame work p95 ms | Frame work max ms |
| --------------- | ----------- | -------------------- | ----------------------- | ----------------------- | --------------- | ----------------- | ----------------- |
| 1 (3456 × 2234) | pen         | 18                   | 17                      | 18                      | 19              | 5                 | 5                 |
| 1 (3456 × 2234) | highlighter | 18                   | 17                      | 18                      | 18              | 8                 | 8                 |
| 5 (2560 × 1440) | pen         | 14                   | 14                      | 14                      | 16              | 4                 | 4                 |
| 5 (2560 × 1440) | highlighter | 14                   | 14                      | 14                      | 15              | 5                 | 6                 |

## Spike S4: idle memory

Status: **idle after launch passes; memory 5 minutes after 10 captures passes NFR-M1-5 in the harness
(limit +20 MB): +14.9, +2.0 and +14.1 MB in three runs after finished captures, and +2.0 MB in one run
after cancelled captures, measured before the card renewal (03fb6d4). Not measured yet with the displays awake and the real clipboard.** The current numbers are
under "After the card renewal"; the sections before it are older. Decision rule: more than
150 MB after 5 minutes idle → lazy overlays for the monitors without the cursor. With the quick-card
page the idle value is 145.5 MB and 140.4 MB in two runs, so the rule is not triggered, but the margin
is only 4.5 MB in the worse run.

`footprint` (`phys_footprint`) in MB, two overlays and the quick-card window, settings closed. In runs 1
and 2 the quick-card page did not exist yet, so its window was empty. Runs 3 and 4 have the page.

| Moment                              | Rust core | GPU | Networking | Quick card | Overlay A | Overlay B | Total |
| ----------------------------------- | --------- | --- | ---------- | ---------- | --------- | --------- | ----- |
| Run 1: 5 min idle, no capture yet   | 20        | 14  | 5.5        | 13         | 48        | 33        | 133.5 |
| Run 1: 10 captures, then 30 s       | 22        | 19  | 5.5        | 13         | 144       | 96        | 299.5 |
| Run 2: 80 captures, then 10 s       | 66        | 19  | 5.5        | 13         | 178       | 87        | 368.5 |
| Run 2: 80 captures, then 5 min idle | 21        | 19  | 5.5        | 13         | 179       | 102       | 339.5 |
| Run 3: 5 min idle, no capture yet   | 27        | 13  | 5.5        | 18         | 49        | 33        | 145.5 |
| Run 4: 5 min idle, no capture yet   | 27        | 8.9 | 5.5        | 18         | 48        | 33        | 140.4 |

Runs 3 and 4 used a harness rebuilt from commit 9a22e95. They differ from runs 1 and 2 in more than the
page, so the 7 to 12 MB difference is not the cost of the page alone:

- Both displays were asleep and the system reported no monitors. The monitor layout was a fixed copy of
  the two displays under S1. Repeat the idle run with the displays awake: pending (manual).
- The capturer was the core mock, and the single-instance plugin was left out.
- `footprint` does not name the pages. The three WebContent processes were matched to the columns by
  size, in line with runs 1 and 2.

In runs 1 and 2 the overlays kept their memory after the captures, 166 MB above the baseline after 10.

### What holds the memory

In the app's own WKWebView the overlay process keeps display-size graphics surfaces, about 30 MB each on
the 3456 × 2234 display (`footprint` category `Owned physical footprint (unmapped) (graphics)`). They
stay after the page has closed its bitmap and set its canvases to size 0. Only the end of the
WebContent process frees them. The earlier finding in headless Playwright WebKit (`WebKit malloc`) does
not describe the app.

### Variants

Change from 20 to 30 s after launch to 65 to 95 s after 10 cancelled captures, total in MB. Harness built
from commit 9ab40b1, otherwise the conditions listed below:

| Variant                                     | Runs            |
| ------------------------------------------- | --------------- |
| No change                                   | +118, +143, +66 |
| The page frees the pixel buffer             | +120, +74, +44  |
| Reload both overlay pages after the capture | +30, +25, +30   |
| Recreate both overlay windows (chosen)      | +13, +6, +10    |

### After the overlay renewal

The app recreates the overlay windows 2 s after a capture ends, unless another capture starts first. One
renewal ran after each capture. Total in MB, with the change from the same run's idle value:

| Moment                     | Cancelled captures | Finished captures |
| -------------------------- | ------------------ | ----------------- |
| 5 min idle, no capture yet | 143.4              | 141.4             |
| 10 captures, then 1 min    | 149.3 (+5.9)       | 163.4 (+22.0)     |
| 10 captures, then 5 min    | 145.4 (+2.0)       | 164.4 (+23.0)     |
| 80 captures, then 1 min    | 146.3 (+2.9)       | 215.3 (+73.9)     |
| 80 captures, then 5 min    | not measured       | 215.4 (+74.0)     |

One run per column. What remains after finished captures is not in the overlays:

- The quick-card page goes from 18 to 25 MB after 10 cards and to 77 MB after 80, and keeps it.
- The GPU process goes from 9 to 23 MB after 10 captures and stays at 22 MB after 80.

Conditions, 2026-12-12: both displays asleep and the screen locked; release build of commit 03fb6d4;
capturer (noise frames), clipboard, permission, autostart, sound and hotkeys mocked; a 16 ms timer in
place of `requestAnimationFrame`, which does not fire with the displays asleep. In the "finished" run the
mock clipboard kept no bytes; with a mock that keeps a copy of the last image inside the app, the same
plan gave 144.5 → 175.5 MB (+31.0) after 5 minutes. Memory with the displays awake and the real
clipboard: pending (manual).

The overlay windows have the system order animation switched off. With it on, each destroyed window left
a blocked `NSAnimation` thread behind in this setup, and after 45 renewals no new overlay page loaded.
With it off, 120 renewals in a row left 5 WebKit processes and no page that missed its ready signal.

Hotkey to painted under the same conditions, captures 4 s apart, two runs of 15 each, first capture left
out: p50 146 and 156 ms, p95 174 and 229 ms without renewal; p50 145 and 144 ms, p95 184 and 149 ms with
it. The renewal build of these runs still had the order animation on. These are not values for NFR-M1-1,
because the capture is mocked.

Since Spike S24 only the overlay of the display with the cursor is created again after a capture; the other
displays get theirs when a capture needs them.

### After the card renewal

The growth of the quick-card page was a leak in the page. Each card creates a new `<img>`, and a removed
element kept its thumbnail until the next garbage collection, which is rare in an idle page: after 16
cards 13 elements were still alive and 1 was attached. Two changes:

1. The page removes the `src` of a thumbnail when its card goes away (7b11777).
2. The app recreates the quick-card window 2 s after the page reports that it is empty (7fa478f). It does
   not do so while a card, a toast, a folder dialog or a waiting event exists.

Finished captures, total in MB, with the change from the same run's idle value. Same conditions and the
same mock clipboard without bytes as in the "Finished captures" column above:

| Moment                     | Change 1 only, 3 runs                       | Both changes, 3 runs                       |
| -------------------------- | ------------------------------------------- | ------------------------------------------ |
| 5 min idle, no capture yet | 143.4, 141.2, 144.4                         | 144.4, 144.5, 143.4                        |
| 10 captures, then 5 min    | 159.4 (+16.0), 161.5 (+20.3), 163.5 (+19.1) | 159.3 (+14.9), 146.5 (+2.0), 157.5 (+14.1) |
| 80 captures, then 5 min    | 168.4 (+25.0), one run                      | 160.5 (+16.1), one run                     |

- Change 1 alone is not enough: one of its three runs is over the limit.
- What remains is the GPU process: 12 MB before the captures, then 23, 10 and 23 MB in the three runs.
  Recreating the card window does not free it.
- The total after captures is above 150 MB in most runs. NFR-M1-5 sets that limit for the idle state before
  any capture.
- A clipboard that keeps the image inside the app would add to these numbers: about 12 MB for this
  selection with the mock. Whether the real clipboard does is part of the pending manual run.
- The captures were 3 s apart, so the card window was recreated once after each series. In a separate run
  with 52 recreations there were 5 WebKit processes at every check and no blocked `NSAnimation` thread.
- A card or a toast raised while the window was being recreated appeared after 62 to 81 ms in 12 of 12
  tries. Ten captures started 7.6 to 8.2 s after the previous one, around the recreation, were painted
  after 119 to 156 ms.

## Spike S5: overlay over a native fullscreen app

Status: **pending (manual)**. Default kept: `NSScreenSaverWindowLevel` with the collection flags.
Decision rule: if it fails, try `CGShieldingWindowLevel`.

1. Start the app as described under "All manual checks that are still open".
2. Open Safari in native fullscreen and press ⌘⇧D. Repeat with Preview.
3. Press ⌘⇧D again, change the Space while the overlay is open, then press Esc.

| App     | Overlay covers the fullscreen app | Esc returns to the app | Space change |
| ------- | --------------------------------- | ---------------------- | ------------ |
| Safari  | pending                           | pending                | pending      |
| Preview | pending                           | pending                | pending      |

## Spike S10: file dialog as a sheet on the overlay

Status: **pending (manual)**. Question: does the open panel work as a sheet on the level-1000 overlay,
also over a fullscreen app? Pass rule: the panel is visible and usable, and the overlay has the keyboard
again after the panel closes.

Implemented path, read from the sources: `WindowManager::pick_image` calls
`FileDialogBuilder::set_parent` with the overlay (`tauri-plugin-dialog` 2.9.0, `src/lib.rs:479`), and
`rfd` 0.18.0 attaches the panel to that window with `begin_modal`
(`src/backend/macos/modal_future.rs`). The panel opens on the main thread, and only if the same capture is
still active there. When the capture ends while the panel is open, the overlay ends its sheet, `rfd`
reports a cancelled dialog, and the command answers `capture-inactive`. An overlay also ends its sheet
before the renewal or the removal of a display destroys it. The tests cover these calls without a real
window. They do not show that AppKit closes the panel and answers the dialog: steps 5 to 7 check that.

Decision rule: if the panel is hidden or unusable, set the overlay to level 0 while the dialog is open
and restore it afterwards.

1. Start the app as described under "All manual checks that are still open". Press ⌘⇧D, select an area
   and press I. The panel must be visible above the overlay.
2. Pick a PNG. The image must appear in the selection; press Esc twice, without a click, to see that the
   overlay has the keyboard.
3. Repeat and close the panel with Cancel. Nothing is inserted, and Enter finishes the capture.
4. Repeat steps 1 to 3 over Safari in native fullscreen.
5. With two displays, open the panel on one, click the other overlay and press Esc. The panel and both
   overlays must close, and clicks and typing must reach the app below at once. Start a new capture: I
   must open the panel again.
6. Open the panel and unplug the second display. The result must be the same as in step 5. Repeat with the
   panel open on the overlay of the display that is unplugged.
7. Press I and Esc as close together as possible, ten times, each time in a new capture. No panel may stay
   on the screen. Wait three seconds, start a new capture, select an area and press I: the panel must open.

| Case              | Panel visible | Panel usable | Keyboard back in the overlay | Panel closes with the capture |
| ----------------- | ------------- | ------------ | ---------------------------- | ----------------------------- |
| Desktop           | pending       | pending      | pending                      | pending                       |
| Fullscreen Safari | pending       | pending      | pending                      | pending                       |

## Spike S12: quit prompt for Dock Quit and log-out

Status: **PENDING (manual)**. Question: does AppKit call an `applicationShouldTerminate:` that is added
to tao's delegate class after the delegate was set? Pass rule: Dock Quit and log-out end the app at once
when no editor has unsaved changes, both show the quit prompt when one has, and Cancel keeps the app
running.

Implemented path, read from the sources: `platform::install_should_terminate` runs once in `setup`. It
adds `applicationShouldTerminate:` to the class of `NSApp.delegate` with `class_addMethod`, then sets the
delegate to nil and to the same object again, because AppKit may remember which delegate methods exist.
The method answers `NSTerminateNow` when no editor is dirty or the app state is missing. Otherwise it
answers `NSTerminateCancel` and calls `request_quit`, which shows the prompt and ends the app with
`app.exit(0)` after "Quit without saving". When the method cannot be added, the log holds
`should_terminate_unavailable` and both paths end the app without a prompt. The tests cover the answer
for each state of the editors and the prompt itself. They do not show that AppKit calls the method.

Decision rule: if one case below fails, remove the method and record the known limitation
`L-TERMINATE-PROMPT`. A handler that delays or cancels a log-out without unsaved changes is not
acceptable.

An editor opens from the Edit button of the quick card.

1. Start the app as described under "All manual checks that are still open". Check that the log holds no
   `should_terminate_unavailable` line.
2. No editor: open Settings so that the Dock icon shows, right-click the icon and choose Quit. The app
   must end at once.
3. No editor: start the app again and log out from the Apple menu. The log-out must not wait for
   Glintshot.
4. Clean editor: capture an area, press Edit on the card and change nothing. Repeat steps 2 and 3. The
   result must be the same.
5. Dirty editor, Dock Quit: open an editor, draw a rectangle and choose Quit from the Dock icon. The
   prompt "Quit Glintshot?" must name one image. Cancel must keep the app and the editor. Repeat and choose
   "Quit without saving": the app must end.
6. Dirty editor, log-out: with a rectangle drawn, log out from the Apple menu. The prompt must show and
   macOS must report that Glintshot cancelled the log-out. Choose Cancel: the app and the editor must stay.
   Log out again and choose "Quit without saving": the app must end. macOS does not go on with the
   log-out by itself, because the first answer was a cancel; log out once more.
7. Dirty editor, ⌘Q and tray Quit: both must show the same prompt once.

| Case         | Dock Quit | Log-out |
| ------------ | --------- | ------- |
| No editor    | pending   | pending |
| Clean editor | pending   | pending |
| Dirty editor | pending   | pending |

## Spike S8: editor open latency, pan and zoom

Status: **page side pass (canvas test)**; the real app is **PENDING (manual)**. Pass rule: card Edit to
`editor_painted` p95 ≤ 400 ms for a 1920 × 1080 image over 20 runs of a release build (NFR-M2-6), and pan
and zoom at 50 fps or more for 10 s on a 14.7 MP image.

Method of the page side: `tests/canvas/editor-performance.test.ts` (`pnpm test:canvas`), Playwright WebKit,
`deviceScaleFactor` 2, window 1512 × 850, dev Mac (Apple M5 Pro). The image is RGBA noise served by a stubbed
`fetch`, so the numbers hold no Rust work, no window creation and no transfer. "Open" is the time from
`session.start()` to the call of `editor_painted`. For pan and zoom the image has six annotations, two of
them mosaics, and every animation frame gets one pan and one zoom wheel event; the frame rate comes from
`requestAnimationFrame`.

| Date       | Part                                   | Target   | Run 1                              | Run 2                              |
| ---------- | -------------------------------------- | -------- | ---------------------------------- | ---------------------------------- |
| 2026-12-13 | Open 1920 × 1080, 20 times, page only  | ≤ 400 ms | p50 30 ms, p95 32 ms               | p50 30 ms, p95 31 ms               |
| 2026-12-13 | Pan and zoom 5120 × 2880 for 10 s      | ≥ 50 fps | 60.0 fps, p95 gap 18 ms, max 22 ms | 59.8 fps, p95 gap 18 ms, max 87 ms |
| pending    | Card Edit to painted, release, 20 runs | ≤ 400 ms | pending                            | pending                            |
| pending    | Pan and zoom in the app                | ≥ 50 fps | pending                            | pending                            |

Decision: the canvas is redrawn on every frame of a gesture. The fallback (move the canvas with a CSS
transform during the gesture and redraw at its end) is not built. If the real open path misses the target,
show the PNG in an `<img>` first and swap in the canvas. If the real pan and zoom miss it, build the CSS
transform fallback.

How to finish S8:

1. Start the app as described under "All manual checks that are still open".
2. Capture an area of 1920 × 1080 pixels (the card shows the size) and press Edit on the card. Close the
   editor. Do this 20 times.
3. Read `editor_open_ms` of the `editor_open` span from the log, 20 values. The clock starts when the editor
   window is created. The p95 must be at most 400 ms.
4. For the frame rate run a debug build (`pnpm tauri dev`), capture the largest
   display you have and press Edit on the card. In Safari choose Develop, the name of the Mac, then
   the editor page, and record the Timelines "Rendering Frames" view while you pan and pinch for 10 s. The
   frames must stay at 20 ms or less on average. Write down the size of the image.

## Spike S11: paste an image into the editor

Status: **handler pass (canvas test)**; the real WKWebView paste is **PENDING (manual)**. Question: does
WKWebView send a `paste` event that carries the image when no input field has the focus?

Method of the handler side: `tests/canvas/editor-window.test.ts` sends a `ClipboardEvent` with a PNG `File`
to the body of the editor page in Playwright WebKit, with no field focused. The image is inserted and the
default action is prevented. This shows that the handler works. It does not show that WKWebView sends the
event.

| Date       | Case                                     | Result  |
| ---------- | ---------------------------------------- | ------- |
| 2026-12-13 | Sent `paste` event with an image `File`  | pass    |
| pending    | ⌘V in the app, image copied in Preview   | pending |
| pending    | ⌘V in the app, image copied in Safari    | pending |
| pending    | ⌘V in the app, PNG file copied in Finder | pending |

Decision rule: if ⌘V does nothing, keep a hidden `contenteditable` element focused together with the
canvas. If that fails too, read the image from the clipboard in Rust, for this command only.

How to finish S11:

1. Start the app as described under "All manual checks that are still open", capture an area and press Edit.
2. Open a PNG in Preview, choose Edit › Select All and Edit › Copy. Click the canvas of the editor and press
   ⌘V. The image must appear on the canvas, selected.
3. Repeat with "Copy Image" from the context menu of a picture in Safari, and with a PNG file copied in
   Finder.
4. Repeat step 2 right after the editor opened, without a click on the canvas.
5. Choose the text tool, click the canvas and paste a word with ⌘V. The word must land in the text and no
   image may appear.

## Spike S13: memory of editor and pin windows

Status: **cycle tests pass**; the `footprint` numbers are **PENDING (manual)**. Question: does closing an
editor or a pin give its memory back? Pass rule (NFR-M2-4): after 10 editor and 10 pin open and close
cycles and 60 s the total is at most 20 MB above the baseline, and no editor or pin window is left. Open
pins are recorded only; there is no limit for them.

What the tests show, without a real window:

- `ten_editors_and_ten_pins_opened_and_closed_leave_nothing_behind` (`src-tauri/tests/commands.rs`): after
  each cycle the editor and pin registries, the holds of the image and the image store are empty.
- "leaves no image, canvas or stage behind after ten windows" (`tests/unit/editor/session.test.ts`): after
  each cycle the base image and an inserted image are closed and `AssetStore.dispose()` ran once.
- The editor page frees its images on `pagehide` (`tests/unit/editor/main.test.ts`). The pin page keeps its
  `<img>` until the window is destroyed (`tests/unit/windows/pin.test.ts`).

They do not show when WebKit ends the WebContent process of a closed window.

| Date    | Moment                                           | Limit            | Total   | WebContent processes |
| ------- | ------------------------------------------------ | ---------------- | ------- | -------------------- |
| pending | Baseline: 1 capture, then 60 s                   | none             | pending | pending              |
| pending | 10 editor cycles, then 60 s                      | baseline + 20 MB | pending | pending              |
| pending | 10 pin cycles, then 60 s                         | baseline + 20 MB | pending | pending              |
| pending | 1 pin open                                       | none             | pending | pending              |
| pending | 12 pins open                                     | none             | pending | pending              |
| pending | 12 pins closed, then 60 s                        | baseline + 20 MB | pending | pending              |
| pending | 1 editor open with 100 MP of inserted images     | none             | pending | pending              |
| pending | The same editor closed without saving, then 60 s | baseline + 20 MB | pending | pending              |

Decision rule: if a closed window keeps its memory, clear the `<img>` source and close the bitmaps before
the window is destroyed (`DetachImage`). This is not built. If that does not help, the web view process is
out of our control: record the number and report it.

How to finish S13:

1. Quit Glintshot, Safari, Mail and every other app with web pages. In a terminal remember the WebKit
   processes that stay, and define the measurement. Keep this terminal open.

   ```sh
   before=$(mktemp)
   pgrep -f 'com.apple.WebKit.(WebContent|GPU|Networking)' > "$before"
   web() { pgrep -f "com.apple.WebKit.($1)" | grep -vxFf "$before"; }
   measure() {
     footprint -f bytes $(pgrep -x glintshot-app) $(web 'WebContent|GPU|Networking') |
       awk '/phys_footprint:/ { sum += $2 } END { printf "%.1f MB\n", sum / 1048576 }'
     echo "$(web WebContent | wc -l) WebContent processes"
   }
   ```

2. Start the app as described under "All manual checks that are still open" in a second terminal. Capture
   the whole display once with `Done`, wait 60 s after the card is gone and run `measure`. This is the
   baseline.
3. Editor cycles: open the capture from the recents in the tray menu, wait until the image shows and close
   the editor with ⌘W. Do this 10 times, wait 60 s and run `measure`. No editor window and no Dock icon may
   be left.
4. Pin cycles: press ⌘⇧D, select the whole display, press Pin in the toolbar, click the pin and close it
   with Esc. Do this 10 times, wait 60 s and run `measure`. No pin may be left.
5. Pin the whole display once and run `measure`. Pin it 11 more times and run `measure` again. A 13th Pin
   must show "Close a pin first. Up to 12 can be open." Close all pins, wait 60 s and run `measure`.
6. Open the capture from the recents and insert two images of 8000 × 6250 pixels (50 MP each) with the
   image tool. Run `measure`. Close the editor without saving, wait 60 s and run `measure`.

Pin menu open for 10 s while a card is showing (status: **pending (manual)**, needs no measurement):

1. Open 12 pins. Capture an area with `Done`, so that its card shows, and right-click a pin at once. Leave
   the menu open for 10 s and keep the pointer off the card. The card must go after its 6 s, while the menu
   is still open.
2. Right-click the pin again and press ⌘⇧D while the menu is open. Write down whether the overlay opens at
   once or only after the menu is closed. Close the menu, capture an area and press Pin: the overlay must
   work as always, and the toast "Close a pin first. Up to 12 can be open." must show.
3. Right-click another pin while a menu is open: at most one menu is open, and every item of the last menu
   still works.

## Spike S9: drag the capture out of the quick card

Status: **PENDING (manual)**. Question: does AppKit accept a drag session that starts from a made-up
`leftMouseDragged` event? The event of the web page is gone when the command runs. Pass rule: in 10 drags the
file arrives 10 times and is byte-identical, the app in front stays active, the end of a drop and of a
cancelled drag is reported, the count of left button releases rises by the end of each drag, the card timer
pauses and goes on, and 0 files are left after 60 s.

What the tests show, without a drag:

- The dragging item carries the URL of the file and the preview image, and the event is a left drag at the
  pointer in the card window (`crates/glintshot-platform/src/drag/macos.rs`).
- The life of the file, the pause of the card timer, a lost end and a second drag within 30 s
  (`crates/glintshot-core/src/drag_out.rs`), and the sweep at the start and at the exit
  (`src-tauri/tests/app_state.rs`).

They do not show that AppKit starts the session. `drag_session_starts`
(`crates/glintshot-platform/tests/drag_session/macos.rs`) asks AppKit for a real session and was not run,
because it takes over the pointer of the Mac. It starts only with `GLINTSHOT_REAL_DRAG=1`, so a run of all
ignored tests leaves the pointer alone. To run it, let go of the mouse and type:

```sh
. "$HOME/.cargo/env" && export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer && GLINTSHOT_REAL_DRAG=1 cargo test -p glintshot-platform --features contract --locked --test drag_session -- --ignored
```

It passes when it prints `S9 session=` and `ok`.

| Date    | Drags | Target                     | Arrived, identical | Front app stays active | Files after 60 s |
| ------- | ----- | -------------------------- | ------------------ | ---------------------- | ---------------- |
| pending | 1–3   | Finder                     | pending            | pending                | pending          |
| pending | 4–5   | TextEdit, rich text        | pending            | pending                | pending          |
| pending | 6–7   | Upload field, in Safari    | pending            | pending                | pending          |
| pending | 8–9   | Slack or another chat      | pending            | pending                | pending          |
| pending | 10    | Slow target, held for 20 s | pending            | pending                | pending          |

How to finish S9. Start the app as described under "All manual checks that are still open" and define these
in a terminal:

```sh
drag="$HOME/Library/Application Support/app.glintshot.Glintshot/drag"
ups() { swift -e 'import CoreGraphics; print(CGEventSource.counterForEventType(.combinedSessionState, eventType: .leftMouseUp))'; }
```

1. Finder: run `ups`. Capture an area with `Done`, press on the image in the card, move and drop it on the
   desktop. Within 30 s run `shasum -a 256 "$drag"/*.png ~/Desktop/Glintshot*.png`: both sums are the same.
   Run `ups` again: the count is higher. The file has the name that Save would give it. Do this three times;
   the third time start from a fullscreen app.
2. During a drag keep the button pressed for 10 s: the card stays. After the drop the card goes within 6 s,
   also when the pointer does not come back to it. If it stays until the pointer visits the card again, write
   that down. Cancel a drag over the card with Esc and move the pointer on the card: the card stays.
3. Drop on a rich text window of TextEdit, on an upload field in a browser and on a chat app. The app that
   was in front before the drag stays in front, and the card never gets the keyboard.
4. Slow target: keep the file over a Finder folder until it springs open, wait 20 s in all and drop it.
5. Cancel a drag with Esc, and cancel one by a drop on the menu bar. No file arrives, `ls "$drag"` shows no file of that drag at once, and the card goes after its time.
6. Drag the same card twice within 30 s: both files arrive, the second one with ` (2)` in its name.
7. Press Close on the card right after a drop: the file still arrives. Start a drag and press
   ⌘⇧D while the button is pressed: whether or not the overlay opens, the file still arrives.
8. Drop the card on a pin, an editor or the settings window of Glintshot: nothing happens.
9. Wait 60 s after the last drag: `ls "$drag"` is empty. Drag once more and quit within 30 s: it is empty too.
10. The log has no line with `drag_end_lost`, `drag_end_failed` or `card_drag_failed`.

If the session does not start (the card shows "Couldn't start the drag."), or if a target gets no file,
write down the target and the log lines. The next step is then a native view over the image that starts the
drag from its own `mouseDragged:`.

## Spike S14: system shortcuts in the shortcut recorder

Status: **PENDING (manual)**. Question: does macOS hand ⌘⇧4 and ⌘Space to the settings window while a
shortcut is being recorded? Pass rule: the key press reaches the page and the row shows "Conflicts with a
system shortcut" with "Use anyway".

The recorder and the warning are built, so the result depends only on macOS delivering the key. The tests
show the way from a key press in the page to the warning and to "Use anyway"
(`tests/unit/windows/recorder.test.ts`, `tests/unit/windows/settings-shortcuts.test.ts`) with made-up
events.

| Combination | System shortcut | Warning shown | What macOS did |
| ----------- | --------------- | ------------- | -------------- |
| ⌘⇧4         | on              | pending       | pending        |
| ⌘⇧4         | off             | pending       | pending        |
| ⌘Space      | on              | pending       | pending        |
| ⌘Space      | off             | pending       | pending        |
| ⌘Q          | not applicable  | pending       | pending        |

How to finish S14. Start the app as described under "All manual checks that are still open" and open
Settings › Shortcuts.

1. Click the shortcut of `Capture full screen` and press ⌘⇧4. Write down whether the warning appears or macOS
   starts its own screenshot. Press Esc in both cases: the old shortcut is still there.
2. Do the same with ⌘Space.
3. Switch both off in System Settings › Keyboard › Keyboard Shortcuts (`Screenshots` and `Spotlight`) and
   repeat steps 1 and 2. For ⌘⇧4 press `Use anyway`: the row shows ⌘⇧4 and the shortcut starts a full screen
   capture, or the row says "Already in use by another app". Switch both on again afterwards.
4. Click a shortcut and press ⌘Q. Write down whether Glintshot records it or quits.
5. Click `Capture area`, press ⌘⌥9 and keep the keys down for two seconds: no capture starts. Let go and
   press ⌘⌥9 again: the capture starts.
6. Press `Reset to defaults`.

If the warning appears only while the system shortcut is off, this is the known limitation
`L-RESERVED-KEYS`.

## Spike S15: type check for Windows on the dev Mac

Status: **pass**. Question: can the Windows code be type-checked on this Mac? Pass rule: both library
crates check and lint clean for `x86_64-pc-windows-msvc`. Fallback: record the refusal and continue with
the tests of the pure decisions.

The target was added with `rustup target add x86_64-pc-windows-msvc` (exit 0, user level, `~/.rustup`).
No Windows SDK, MSVC linker or Windows machine is involved: nothing was linked and **no Windows code was
run**.

| Command (2026-12-13, rustc 1.100.1)                                                                                                  | Exit | Result                                                                                                              |
| ------------------------------------------------------------------------------------------------------------------------------------ | ---- | ------------------------------------------------------------------------------------------------------------------- |
| `cargo check --locked --target x86_64-pc-windows-msvc -p glintshot-core -p glintshot-platform`                                       | 0    | clean                                                                                                               |
| `cargo clippy --locked --target x86_64-pc-windows-msvc -p glintshot-core -p glintshot-platform -- -D warnings`                       | 0    | clean                                                                                                               |
| `cargo clippy --locked --all-targets --target x86_64-pc-windows-msvc -p glintshot-platform -- -D warnings`                           | 0    | clean, tests included                                                                                               |
| `PATH="/opt/homebrew/opt/llvm/bin:$PATH" cargo check --locked --target x86_64-pc-windows-msvc -p glintshot-app` (after `pnpm build`) | 0    | clean; the Homebrew LLVM gives `llvm-rc` for the resource step                                                      |
| `cargo clippy --locked --all-targets --target x86_64-pc-windows-msvc -p glintshot-core -p glintshot-platform -- -D warnings`         | 101  | refused: `alloca 0.4.0` (through `criterion`, a dev-dependency of `glintshot-core`) compiles C and needs `malloc.h` |

So the tests and the benchmark of `glintshot-core` are the only part that cannot be type-checked for
Windows without the Windows SDK.

The app check writes `src-tauri/gen/schemas/windows-schema.json`; it is not part of the repository.

Since version 0.4 the workspace contains SQLite, which is compiled from C code. The C compiler of the
development Mac has no Windows headers, so a plain check of the workspace stops in `libsqlite3-sys` with
`'stdlib.h' file not found` (exit 101, run on 2026-12-14). Two variables skip that step and leave the Rust
code type-checked. The resource step of the app needs `llvm-rc`; without it the check stops there (exit 101),
and the Homebrew LLVM provides it. Run `pnpm build` first.

```sh
PATH="/opt/homebrew/opt/llvm/bin:$PATH" LIBSQLITE3_SYS_USE_PKG_CONFIG=1 SQLITE3_LIB_DIR=/nonexistent \
  cargo check --workspace --locked --target x86_64-pc-windows-msvc
```

With both in place the check ends with exit 0 (2026-12-14, rustc 1.100.1 as in the table above). The C code of
SQLite is not compiled for Windows on the Mac, so only a Windows build shows that it compiles.

The first four commands were run again with the Windows capturer (FR-M2-30, FR-M2-31) in place, and once
more with the Windows clipboard and drag source (FR-M2-22, FR-M2-35), with the same exit codes.

## Spike S16: text recognition with Vision, shared tiles and memory

Status: **the first memory limit is not met; everything else passes.** Both fallbacks (copied tiles,
1536 px tiles) were measured and miss it too, so the code stays with shared 2048 px tiles. The limit was
changed on 2026-12-13 to a footprint of at most +420 MB at the peak, with a second picture in memory, and at
most +60 MB 5 s after 10 runs. The measured +409 MB and +41 MB are within it. The table shows the first limit.

Machine: Apple M5 Pro, 48 GB, macOS 26.7.3 (25G342), 2026-12-13, release build of a small program around
`VisionOcr`. Page: 5120 × 2880, 834 lines of 13 px text, 6 tiles of 2048 px. Memory was sampled every 3 ms.
"Idle" is the same program before its first recognition: 7 MB resident, 2 MB footprint.

| Question                                              | Pass rule       | Result                                                       |
| ----------------------------------------------------- | --------------- | ------------------------------------------------------------ |
| Does the engine read a shared, uncopied tile?         | fixtures read   | pass; after a read the engine holds no reference to the page |
| Does the program end cleanly while a tile runs?       | exit code 0     | pass, 20 of 20, 120 ms to 2.4 s after the start of a tile    |
| Peak during the dense page                            | at most +300 MB | **fail**: +395 MB resident, +353 MB footprint                |
| The same with a second picture of this size in memory | at most +300 MB | **fail**: +465 MB resident, +409 MB footprint                |
| 5 s after 10 runs                                     | at most +20 MB  | **fail**: +244 MB resident, +41 MB footprint                 |

Megabytes over idle for the variants, resident / footprint:

| Variant                    | Runs | Peak        | 5 s after the last run | Peak with a second picture (3 runs) | Seconds per page |
| -------------------------- | ---- | ----------- | ---------------------- | ----------------------------------- | ---------------- |
| 2048 px, shared (in use)   | 10   | +395 / +353 | +244 / +41             | +465 / +409                         | 13.2 to 13.9     |
| 2048 px, every tile copied | 3    | +398 / +404 | +233 / +43             | not measured                        | 13.2 to 13.3     |
| 1536 px, shared            | 10   | +409 / +340 | +247 / +77             | +443 / +391                         | 16.9 to 18.1     |

What the numbers contain: 56 MB for the page itself, another 56 MB for the second picture, and what Vision
loads for its first read and keeps. After one read of an empty page that is +98 MB footprint 5 s later.
Over that level the peak of one dense page is +253 MB footprint. The memory does not grow from run to run:
the footprint peak of 10 runs was reached in the first. With a fuller page (1 080 lines) the peak was
+480 MB footprint in 10 runs.

1536 px tiles save 13 MB of footprint, take about a quarter longer, and a 100 MP picture would need more than
the 40 tiles that a plan may have.

Turkish is confirmed on macOS 26 only. The Turkish line of the fixture (`İstanbul ve ısparta güzel
şehirler`) was read without a fault in 22 of 48 renderings from 24 to 64 px; the usual faults are `Istanbul`
and `isparta`. The fixture is one of the good renderings. The order of the languages, language correction and
automatic detection make no difference: each of 8 combinations read the same 22 of 48 pages.

## Spike S17: text under a mosaic with the real engine

Status: **pass: Vision read no character in any of the 1 500 pictures, so the cell sizes stay as decided.**
Machine: Apple M5 Pro, macOS 26.7.3, 2026-12-13.

The pictures are `word-16` and `word-24` (the word `GLINTSECRET` at 16 px and 24 px, which Vision reads
without a mosaic) with a mosaic over the word, drawn by `composeBase`: 10 intensities, 3 modes and 25 grid
positions, each a fifth of a cell apart. The mosaic reaches one cell past the word, so that cells of the
normal size lie on it. The result is the longest part of the word in the recognized text, in any case.

| Intensity              | 1   | 2   | 3   | 4   | 5   | 6   | 7   | 8   | 9   | 10  |
| ---------------------- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Cell at scale 1, px    | 10  | 12  | 13  | 15  | 16  | 18  | 21  | 24  | 27  | 30  |
| Pixelate, 16 and 24 px | 0   | 0   | 0   | 0   | 0   | 0   | 0   | 0   | 0   | 0   |
| Blur, 16 and 24 px     | 0   | 0   | 0   | 0   | 0   | 0   | 0   | 0   | 0   | 0   |
| Solid, 16 and 24 px    | 0   | 0   | 0   | 0   | 0   | 0   | 0   | 0   | 0   | 0   |

The lowest intensity that passes is 1 in every mode. As a control, the same 25 positions were read with
smaller cells. The longest part read was:

| Cell, px        | 4   | 6   | 8   | 9   |
| --------------- | --- | --- | --- | --- |
| Pixelate, 16 px | 0   | 0   | 0   | 0   |
| Blur, 16 px     | 5   | 0   | 0   | 0   |
| Pixelate, 24 px | 10  | 2   | 1   | 0   |
| Blur, 24 px     | 11  | 3   | 0   | 0   |

Larger text stays readable under small cells. The design review measured other fonts and sizes: at intensity 1
a word is read from 40 px text on, at the default 6 from 80 px on. Short texts such as numbers can also be
found by trying every possible content.

What the modes keep of the hidden pixels:

- **Pixelate** keeps the mean of each cell.
- **Blur** is computed from the same means and nothing else. Each pixel mixes at most four of them, so Blur
  reveals nothing that Pixelate with the same intensity does not reveal. The tests compare pictures that
  differ only inside the cells, with tolerance 0.
- **Solid** keeps nothing. It is the mode for secrets.

Six sheets with three positions each are committed as
`crates/glintshot-platform/tests/fixtures/ocr/mosaic-{pixelate,blur,solid}-{16,24}.png`. A unit test compares
them with what the engine draws, and a macOS test reads their 180 fields. `Windows.Media.Ocr` has not read
them: **UNVERIFIED**.

To repeat the full run and to write the sheets again, choose an empty folder:

```sh
export GLINTSHOT_S17_DIR=/path/to/folder
pnpm exec vitest run --project unit tests/unit/annotation/mosaic-sheets.test.ts
cargo test -p glintshot-platform --test ocr_macos --locked s17 -- --nocapture
```

### Export time of the modes (NFR-M3-4)

`tests/canvas/large-export.test.ts`, WebKit, one mosaic over a whole frame of 5120 × 2880 (14.7 MP), cells of
36 px, median of 5 exports: Pixelate 453 ms, Blur 120 ms, Solid 45 ms. The limit for Blur is 1.2 times the time
of Pixelate.

## Spike S18: a new Blur while it is drawn

Status: **page side pass (canvas test)**; the look in the real app is **PENDING (manual)**, row
`M3-BLUR-LOOK`, and on Windows **PENDING (Windows)**, row `M3-BLUR-LOOK-WIN`. Pass rule: a new Blur over a
whole 14.7 MP image is drawn at 50 fps or more, the picture is complete within 250 ms after the pointer stops
(NFR-M3-4), and two frames that differ only inside the box give the same screen at every zoom and pixel ratio.

Method: `tests/canvas/editor-performance.test.ts` (`pnpm test:canvas`), Playwright WebKit, pixel ratio 2, window
1512 × 850, dev Mac (Apple M5 Pro), RGBA noise of 5120 × 2880, cells of 36 px. The box covers the whole image and
changes on every animation frame for 10 s. Then the pointer stops 12 times at different moments of the
computation. The pixels are checked by `tests/canvas/mosaic-draft.test.ts` with tolerance 0: zoom 1/64, 10, 25,
33, 50, 67, 100, 110, 150, 400 and 800 %, pixel ratios 1, 1.25 and 2.

| Date       | Part                                 | Target   | Run 1                              | Run 2                              |
| ---------- | ------------------------------------ | -------- | ---------------------------------- | ---------------------------------- |
| 2026-12-13 | Draw a new Blur for 10 s             | ≥ 50 fps | 59.7 fps, p95 gap 26 ms, max 42 ms | 59.8 fps, p95 gap 26 ms, max 44 ms |
| 2026-12-13 | Complete after the pointer stops, 12 | ≤ 250 ms | p50 181 ms, max 210 ms             | p50 181 ms, max 215 ms             |

Decision: the budget stays at 8 ms per animation frame and the cover at one image pixel around the box. No
fallback is needed. One band of 180 rows (0.9 MP) takes 4.8 ms, so a frame computes two. A box that is less than half done
when the pointer rests is left for the newest box; without this rule the slowest stop took 238 ms and 262 ms in
two runs.

The other modes have no limit of their own. In two runs of 5 s with the same box, Solid was drawn at 60 fps.
Filling the cells of Pixelate takes about 26 ms for 1 MP, so one band of 180 rows held a frame for longer than the
budget and Pixelate was drawn at 40 fps. A box is therefore cut into bands that fit in the budget at the speed
measured for the box before it. In two runs of 10 s Pixelate is now drawn at 57.6 and 58.7 fps. The price is the
time to complete a whole 14.7 MP image after the pointer stops: 1020 ms at most, before 503 ms. With the same rule
Blur was drawn at 59.4 and 57.6 fps and was complete after 218 ms at most.

## Spike S19: the updater plugin in the test harness

Status: **pass**, completely in the harness: a server on `127.0.0.1` and a key pair in memory. Nothing
contacted the network, so the hosts of a real check are still **PENDING (manual)**, row `M3-NETWORK`. The
Windows part is type-checked only, **PENDING (Windows)**.

Question: which headers does `tauri-plugin-updater` 2.14.1 send, is a build without a key safe, does an abort
end the download, and is the log clean? The tests that keep the answers are in `src-tauri/tests/updater.rs`.

| Question (2026-12-13, debug build)          | Pass rule                       | Result                                                                                                                      |
| ------------------------------------------- | ------------------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| Headers of a check and of a download        | `accept`, `host`, `user-agent`  | exactly these three; the agent is `tauri-plugin-updater/2.14.1`; one `GET` each, no query, no `Referer` after a redirect    |
| Connections of a build without a usable key | 0                               | 0; the plugin is not registered. Registering it opens no connection either                                                  |
| Abort of a running download                 | server sees the close in ≤ 1 s  | 0.13 ms after the task was aborted                                                                                          |
| Log                                         | addresses never reach our files | no logger of the `log` crate is installed; a test logger saw 47 records with addresses and a planted one, our file had none |
| Redirect from `https` to `http`             | refused                         | refused with `https_only(true)`, 0 requests at the target; with `https_only(false)` the same redirect was followed          |

The redirect was tried once by hand against a local TLS server with a throw-away certificate. The test suite
has no TLS server; it checks that a client for `https` refuses an `http` address.

A broken `latest.json` arrives as a decoding error of `reqwest` with a `serde_json` source, not as
`Serialization`. It counts as invalid; a reply that breaks off has another source and counts as a server error.

Start (NFR-M3-6): the updater starts after the `tray_ready` line, so it adds nothing to that time. The step
itself, over 50 starts each in a debug build on the same machine:

| Build                | p50      | Max      |
| -------------------- | -------- | -------- |
| without a usable key | 0.014 ms | 0.285 ms |
| with the updater     | 0.064 ms | 0.840 ms |

## Spike S20: exchange and restart of an ad-hoc signed app

Status: **PENDING (manual)**. Until it has passed, `INSTALL_ON_QUIT_VERIFIED` in `src-tauri/src/updater.rs`
stays `false`, and a bundle whose signature names no team is `ManualOnly`
(`crates/glintshot-platform/src/app_placement/macos.rs`).

Question: can a copy of the ad-hoc signed app be exchanged and restarted, and does an operation that macOS
refuses lead to the administrator prompt? Pass rule: the copy is replaced, the new version runs, exactly one
instance; in the refused case our check stops before the install.

A first run was stopped. It used a debug build with its own identifier and data folder, a throw-away key and a
server on `127.0.0.1`, and it was started from a shell. The restart goes through `/usr/bin/open`, so the new
process no longer has the rights of the shell. Its data folder lay below `~/Desktop`, and the process stood
still in its first `chmod` there. That is how macOS holds a program while it asks for access to the Desktop
folder; the question itself was not seen. The run was ended, so nothing shows yet that the new version
works after a restart.

| Case (2026-12-14, macOS 26, arm64)              | Result                                                                                |
| ----------------------------------------------- | ------------------------------------------------------------------------------------- |
| Signature without a team                        | `ManualOnly`, 1 request for `latest.json`, 0 for the archive, the app unchanged       |
| Folder of the app not writable                  | the same                                                                              |
| "Restart to update", team check bypassed        | app exchanged in 1.1 s, one process at any time; the new version stood still as above |
| Quit, team check and constant bypassed          | app exchanged, the old process ended with code 0, no new process                      |
| An exchange that macOS refuses (App Management) | pending                                                                               |

Steps for a person. Work on a copy, never on the installed app:

1. Make a folder outside Desktop, Documents and Downloads, for example `~/glintshot-s20`. Put a key pair
   made with `pnpm exec tauri signer generate` there.
2. Copy the sources there. Give the copy its own `identifier`, a `plugins.updater` section with the public
   key, `requireSignedVersion` and a `127.0.0.1` address, set `INSTALL_ON_QUIT_VERIFIED` to `true` and let
   `facts_of` skip `names_a_team`. Build version 0.2.0 and version 9.9.9 with the feature `test-harness`.
3. Pack 9.9.9 as `.app.tar.gz`, sign it with `pnpm exec tauri signer sign --app-version 9.9.9` and serve it
   with a `latest.json` below `/owner/repo/releases/`.
4. Open 0.2.0 from Finder, wait for the download and choose "Restart to update". Version 9.9.9 must run,
   and Activity Monitor must show one instance. Repeat with ⌘Q from the open Settings window: 9.9.9 must be
   on the disk and nothing may start.
5. Write down every question of macOS. A question for an administrator password fails the spike.
6. Delete the folder with the key pair.

## Spike S21: bundle in a clean checkout

Status: **pass for `aarch64-apple-darwin`**, the only macOS target of Glintshot (Apple silicon only, no Intel
and no universal build). Run on 2026-12-14, macOS 26, arm64, with
`node scripts/release-check.mjs --build --target aarch64-apple-darwin`.

Question: does `tauri bundle` in a clean checkout that got only the compiled program give the same app as one
step, ad-hoc signed, with the release overlay and after an install with `--ignore-scripts`?

| Check                                                           | Pass rule                   | Result                                                    |
| --------------------------------------------------------------- | --------------------------- | --------------------------------------------------------- |
| `tauri build --no-bundle` in the working copy                   | exit 0                      | exit 0, 40 s from an empty `target/`                      |
| `pnpm install --frozen-lockfile --ignore-scripts --offline`     | exit 0, no network          | exit 0 from the local store                               |
| `tauri bundle --bundles app dmg` in the clean checkout          | exit 0                      | exit 0, `CI=true` (no Finder script for the dmg window)   |
| `lipo -archs` on the program                                    | `arm64`                     | `arm64`                                                   |
| `codesign -dvv`                                                 | `runtime` flag, ad hoc      | `flags=0x10002(adhoc,runtime)`, `Signature=adhoc`         |
| `codesign -d --entitlements :-`                                 | equals `entitlements.plist` | an empty dictionary, equal                                |
| `pnpm check:dist`, `pnpm check:size` (15 MB)                    | exit 0                      | exit 0, dmg 7.81 MB                                       |
| One step: `tauri build --bundles app dmg` with the same overlay | same dmg size, same flags   | dmg 7,807,516 bytes = 7.81 MB, same flags, app 25,608 KiB |

The clean checkout needs the program at `target/<target>/release/glintshot-app`, the tracked files and the
packages of `pnpm-lock.yaml`; it needs no `dist/` and runs no package script. The two dmg
files agree to the second decimal. The bytes of the two apps were not compared.

## Spike S22: licence texts of the crates without a licence file

Status: **passed for 3 repositories out of 4; 23 of 26 crates also needed the SPDX standard text.** Read once
on 2026-12-14 with `curl`, 13 requests to `raw.githubusercontent.com`. The scripts never use the network.

Question: can the licence texts of the crates that ship no licence file be taken from their repositories at the
released state? The address holds the commit that `cargo publish` recorded in `.cargo_vcs_info.json`. A commit
cannot be moved later, a tag can.

| Crates                                    | Repository                     | File at that commit      | Text in `license-clarifications.json`   |
| ----------------------------------------- | ------------------------------ | ------------------------ | --------------------------------------- |
| 22 of the `objc2` family, at 5 commits    | `madsmtm/objc2`                | `LICENSE.md`, 5 × equal  | SPDX standard text of MIT, and the file |
| `alloc-stdlib` 0.3.0                      | `dropbox/rust-alloc-no-stdlib` | `LICENSE` (BSD-3-Clause) | the file                                |
| `webview2-com`, `webview2-com-sys` 0.39.1 | `wravery/webview2-rs`          | `LICENSE` (MIT)          | the file                                |
| `selectors` 0.41.0                        | `servo/stylo`                  | none, 6 names tried      | SPDX standard text of MPL-2.0           |

- The design counted 25 crates. `objc2-vision` came with the text recognition, so there are 26. It is in the
  same repository and commit as the other framework crates and needed no request of its own.
- `LICENSE.md` of `objc2` explains which licence applies and links to the texts, but holds none of them.
  Those crates therefore carry the fallback, marked `"source": "spdx-standard"`.
- The copyright line of a standard text names the authors of `Cargo.toml`. The framework crates of `objc2`
  name no author there; they carry the author of `objc2` itself.

Result of `node scripts/gen-licenses.mjs`: 282 crates on each macOS target, 263 on Windows, 309 together, with
11 npm packages and 2 fonts 322 entries, 200 different texts. `src/assets/third-party-licenses.json` has
718 370 bytes; the limit is 2 MB (NFR-M3-8). `pnpm check:licenses` takes about 1 s on this machine.

## Spike S23: merged lines with the real engine

Status: **the merge passes: no line was lost, cut or doubled. The pass rule taken literally fails in 1 of
1 788 lines, because Vision misread it.** Same machine as S16.

Command: `GLINTSHOT_S23_FULL=1 cargo test -p glintshot-platform --test ocr_macos --locked s23 -- --nocapture`
(about 95 s). Without the variable the test reads four pages, one per size.

| Pages                                          | Lines | Exact | 1 to 3 wrong letters | More than 3 | Extra lines |
| ---------------------------------------------- | ----- | ----- | -------------------- | ----------- | ----------- |
| 48 English pages, 26 px, margin 0, 2, 5, 20 px | 1 788 | 1 784 | 3                    | **1**       | 1           |
| 1 Turkish page, 2880 × 2600, 26 px, margin 0   | 59    | 57    | 2                    | 0           | 0           |

- The line with 14 wrong letters is on 5120 × 700, margin 5 px, seed 13. Vision reads "yellow garden mirror
  green yellow lamp" as "below are mr green tell am" in the middle tile, and no other tile contains that
  part of the line. A plain Swift program gives the same result on the same pixels, with and without a copy
  of the tile and with and without language detection. With the tile 6 px further left or 4 px further right
  it reads the line correctly. The merge cannot repair this. The full run therefore ends with a failed test.
- The extra line is on 2880 × 2600, margin 2 px, seed 11. Vision returned a box over two rows of text with
  distorted words, in addition to the two correct lines. The merge keeps it, because it never drops text
  that no other tile explains.

## Spike S25: the previous app in front again after the shelf hides

Status: **passed, 20 of 20 runs within 60 ms, the slowest after 4.2 ms.** Measured on 2026-12-14 on an Apple
M5 Pro with macOS 26.7.3. A paste waits 60 ms once and then checks the app in front. The fallback (ask every
10 ms, up to 80 ms) is not built.

Question: the shelf hides and gives the focus back. Is the previous app in front 60 ms later? If it is not,
the paste presses no key and the item stays on the clipboard.

A temporary harness that is not in the repository ran the code of this app, built for release, with the real
shelf window, the real `NSWorkspace` calls and its own identifier. Its data lay in `$TMPDIR`. The previous app was
a second process with one window. The clipboard, the permission and the key press were mocks: nothing was
written to the pasteboard and no key was sent.

- A: from the start of the hide until `frontmostApplication` names the previous app, asked every 1 ms.
- B: the whole `ShelfService::paste` of a short text, with its fixed wait of 60 ms and the database update at
  the end. Each of the 20 runs ended with `Pasted`, so the previous app was in front at the check.

| Run | A      | B       | Run | A      | B       |
| --- | ------ | ------- | --- | ------ | ------- |
| 1   | 4.0 ms | 70.4 ms | 11  | 3.3 ms | 75.0 ms |
| 2   | 3.2 ms | 74.4 ms | 12  | 3.1 ms | 72.4 ms |
| 3   | 3.3 ms | 70.9 ms | 13  | 3.2 ms | 68.4 ms |
| 4   | 3.1 ms | 76.3 ms | 14  | 3.9 ms | 71.1 ms |
| 5   | 3.0 ms | 67.8 ms | 15  | 4.2 ms | 71.4 ms |
| 6   | 3.2 ms | 72.5 ms | 16  | 3.0 ms | 71.5 ms |
| 7   | 3.3 ms | 73.1 ms | 17  | 2.8 ms | 73.2 ms |
| 8   | 3.1 ms | 74.7 ms | 18  | 3.1 ms | 72.6 ms |
| 9   | 3.0 ms | 71.3 ms | 19  | 2.9 ms | 71.4 ms |
| 10  | 3.3 ms | 72.3 ms | 20  | 3.2 ms | 71.4 ms |

Median: A 3.2 ms, B 71.9 ms. The limit for B is 120 ms.

Not shown by these runs: a real ⌘V with the Accessibility permission, a previous app that is busy or in
fullscreen on another Space, and Windows. They are manual checks.

## Spike S26: read a 50 MP TIFF from the pasteboard

Status: **passed, at most 50 ms of 100 ms on the main thread.** Measured on 2026-12-14 on the dev Mac of S1.
The fallback (PNG first, image reads on the recorder thread) is not needed: every pasteboard call stays on
the main thread, one job per format.

Question: how long does the main thread stand still while the clipboard history reads a very large image?
One process put an uncompressed TIFF of 8660 × 5774 pixels with alpha (200 026 970 bytes) on a named
pasteboard and ended. The general pasteboard was not used.

| Read                                                              | Runs | Time                                        |
| ----------------------------------------------------------------- | ---- | ------------------------------------------- |
| Swift program, a new process per run: types, data and one copy    | 7    | 45 to 46 ms, 50 ms with the first type list |
| `PasteboardBackend::read`, release build, first read in a process | 1    | 31 ms                                       |
| The same read again, the data is already in the process           | 19   | 3 ms                                        |

The time holds for data that is already on the pasteboard. An app that only promised the image draws it when
it is asked, and that time comes on top.

The other jobs of the same build, on named pasteboards:

| Job                                                | Runs | Median   | Longest                            |
| -------------------------------------------------- | ---- | -------- | ---------------------------------- |
| `clipboard_sample` (change count and app in front) | 100  | 0.003 ms | 0.017 ms, 1.8 ms for the first one |
| List the formats                                   | 20   | 0.002 ms | 0.007 ms                           |
| 10 MB of text, first 1 MB kept                     | 20   | 0.04 ms  | 1.4 ms                             |
| 10 MB of HTML, first 256 KB kept                   | 20   | 0.02 ms  | 0.03 ms                            |
| Read 1 000 files                                   | 20   | 5.2 ms   | 8.1 ms                             |
| Write 100 files                                    | 4    | 4.3 ms   | 7.6 ms                             |
| Write 1 000 files                                  | 5    | 27 ms    | 37 ms                              |

Writing 1 000 files is above the 16 ms of a main-thread job. AppKit spends that time in `writeObjects`;
one `NSPasteboardItem` per file takes as long.

### Interval of the clipboard ticks

100 ticks of the `clip-tick` thread that read only `changeCount`: mean 249.98 ms, shortest gap 240.4 ms,
longest 259.4 ms. The limit is 250 ± 25 ms.

### Windows

Status: **PENDING (Windows)**. The listener, the reads and the new formats are type-checked and were never
run. Proven by tests on macOS (`crates/glintshot-platform/src/clipboard/win_read.rs` and `win_write.rs`): the
conversions of UTF-16 text, `HTML Format`, `CF_HDROP` and `CF_DIB`, the three exclusion formats, the retries
of a busy clipboard, and that it is closed after an error or a panic.

## Spike S24: idle memory with the clipboard history

Status: **failed without changes, passed after both fallbacks.** Measured on 2026-12-14 on an Apple M5 Pro with
48 GB, macOS 26.7.3.

Question: does the app stay at 150 MB or less in total (Rust core at 40 MB or less) with the hidden shelf page
and 5,000 stored items, and does it grow by at most 10 MB after the shelf was opened 50 times?

Method: a release build of commit 19a14ff with its own identifier and data folder, 4,000 texts and 1,000
pictures (524 MB on disk). Windows, WebKit, protocol, database, files and the poll of the change count were
real. The contents of the clipboard, the hotkey, the paste and the capturer were replaced, so nothing of the
user's clipboard was read. `footprint` (`phys_footprint`) in MB. "Two displays" is the fixed layout of S1; only
the built-in display was attached, so the second overlay lay on that 2x screen and used more memory than it
does on a 1x display. One run per row, unless a range is given.

| Build           | Displays | Idle for 5 min | Rust core | 50 opens, then 5 s | 50 opens, then 5 min |
| --------------- | -------- | -------------- | --------- | ------------------ | -------------------- |
| Without changes | 2        | 213.4          | 33.7      | not measured       | not measured         |
| Without changes | 1        | 128.5          | 29.4      | 268.3              | 283.1 (+154.6)       |
| Both fallbacks  | 2        | 131.9          | 29.2      | 156.7              | 141.4 (+9.5)         |
| Both fallbacks  | 2        | 145.2          | 38.0      | 161.4              | 149.3 (+4.1)         |
| Both fallbacks  | 1        | 131.4          | 28.6      | not measured       | not measured         |

Each open typed a search and scrolled the list. In the second run with two displays the shelf was also opened
twice by hand during the idle phase, so its idle value is not a clean one. Its Rust core was at 40.5 MB 5
minutes after the last open. Without the changes the page of the shelf held the growth: 17.6 MB before and
159.1 MB after the opens.

What was built:

- Before a capture only the display with the cursor has an overlay. A capture shows that one first and creates
  the others; after the capture all are closed and one is prepared again.
- If the display with the cursor has no overlay at a trigger, its overlay is created while the frames are
  captured, not after them. When such a capture ends before it is shown, one overlay stays after 2 s.
- When the displays change while no capture is open, the overlays of all displays but the one with the cursor
  are closed, so one stays.
- A capture is closed when the display with the cursor does not paint within 2 s. Another display that is
  slower than that no longer closes it; its overlay appears when it has painted.
- The shelf window is replaced 2 s after it was hidden, never while it is open. The new window is created and
  its page loaded next to the old one, under the second label `shelf-2`, and the two change places only then.
  An open during that time uses the old window, and the new one is closed.

Cost of the overlay on demand, two displays, six captures each, in turn. The capturer was replaced, so the
times compare the two ways and are not values for NFR-M1-1:

| Overlays before the capture | Trigger to the first painted overlay | Trigger to the second overlay on the screen |
| --------------------------- | ------------------------------------ | ------------------------------------------- |
| Only the display in use     | 148 to 175 ms                        | 168 to 183 ms                               |
| Both                        | 130 to 146 ms                        | 93 to 95 ms, not painted yet                |

The overlays were closed 0.45 s after the trigger. In neither way was the page on the simulated display seen
to paint in that time. That needs a second display: PENDING (manual), row `FR-M1-11 sleep and wake`.

### Cursor on a display without an overlay

The one overlay is prepared on the display where the cursor was after the last capture. If the cursor is on
another display at the next trigger, that display starts with a new page. Its overlay used to be created after
the frames were captured; now both start together.

Measured on 2026-12-14 with the same Mac and method as above: two runs of 40 captures for each of the two
ways, in the order new, old, old, new, with one build and a switch. In half of the captures the cursor was on
the other display, equally often on each of the two. Each capture started 5 s after the end of one that had
prepared the overlay. The replaced capturer waited 42 ms, the time of a real capture on this Mac (NFR-M1-2),
and then built its frames; together 46 to 61 ms. A 16 ms timer replaced `requestAnimationFrame`, so the overlay
on the simulated display painted too. Trigger to painted overlay in ms:

| Cursor at the trigger          | Overlay created    | Captures | Display with the cursor: p50, p95, max | The other display: p50, p95, max |
| ------------------------------ | ------------------ | -------- | -------------------------------------- | -------------------------------- |
| On the display with an overlay | before the trigger | 40       | 142, 152, 154                          | 200, 207, 251                    |
| On the other display           | during the capture | 40       | 145, 151, 155                          | 298.5, 334, 339                  |
| On the other display, old way  | after the capture  | 40       | 196, 204, 204                          | 325.5, 341, 348                  |

A new page now costs about 3 ms at p50 instead of 53 ms, and a prepared overlay is as fast as it was (143, 150,
152 in the old way). Both ways to start are close to the 150 ms of NFR-M1-1 here: 4 of 40 captures with a
prepared overlay and 5 of 40 with a new one were above it. These times come from a replaced capturer and are not
values for NFR-M1-1. The value with the real capturer is PENDING (manual), row
`Memory and latency, displays awake`, with the two kinds of captures noted apart.

## Spike S27: the activation notification and the app in front

Status: **passed, 50 of 50 switches within 16 ms, the longest lag 0.26 ms.** Measured on 2026-12-14 on the Mac
of Spike S24.

Question: the poll of the clipboard asks macOS for the app in front only when there is a reason to, and one
reason is `NSWorkspace.didActivateApplicationNotification`. Does the notification come late, so that a poll
could still name the app before the switch? Apple documents no order between the notification and
`frontmostApplication`.

Method: two own processes with one small window each gave the focus to each other 50 times, 25 times in each
direction. One of them observed the notification without a queue and read `frontmostApplication` every 1 ms on
its main thread. Lag = time of the notification minus the first read that named the new app. One run.

| Switches | Shortest lag | Median  | Longest | Property already named the new app in the notification |
| -------- | ------------ | ------- | ------- | ------------------------------------------------------ |
| 50       | -0.28 ms     | 0.11 ms | 0.26 ms | 50 of 50                                               |

A negative lag means that the notification came first. The reads were up to 15 ms apart when the main thread
was busy, so a single lag is only as exact as the read before it.

The app does not rely on this order. It reads the app in front again

- on a tick of the poll, when the change count differs or differed within the last second,
- on a tick, when a notification came and the app that it names was not seen in front yet,
- on a tick, when the last read is 5 s old or no app is known,
- always, when the sample is not from a tick: the first one, and the one after a copy has settled.

Every other tick uses the app of the last read.

## Spike S28: read a picture in a child process

Status: **pass**. A signed copy of the release build reads a picture as a child process, without an app
object, a window or a permission, and the memory of the text engine ends with the child.

Machine: Apple M5 Pro, 48 GB, macOS 26.7.3 (25G342), 2026-12-16. The release build of the app was copied to a
new folder in `$TMPDIR` and signed ad hoc with the hardened runtime and an identifier of its own. The parent
was a small release program around `ChildReader`, not the app: it started the copy with `--read-text` 20
times, 10 times for each picture. Both pictures are synthetic, 3024 × 1964, with English and Turkish words.

| Question                                                  | Pass rule     | Result                                     |
| --------------------------------------------------------- | ------------- | ------------------------------------------ |
| Time for a shot with 26 px text, 84 lines, 10 runs        | at most 3 s   | pass: 1.11 to 1.20 s, the first run 1.61 s |
| Time for a dense page with 15 px text, 146 lines, 10 runs | no rule       | 1.95 to 2.11 s                             |
| Footprint of the parent 60 s after the 20 reads           | at most +5 MB | pass: +1.1 MB (1.8 MB to 2.9 MB)           |

The time is the whole read: start of the process, PNG through the pipe, decoding, Vision and the answer.
The idle memory of the app itself with this reader is not part of this spike.

## Spike S29: the shutter flash over a full-screen app

Status: **PENDING (manual)**, row `M5-FLASH`. Question: does a native window that covers the display for 180 ms
leave the app in front, its key window, the keyboard and the pointer alone, also over a native full-screen app?
Pass rule: 20 of 20 flashes. Decision rule: if it fails, no flash while the front app is in a full-screen space.

The window is borderless, white, on the level of the overlay (1000), joins every Space, ignores the mouse, is
left out of captures and is ordered to the front without activating the app. The main thread opens, fades and
closes it; a thread `glintshot-flash` keeps the time and ends with the flash. The job that opens the window is
queued before the shutter sound is asked for, and it commits the window itself (`CATransaction::flush`): the first
sound can hold the main thread for 80 ms, and without the commit the first frame would wait for it. The time of the
first frame is read after this commit.

`shutter_flash_over_the_front_app` (`crates/glintshot-platform/tests/shutter_flash/macos.rs`) does 20 flashes,
one stop in the middle of a flash and 100 calls of `PostCaptureService::shutter` with the real window. It starts
only with `GLINTSHOT_REAL_FLASH=silent` or `=sound` (a shutter sound with each of the 20 flashes and the 100
calls) and needs no permission. It reads the session and the display before and after, and without an unlocked, lit display it ends with `Pending`.

```sh
. "$HOME/.cargo/env" && export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer && GLINTSHOT_REAL_FLASH=silent cargo test -p glintshot-platform --features contract --locked --test shutter_flash -- --ignored
```

| Date       | Session        | Same app and window | Click-through, never key | First frame, max | Gone, max | `shutter()` p95, 100 calls | Verdict |
| ---------- | -------------- | ------------------- | ------------------------ | ---------------- | --------- | -------------------------- | ------- |
| 2026-12-16 | locked, asleep | not valid           | 20 of 20 windows         | 16 ms            | 204 ms    | 0.14 ms, sound off         | Pending |
| 2026-12-16 | locked, asleep | not valid           | 20 of 20 windows         | 22 ms            | 203 ms    | 0.15 ms, sound at volume 0 | Pending |
| pending    | unlocked, lit  | pending             | pending                  | pending          | pending   | pending                    | pending |

The limits are 50 ms to the first frame, 250 ms until the window is gone and 2 ms for the call. The first run was
before the commit in the opening job, so its first frame is only the time of the order to the front. The runs of
2026-12-16 show that the real window opens, fades and closes; they were debug builds without a display, so they say
nothing about the app in front, and their times are not a pass.

How to finish S29:

1. Open Safari in native full screen and a terminal in another Space. Run the command above. When it prints
   `bring the full-screen app to the front now`, go to Safari within 10 s and do not touch the Mac until the
   test ends, after about 20 s. It prints `front_window=true`, `same=20/20` and `Pass`. Run it again with
   `GLINTSHOT_REAL_FLASH=sound`: `first_frame_max_ms` stays at 50 or less.
2. Start a release build, switch on the shutter sound in Settings, General, and open TextEdit in full screen.
   Press ⌥⇧3 while typing, 20 times: no keystroke is lost and TextEdit stays in front. Click a button under a
   flash: the click arrives.
3. Press ⌥⇧3 ten times as fast as you can: no saved or copied picture is white or has a white veil.

## Spike S30: the shelf window grows for the preview

Status: **PENDING (manual)**, row `M5-PREVIEW`. On 2026-12-16 the display was off and the session locked, so the
live run was not started. Question: does the shelf window grow for the preview without a visible jump of the
docked edge, and does the hidden shelf page stay within 10 MB of its idle value after 20 previews?

What the page does about the jump: while the preview is open the list keeps its size in pixels and stays at the
docked edge, and only the preview takes the room that the window gains. Before the window has grown, the preview
has no room and is cut off. After the close the panel has its old size at once, also while the window is still
large. `tests/canvas/shelf-window.test.ts` compares the place and the size of the list before, during and after a
preview at all four edges in WebKit: no difference. It cannot see how macOS moves the real window.

What the app already does about the memory: the window of the shelf is replaced 2 s after it was hidden (Spike
S24), so the memory of a preview session goes with its window. This is the fallback that was planned for S30.

The page part of NFR-M5-5, from the key to the frame with the preview, was measured in the same test with a PNG
of 3024 × 1964 in headless WebKit: p95 17 ms in 20 openings, limit 50 ms. This is not the time in the app.

| Run     | Session       | Jump of the docked edge | Shelf page idle | After 20 previews | Verdict |
| ------- | ------------- | ----------------------- | --------------- | ----------------- | ------- |
| pending | unlocked, lit | pending                 | pending         | pending           | pending |

How to finish S30:

1. Use a release build with its own identifier and data folder, never the installed app. Copy five large
   screenshots. Open and close the shelf once, wait 5 minutes and note `footprint` of its WebKit process.
2. Start a screen recording of the area around the shelf. Open the shelf, press Space 20 times to open and close
   the preview, and walk with → in between. Do it at the bottom, the top, the left and the right edge.
3. Close the shelf, wait 5 minutes and note `footprint` again: at most 10 MB more.
4. Walk through the recording frame by frame: the edge of the list at the docked side does not move.

## NFR-M2-2: Windows capture and window list

Status: **UNVERIFIED**. The code is written and type-checked (Spike S15) and was never run. Target: one
monitor at 5K in at most 80 ms.

Choice: Windows.Graphics.Capture (WGC) through `xcap` first. When it fails or panics, the app logs
`wgc_failed` once and uses its own GDI copy until it is restarted. `xcap` holds one lock for a whole WGC
capture, so several monitors are captured one after the other with WGC and at the same time with GDI.

Proven by tests on macOS (`crates/glintshot-platform/src/capture/win_layout.rs`): layouts at 100 to 300 %,
mixed scales, a monitor at a negative origin, the taskbar at the bottom, at the left and hidden, frame size
= `round(logical × scale)`, BGRA to RGBA, the size and row order of the GDI copy, the choice between WGC and
GDI, and which windows count (cloaked, minimized, tool window without a title, own process, desktop).

UNVERIFIED, for a person with a Windows 10 21H2 or Windows 11 PC. Build the app there and start it from
PowerShell with `$env:RUST_LOG="debug"`. The log then has one `capture_monitor` line per monitor with
`backend`, `width`, `height` and `capture_ms`.

The rows of this check are in the Windows list at the end of this file, with the ids `W-CAP-…` and
`W-WINLIST-…`.

## FR-M2-32, 33, 34: Windows system events, windows, app info and sound

Status: **UNVERIFIED**. The code is written and type-checked for `x86_64-pc-windows-msvc` with the commands
of Spike S15 (clippy with tests for the platform crate, check for the app). It was never run.

Proven by tests on macOS: which Windows message means which event, the retry delays, and what the capture
controller does on lock, resume and a display change (`system_events/win_messages.rs`); extended styles,
cloak and transition decisions, and the pixels of overlay, card and pin with the taskbar at the left, at the
bottom and hidden (`window_native/win_policy.rs`); the app name from a program path
(`app_info/win_process.rs`); the sound request (`sound/win_alias.rs`); the tray labels and shortcuts of
Windows (`src-tauri/tests/tray_i18n.rs`).

For a person with a Windows 10 21H2 or Windows 11 PC. Start the app from PowerShell with
`$env:RUST_LOG="debug"` and keep the log open. "Capture" means `Ctrl+Shift+D` unless the row says otherwise.

The rows of these checks are in the Windows list at the end of this file, with the ids `W-SYS-…`,
`W-WIN-…`, `W-PIN-…`, `W-TRAY-…` and `W-SHORTCUT-…`.

## FR-M2-22, 35, 36: Windows clipboard, folders, drag and page addresses

Status: **UNVERIFIED**. The code is written and type-checked for `x86_64-pc-windows-msvc` with the commands
of Spike S15. It was never run.

Proven by tests on macOS: the header and the rows of the `CF_DIBV5` image
(`crates/glintshot-platform/src/clipboard/dib.rs`); the order of the clipboard calls, the retries after 10,
20, 40 and 80 ms, the closed clipboard and the freed memory on every path
(`crates/glintshot-platform/src/clipboard/win_write.rs`); that a drag returns before its modal loop runs and
ends exactly once (`crates/glintshot-platform/src/drag/modal.rs`); how a Windows folder is shown
(`src-tauri/src/windows_folder.rs`); the addresses of frames and shots (`tests/unit/ipc/frame-url.test.ts`)
and the answers to the page origin of Windows (`src-tauri/tests/protocol.rs`).

For a person with a Windows 10 21H2 or Windows 11 PC. Start the app from PowerShell with
`$env:RUST_LOG="debug"` and keep the log open. The drag folder is
`$drag = "$env:APPDATA\app.glintshot.Glintshot\drag"`. These two lines hold the clipboard open for 10 s:

```powershell
Add-Type 'using System; using System.Runtime.InteropServices; public class Held { [DllImport("user32.dll")] public static extern bool OpenClipboard(IntPtr h); [DllImport("user32.dll")] public static extern bool CloseClipboard(); }'
[Held]::OpenClipboard([IntPtr]::Zero); Start-Sleep 10; [Held]::CloseClipboard()
```

The rows of these checks are in the Windows list at the end of this file, with the ids `W-CLIP-…`,
`W-FOLDER-…`, `W-DRAG-…` and `W-PAGE-…`. The PowerShell lines above are used by `W-CLIP-BUSY` and
`W-DRAG-…`.

## NFR-M4-2: search

Target: p95 ≤ 30 ms for a search over 10,000 items, 200 searches. `crates/glintshot-core/benches/history.rs`
fills a history file with 10,000 items, a mix of Turkish and English: 8,000 texts of 41 words each and 2,000
pictures with 2 KB of recognized text each (NFR 6 of version 0.5). Then it runs 200 searches of 2 to 6 typed
letters through `HistoryStore::page`, about a third of them with a whole word in front, and asks for 100 rows
and the total. The bench fails when the p95 is over 30 ms.

```sh
cargo bench -p glintshot-core --bench history
```

| Date       | Machine                    | Hits per search (mean) | p50 ms | p95 ms | Max ms |
| ---------- | -------------------------- | ---------------------- | ------ | ------ | ------ |
| 2026-12-14 | Apple M5 Pro, macOS 26.7.3 | 4,522                  | 8.5    | 9.7    | 11.2   |
| 2026-12-16 | Apple M5 Pro, macOS 26.7.3 | 5,492                  | 9.5    | 11.1   | 12.3   |

The row of 2026-12-14 is from the bench before it had pictures: 10,000 texts.

### Opening a history of version 0.4 (NFR 12 of version 0.5)

The same bench first opens a version 1 file with 5,000 rows, 1,000 of them pictures. The first open adds the
column and the two indexes of version 2 and marks the pictures as not read yet. The bench fails when that open
takes longer than 1 s. At its start the app opens the history on the recorder thread or in a blocking task, not
on the main thread.

| Date       | Machine                    | First open, with the migration | Next open |
| ---------- | -------------------------- | ------------------------------ | --------- |
| 2026-12-16 | Apple M5 Pro, macOS 26.7.3 | 23.8 ms                        | 5.7 ms    |

## NFR-M1-1: hotkey to painted overlay

Status: **pending (manual)**. The target is p95 ≤ 150 ms over 100 runs. The instrumentation exists: the
driver logs `hotkey_to_painted_ms` on the `overlay_painted` line
(`crates/glintshot-core/src/capture/driver.rs:183`) when the first frame is painted. Read it from the log
of a release build (`~/Library/Application Support/app.glintshot.Glintshot/logs`, files named
`glintshot*`) while capturing with the real hotkey, the real capturer and the displays awake. No number
is recorded yet. S2 covers only the part after the capture.

| Runs    | p50 ms  | p95 ms  | Max ms  |
| ------- | ------- | ------- | ------- |
| pending | pending | pending | pending |

## NFR-M1-2: capture of one monitor to memory

Target: 80 ms on a 5K display (not available here); 42 ms on the dev display; 40 ms for the
colour conversion of a synthetic 5K buffer.

| Part                                              | Target    | Measured                              | Date       | Method                                                 |
| ------------------------------------------------- | --------- | ------------------------------------- | ---------- | ------------------------------------------------------ |
| Convert a synthetic 5K buffer, Display P3 to sRGB | 40 ms     | 3.63 ms (mean, interval 3.56 to 3.69) | 2026-12-12 | `cargo bench -p glintshot-core`, bench `p3_to_srgb_5k` |
| Capture and convert, dev display (3456 × 2234)    | 42 ms p95 | pending (manual)                      |            | Spike S1 above: needs the Screen Recording permission  |
| Capture and convert, 5K display                   | 80 ms     | pending (manual, owner: user)         |            | Spike S1 on a 5K display                               |

## NFR-M1-3: confirm to PNG on the clipboard

Target: p95 ≤ 200 ms over 20 runs for a 1920 × 1080 selection.

| Part                          | Target   | Measured                                 | Date       | Method                                                                                                           |
| ----------------------------- | -------- | ---------------------------------------- | ---------- | ---------------------------------------------------------------------------------------------------------------- |
| Crop and encode PNG, 4K frame | none set | 23.07 ms (mean, interval 22.95 to 23.16) | 2026-12-12 | `cargo bench -p glintshot-core`, bench `crop_encode_png_4k`                                                      |
| Crop and encode PNG, 5K frame | none set | 41.69 ms (mean, interval 41.36 to 41.84) | 2026-12-12 | `cargo bench -p glintshot-core`, bench `crop_encode_png_5k`                                                      |
| Whole path, 1920 × 1080       | 200 ms   | pending (manual)                         |            | 20 real confirms, read `export_ms` of the `export` span and `main_thread_ms` of the clipboard write from the log |

## NFR-M1-5: memory

Target: 150 MB in total including the web view processes after 5 minutes idle, and the total within
20 MB of that idle value after 10 captures.

| Part                                        | Target | Measured                                                 | Date       | Method                           |
| ------------------------------------------- | ------ | -------------------------------------------------------- | ---------- | -------------------------------- |
| Idle, 5 minutes after launch                | 150 MB | 141.2 to 144.5 MB in six runs (harness, displays asleep) | 2026-12-12 | Spike S4, `footprint`            |
| 10 finished captures, then 5 minutes        | +20 MB | +14.9, +2.0, +14.1 MB (harness, displays asleep)         | 2026-12-12 | Spike S4, after the card renewal |
| Displays awake, real capturer and clipboard | both   | pending (manual); the real clipboard may add about 12 MB |            | Manual checks below              |

## NFR-M1-6: cold start to the tray

Target: 1 s from the start of the process to the tray being ready.

Status: **pending (manual)**. The app logs `tray_ready_ms` on the `tray_ready` line
(`src-tauri/src/setup.rs:66`). Read it from the log of the first start of a release build.

| Runs    | p50 ms  | Max ms  |
| ------- | ------- | ------- |
| pending | pending | pending |

## NFR-M1-7: installer size

Target: 15 MB for the Apple silicon dmg, the only macOS build. `pnpm check:size` fails above 15 MB.

| Build                                | Target | Measured           | Date       | Method                                                               |
| ------------------------------------ | ------ | ------------------ | ---------- | -------------------------------------------------------------------- |
| `Glintshot_0.3.0_aarch64.dmg`, local | 15 MB  | 9.32 MB (8.89 MiB) | 2026-12-14 | `CI=true pnpm tauri build --bundles app,dmg`, then `pnpm check:size` |
| `Glintshot_0.2.0_aarch64.dmg`, local | 15 MB  | 6.66 MB (6.35 MiB) | 2026-12-13 | `CI=true pnpm tauri build --bundles app,dmg`, then `pnpm check:size` |
| `Glintshot_0.1.0_aarch64.dmg`, local | 15 MB  | 6.10 MB (5.82 MiB) | 2026-12-12 | `pnpm tauri build --bundles app,dmg`, then `pnpm check:size`         |
| `Glintshot_0.2.0_aarch64.dmg`, clean | 15 MB  | 7.81 MB            | 2026-12-14 | `pnpm release:check --build --target aarch64-apple-darwin`           |

The app bundle itself is 21.66 MiB in 0.2.0 (19.84 MiB in 0.1.0).

The updater adds 2.79 MB to the arm64 program (23.33 MB before commit `bfc261b`, 26.12 MB with it), and
0.90 MB after `gzip -9`. Measured on 2026-12-14 with
`cargo build --release --locked -p glintshot-app --features tauri/custom-protocol` and the same `dist/`. All of
it is what an update needs (NFR-M3-8): the plugin brings an HTTP client (`reqwest`, `hyper`, `tower`), TLS
through the system (`native-tls`, `security-framework`), the signature check (`minisign-verify`) and the
unpacking of the archive (`tar`). No second TLS library is linked.

## Benchmarks

`cargo bench -p glintshot-core --locked` on the dev Mac (Apple Silicon), 2026-12-12. Mean time with the
confidence interval criterion reports. The frames are synthetic: 4K is 3840 × 2160, 5K is 5120 × 2880.

| Bench                | Time                      |
| -------------------- | ------------------------- |
| `crop_encode_png_4k` | 23.07 ms (22.95 to 23.16) |
| `crop_encode_png_5k` | 41.69 ms (41.36 to 41.84) |
| `thumbnail_5k`       | 9.31 ms (9.23 to 9.36)    |
| `p3_to_srgb_5k`      | 3.63 ms (3.56 to 3.69)    |
| `history`            | see below                 |

The `history` bench is a search over 10,000 items and reports a p95, not a mean: 9.7 ms on 2026-12-14, and it
fails above 30 ms. Its method and the full numbers are under "NFR-M4-2: search".

## Results of the spikes S8 to S15

As recorded by the tasks that ran them. `passed` means the part that can be proven without a person or a
Windows PC. Nothing in the last column has been run.

| Spike | Question                                  | Result here                                                                                                                                                                    | Still open                                                                                                                                |
| ----- | ----------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------- |
| S8    | Editor open latency, pan and zoom         | passed, page side only: open p95 32 ms, 60 fps in `tests/canvas/editor-performance.test.ts`                                                                                    | PENDING (manual): card Edit to painted in the app (20 runs, release), pan and zoom in the app                                             |
| S9    | Drag the capture out of the quick card    | PENDING (manual); implemented, tests cover the file, the timer and the sweep but not the AppKit session                                                                        | The real drag, including the test that needs `GLINTSHOT_REAL_DRAG=1`; PENDING (Windows)                                                   |
| S10   | File dialog as a sheet on the overlay     | passed, code path and tests without a window                                                                                                                                   | PENDING (manual): steps 1 to 7; PENDING (Windows): the dialog                                                                             |
| S11   | Paste an image into the editor            | passed, handler with a made-up `paste` event                                                                                                                                   | PENDING (manual): real paste from Preview, Safari and Finder                                                                              |
| S12   | Quit prompt for Dock Quit and log-out     | PENDING (manual); the answer of the handler for each state of the editors is covered by tests                                                                                  | Dock Quit and log-out with no, a clean and a dirty editor; known limitation `L-TERMINATE-PROMPT`                                          |
| S13   | Memory of editor and pin windows          | passed, ten editor and ten pin cycles leave nothing behind in the registries and stores                                                                                        | PENDING (manual): `footprint` numbers; pin menu open for 10 s                                                                             |
| S14   | System shortcuts in the shortcut recorder | PENDING (manual); the way from a key press to the warning is covered by tests with made-up events                                                                              | `⌘⇧4` and `⌘Space`, system shortcut on and off; known limitation `L-RESERVED-KEYS`                                                        |
| S15   | Type check for Windows on the Mac         | passed: `cargo check` and `cargo clippy -D warnings` for both libraries and clippy with tests for the platform crate; `cargo check` of the app crate (`llvm-rc` from Homebrew) | toolchain refused: `cargo clippy --all-targets` for `glintshot-core` (`alloca` needs `malloc.h`); PENDING (Windows): everything that runs |

The app crate check was run again for the app manifest of Task 16 (`src-tauri/windows-app-manifest.xml`):
the generated `resource.rc` holds one manifest resource, and it declares `PerMonitorV2`. `tauri-build`
replaces its default manifest with the one given to `WindowsAttributes::app_manifest`, so there is no
second manifest. The manifest keeps the Common Controls v6 dependency of the default one. `tao` also asks
Windows for Per-Monitor-V2 when its event loop starts; with the manifest the process is already aware and
that call changes nothing.

## Numbers for NFR-M2-1 to NFR-M2-3

Nothing was measured. Every cell is `PENDING (manual)` on the Mac and `PENDING (Windows)` on Windows.

| Requirement | Target                                                                           | Where to read it                                                                                             | Mac              | Windows           |
| ----------- | -------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------ | ---------------- | ----------------- |
| NFR-M2-1    | Hotkey to painted overlay, every mode, p95 at most 150 ms over 100 runs          | `hotkey_to_painted_ms` on the `overlay_painted` line (`crates/glintshot-core/src/capture/driver.rs`)         | PENDING (manual) | PENDING (Windows) |
| NFR-M2-1    | The window list adds at most 20 ms                                               | span `window_list`                                                                                           | PENDING (manual) | PENDING (Windows) |
| NFR-M2-2    | Capture of one 5K monitor on Windows at most 80 ms, WGC or GDI recorded          | `capture_monitor` line, field `capture_ms` and `backend`                                                     | not applicable   | PENDING (Windows) |
| NFR-M2-3    | Full screen and recapture, trigger to clipboard, 1920 × 1080, p95 at most 200 ms | spans `capture`, `export` (`export_ms`) and `main_thread` with `op="clipboard_write"`; add 23 ms for the PNG | PENDING (manual) | PENDING (Windows) |

NFR-M2-4 to NFR-M2-6 are read in the rows for S13 (memory), the one-hour idle soak (CPU) and S8 (editor
open) of the macOS list.

## Numbers for NFR-M3

Mac numbers come from the development Mac (Apple M5 Pro, macOS 26.7.3); the date is the day the number was
measured. `PENDING (manual)` needs a person at a Mac, `PENDING (Windows)` a Windows PC. The target of
NFR-M3-2 is the amended one: at most +420 MB footprint at the peak and +60 MB 5 s after 10 runs.

| Requirement | Target                                                                                                                                  | Mac                                                                                                                                                                                                                                                                      | Windows                                   |
| ----------- | --------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ----------------------------------------- |
| NFR-M3-1    | Text capture, confirm to text on the clipboard, 1920 × 1080 text page: p95 at most 1.5 s over 20 runs; toast within 100 ms of the write | Reader on the page: 371 to 402 ms in 5 runs, 2026-12-13 (table below). Whole path from the spans `export`, `ocr` and `clipboard_write`: PENDING (manual), row `M3-NFR-TIMING`                                                                                            | PENDING (Windows), row `M3-OCR-WIN`       |
| NFR-M3-2    | Peak at most +420 MB footprint over idle while a dense 5K page is read with a second picture waiting; at most +60 MB 5 s after 10 runs  | +353 MB (+409 MB with a second picture) and +41 MB, 2026-12-13, Spike S16. In the app: PENDING (manual), row `M3-NFR-TIMING`                                                                                                                                             | PENDING (Windows)                         |
| NFR-M3-3    | No command of 0.3 holds the main thread for more than 16 ms                                                                             | `COMMAND_BUDGET` of 16 ms in `src-tauri/tests/commands.rs` for the text read, and `main_thread_ms_le_16` in `crates/glintshot-core/tests/pipeline.rs` for the finish path. Opening a link: PENDING (manual), row `M3-ABOUT`                                              | PENDING (Windows), row `M3-ABOUT-WIN`     |
| NFR-M3-4    | Blur export of 14.7 MP at most 1.2 times the Pixelate export; dragging a mosaic over 14.7 MP at 50 fps or more                          | Export: Blur 120 ms, Pixelate 453 ms (0.26 times), Solid 45 ms. A new Blur is drawn at 59.4 and 57.6 fps, a new Pixelate at 57.6 and 58.7 fps, a new Solid at 60 fps (Spikes S17 and S18, WebKit, 2026-12-13). The look in the app: PENDING (manual), row `M3-BLUR-LOOK` | PENDING (Windows), row `M3-BLUR-LOOK-WIN` |
| NFR-M3-5    | Hotkey to painted overlay at most 150 ms p95 over 100 runs while a download runs                                                        | PENDING (manual), row `M3-NFR-TIMING`                                                                                                                                                                                                                                    | PENDING (Windows)                         |
| NFR-M3-6    | Cold start to the tray at most 1 s; the updater adds nothing before it                                                                  | The updater starts after the `tray_ready` line (`tests/config/updater.test.ts`); its start step takes 0.064 ms p50 and 0.84 ms at most over 50 starts, 2026-12-13 (Spike S19). `tray_ready_ms` itself: PENDING (manual), see NFR-M1-6                                    | PENDING (Windows)                         |
| NFR-M3-7    | Idle with the updater: CPU about 0 %, one timer, at most 150 MB in total, Rust core at most 40 MB                                       | PENDING (manual): `ps` sample over 10 minutes, row `M3-NFR-TIMING`                                                                                                                                                                                                       | PENDING (Windows)                         |
| NFR-M3-8    | Installer at most 15 MB, licence file at most 2 MB, updater at most 1 MB beyond what an update needs                                    | arm64 dmg 7.81 MB and licence file 718 370 bytes, 2026-12-14. The updater adds 2.79 MB (0.90 MB gzipped) to the program, all of it needed by an update (see NFR-M1-7).                                                                                                   | PENDING (Windows), row `M3-INSTALLER-WIN` |
| NFR-M3-9    | Only the requests of the Privacy section in `README.md`, only from the updater files, none with `autoCheck` off                         | Loopback tests record one request per check and per download and the header names `accept`, `host` and `user-agent` (`src-tauri/tests/updater.rs`); `pnpm check:arch` scans the source tree. Hosts of a real run: PENDING (manual), row `M3-NETWORK`                     | PENDING (Windows), row `M3-NETWORK-WIN`   |
| NFR-M3-12   | A signature is checked before any install, https only in release builds, no key in the repository                                       | Tests: `src-tauri/tests/updater.rs`, `tests/config/updater.test.ts`, `tests/config/release.test.ts`, `pnpm check:secrets`. A real signed update needs the owner (OS-4 to OS-10 in `docs/release/OWNER-STEPS.md`)                                                         | PENDING (Windows), row `M3-UPDATE-WIN`    |
| NFR-M3-14   | Contrast 4.5:1 for text and 3:1 for controls, targets of 36 px, named controls, focus ring on every new control                         | `tests/config/contrast.test.ts` and the page tests; the keyboard path through the About tab and the style control: PENDING (manual), rows `M3-ABOUT` and `M3-EDITOR-TAB`                                                                                                 | PENDING (Windows)                         |
| NFR-M3-15   | English and Turkish keys equal, layouts tolerate 40 % more text                                                                         | `pnpm i18n:check`. With 40 % longer texts the toolbars need 956 px (overlay) and 1012 px (editor) and scroll below that, 2026-12-13                                                                                                                                      | PENDING (Windows)                         |
| NFR-M3-18   | Coverage of `glintshot-core` and `src/annotation` not below the 0.2 level                                                               | PENDING (manual): not measured, `cargo llvm-cov` is not installed on the development Mac. CI runs `cargo llvm-cov -p glintshot-core --all-features --locked --fail-under-lines 80` and `pnpm test:coverage`                                                              | not applicable                            |
| NFR-M3-19   | macOS 13 or later, Windows 10 21H2 or later with WebView2, no Windows on ARM                                                            | `minimumSystemVersion` is `13.0` in `src-tauri/tauri.conf.json`. macOS 13 to 15 were not tried (row `D-M1-8`)                                                                                                                                                            | PENDING (Windows), rows of this list      |
| NFR-M3-21   | `cfg(target_os)` only in allowed files, no tauri or HTTP client in `glintshot-core`, Windows code only in `windows.rs` files            | `pnpm check:arch`                                                                                                                                                                                                                                                        | not applicable                            |
| NFR-M3-22   | Release inputs are built from a tag with locked dependencies; licence list and `latest.json` are generated                              | `pnpm check:licenses`, `node scripts/release-check.mjs`, `tests/config/release.test.ts`. The release workflow has not run                                                                                                                                                | PENDING (Windows), row `M3-RELEASE-WIN`   |

### NFR-M3-1: the reader on a page of text

Measured through the text reader with the Vision engine, release build, 2026-12-13, outcome `Copied`. A
throw-away test took the times; it is not kept in the repository, so they cannot be repeated from here. The
time limit of a read is 10 s for the first tile and 3 s for each further one, at most 60 s
(`crates/glintshot-core/src/ocr/tiles.rs`).

| Page               | Tiles | Characters | Time                          |
| ------------------ | ----- | ---------- | ----------------------------- |
| 1920 × 1080, text  | 1     | 2 274      | 371, 381, 384, 387 and 402 ms |
| 2048 px, dense     | 1     | 23 358     | 3 145 ms                      |
| 5120 × 2880, text  | 6     | 14 720     | 4 337 ms                      |
| 5120 × 2880, dense | 6     | 80 651     | 16 500 ms, the limit is 25 s  |

## Numbers for NFR-M4

Measured on 2026-12-14 on the development Mac (Apple M5 Pro, 48 GB, macOS 26.7.3) with the build and the method
of Spike S24, both fallbacks included and 5,000 stored items. NFR-M4-4, 7 and 10 are from the final build, which
also has the rules of Spike S27. `PENDING (manual)` needs a person at a Mac, `PENDING (Windows)` a Windows PC.

| Requirement | Target                                                                         | Mac                                                                                                                                                                                                                                                                                                                                                                                                                            | Windows                               |
| ----------- | ------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------- |
| NFR-M4-1    | Hotkey to the shelf with its items, p95 at most 120 ms                         | Span `shelf_open`, 2026-12-15, three runs of 50 opens with the display on, in each 25 opens 3 s apart and 25 timed on the moment the window is replaced: p95 71 ms, 67 ms and 62 ms, p50 55 ms in each, longest 75 ms. The 75 opens on the replacement alone: p95 67, 67 and 62 ms. First open after the start 61 to 71 ms. See "Slow opens of the shelf" below. With the real hotkey: PENDING (manual), row `M4-SHELF-HOTKEY` | PENDING (Windows), row `M4-SHELF-WIN` |
| NFR-M4-4    | Idle poll of the clipboard, CPU at most 0.1 % over 10 minutes                  | 0.060 % over 10 minutes of `ps` (2,399 polls) with one display and the default log level. Before the rules of Spike S27 it was 0.19 %. The span of a poll is written only at the level `debug`; counted in a separate run over 2 minutes each: 480 polls with saving on, 0 with saving off                                                                                                                                     | PENDING (Windows), row `M4-CLIP-WIN`  |
| NFR-M4-5    | Idle with all windows hidden, at most 150 MB in total, Rust core at most 40 MB | 131.9 MB, core 29.2 MB with two displays; 131.4 MB, core 28.6 MB with one (Spike S24), and 133.8 MB, core 31.1 MB with one and the final build. With the real clipboard: PENDING (manual), row `M4-MEMORY`                                                                                                                                                                                                                     | PENDING (Windows)                     |
| NFR-M4-6    | Cold start to the tray at most 1 s, median of 10                               | `tray_ready_ms`: median 90.5 ms, longest 101 ms; with an empty history median 114.5 ms, longest 119 ms. The program was already in the file cache. After a restart of the Mac: PENDING (manual), row `M4-COLD-START`                                                                                                                                                                                                           | PENDING (Windows)                     |
| NFR-M4-7    | Installer at most 15 MB                                                        | arm64 dmg 9.32 MB, local build with an ad-hoc signature                                                                                                                                                                                                                                                                                                                                                                        | PENDING (Windows)                     |
| NFR-M4-8    | 20 copies a second for 60 s: a row for each final state, memory at most +50 MB | At most +33.0 MB during the burst and +0.3 to +5.4 MB one minute later, 2 runs of 1,200 copies; resident memory at most +33 MB. The last copy was stored in both runs and after 30 of 30 bursts of 1 s. Copies that are replaced after 50 ms are stored only now and then: 6 and 7 of 1,200. No queue                                                                                                                          | PENDING (Windows)                     |
| NFR-M4-10   | Idle for 8 hours, memory at most +10 MB, CPU at most 0.1 %                     | 1 hour: from 133.8 to 127.1 MB (Rust core from 31.1 to 28.0 MB), CPU 0.062 % with 14,403 polls, no line of the poll in the log. 8 hours: PENDING (manual), row `M4-IDLE-8H`                                                                                                                                                                                                                                                    | PENDING (Windows)                     |
| NFR-M4-12   | The history makes no connection of its own                                     | PENDING (manual), row `M4-NETWORK`. The checks of `cargo deny` and `scripts/check-network-scope.mjs` stay in the gates.                                                                                                                                                                                                                                                                                                        | PENDING (Windows)                     |
| NFR-M4-13   | Data files readable by you only                                                | Folders 0700 and files 0600 (database, its side files, images, thumbnails) in `modes`, and no copied text in an error value in `errors_hold_no_content`, both in `crates/glintshot-core/tests/history_store.rs`.                                                                                                                                                                                                               | PENDING (Windows), row `M4-ACL-WIN`   |

### Slow opens of the shelf

Before 2026-12-15 an open could miss the target in two ways: 20 opens timed on the moment the window is replaced
had p95 129 ms, and in one of three runs of 50 opens, 3 opens took 254 ms, the limit after which the shelf is
shown without an answer of its page. Time marks in the page showed the causes:

- The old window was closed before the new one was created, so an open in between waited for a new window and
  its page.
- WebKit still counted the page as hidden at some opens. It then slows down timers and may give the page no
  animation frames, and the page waited for two of them before it reported that it had painted.

What was changed: the new window is loaded next to the old one (see Spike S24), the shelf window is created
with background throttling off, and the page waits for its two animation frames for at most 50 ms. With the
shelf hidden the new build uses 128.4 MB in total, Rust core 32 MB, one minute after the start, and all its
processes together 0.07 % CPU over the next 2 minutes.

Opens that the 50 ms limit ended are counted apart. In the three runs of 50 opens, 33 of 150 opens (13, 11 and 9)
took 50 ms or more from the page's ready to its report that it had painted, so the page reported it without
having drawn two frames. Their `shelf_open` was 54 to 75 ms, p95 71 ms. The other 117 opens: 36 to 70 ms, p95
59 ms. All 150 are within the 120 ms target, but the limit ended about one open in five, so the p95 above includes
them; they are not opens that drew a frame first.

The build measured is the one with the changes, with its own identifier and data folder. The method is that of
Spike S24: 5,000 stored items, the clipboard, the hotkey and the paste replaced. The display was on and unlocked
before and after each run.

## Numbers for NFR-M5

Measured on 2026-12-16 on the development Mac (Apple M5 Pro, 48 GB, macOS 26.7.3) at commit `63e3c1f`, still with
version number 0.4.0, unless a row says otherwise. Windows was not measured: every row is PENDING (Windows) there.

**The session was locked and the display asleep the whole time (08:36 to 09:54).** The rule for this version is that
a run of the app counts only with the display on and unlocked before and after it. So every row that needs the running
app is `PENDING (manual)`. The numbers in those rows are real, but they are not a pass. NFR-M5-1 to 5 have no number
for the app: it refuses a capture in a locked session, and a page on a sleeping display does not paint as it does on
a lit one.

| Requirement | Target                                                                                                                     | Result                                                 | Number                                                                                                                                                                                                                                    | Display                     | Method                                                                                                       |
| ----------- | -------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------- | ------------------------------------------------------------------------------------------------------------ |
| NFR-M5-1    | Hotkey to overlay at most 150 ms p95, with and without 100 windows listed                                                  | PENDING (manual), row `M5-OVERLAY-TIME`                | none                                                                                                                                                                                                                                      | locked, asleep              | not run                                                                                                      |
| NFR-M5-2    | Finish to PNG on the clipboard at most 200 ms p95 (1920 × 1080); flash and sound add at most 2 ms                          | PENDING (manual), rows `M5-FINISH-TIME` and `M5-FLASH` | none for the whole path; the `shutter()` call alone is in Spike S29, from a debug build                                                                                                                                                   | locked, asleep              | not run                                                                                                      |
| NFR-M5-3    | First frame of the flash at most 50 ms after the finish is accepted, gone after at most 250 ms                             | PENDING (manual), row `M5-FLASH`                       | none; debug runs in Spike S29                                                                                                                                                                                                             | locked, asleep              | not run                                                                                                      |
| NFR-M5-4    | Shelf open at most 120 ms p95 with 5,000 items, 20 sections and a queue of 100                                             | PENDING (manual), row `M5-SHELF-TIME`                  | none                                                                                                                                                                                                                                      | locked, asleep              | not run                                                                                                      |
| NFR-M5-5    | Space to the preview with its picture at most 200 ms p95 (3024 × 1964), the same for a change of the item                  | PENDING (manual), row `M5-PREVIEW-TIME`                | none in the app; the page part is in Spike S30                                                                                                                                                                                            | locked, asleep              | not run                                                                                                      |
| NFR-M5-6    | Search in 10,000 items, 2,000 of them with 2 KB of picture text, at most 30 ms p95                                         | pass                                                   | p50 9.5 ms, p95 11.1 ms, n = 200                                                                                                                                                                                                          | not needed                  | `cargo bench`, see "NFR-M4-2: search"; run of 2026-12-16 at commit `3e92969`, not repeated here              |
| NFR-M5-7    | 60 s after 20 pictures were read: at most 150 MB in total, Rust core at most 40 MB, CPU at most 0.1 %                      | PENDING (manual), row `M5-READING`                     | 131.6 MB in total, core 29.0 MB, CPU 0.074 %, 12 samples in 60 s                                                                                                                                                                          | locked, asleep              | harness below                                                                                                |
| NFR-M5-8    | Reading in the background: at most 50 % of wall time, none running 100 ms after a capture starts, never on the main thread | PENDING (manual), row `M5-READING`                     | Share 49.9 % over 19 reads with their rests, highest single one 49.95 %. Trigger to the end of the child: p50 33.9 ms, p95 61.0 ms, longest 62.4 ms, n = 20. Main thread during the reads: answer p95 0.05 ms, longest 4.3 ms, n = 11,353 | locked, asleep              | harness below                                                                                                |
| NFR-M5-9    | Idle for 8 hours: at most +10 MB, CPU at most 0.1 %                                                                        | PENDING (manual), row `M5-IDLE-8H`                     | Sample of 1 hour, not 8: from 131.6 MB to at most 141.1 MB (+9.5 MB), core from 29.0 to 31.4 MB, CPU 0.068 to 0.071 % in the last five spans of 10 minutes                                                                                | locked, asleep              | harness below                                                                                                |
| NFR-M5-10   | Thickness slider at 60 pt on a 5K image with 100 shapes: frame at most 16 ms p95                                           | pass, page only                                        | Work per frame p50 2.0 ms, p95 2.0 ms, n = 60. The time between two frames, with the wait for the 60 Hz screen, is 18.0 ms p95                                                                                                            | not needed, headless WebKit | `GLINTSHOT_PERF=enforce pnpm exec vitest run --project canvas tests/canvas/editor-performance.test.ts`       |
| NFR-M5-11   | No network connection added                                                                                                | PENDING (manual), row `M5-NETWORK`; the gates pass     | 0 connections in 208 looks over the reads and the idle hour, updater switched off                                                                                                                                                         | locked, asleep              | `lsof -i` on the app, its children and its WebKit processes; `pnpm check:arch` and `cargo deny check` exit 0 |
| NFR-M5-12   | dmg at most 15 MB                                                                                                          | pass                                                   | 9.58 MB (9,576,157 bytes), n = 1                                                                                                                                                                                                          | not needed                  | `CI=true pnpm tauri build --bundles app,dmg`, ad-hoc signature                                               |
| NFR-M5-12   | Cold start at most 1 s, with the migration of 5,000 items                                                                  | PENDING (manual), row `M5-COLD-START`                  | `tray_ready_ms`: first start, with the migration, 77 ms; 10 starts p50 96.5 ms, longest 102 ms. Launch to the open history: first start 231 ms, longest 238 ms. The program was already in the file cache                                 | locked, asleep              | harness below                                                                                                |
| NFR-M5-13   | 0 new gate failures against `33c66d9`; type check for Windows exits 0                                                      | pass                                                   | 0 new: the full gate run exits 0 at commit `bf1af9d`, as at `33c66d9`. Type check for Windows: exit 0 on `bf1af9d` plus the fixes that follow it                                                                                          | not needed                  | the gates of `CONTRIBUTING.md`; `cargo check --workspace --locked --target x86_64-pc-windows-msvc`           |

The harness was a release build of this app that is not in the repository, with its own identifier and data folder.
The history held 5,000 items, 1,000 of them pictures, and 20 sections, with a queue of 100. 20 of the pictures were
synthetic pages of text of 3024 × 1964. Windows, WebKit, the database, the files, the poll of the change count and the
child process that reads a picture were real. Replaced were the contents of the clipboard, the paste, the hotkeys, the
permission and the pixels of a capture. The single-instance check, the start at login and the updater were left out.
Memory is `phys_footprint` and CPU is the processor time of the app and its WebKit processes together.

- Reading: a read took 1.87 to 2.31 s, p50 2.09 s. After each read the app rests as long as the read took. From the
  start of the first read to the end of the last one, without the rest that follows it, the share is 51.2 %.
- The end of the child: 20 captures started by the app's own dispatch while a child was reading. For these the
  harness reported the locked session as active, because the app refuses a capture otherwise.
- Memory in the idle hour: the growth came within the first 10 minutes. From then on the total stayed between 140.4
  and 141.1 MB. The cause was not looked into. The record of the first 10 minutes was lost.
- Cold start: the version 1 file was made from the same history by taking the changes of version 2 back.

## All manual checks for a Windows PC

Status: every row is **UNVERIFIED**. Nothing of Glintshot has ever run on Windows. These rows are for a
person with a Windows 10 21H2 or Windows 11 PC (x64), and the most doubtful ones are first. The rows hold
the checks of FR-M2-30 to FR-M2-37; the code behind them and what the Mac tests prove are described in
the sections "NFR-M2-2", "FR-M2-32, 33, 34" and "FR-M2-22, 35, 36" above. Write the result next to a row
only after running it; a row stays UNVERIFIED until then.

Start the app from PowerShell with `$env:RUST_LOG="debug"` and keep the log open. "Capture" means
`Ctrl+Shift+D` unless a row says otherwise. `$drag` is `"$env:APPDATA\app.glintshot.Glintshot\drag"`.

| Id                        | Check                                                | Steps                                                                                                                                                                                                                                                                                                                                                                                                                                    | Expected                                                                                                                                                                                                     | Status     |
| ------------------------- | ---------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ---------- |
| W-WINLIST-ORDER           | Window order (FR-M2-31)                              | Let two windows overlap, point at the shared area, bring the other one to the front and repeat.                                                                                                                                                                                                                                                                                                                                          | The front window is chosen; if not, write down both windows                                                                                                                                                  | UNVERIFIED |
| W-CAP-SPEED               | Capture speed, one monitor and all (FR-M2-30)        | 20 captures of a 5K monitor (or the largest there is), with WGC and with GDI. Then 20 captures with every monitor connected, with WGC.                                                                                                                                                                                                                                                                                                   | p95 of `capture_ms` at most 80 for one monitor; write down the time with several monitors, WGC captures them one after the other                                                                             | UNVERIFIED |
| W-CAP-WGC-PANIC           | A failure or panic inside the WGC capture (FR-M2-30) | Capture ten times in a row while pressing Win+Ctrl+Shift+B (resets the graphics driver) and while changing the resolution.                                                                                                                                                                                                                                                                                                               | The app keeps running; at most one `wgc_failed` line with its cause, and later captures use `backend="gdi"` until the app is restarted; no crash or hang                                                     | UNVERIFIED |
| W-DRAG-START              | The drag starts at all (FR-M2-22)                    | Drag the card image to the desktop, an Explorer folder, Slack, Word and a web page that takes uploads.                                                                                                                                                                                                                                                                                                                                   | The PNG arrives complete; the original is still in `$drag` and is gone after 30 s                                                                                                                            | UNVERIFIED |
| W-DRAG-POINTER-END        | The page gets the end of the pointer (FR-M2-22)      | After a drop and after Esc move over the card, click its buttons and start the next drag.                                                                                                                                                                                                                                                                                                                                                | The buttons react to the first click; the page does not think the button is still pressed                                                                                                                    | UNVERIFIED |
| W-DRAG-ELEVATED           | Elevated app in front (FR-M2-22)                     | Start Task Manager as administrator, bring it to the front and drag the card.                                                                                                                                                                                                                                                                                                                                                            | Write down whether the drag starts: Windows may hide the state of the mouse button there                                                                                                                     | UNVERIFIED |
| W-CLIP-ALPHA              | Alpha of the pasted image per app (FR-M2-35)         | Copy a transparent PNG from the editor and paste it into Paint, Word, PowerPoint and Slack.                                                                                                                                                                                                                                                                                                                                              | Write down for each app whether the corners are transparent, white or black                                                                                                                                  | UNVERIFIED |
| W-DRAG-NO-EFFECT          | Target that does nothing with the drop (FR-M2-22)    | Drop the card image on an app that accepts a drop but ignores it, such as the text area of Notepad.                                                                                                                                                                                                                                                                                                                                      | The drag ends once; no file is left in `$drag` after 30 s; the card is usable                                                                                                                                | UNVERIFIED |
| W-SYS-OVERLAY-PAINT       | Overlay paints (FR-M2-33)                            | Capture ten times, the first time right after the start.                                                                                                                                                                                                                                                                                                                                                                                 | The overlay appears without a white or black flash and the log has `overlay_painted`; a cloaked WebView2 may never paint                                                                                     | UNVERIFIED |
| W-SYS-OVERLAY-FOCUS       | Overlay focus (FR-M2-33)                             | Type in Notepad, capture, press Esc. Repeat with the tray menu instead of the shortcut.                                                                                                                                                                                                                                                                                                                                                  | Esc closes the overlay without a click; no `foreground_refused`; the cursor is in Notepad again                                                                                                              | UNVERIFIED |
| W-PIN-FOCUS               | Pin without focus, keyboard on click (FR-M2-33)      | Type in Notepad, click, drag and zoom a pin, open its menu and close it with Esc. Then click a pin and press Esc, click another and press Ctrl+W.                                                                                                                                                                                                                                                                                        | Notepad keeps the focus or gets it back after the menu; Esc and Ctrl+W close only the pin that was clicked                                                                                                   | UNVERIFIED |
| W-SYS-SLEEP               | Sleep and wake (FR-M2-32)                            | Sleep and wake the PC, also one with Modern Standby. Capture.                                                                                                                                                                                                                                                                                                                                                                            | The shortcut works; monitors are read once per wake                                                                                                                                                          | UNVERIFIED |
| W-CAP-OVERLAYS            | Click-through GPU overlays (FR-M2-31)                | Run an app that draws a click-through overlay over the desktop (a game or recorder overlay, a transparent always-on-top tool), start a capture and point at the area it covers.                                                                                                                                                                                                                                                          | The overlay is not offered as a window and the window under it is; write down the app that is offered wrongly                                                                                                | UNVERIFIED |
| W-WIN-FIRSTSHOW           | Size on the first show on another scale (FR-M2-33)   | With monitors at 100 and 150 %, capture with the pointer on the second one, and look at the first card and the first pin that show there, also after a restart.                                                                                                                                                                                                                                                                          | Card and pin have the right size and place the first time; if not, write down the size and the scale                                                                                                         | UNVERIFIED |
| W-SHORTCUT-STARTUP-FAIL   | Change and clear a shortcut that failed (FR-M2-32)   | Let another app hold `Ctrl+Shift+D`, start Glintshot, then in Settings change that shortcut to a free one and clear another one.                                                                                                                                                                                                                                                                                                         | The warning showed at the start; the new shortcut works at once; clearing gives no error                                                                                                                     | UNVERIFIED |
| W-SHORTCUT-HELD           | A new shortcut while its keys are held (FR-M2-32)    | Record a new shortcut for Capture area and keep its keys down for two seconds.                                                                                                                                                                                                                                                                                                                                                           | Write down whether a capture starts while the keys are held                                                                                                                                                  | UNVERIFIED |
| W-SHORTCUT-CAP-FOCUS      | Focus around a click on a key cap (FR-M2-32)         | Click a key cap right after switching to Settings from another app, and after the folder dialog closed.                                                                                                                                                                                                                                                                                                                                  | Recording starts and is not cancelled by a focus event                                                                                                                                                       | UNVERIFIED |
| W-SHORTCUT-NEEDS-MODIFIER | The text for a missing modifier (FR-M2-32)           | Record a key without a modifier for a global shortcut.                                                                                                                                                                                                                                                                                                                                                                                   | The message names Ctrl, Alt or Win; write down if it shows ⌘                                                                                                                                                 | UNVERIFIED |
| W-SHORTCUT-CONFLICT       | Shortcut held by another app (FR-M2-32)              | Let another app hold `Ctrl+Shift+D` at the start, then record, change and clear a shortcut in Settings.                                                                                                                                                                                                                                                                                                                                  | The warning is shown; the new shortcut works at once; the recorder does not lose its focus; note the plugin's error text                                                                                     | UNVERIFIED |
| W-DIALOG-INSERT-IMAGE     | File dialog for Insert image (FR-M2-33)              | In the overlay press I and pick a PNG, also over a full screen app; then use Insert image in the editor.                                                                                                                                                                                                                                                                                                                                 | The dialog is visible in front, the image is inserted and the overlay has the keyboard again                                                                                                                 | UNVERIFIED |
| W-DRAG-FAST               | Fast drags (FR-M2-22)                                | Press the button on the card, move and release very fast, 20 times.                                                                                                                                                                                                                                                                                                                                                                      | No file sticks to the pointer; each drag ends, `dir $drag` is empty after a cancelled one                                                                                                                    | UNVERIFIED |
| W-DRAG-CANCEL             | Cancelled drag (FR-M2-22)                            | Press Esc during a drag; release over the taskbar.                                                                                                                                                                                                                                                                                                                                                                                       | No file arrives, the card is usable and closes after its time                                                                                                                                                | UNVERIFIED |
| W-DRAG-FOCUS              | Drag and keyboard focus (FR-M2-22)                   | Type in Notepad, drag a card into Explorer.                                                                                                                                                                                                                                                                                                                                                                                              | The card does not take the keyboard focus                                                                                                                                                                    | UNVERIFIED |
| W-DRAG-IMAGE              | Image shown during a drag (FR-M2-22)                 | Look at the pointer during a drag.                                                                                                                                                                                                                                                                                                                                                                                                       | Write down what is shown: Windows chooses the image itself, not the thumbnail of the card                                                                                                                    | UNVERIFIED |
| W-DRAG-OWN                | Drop on own windows (FR-M2-22)                       | Drop the card image on a Glintshot editor, a pin and the card.                                                                                                                                                                                                                                                                                                                                                                           | Write down what happens; macOS refuses a drop on its own windows                                                                                                                                             | UNVERIFIED |
| W-DRAG-HELD               | Capture while a drag is held (FR-M2-22)              | Hold a drag for 10 s, press the capture shortcut, then release the button.                                                                                                                                                                                                                                                                                                                                                               | The app does not hang; the drag ends once                                                                                                                                                                    | UNVERIFIED |
| W-DRAG-SLOW               | Slow target (FR-M2-22)                               | Drop on an app that is stopped in a debugger or does not answer.                                                                                                                                                                                                                                                                                                                                                                         | Write down how long the card and the tray stay blocked                                                                                                                                                       | UNVERIFIED |
| W-DRAG-BUTTONS            | Mouse buttons, touch and pen (FR-M2-22)              | Swap the buttons in Settings › Mouse and drag with the new primary button. Repeat with a touch screen and a pen.                                                                                                                                                                                                                                                                                                                         | The mouse works; write down touch and pen, OLE does not promise them                                                                                                                                         | UNVERIFIED |
| W-DRAG-LINKED             | Linked drag folder (FR-M2-22)                        | Quit, delete `$drag`, run `cmd /c mklink /J "$drag" C:\Temp\other`, start the app and drag. Repeat with `mklink /D`.                                                                                                                                                                                                                                                                                                                     | The drag is refused with a message, no file in `C:\Temp\other` is written or removed, the log has `drag_sweep_failed`                                                                                        | UNVERIFIED |
| W-CLIP-BUSY               | Busy clipboard (FR-M2-35)                            | Run these two lines in a second PowerShell and copy from the card, an editor and a pin within the 10 s: `Add-Type 'using System; using System.Runtime.InteropServices; public class Held { [DllImport("user32.dll")] public static extern bool OpenClipboard(IntPtr h); [DllImport("user32.dll")] public static extern bool CloseClipboard(); }'` and `[Held]::OpenClipboard([IntPtr]::Zero); Start-Sleep 10; [Held]::CloseClipboard()`. | Each copy fails after about 150 ms with the clipboard message and five `clipboard_open_refused` lines; it works after the 10 s                                                                               | UNVERIFIED |
| W-CLIP-PASTE              | Paste (FR-M2-35)                                     | Copy a capture and paste it into Paint, Word, Outlook, Slack, Edge and Chrome.                                                                                                                                                                                                                                                                                                                                                           | The image is upright, complete, sharp and has the right colours                                                                                                                                              | UNVERIFIED |
| W-CLIP-HISTORY            | Windows clipboard history (FR-M2-35)                 | Copy twice, press Win+V.                                                                                                                                                                                                                                                                                                                                                                                                                 | Both images are offered and can be pasted                                                                                                                                                                    | UNVERIFIED |
| W-CLIP-OUTLIVE            | Data outlives the app (FR-M2-35)                     | Copy, quit Glintshot, paste.                                                                                                                                                                                                                                                                                                                                                                                                             | The image is pasted                                                                                                                                                                                          | UNVERIFIED |
| W-CLIP-MEMORY             | Clipboard memory and handles (FR-M2-35)              | Copy a 5K capture 50 times. Watch memory and handles of the app in Task Manager.                                                                                                                                                                                                                                                                                                                                                         | Neither grows; no `clipboard_memory_left`, `clipboard_left_open` or `clipboard_owner_left`                                                                                                                   | UNVERIFIED |
| W-CAP-SIZE                | Pixel size per scale (FR-M2-30)                      | Settings › Display: set 100, 125, 150, 175 and 200 % in turn, restart the app, capture the full screen.                                                                                                                                                                                                                                                                                                                                  | `width` and `height` are the resolution in Settings; no size error in the log                                                                                                                                | UNVERIFIED |
| W-CAP-MIXED               | Mixed scales in capture (FR-M2-30)                   | Two monitors at 100 and 150 %, then exchange the scales. Capture with the pointer on each.                                                                                                                                                                                                                                                                                                                                               | Each frame shows its own monitor in its own resolution                                                                                                                                                       | UNVERIFIED |
| W-CAP-NEGATIVE            | Monitor left of or above the main one (FR-M2-30)     | Place the second monitor to the left of and then above the main one. Capture each.                                                                                                                                                                                                                                                                                                                                                       | The right monitor, not shifted                                                                                                                                                                               | UNVERIFIED |
| W-CAP-WGC                 | WGC backend (FR-M2-30)                               | Capture on a normal PC.                                                                                                                                                                                                                                                                                                                                                                                                                  | `backend="wgc"`, no yellow border or pointer in the image, no `wgc_failed`                                                                                                                                   | UNVERIFIED |
| W-CAP-GDI                 | GDI fallback (FR-M2-30)                              | Capture in a virtual machine or a Remote Desktop session without a hardware Direct3D 11 device.                                                                                                                                                                                                                                                                                                                                          | One `wgc_failed` line, then `backend="gdi"`; the image is upright, opaque and has the right colours                                                                                                          | UNVERIFIED |
| W-CAP-HDR                 | HDR (FR-M2-30)                                       | Turn HDR on for one monitor and capture it with a photo on screen.                                                                                                                                                                                                                                                                                                                                                                       | Write down whether the colours are washed out or too bright                                                                                                                                                  | UNVERIFIED |
| W-CAP-PROTECTED           | Protected content (FR-M2-30)                         | Play a protected video in Edge and capture.                                                                                                                                                                                                                                                                                                                                                                                              | The video is black, the rest is correct                                                                                                                                                                      | UNVERIFIED |
| W-CAP-UNPLUG              | Unplugging a monitor during a capture (FR-M2-30)     | Unplug a monitor during a capture, plug it in again, capture.                                                                                                                                                                                                                                                                                                                                                                            | One failed capture at most; the next one works. A lost monitor keeps `backend="wgc"`; any other WGC error logs `wgc_failed` once and the app uses `gdi` until it is restarted; write down which one happened | UNVERIFIED |
| W-CAP-HANDLES             | GDI handles (FR-M2-30)                               | Task Manager › Details, column GDI objects, before and after 50 GDI captures.                                                                                                                                                                                                                                                                                                                                                            | The number does not grow; no `gdi_release_failed`                                                                                                                                                            | UNVERIFIED |
| W-WINLIST-BOUNDS          | Window bounds (FR-M2-31)                             | Start a capture and point at a maximized, a snapped and a normal window at 100 and 150 %.                                                                                                                                                                                                                                                                                                                                                | The highlight ends at the visible edge, without the invisible border of about 7 px                                                                                                                           | UNVERIFIED |
| W-WINLIST-HIDDEN          | Hidden windows (FR-M2-31)                            | Open Settings and Calculator, close them, minimize Notepad, use a second virtual desktop. Point at their old places and at the bare desktop.                                                                                                                                                                                                                                                                                             | None of them is offered, nor the desktop, the taskbar or a Glintshot window                                                                                                                                  | UNVERIFIED |
| W-WINLIST-ELEVATED        | Elevated window (FR-M2-31)                           | Start Task Manager as administrator and point at it.                                                                                                                                                                                                                                                                                                                                                                                     | It is offered with the right bounds                                                                                                                                                                          | UNVERIFIED |
| W-WINLIST-SPEED           | Window list speed (FR-M2-31)                         | With 30 windows open read the time of the `window_list` span.                                                                                                                                                                                                                                                                                                                                                                            | At most 20 ms                                                                                                                                                                                                | UNVERIFIED |
| W-WIN-OWN                 | Own windows are not in the capture (FR-M2-33)        | Open a card, a pin, an editor and Settings. Capture the full screen, also a second time after hiding and showing.                                                                                                                                                                                                                                                                                                                        | None of them is in the image, with WGC and with GDI; no `exclude_from_capture` in the log                                                                                                                    | UNVERIFIED |
| W-WIN-FULLSCREEN          | Full screen app (FR-M2-33)                           | Capture over a full screen video, a borderless game and a full screen slide show.                                                                                                                                                                                                                                                                                                                                                        | The overlay covers the app and the taskbar                                                                                                                                                                   | UNVERIFIED |
| W-WIN-CORNERS             | Transparent corners of card and pin (FR-M2-33)       | Look at the corners of the card and of a pin with a transparent PNG.                                                                                                                                                                                                                                                                                                                                                                     | The desktop is visible, no black or white box                                                                                                                                                                | UNVERIFIED |
| W-WIN-MENUBAR             | No menu bar (FR-M2-33)                               | Look at the top of the overlay, card, pin, editor and Settings. Change the language and look again.                                                                                                                                                                                                                                                                                                                                      | No window has a `Glintshot`/`Edit` menu bar                                                                                                                                                                  | UNVERIFIED |
| W-WIN-EDITKEYS            | Edit shortcuts without an Edit menu (FR-M2-33)       | In the file name pattern in Settings and in a text of the editor press Ctrl+A, C, X, V and Z.                                                                                                                                                                                                                                                                                                                                            | Each one works, although there is no Edit menu                                                                                                                                                               | UNVERIFIED |
| W-WIN-MAXIMIZE            | No maximizing (FR-M2-33)                             | Click a pin, then press Win+Up, double-click it and drag it to the top edge. Press Win+Up on the overlay.                                                                                                                                                                                                                                                                                                                                | Neither of them is maximized or snapped                                                                                                                                                                      | UNVERIFIED |
| W-WIN-MIXED               | Mixed scales for windows (FR-M2-33)                  | Monitors at 100 and 150 %, also with the second one at the left. Capture, pin and show the card on each.                                                                                                                                                                                                                                                                                                                                 | Overlay, pin and card have the right place and size; the pin covers its capture exactly                                                                                                                      | UNVERIFIED |
| W-WIN-TASKBAR             | Taskbar position (FR-M2-33)                          | Taskbar at the bottom, at the left (Windows 10) and hidden. Show the card, then move the taskbar and show it.                                                                                                                                                                                                                                                                                                                            | The card keeps its margin to the taskbar                                                                                                                                                                     | UNVERIFIED |
| W-WIN-SCALE-CHANGE        | Scale change while windows are open (FR-M2-33)       | Change the scale of a monitor while a card, a pin and an editor are open. Capture.                                                                                                                                                                                                                                                                                                                                                       | Pin and editor stay usable; overlay and the next card fit                                                                                                                                                    | UNVERIFIED |
| W-WIN-ALTTAB              | Alt+Tab (FR-M2-33)                                   | Press Alt+Tab with an overlay, a card and a pin open.                                                                                                                                                                                                                                                                                                                                                                                    | Only the editor and Settings are offered                                                                                                                                                                     | UNVERIFIED |
| W-PIN-MOVE                | Moving and zooming a pin (FR-M2-33)                  | Drag a pin to a monitor with another scale, then zoom it. Zoom a pin to more than the whole desktop.                                                                                                                                                                                                                                                                                                                                     | The zoom starts at the place of the pin; write down whether Windows limits its size (`window_frame_differs`)                                                                                                 | UNVERIFIED |
| W-PIN-MENU                | Pin menu (FR-M2-33)                                  | Open the menu of a pin, leave it open for 10 s and capture meanwhile. Open it ten times.                                                                                                                                                                                                                                                                                                                                                 | The capture is not delayed until the menu closes; every choice works once                                                                                                                                    | UNVERIFIED |
| W-SYS-LOCK                | Lock and fast user switch (FR-M2-32)                 | Press Win+L, press the shortcut, unlock, capture. Repeat with a fast user switch.                                                                                                                                                                                                                                                                                                                                                        | Nothing is captured while locked; capturing works again after it; no `session_events_unavailable`                                                                                                            | UNVERIFIED |
| W-SYS-DISPLAYS            | Display changes (FR-M2-32)                           | Unplug a monitor, plug it in, change its resolution, close the laptop lid.                                                                                                                                                                                                                                                                                                                                                               | One rebuild per change; the overlay covers each monitor                                                                                                                                                      | UNVERIFIED |
| W-TRAY-AUTOSTART          | Start with Windows (FR-M2-34)                        | Turn on "Launch at login", sign out and in.                                                                                                                                                                                                                                                                                                                                                                                              | The app starts once; the entry is in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`; no `session_events_unavailable`                                                                                   | UNVERIFIED |
| W-TRAY-SECOND             | Second start (FR-M2-34)                              | Start the app again while it runs.                                                                                                                                                                                                                                                                                                                                                                                                       | One tray icon, no second process                                                                                                                                                                             | UNVERIFIED |
| W-TRAY-MENU               | Tray menu (FR-M2-34)                                 | Open the tray menu at 100 and 150 %, in both languages.                                                                                                                                                                                                                                                                                                                                                                                  | Sharp icon, the shortcuts are right, no ⌘                                                                                                                                                                    | UNVERIFIED |
| W-TRAY-APPNAME            | App name in the file name (FR-M2-34)                 | Pattern `{app} {n}`: capture over Notepad, an elevated app and a Store app.                                                                                                                                                                                                                                                                                                                                                              | `Notepad 1`; a Store app gives `ApplicationFrameHost`; an unknown one gives no name and `app_name_unavailable`                                                                                               | UNVERIFIED |
| W-TRAY-REACTIVATE         | Back to the captured app (FR-M2-34)                  | Copy from the card while another app was captured.                                                                                                                                                                                                                                                                                                                                                                                       | The captured app is in front again; no `reactivate_failed`                                                                                                                                                   | UNVERIFIED |
| W-TRAY-SOUND              | Capture sound (FR-M2-34)                             | Turn the sound on and capture; repeat with the sound scheme "No Sounds".                                                                                                                                                                                                                                                                                                                                                                 | The "Asterisk" sound without a delay; with "No Sounds" it is silent                                                                                                                                          | UNVERIFIED |
| W-TRAY-CLOCK              | Local time in file names (FR-M2-34)                  | Pattern `{date} {time}`, then change the time zone and capture.                                                                                                                                                                                                                                                                                                                                                                          | The local time of the taskbar                                                                                                                                                                                | UNVERIFIED |
| W-TRAY-PERMISSION         | Permission row (FR-M2-34)                            | Open Settings › General in both languages.                                                                                                                                                                                                                                                                                                                                                                                               | "Not required" / "Gerekmiyor" without a button; the first-run permission window never opens                                                                                                                  | UNVERIFIED |
| W-FOLDER-SAVE             | Save folders (FR-M2-35)                              | Settings › General: choose a folder in the profile, on another drive, on a network share and one with a path of more than 260 characters. Save each time.                                                                                                                                                                                                                                                                                | `~\…\` only inside the profile, never `\\?\`; every file is saved                                                                                                                                            | UNVERIFIED |
| W-FOLDER-DEFAULT          | Default folder (FR-M2-35)                            | Start with a new profile, also with Pictures moved to OneDrive.                                                                                                                                                                                                                                                                                                                                                                          | The folder is `Glintshot` in the Pictures folder that Explorer shows                                                                                                                                         | UNVERIFIED |
| W-FOLDER-ACCESS           | File access rights (FR-M2-35)                        | `icacls "$env:APPDATA\app.glintshot.Glintshot"` and `icacls $drag`.                                                                                                                                                                                                                                                                                                                                                                      | Only the user, SYSTEM and Administrators: Windows has no 0700 and 0600 modes, the app relies on the rights of the profile                                                                                    | UNVERIFIED |
| W-PAGE-ADDRESSES          | Page addresses (FR-M2-36)                            | Run a debug build, open the developer tools of overlay, card, editor and pin, and use each once.                                                                                                                                                                                                                                                                                                                                         | Images come from `http://glintshot.localhost`; no CSP, CORS or tainted canvas error in the console; Copy and Save from the editor work                                                                       | UNVERIFIED |
| W-CI-WINDOWS              | The Windows CI job (FR-M2-37)                        | Open the `windows` job of the latest run of the workflow in `.github/workflows/ci.yml`. It was green for version 0.2 on 2026-12-13; the run for version 0.3 is the check.                                                                                                                                                                                                                                                                | Every step is green, including `cargo test --workspace --all-features --locked`; list every test that fails only on Windows                                                                                  | UNVERIFIED |
| W-CI-SMOKE                | The WebDriver smoke script (FR-M2-37)                | Open the `windows-smoke` job (it never blocks the build) or run `node e2e/windows-smoke.mjs` on a PC with `tauri-driver` and `msedgedriver` running. The job did not reach the app on 2026-12-13; its workflow now opens the debugging port of WebView2 for the elevated app, and that change has not run.                                                                                                                               | Settings opens, the language changes, a shortcut is recorded; write down where it stops if not                                                                                                               | UNVERIFIED |

## All manual checks that are still open (macOS)

Nothing in this list has been run. The most doubtful checks are first: the real drag out of the card and
the pin menu that stays open for 10 s. The size of the dmg (NFR-M1-7) is not a manual check: the
CI macOS job reads it. Start a release build, allow Glintshot (or the terminal that starts
it) under System Settings › Privacy & Security › Screen Recording and start it again:

```sh
. "$HOME/.cargo/env" && export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer && pnpm tauri build --no-bundle && ./target/release/glintshot-app
```

The app asks for Screen Recording permission the first time, so these are for a person at the Mac. Owner `user` means the check needs hardware the development Mac does not
have or a person to judge the result.

| Check                                     | Owner | Steps                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| ----------------------------------------- | ----- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| M2-DRAG (S9)                              | user  | Follow "How to finish S9" under Spike S9 and fill its table (10 drags). First run the real-session test with the mouse let go: `GLINTSHOT_REAL_DRAG=1 cargo test -p glintshot-platform --features contract --locked --test drag_session -- --ignored`; it passes when it prints `S9 session=` and `ok`. Until both are done, FR-M2-22 on macOS is implemented and waiting for this check, not verified.                                                                                                               |
| M2-PIN-MENU-10S (S13)                     | user  | Follow "Pin menu open for 10 s while a card is showing" under Spike S13 (3 steps): the card goes after its 6 s while the menu is still open; with a menu open press ⌘⇧D and write down when the overlay opens; at most one menu is open at a time.                                                                                                                                                                                                                                                                    |
| M2-UNSAVED (S12)                          | user  | Follow the steps under Spike S12 (Dock Quit and log-out with no, a clean and a dirty editor; ⌘Q and Quit in the tray show the same prompt once). Also close an editor that has unsaved changes with ⌘W and with the red button (Save, Discard, Cancel), and check what no test reaches: the open and close flags of the editor, a window that fails to build, a focus failure, the title after Save As, and the native dialogs.                                                                                       |
| M2-RESERVED (S14)                         | user  | Follow "How to finish S14" under Spike S14 and fill its table: `⌘⇧4` and `⌘Space` with the system shortcut on and off, ⌘Q while recording, ⌘⌥9 held for two seconds does not start a capture, and a click on a key cap right after switching apps and after the folder dialog.                                                                                                                                                                                                                                        |
| M2-DIALOG (S10)                           | user  | Follow the steps under Spike S10. Also insert a PNG with I (also over a fullscreen app) and select, move, resize and delete it in the overlay.                                                                                                                                                                                                                                                                                                                                                                        |
| M2-PASTE (S11)                            | user  | Follow "How to finish S11" under Spike S11 and fill its table.                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| M2-EDITOR-PERF (S8)                       | user  | Follow "How to finish S8" under Spike S8 and fill its table (NFR-M2-6: 20 runs of card Edit to painted on a release build; pan and zoom for 10 s). Also pinch on a trackpad, and ⌘C, ⌘V and ⌘W with the app menu.                                                                                                                                                                                                                                                                                                     |
| M2-MEMORY (S13)                           | user  | Follow "How to finish S13" under Spike S13 and fill its table (NFR-M2-4: 10 editor and 10 pin cycles, 1 and 12 open pins, 100 MP of inserted images).                                                                                                                                                                                                                                                                                                                                                                 |
| M2-PIN-ABOVE                              | user  | With TextEdit in front, pin a selection from the overlay and one from the card: each pin lies over the place it was captured from, and typing goes on in TextEdit. Bring Safari to native fullscreen and change the Space: the pins stay visible. With pins only, there is no Dock icon.                                                                                                                                                                                                                              |
| M2-PIN-MOUSE                              | user  | Drag a pin. Scroll and pinch over it: it grows and shrinks around the pointer, between 10 % and 800 %. Hold ⌥ and scroll: it fades between 10 % and 100 %. Double-click it: an editor opens and the pin stays. Do each also while another app is active, and write down whether the first click only activates the pin. Look at the text of a pin of odd size on a 2x display: it is sharp.                                                                                                                           |
| M2-PIN-KEYS                               | user  | Right-click a pin: Copy, Save, Edit and Close work, also after the language is changed in Settings. Click a pin and press Esc, then another one and press ⌘W: each closes only that pin.                                                                                                                                                                                                                                                                                                                              |
| M2-WINDOW                                 | user  | Press ⌘⇧D (or Capture area in the tray) and point at windows: the highlight follows the window under the cursor while nothing is selected and ends at its visible edge; a click without a drag picks it and the capture is that window; a drag selects an area; a click on no window cancels. With two displays move the pointer across: the highlight is on the right display. Write down any window that is offered although it is hidden or belongs to Glintshot.                                                  |
| M2-FULL                                   | user  | Press ⌥⇧3 (or Capture full screen in the tray) with the cursor on each display, also with displays of different scales: the capture is the display under the cursor, at its pixel size, and it goes to the clipboard and the card without an overlay.                                                                                                                                                                                                                                                                 |
| M2-RECAPTURE                              | user  | Capture an area, then choose Recapture last area in the tray (or press the shortcut that you assigned to it in Settings, Shortcuts; it has none by default): the same area is captured again without an overlay. Quit and start the app, and recapture: it still works. Unplug the display of the area, or capture when no area was ever captured: the capture falls back to area mode.                                                                                                                               |
| M2-NFR-TIMING (NFR-M2-1, NFR-M2-3)        | user  | Release build, real capturer and clipboard. 100 captures in each mode: read `hotkey_to_painted_ms` on the `overlay_painted` line (p95 at most 150 ms) and the time of the `window_list` span (at most 20 ms). 20 full screen captures and 20 recaptures of 1920 × 1080: add `export_ms`, `main_thread_ms` of `clipboard_write` and 23 ms for the PNG (p95 at most 200 ms). Fill the table "Numbers for NFR-M2-1 to NFR-M2-3".                                                                                         |
| M2-EDITOR                                 | user  | Open an editor from the card, from the tray Recent captures and from a pin. Crop, zoom (10 to 800 %), draw, Save, Save As and Copy; right-click and ⌘R keep the edits made before; the saved PNG has the crop and the annotations, and a mosaic over an inserted image leaves none of its pixels.                                                                                                                                                                                                                     |
| M2-DOCK                                   | user  | With only an editor open the Dock icon shows; close the last editor, Settings and the welcome window: the icon goes. With only pins open there is no Dock icon.                                                                                                                                                                                                                                                                                                                                                       |
| M2-REOPEN                                 | user  | With no window open, open the built app again from Finder, Launchpad and with `open`: Settings opens each time, also while a pin or the card is on the screen. With only an editor, Settings or the welcome window open behind another app, do it again and click the Dock icon: that window comes forward, also when minimized, and no other window opens. Use Spotlight while the overlay is up and while the start-up failure dialog is open: no window opens, and the overlay and the dialog stay as they were.   |
| M2-STARTUP-DIALOG                         | user  | Make the start fail (for example make the data folder unwritable) and start the app: look at the start-up failure dialog, its texts in both languages and its buttons.                                                                                                                                                                                                                                                                                                                                                |
| M2-TAB-EDITOR                             | user  | In an editor press Tab from the first tool to Save, and Shift-Tab back: the focus ring goes over the tools, colours, strokes, Undo and Redo when they are enabled, the image, Cancel and Apply while cropping, the zoom buttons, Copy, Save as and Save. No control is skipped and none traps the focus. Do it with Keyboard navigation off and on in System Settings › Keyboard.                                                                                                                                     |
| M2-TAB-SHORTCUTS                          | user  | In Settings › Shortcuts press Tab and Shift-Tab: the focus ring goes over the tabs, every shortcut, every tool key and the reset button, in the order on the screen, and the page scrolls to it. Press Space on a key cap to record and Esc to stop: the focus stays on that key cap. Do it with Keyboard navigation off and on in System Settings › Keyboard.                                                                                                                                                        |
| S1 capture half                           | user  | Follow "How to finish S1" and fill the capture table. Two contract tests need the Screen Recording permission.                                                                                                                                                                                                                                                                                                                                                                                                        |
| M-SWATCH                                  | user  | Show a Display P3 colour swatch, capture it, paste into Preview, and compare the colour with the source. Apply the S1 decision rule if it differs.                                                                                                                                                                                                                                                                                                                                                                    |
| S3 flash                                  | user  | 20 captures on a dark and on a light desktop; look for a white or empty flash when the overlay appears.                                                                                                                                                                                                                                                                                                                                                                                                               |
| S5 fullscreen apps                        | user  | Follow the steps under Spike S5 for Safari and Preview.                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| FR-M1-19                                  | user  | The overlay covers the menu bar and the notch area, and the frozen frame lines up with the screen.                                                                                                                                                                                                                                                                                                                                                                                                                    |
| FR-M1-33                                  | user  | Save a capture with a mosaic and look at the saved PNG at full size: the covered pixels cannot be recovered.                                                                                                                                                                                                                                                                                                                                                                                                          |
| FR-M1-34                                  | user  | Type `İ ı ş ğ`, a Japanese IME phrase and an emoji in the text tool and compare the overlay with the saved PNG.                                                                                                                                                                                                                                                                                                                                                                                                       |
| M-EDIT-KEYS                               | user  | Command-C, V, X, A and Z in the text-tool text area and in the file-name field in Settings; Command-W, M and H do nothing in an overlay; Command-A outside the text area selects no text.                                                                                                                                                                                                                                                                                                                             |
| M-CARD-HOVER                              | user  | With TextEdit in front, hover the card (the 6 s timer pauses) and leave it (the timer resumes).                                                                                                                                                                                                                                                                                                                                                                                                                       |
| M-PANEL-FRONT                             | user  | `Change…` in Settings opens the folder panel in front of all apps.                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| D-M1-8                                    | user  | Two or three monitors, mixed scale, a monitor to the left of the main one, unplugging a monitor during a capture, 5K and 3x4K timings, macOS 13 to 15.                                                                                                                                                                                                                                                                                                                                                                |
| Memory and latency, displays awake        | user  | Release build, real capturer, real clipboard. Idle for 5 minutes, then 10 captures, then 5 minutes; read `footprint`. The real clipboard may add about 12 MB. Read `hotkey_to_painted_ms` for NFR-M1-1 over 100 captures. With two displays also do 20 captures after moving the cursor to the other display, and note them apart.                                                                                                                                                                                    |
| No flicker after a renewal                | user  | 2 s after a capture, and after its card is gone, nothing flickers and the focus does not change.                                                                                                                                                                                                                                                                                                                                                                                                                      |
| Tab order in the real WKWebView           | user  | Tab reaches every toolbar and popover control in the overlay, and every control in Settings and the welcome window.                                                                                                                                                                                                                                                                                                                                                                                                   |
| Start with the displays asleep, then wake | user  | Start the app with the displays asleep, wake them, and capture.                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| Card and toast on two displays            | user  | The card and toast hide correctly and appear on the monitor with the cursor.                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| Window sizes on a small display           | user  | Settings, the welcome window, the card and the toasts fit a small display.                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| Network                                   | user  | `nettop` or Little Snitch shows connections to GitHub only, and only for an update check or download, during a 10-minute session of capture, save and Settings. A build without an update key shows none.                                                                                                                                                                                                                                                                                                             |
| One-hour idle soak                        | user  | CPU averaged at most 0.1 %, memory at most 150 MB. The 8-hour soak belongs to M5.                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| First-run Screen Recording flow           | user  | Start with a stable Apple Development identity (see `README.md`); revoke and grant the permission.                                                                                                                                                                                                                                                                                                                                                                                                                    |
| FR-M1-41                                  | user  | Type in TextEdit while the card appears and disappears: no keystroke is lost and TextEdit stays frontmost.                                                                                                                                                                                                                                                                                                                                                                                                            |
| FR-M1-43                                  | user  | Make the save folder read-only and save; `Choose folder` in the toast opens the panel in front.                                                                                                                                                                                                                                                                                                                                                                                                                       |
| FR-M1-44                                  | user  | Change every setting, quit, start again: the values are kept.                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| FR-M1-9, FR-M1-46                         | user  | Switch English, Turkish and System with Settings open: all windows and the tray change without a restart.                                                                                                                                                                                                                                                                                                                                                                                                             |
| FR-M1-46 unsupported language             | user  | Start with an unsupported macOS language and Glintshot set to System: the texts are English.                                                                                                                                                                                                                                                                                                                                                                                                                          |
| FR-M1-47                                  | user  | Launch at login on creates the plist in `~/Library/LaunchAgents`, off removes it.                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| FR-M1-12                                  | user  | Revoke Screen Recording, press ⌘⇧D: onboarding appears; grant it: the status changes.                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| FR-M1-8                                   | user  | Click a recent capture in the tray: an editor opens with that image.                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| FR-M1-5                                   | user  | With Glintshot running and Settings closed, there is no Dock icon. Run `./target/release/glintshot-app` in a second terminal: the second process exits within 1 s and Settings opens in the first one. The Dock icon is there while Settings is open and goes when you close it.                                                                                                                                                                                                                                      |
| FR-M1-6                                   | user  | Click the menu bar icon: the menu opens. `Capture area` starts the overlay; press Esc. Open the menu again and choose `Quit Glintshot`: the icon goes and the process ends.                                                                                                                                                                                                                                                                                                                                           |
| FR-M1-10                                  | user  | Quit Glintshot, start another app that holds ⌘⇧D as a global shortcut, then start Glintshot: the tray menu shows `Some shortcuts couldn't be registered` under the header, and clicking it opens Settings. If the row is missing, record which of the two apps reacts to ⌘⇧D.                                                                                                                                                                                                                                         |
| FR-M1-11 sleep and wake                   | user  | With Glintshot running, choose Apple menu › Sleep, wake the Mac and unlock it. Press ⌘⇧D once: one overlay appears on each display with the current screen content, and a capture can be finished.                                                                                                                                                                                                                                                                                                                    |
| FR-M1-14                                  | user  | Finish a capture with `Done`. While its card is still visible (6 s, or longer with the pointer on it), press ⌘⇧D: the card is not in the frozen frame. Repeat with Settings open: Settings is not in the frame.                                                                                                                                                                                                                                                                                                       |
| FR-M1-21 resolution change                | user  | With no overlay open, choose another scaled resolution in System Settings › Displays, then press ⌘⇧D: the overlay covers the whole display, the frozen frame lines up with the screen, and a capture can be finished. Set the old resolution again and repeat.                                                                                                                                                                                                                                                        |
| FR-M1-40                                  | user  | On a Retina display, capture an area with known colours and press `Done`. Paste into Preview (File › New from Clipboard), Slack, Word, Figma and a browser page that accepts images: the size in pixels is the one on the card and the colours match the source. Quit Glintshot, set `editor.saveRetina2x` to `false` in `~/Library/Application Support/app.glintshot.Glintshot/settings.json`, start it and capture the same area: the pasted image has half the width and height. Set it back to `true` afterwards. |
| FR-M1-42                                  | user  | Settings › File name: `Shot`. Choose PNG, JPG and WebP in turn and save one capture with each: `Shot.png`, `Shot.jpg` and `Shot.webp` are in the save folder and open in Preview with the right content. Save two more as PNG: they are named `Shot (2).png` and `Shot (3).png`, and `Shot.png` is unchanged.                                                                                                                                                                                                         |
| FR-M1-31 to FR-M1-37, every tool          | user  | In one capture draw with Arrow (A), Rectangle (R), Ellipse (E), Line (L), Pen (P), Highlighter (H), Mosaic (M), Text (T) and Numbered step (N, three times), with at least two colours and all three strokes. Press ⌘Z three times and ⇧⌘Z three times: each step is removed and comes back. Save as PNG and open the file at full size: every annotation is there with the same position, colour and stroke as in the overlay, the steps read 1, 2, 3, and the mosaic area shows only uniform blocks.                |
| NFR-M1-3 timing                           | user  | Release build. Make 20 captures of 1920 × 1080 pixels (the card shows the size) and press `Done` for each. For each one read from the log `export_ms` of the `export` span and `main_thread_ms` of the `main_thread` span with `op="clipboard_write"`, and add them. The PNG encoding is in neither number: add 23 ms, the `crop_encode_png_4k` bench, as an upper bound. Expected: the p95 of the 20 sums is at most 200 ms. Fill the table under NFR-M1-3.                                                          |
| NFR-M1-6 timing                           | user  | Release build. Restart the Mac, start Glintshot and read `tray_ready_ms` on the `tray_ready` line of the log. Quit and start it 9 more times and read each value. Expected: every value, also the first, is at most 1000 ms. Fill the table under NFR-M1-6.                                                                                                                                                                                                                                                           |

## Version 0.3: manual checks on macOS

Nothing in this list has been run. Start a release build and allow Screen Recording as described at the start
of the list above. Rows that need an update server use the copy of Spike S20 (steps 1 to 3 there): its own
identifier, a throw-away key pair and a server on `127.0.0.1`; a build from the repository has no update key
and no address, so its About tab says "Updates are not available in this build." Owner `user` means a person
at a Mac.

| Id                 | Owner | Steps                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | Expected                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| ------------------ | ----- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| M3-OCR             | user  | Choose Capture text in the tray menu, drag over a page of text and press Enter. Then assign a shortcut to Capture text in Settings, Shortcuts (it has none by default), press it and repeat. Then press ⌘⇧D, drag over text and click Copy text in the toolbar. Select an area without text. Draw Solid over one line and Pixelate over another and copy the text. Select a dense 5K page (or the largest display filled with small text), press Enter and press `Esc` while "Reading text …" shows; start a second text capture directly after it and finish it. With two displays, press Enter on a long read and click on the second display while it runs. Paste into TextEdit after each copy.                               | "Reading text …" shows, the overlay closes, the toast says "Text copied" and the pasted text is the text on the screen in reading order. An area without text gives "No text found" and leaves the clipboard as it was. The covered lines are missing. `Esc` closes the overlay at once and changes nothing on the clipboard. The second capture reads its text, possibly after "Text recognition is still busy" for about a second. Write down what the click on the second display does; it must not start a capture or lose the read. |
| M3-OCR-BUTTON      | user  | In an area capture (⌘⇧D) select text and reach Copy text in the toolbar with Tab, then press Space. Look at the focus ring and read the button name with VoiceOver.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | The focus ring is visible, VoiceOver says "Copy text", and the result is the same as with Enter.                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| M3-OCR-TURKISH     | user  | Show `İstanbul ve ısparta güzel şehirler` at 24, 32, 48 and 64 px in TextEdit, capture the text of each size and paste it.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | Write down which sizes are read without a fault and the macOS version. `Istanbul` and `isparta` are the known faults (`L-OCR-LANG`); a lost letter or a missing line is not.                                                                                                                                                                                                                                                                                                                                                             |
| M3-MOSAIC          | user  | In the overlay and in an editor draw Pixelate, Blur and Solid over lines of text of 16, 24 and 80 px, each at intensity 1, 6 and 10. Save the picture as PNG and open it in Preview at 100 % and 400 %. Copy it and paste it into Preview.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | Solid leaves no trace of the text. Pixelate and Blur leave no readable character of 16 and 24 px text; at 80 px a word may stay readable (`L-MOSAIC-STRENGTH`). The saved and the pasted picture show what the screen showed, and no sharp original pixel lies outside the mosaic box.                                                                                                                                                                                                                                                   |
| M3-BLUR-LOOK       | user  | In an editor draw a Blur over a photo and over text. Drag its corners and its box, change the intensity, zoom to 100 % and 200 % on a Retina display, and do it once with a Blur over a whole 5K capture.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         | The blur follows the pointer without a stall, has no seam at its edge and shows no original pixel outside the box at any zoom.                                                                                                                                                                                                                                                                                                                                                                                                           |
| M3-ARROW           | user  | In the overlay and in an editor draw an arrow with each style (straight, curved, double-headed), switch the style back and draw again, and save the picture. In Settings, Editor pick a default style and draw a new arrow.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       | Each arrow has the chosen style in both windows and in the saved PNG. After switching back, the next arrow is straight again. The new default applies to the next arrow; the default of a fresh install is curved.                                                                                                                                                                                                                                                                                                                       |
| M3-EDITOR-TAB      | user  | In Settings, Editor look at the arrow styles and the mosaic types, change them, press Tab from the first to the last option, and set the language to Turkish.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | All three arrow styles and all three mosaic types are enabled, and no text says that an option comes in v0.3. The next arrow and mosaic follow the choice. The focus ring goes over every option. The Turkish texts fit.                                                                                                                                                                                                                                                                                                                 |
| M3-ABOUT           | user  | Open Settings, About. Walk through the ten states of the update block with the S20 copy and its server: not available (a build without a key), up to date, checking, available (turn Download updates automatically off), downloading, ready, can't update here (run it from the dmg), check failed (stop the server), signature invalid (serve an archive signed with another key) and install failed. Click Source code, Report a bug and Help translate (they show once the repository address is set, OS-3 in `docs/release/OWNER-STEPS.md`). Open the list of open-source components, search it and page through it. With the log open, read `main_thread_ms` of the `main_thread` span with `op="open_url"` for each click. | Each state shows its title from the `updater.*` texts in `src/locales/en.json` and only the buttons that belong to it. The links open the project pages in the default browser. The licence list loads and filters. Each `open_url` takes at most 16 ms and no `main_thread_over_budget` line appears. The privacy note says that Glintshot only contacts GitHub to check for updates.                                                                                                                                                   |
| M3-UPDATE-OFFLINE  | user  | With the S20 copy and its server running, switch Wi-Fi off, press Check for updates in About, then switch Wi-Fi on and press it again.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            | The first check shows "Couldn't get updates" and "GitHub can't be reached. Check your internet connection and try again." The tray has no "Update ready" row, a capture still works, and the second check shows "You're up to date".                                                                                                                                                                                                                                                                                                     |
| M3-UPDATE-DIRTY    | user  | With an update in the state "ready", open an editor and draw something without saving. Press Restart to update in About; choose Cancel. Press ⌘Q and choose Cancel; use Quit in the tray menu and choose Cancel. Quit from the Dock icon. With the quit prompt open, press the capture shortcut. Close the prompt, switch Download updates automatically and Check for updates automatically off, and quit with ⌘Q after saving the editor.                                                                                                                                                                                                                                                                                       | The prompt (Save, Don't save, Cancel) comes first every time and Cancel keeps both the app and the update. Dock Quit does not install; the next start deletes the downloaded update (`E14.4-3`). No capture starts while the prompt is open. With a switch off, quitting installs nothing.                                                                                                                                                                                                                                               |
| M3-UPDATE-INSTALL  | user  | Follow the steps under Spike S20 (Restart to update, then ⌘Q from the open Settings window) and write down every question that macOS asks, also for an exchange that macOS refuses (App Management).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              | Version 9.9.9 runs after Restart to update, exactly one instance. After ⌘Q it is on the disk and nothing starts. No question asks for an administrator password; one that does fails the spike, and `INSTALL_ON_QUIT_VERIFIED` stays `false`.                                                                                                                                                                                                                                                                                            |
| M3-UPDATE-READONLY | user  | Run the S20 copy from the mounted dmg without copying it, and again from a folder that you made read-only (`chmod a-w <folder>`). Press Check for updates.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | The check finds the new version, nothing is downloaded (the server sees no request for the archive), About says "Glintshot can't update itself here. Download version 9.9.9 from the release page." with Open release page, and the tray has no "Update ready" row.                                                                                                                                                                                                                                                                      |
| M3-NETWORK         | user  | With a build that has the real update key and address, run Little Snitch in alert mode (or `nettop -m tcp` in a terminal) during one automatic check, one press of Check for updates, one download, and a 10-minute session of capture, text capture, save and Settings with Check for updates automatically off. Write down every host name and port.                                                                                                                                                                                                                                                                                                                                                                            | Only `github.com` and the release host it redirects to, only for a check and a download, nothing during capture, text capture, the editor or saving, and nothing in the 10 minutes with the switch off. Send the host list to the owner so that README and SECURITY.md can name it (OS-13).                                                                                                                                                                                                                                              |
| M3-NOTARIZED       | user  | After the owner's first signed and notarized build (OS-5, OS-6 and OS-10), download the dmg on a clean user account, drag the app to Applications and open it. Run `spctl -a -vv /Applications/Glintshot.app`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    | Gatekeeper opens the app without "Open Anyway", and `spctl` says "accepted" with the source "Notarized Developer ID".                                                                                                                                                                                                                                                                                                                                                                                                                    |
| M3-BREW-STYLE      | user  | Render the cask with `node scripts/render-packaging.mjs --version 0.3.0 --owner kemalbastak --repo glintshot --dmg <dmg> --out <folder>` and run `brew style <folder>/homebrew/glintshot.rb`. The check needs rubocop gems, which the development Mac could not download.                                                                                                                                                                                                                                                                                                                                                                                                                                                         | `brew style` reports no offences.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| M3-NFR-TIMING      | user  | Release build. 20 text captures of a 1920 × 1080 page: read the `ocr` span and `export_ms` of the `export` span from the log and the time from the clipboard write to the toast. Read a dense 5K page ten times and take `footprint <pid>` at the peak and 5 s after the last run. With the S20 copy downloading a large file, make 100 area captures and read `hotkey_to_painted_ms`. Let the app idle for 10 minutes and sample `ps -o %cpu,rss -p <pid>` every 10 s. Fill the table "Numbers for NFR-M3".                                                                                                                                                                                                                      | Text on the clipboard within 1.5 s at p95, toast within 100 ms of it. Peak at most +420 MB footprint and at most +60 MB after the 10 runs. `hotkey_to_painted_ms` at most 150 ms at p95 during the download. CPU about 0 % and at most 150 MB in total at idle.                                                                                                                                                                                                                                                                          |

## Version 0.3: manual checks for a Windows PC

Status: every row is **UNVERIFIED**. Nothing of this was run on Windows. The rows are for a person with a
Windows 10 21H2 or Windows 11 PC (x64). Start the app from PowerShell with `$env:RUST_LOG="debug"` and keep the
log open. Write the result next to a row only after running it.

| Id                      | Check                                               | Steps                                                                                                                                                                                                                                                   | Expected                                                                                                                                                                                                                                                                | Status     |
| ----------------------- | --------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------- |
| M3-OCR-WIN              | Text recognition with `Windows.Media.Ocr` (FR-M3-5) | With the English and the Turkish language pack installed, show `latin.png` and `turkish.png` from `crates/glintshot-platform/tests/fixtures/ocr/` and a skewed page of text, capture their text, and press `Esc` during a long read of a 5K page.       | The text of each picture is on the clipboard; skewed text may be read worse, write down how; `Esc` closes the overlay at once and the next text capture works within a minute.                                                                                          | UNVERIFIED |
| M3-OCR-NOPACK-WIN       | Failure without a language pack (FR-M3-11)          | Remove every language pack that Glintshot could use (or use a PC without one) and capture text. With the packs back, capture an area of more than 100 MP if the monitors allow it.                                                                      | The toast says "Text recognition isn't available. On Windows, install a language pack in Windows settings."; the large area shows "This area is too large to read"; the clipboard is unchanged; the log names the error kind and the pixel count and no text.           | UNVERIFIED |
| M3-OCR-HOTKEY-WIN       | Text hotkey and pill on a second monitor (FR-M3-13) | In Settings, Shortcuts assign a shortcut to Capture text (it has none on Windows), capture text with it, and show the pill "Reading text …" with the capture on the second monitor.                                                                     | The shortcut registers and starts a text capture; the pill is on the monitor of the capture and is sharp.                                                                                                                                                               | UNVERIFIED |
| M3-MOSAIC-OCR-WIN       | Mosaic sheets through `Windows.Media.Ocr` (FR-M3-3) | Capture the text of the six sheets `mosaic-{pixelate,blur,solid}-{16,24}.png` in `crates/glintshot-platform/tests/fixtures/ocr/`.                                                                                                                       | No character of the word `GLINTSECRET` is read from any sheet.                                                                                                                                                                                                          | UNVERIFIED |
| M3-BLUR-LOOK-WIN        | Blur under WebView2 (FR-M3-18)                      | In an editor drag a Blur at 100 % and at 150 % display scale and look for original pixels outside its box.                                                                                                                                              | No original pixel outside the box, no seam at its edge.                                                                                                                                                                                                                 | UNVERIFIED |
| M3-ARROW-WIN            | Style control at 125 % scaling (FR-M3-21)           | Open the overlay and an editor at 125 % scaling and look at the style control and the toolbar.                                                                                                                                                          | The control is complete and sharp and nothing is cut off.                                                                                                                                                                                                               | UNVERIFIED |
| M3-ABOUT-WIN            | About tab under WebView2 (FR-M3-24)                 | Open Settings, About and walk through the update states of the row `M3-ABOUT` with a server on `127.0.0.1`.                                                                                                                                             | The same texts and buttons as on the Mac; the licence list loads.                                                                                                                                                                                                       | UNVERIFIED |
| M3-LINKS-WIN            | Project links open the browser (FR-M3-25)           | Click Source code, Report a bug and Help translate, with the log open.                                                                                                                                                                                  | The default browser opens each page; `main_thread_ms` of `open_url` is at most 16; no link opens for another address.                                                                                                                                                   | UNVERIFIED |
| M3-UPDATE-WIN           | Install timing and unsaved work (FR-M3-35)          | With a downloaded update, press Restart to update with a dirty editor and with a clean one. If the installer does not start, for example because security software blocks it, write down what happens.                                                  | A dirty editor gets the unsaved-changes prompt first and Cancel installs nothing. A clean one installs and the tray reopens without windows. If the installer does not start, Glintshot ends without a message and the next start offers the version again (`E14.4-3`). | UNVERIFIED |
| M3-UPDATE-FOLDER-WIN    | App folder not writable (FR-M3-36)                  | Press Check for updates in the installed app, then run a copy of it from a folder where the user has no write right (deny Write in the Security properties of the folder) and press it again.                                                           | The installed app downloads and updates itself; the copy in the protected folder says "Glintshot can't update itself here. Download version x from the release page." and downloads nothing.                                                                            | UNVERIFIED |
| M3-UPDATE-INSTALLER-WIN | Passive install of the installer (FR-M3-39)         | Update from 0.3.0 to a test version with the installer and its `.sig` from the S20 server (a copy with its own key).                                                                                                                                    | The installer runs in passive mode without asking for administrator rights, the new version starts once and the old one is gone.                                                                                                                                        | UNVERIFIED |
| M3-INSTALLER-WIN        | Per-user installer (FR-M3-43)                       | Build or take `Glintshot_0.3.0_x64-setup.exe`, run it on a PC without WebView2 and on one with it, start Glintshot, then uninstall it from Settings, Apps. Look at the SmartScreen text and at the uninstaller.                                         | No administrator prompt; the bootstrapper downloads WebView2 when it is missing; SmartScreen shows the text of `L-UNSIGNED-WIN` for an unsigned installer; the uninstaller removes the app (`L-WIN-UNINSTALLER`).                                                       | UNVERIFIED |
| M3-WINGET-WIN           | winget files (FR-M3-47)                             | Render the manifests with `node scripts/render-packaging.mjs` and run `winget validate <folder>`.                                                                                                                                                       | `winget validate` reports no error.                                                                                                                                                                                                                                     | UNVERIFIED |
| M3-NETWORK-WIN          | Network observation (FR-M3-29)                      | With the real update key and address, watch the connections of Glintshot with `Get-NetTCPConnection` or the firewall log during one check and one download, and during 10 minutes of capture and text capture with Check for updates automatically off. | Only `github.com` and its release host for a check and a download, nothing else. Send the host list to the owner (OS-13).                                                                                                                                               | UNVERIFIED |
| M3-RELEASE-WIN          | Windows jobs of the release workflow (FR-M3-44)     | Run the `release` workflow once as a dry run and open `compile-windows` and `sign-windows`.                                                                                                                                                             | Both jobs are green and keep an unsigned installer as an artifact; nothing is published.                                                                                                                                                                                | UNVERIFIED |
| M3-SMOKE-WIN            | The WebDriver smoke job after its fix (FR-M2-37)    | Open the `windows-smoke` job of `.github/workflows/ci.yml` after a push, or run its steps on a PC with `tauri-driver` and `msedgedriver`.                                                                                                               | The script reaches the app: Settings opens, the language changes and a shortcut is recorded. Write down where it stops if it does not.                                                                                                                                  | UNVERIFIED |

## Version 0.4: manual checks on macOS

Nothing in this list has been run. Start a release build as described at the start of "All manual checks that
are still open (macOS)", with saving on (the default) and the Screen Recording permission granted. The
checks that need Accessibility access ask you to grant it yourself; Glintshot never grants it. Owner `user`
means a person at a Mac. The process of the release build is `glintshot-app`.

| Id                    | Owner | Steps                                                                                                                                                                                                                                                                                                  | Expected                                                                                                                                                                                |
| --------------------- | ----- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| M4-POLL               | user  | One display, all Glintshot windows hidden, nothing else running. Leave the Mac alone for 10 minutes and run `ps -o %cpu= -p $(pgrep -x glintshot-app)` every 30 seconds. Then copy a word in TextEdit and open the shelf with ⌘⇧V (FR 1, NFR-M4-4).                                                    | The mean is at most 0.1 % CPU. The copied word is the first card of the shelf.                                                                                                          |
| M4-MARKERS            | user  | With "Don't save items copied from password managers" switched off, copy a password in 1Password, Bitwarden, Dashlane, LastPass, KeePassXC and Keychain Access, one at a time. After each copy run `swift -e 'import AppKit; print(NSPasteboard.general.types ?? [])'` and open the shelf (FR 4).      | An app that lists `org.nspasteboard.ConcealedType`, `org.nspasteboard.TransientType` or `org.nspasteboard.AutoGeneratedType` adds no card. Write down each app that lists none of them. |
| M4-1PASSWORD          | user  | Switch "Don't save items copied from password managers" on and copy in 1Password and in the apps of the previous row, then switch it off and copy again. Add an app under Settings, Clipboard, Excluded apps and copy in it. Check whether copies from Apple Passwords set one of the markers (FR 5).  | With the switch on, none of the apps adds a card, and neither does the added app. With it off, an app that sets no marker adds a card. Write down what Apple Passwords does.            |
| M4-SHELF-HOTKEY       | user  | From TextEdit, from Safari in full screen and with the cursor on each of two displays, press ⌘⇧V, then choose Clipboard history in the tray menu. Run 30 opens 3 seconds apart with `RUST_LOG=debug` and read the `shelf_open` times from the log (FR 21, NFR-M4-1).                                   | The shelf opens on the display with the cursor, also over a full-screen app, with its cards. p95 is at most 120 ms. A taken shortcut shows the conflict message of the Shortcuts tab.   |
| M4-SHELF-DOCKS        | user  | Put the Dock at the bottom, the left and the right, and once hidden automatically (System Settings, Desktop & Dock). For each, set Settings, Clipboard, Panel position to Bottom, Top, Left and Right in turn and open the shelf. With the shelf open move the Dock to another edge (FR 22, E14.3-19). | The shelf never lies under the Dock or the menu bar and keeps its margin. Write down whether the open shelf moves when the Dock moves or stays until it is opened again.                |
| M4-PASTE-TEXTEDIT     | user  | In TextEdit copy a word, open the shelf and press Return on the first card. Grant Accessibility access to Glintshot when it asks, then press Return again. Copy formatted text and press ⇧Return (FR 27).                                                                                              | Before the grant, the word stays on the clipboard and a message says to press ⌘V. After it, Return pastes the word at the insertion point of TextEdit and ⇧Return pastes plain text.    |
| M4-PASTE-REFUSED      | user  | Paste a card into a password field of a web page, paste with Accessibility access refused, and paste after the app in front has quit (start `sleep 8; osascript -e 'tell application "TextEdit" to quit'` in a terminal, then bring TextEdit to the front and open the shelf) (FR 28).                 | Each case leaves the item on the clipboard, shows the message that says to press ⌘V and does not crash. ⌘V then pastes where you are.                                                   |
| M4-FOCUS-BACK         | user  | Open the shelf from TextEdit and close it with Esc, with a paste and by clicking an app in the Dock. After each, look at the name in the menu bar and type a letter (FR 29).                                                                                                                           | After the shelf is gone the app that was in front is in front again and gets the letter. Glintshot is never the app in the menu bar.                                                    |
| M4-PASTEBOARD-PRIVACY | user  | On a Mac whose macOS asks before an app reads the pasteboard, deny Glintshot and copy a word. In Settings, Clipboard follow the notice to the system settings (its address is `x-apple.systempreferences:com.apple.preference.security?Privacy_Pasteboard`) (FR 37).                                   | One notice in the Clipboard tab, no repeated prompt, and the link opens the pasteboard pane or, if macOS 26 has no such pane, Privacy & Security. Write down which.                     |
| M4-FILES-ACCESS       | user  | Copy files in Finder from Desktop and from Documents and open the shelf. Delete one of them and open the shelf again (R-3).                                                                                                                                                                            | One card for the files, and "Missing" after the delete. Write down whether macOS asks for access to Desktop or Documents when the card checks the file.                                 |
| M4-IDLE-8H            | user  | With 5,000 items in the history and all windows hidden, read `footprint` and `ps -o %cpu= -p $(pgrep -x glintshot-app)` once, leave the Mac on for 8 hours with the displays asleep and read both again (NFR-M4-10).                                                                                   | Memory grew by at most 10 MB and the CPU is at most 0.1 %.                                                                                                                              |
| M4-MEMORY             | user  | Release build, real clipboard, 5,000 items in the history, all windows hidden. Idle for 5 minutes, then read `footprint` (NFR-M4-5).                                                                                                                                                                   | At most 150 MB in total and at most 40 MB for the Rust core.                                                                                                                            |
| M4-COLD-START         | user  | Restart the Mac with 5,000 items in the history. Start Glintshot and read `tray_ready_ms` from the `tray_ready` line of the log. Quit and start it 9 more times (NFR-M4-6).                                                                                                                            | The median of the 10 is at most 1 s.                                                                                                                                                    |
| M4-NETWORK            | user  | During a 10-minute session of copying, searching, pasting and clearing the history, watch `nettop -m tcp` or Little Snitch (NFR-M4-12).                                                                                                                                                                | No connection of Glintshot except GitHub for an update check or download. A build without an update key shows none.                                                                     |

## Version 0.4: manual checks for a Windows PC

Status: every row is UNVERIFIED. Nothing of the clipboard history was run on Windows. The rows are for a person
with a Windows 10 21H2 or Windows 11 PC (x64). Start the app from PowerShell with `$env:RUST_LOG="debug"` and
keep the log open. Write the result next to a row only after running it. The data folder is
`%APPDATA%\app.glintshot.Glintshot` (unverified), and the history is in its `history` folder.

| Id                    | Check                                                | Steps                                                                                                                                                                                                                                       | Expected                                                                                                                                     | Status     |
| --------------------- | ---------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------- | ---------- |
| M4-CLIP-WIN           | Clipboard listener and busy clipboard (FR 1, FR 10)  | Copy text in Notepad and open the shelf. Then hold the clipboard open with the two lines of `W-CLIP-BUSY`, copy in Notepad within the 10 s and release it. With the history idle for 10 minutes, read the CPU of Glintshot in Task Manager. | The copy appears as a card. The copy during the hold gives no card and no message, and the next copy is saved. Idle CPU is at most 0.1 %.    | UNVERIFIED |
| M4-MARKERS-WIN        | Privacy formats (FR 4)                               | Copy from an app that sets `ExcludeClipboardContentFromMonitorProcessing`, `CanIncludeInClipboardHistory` with the value 0 or `Clipboard Viewer Ignore` (for example Bitwarden or KeePassXC).                                               | None of these copies adds a card. A copy without these formats does.                                                                         | UNVERIFIED |
| M4-MANAGERS-WIN       | Password managers by program name (FR 5)             | Switch "Don't save items copied from password managers" on and copy in 1Password, Bitwarden, KeePassXC and the other apps of the list on Windows, then add a program under Excluded apps.                                                   | No card for any of them with the switch on. The names of the programs match the list. Write down each program that is not matched.           | UNVERIFIED |
| M4-SHELF-WIN          | Shelf, shortcut and taskbar (FR 21, FR 22, NFR-M4-1) | Press Ctrl+Shift+V on two monitors. Put the taskbar at the bottom, top, left and right and set each Panel position in turn. Press Win+V and read the Windows history next to Glintshot.                                                     | The shelf opens on the monitor with the cursor and stays outside the taskbar. Win+V shows the Windows history and Glintshot is not affected. | UNVERIFIED |
| M4-PASTE-WIN          | Paste with Ctrl+V (FR 27)                            | Copy a word, open the shelf, press Return on the card with Notepad in front, then with Word and a browser text field.                                                                                                                       | The word is pasted at the insertion point and the shelf is gone.                                                                             | UNVERIFIED |
| M4-PASTE-ELEVATED-WIN | Paste into an elevated program (FR 28)               | Start Notepad as administrator, open the shelf and press Return on a card.                                                                                                                                                                  | The item stays on the clipboard and a message says to press Ctrl+V. Nothing crashes.                                                         | UNVERIFIED |
| M4-FILES-WIN          | Copied files (file lists)                            | Copy three files in Explorer and open the shelf. Delete one of them. Copy a folder.                                                                                                                                                         | One card for the three files with their names, "Missing" after the delete, and no file copied into the `history` folder.                     | UNVERIFIED |
| M4-ACL-WIN            | Access rights of the history folder (NFR-M4-13)      | Run `icacls "%APPDATA%\app.glintshot.Glintshot\history"` after a copy of an image.                                                                                                                                                          | Only your account, SYSTEM and Administrators have access (see `L-WIN-MODES`).                                                                | UNVERIFIED |

## Version 0.5: manual checks on macOS

Nothing in this list has been run. Start a release build as described at the start of "All manual checks that
are still open (macOS)", with its own identifier and data folder, never the installed app. A run counts only with
the display on and the session unlocked before and after it; otherwise the row stays PENDING. Owner `user` means a
person at a Mac. The rows `M5-OVERLAY-TIME` to `M5-COLD-START` are the checks behind "Numbers for NFR-M5".

| Id              | Owner | Steps                                                                                                                                                                                                                                                                                                                                                                                                | Expected                                                                                                                                                                                                                                                                                                                                                                                                                            |
| --------------- | ----- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| M5-FLASH        | user  | Follow "How to finish S29" under Spike S29 and fill its table. Then capture an area with `Done` on each display, and press ⌥⇧3 ten times as fast as you can with a native full-screen app in front, typing and clicking while it flashes. Use Copy, Save, Pin and Copy text once each. Switch on Reduce motion in System Settings, Accessibility, Display, and capture again (FR 1, FR 2, NFR-M5-3). | The flash covers exactly the captured area (the display for a full screen capture), starts as the overlay goes, its first frame is at most 50 ms after the finish and it is gone after at most 250 ms. The sound starts with it. No key or click is lost, the app in front stays in front, no picture has a white veil. Copy, Save and Pin flash too, Copy text does not. With Reduce motion there is no flash and the sound stays. |
| M5-COPY-SOUND   | user  | With the volume up, switch on "Play a sound when something is copied" in Settings, Clipboard. Copy a word in TextEdit, then the same word again. Copy in an app under Excluded apps, and with "Save clipboard history" off. Paste a card from the shelf. Finish a capture with `Done` with this switch and "Play shutter sound" both on (FR 5).                                                      | The first two copies play the Pop sound. The excluded app, the switched-off history and the paste from the shelf are silent. The capture plays the shutter sound once and no copy sound.                                                                                                                                                                                                                                            |
| M5-PREVIEW      | user  | Follow "How to finish S30" under Spike S30 and fill its table. Then in the shelf press Space on a picture and on a text card, → and ←, and Space again. Type a letter in the search and press Space. Clear the search and press Space. Tab to a button of the preview and press Space. Open a masked card and hold ⌥ (FR 18, FR 19).                                                                 | The preview opens over the item, shows the picture sharp or the text, and closes with Space and Esc. With text in the search, Space types a space. A focused button keeps its own Space. The masked card stays masked until ⌥ is held. The edge of the list does not move and the memory stays within the limit of S30.                                                                                                             |
| M5-SECTIONS     | user  | In the shelf create a section with "+", rename it, move it left and right, put three items in it with ⌘S, delete it from its menu and confirm. Create 25 names to reach the limit and one name that exists already. Do it at the bottom and the left dock (FR 25, FR 26).                                                                                                                            | The tab appears after the built-in tabs, the three items are in it, and deleting it keeps the items in All. The 21st section and the repeated name show the message under the field. Long names end in an ellipsis with the full name as the tooltip, and "+" stays visible.                                                                                                                                                        |
| M5-OVERLAY-TIME | user  | With few windows open, press the area shortcut 30 times, 3 s apart, and close each overlay with Esc. Open 100 windows, for example TextEdit documents, and do it again. Read `hotkey_to_painted_ms` on the `overlay_painted` lines of the log (NFR-M5-1).                                                                                                                                            | p95 at most 150 ms in both runs.                                                                                                                                                                                                                                                                                                                                                                                                    |
| M5-FINISH-TIME  | user  | Capture an area of 1920 × 1080 pixels with `Done` 30 times with the shutter animation and sound on and 30 times with both off. Read `export_ms` and the `main_thread` lines with `op="clipboard_write"` and add 23 ms for the PNG (NFR-M5-2). What flash and sound add is `shutter()` in the table of Spike S29.                                                                                     | p95 of the sum at most 200 ms. `shutter()` at most 2 ms.                                                                                                                                                                                                                                                                                                                                                                            |
| M5-SHELF-TIME   | user  | With 5,000 items, 20 sections and 100 items in the queue, open and close the shelf 30 times, 3 s apart. Read `shelf_open_ms` from the log and note the first open apart (NFR-M5-4).                                                                                                                                                                                                                  | p95 at most 120 ms over the 30 opens, the first one named apart.                                                                                                                                                                                                                                                                                                                                                                    |
| M5-PREVIEW-TIME | user  | Copy 20 full-screen screenshots of 3024 × 1964. Record the screen at 60 frames a second with the key presses visible. In the shelf press Space 30 times to open the preview and → 30 times with it open. Count the frames from the key to the sharp picture, for each key (NFR-M5-5).                                                                                                                | At most 12 frames in at least 29 of 30 presses, for each key.                                                                                                                                                                                                                                                                                                                                                                       |
| M5-READING      | user  | With 5,000 items, copy 20 full-screen screenshots and hide all windows. While they are read, run `pgrep -f -- --read-text` every second. Press the area shortcut during a read. 60 s after the last read, read `footprint` of the app and its WebKit processes, and the CPU over the next 60 s (NFR-M5-7, NFR-M5-8).                                                                                 | A reader process runs at most half of the time and none is left 100 ms after the area shortcut. Total at most 150 MB, the app alone at most 40 MB, CPU at most 0.1 %.                                                                                                                                                                                                                                                               |
| M5-IDLE-8H      | user  | With 5,000 items and all windows hidden, read `footprint` and the processor time (`ps -o time=`) of the app and its WebKit processes, leave the Mac on for 8 hours and read both again (NFR-M5-9).                                                                                                                                                                                                   | At most 10 MB more and at most 0.1 % CPU.                                                                                                                                                                                                                                                                                                                                                                                           |
| M5-NETWORK      | user  | With "Check for updates automatically" off, use the history, the preview, the queue and the reading of pictures for 10 minutes and watch `nettop -m tcp` (NFR-M5-11).                                                                                                                                                                                                                                | No connection of Glintshot or of its reader process.                                                                                                                                                                                                                                                                                                                                                                                |
| M5-COLD-START   | user  | Restart the Mac with a history of version 0.4 that holds 5,000 items. Start the app 10 times; the first start moves the history to the new version. Read `tray_ready_ms` on the `tray_ready` line (NFR-M5-12).                                                                                                                                                                                       | At most 1 s each time.                                                                                                                                                                                                                                                                                                                                                                                                              |
| M5-PASTE-NEXT   | user  | In Settings, Shortcuts assign ⌥⌘V to "Paste next from queue" (it has none). Copy the words one, two and three, open the shelf and press ⌘K on each, close it. Open TextEdit, grant Accessibility access when asked, and press ⌥⌘V three times, keeping ⌥ held between the presses. Queue three more words and use the tray row "Paste next from queue" and "Paste next" in the chip menu (FR 28).    | Each press pastes the next word at the insertion point of TextEdit in the order queued, as the word itself and not as a key combination of ⌥. The count in the tray row and the chip goes down and the row is gone at 0. The tray row and the chip menu paste into TextEdit too; write down where they paste if they do not.                                                                                                        |
| M5-VOICEOVER    | user  | Switch VoiceOver on with ⌘F5. Open the Thickness slider in the capture toolbar, in the editor and in Settings, Editor. In the shelf move over cards, open the preview, press → in it, add a card to the queue with ⌘K, create a section and enter a taken name (FR 32).                                                                                                                              | VoiceOver says the name, role and value of each new control: the slider reads "Thickness" and its value in pt, the preview is a region named by kind and app, the position "3 of 120", the state of the picture text, the queue chip "Paste queue, 3 items" and the message under the section field are read, and each control shows a visible focus.                                                                               |

## Version 0.5: manual checks for a Windows PC

Status: every row is UNVERIFIED. The code was only type checked for Windows, and its decisions are tested with
fixtures on the Mac. The rows are for a person with a Windows 10 21H2 or Windows 11 PC (x64). Start the app from
PowerShell with `$env:RUST_LOG="debug"` and keep the log open. "Capture" means `Ctrl+Shift+D`. Write the result next to
a row only after running it.

| Id                | Check                                           | Steps                                                                                                                                                                                                                                                                                                                           | Expected                                                                                                                                                                                                                                                                     | Status     |
| ----------------- | ----------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------- |
| M5-FLASH-WIN      | Shutter flash (FR 1 to FR 4)                    | Capture an area with `Done` on two monitors with different scales. Type in Notepad and click through a flash of a full-screen capture. Capture ten times quickly. Switch off Animation effects in Settings, Accessibility, Visual effects and capture again.                                                                    | The flash covers exactly the area. No key and no click is lost. No picture has a white veil. Without animation effects there is no flash and the sound stays.                                                                                                                | UNVERIFIED |
| M5-SOUND-WIN      | Shutter and copy sound (FR 4, FR 5)             | Switch on "Play shutter sound" and capture, then switch on "Play a sound when something is copied" and copy a word in Notepad, the same word again, and a word in an app under Excluded apps. Repeat with the sound scheme "No Sounds".                                                                                         | The shutter sound starts with the flash, not after the copy. The first two copies play a sound, the excluded app does not. With "No Sounds" everything is silent. Write down which sound plays.                                                                              | UNVERIFIED |
| M5-OCR-CHILD-WIN  | Reading the text of pictures (FR 22 to FR 24)   | With the English and the Turkish language pack installed, copy three screenshots with text, one of them with `İstanbul`, and look at Task Manager while they are read. Search for `istanbul`. End the reading process in Task Manager during a read. Press Capture during a read. Remove the language packs and copy a picture. | Search finds the words. One reading process runs at a time, no console window shows, and none is left shortly after the capture starts. The ended read leaves that picture with "Text could not be read" and the app keeps running. Without a pack the picture stays unread. | UNVERIFIED |
| M5-KEYBOARD-WIN   | Start a capture with the keyboard (FR 6, FR 10) | Press Capture and use only the keyboard: arrows, Shift+arrows, Alt+arrows, Space twice, then again with Tab and Shift+Tab through the windows and Enter, and Esc after each step. Then click a window and drag an area with the mouse.                                                                                          | The crosshair moves 10 px, 100 px with Shift and 1 px with Alt. Space sets the first and then the second corner, Tab walks the windows from the front, Enter takes the highlighted one, Esc steps back. Write down what Alt+arrows does on this PC.                          | UNVERIFIED |
| M5-PASTE-NEXT-WIN | Paste next from the queue (FR 28)               | In Settings, Shortcuts assign a shortcut with Alt, for example `Ctrl+Alt+F9`, to "Paste next from queue". Queue three words with `Ctrl+K`, close the shelf, open Notepad and press the shortcut three times with Alt held. Then use the tray row and the chip menu. Start Notepad as administrator and press the shortcut.      | Each press pastes the next word into Notepad in order, and Alt does not change the key. The tray row and the chip menu paste into the app in front or only copy; write down which. In the elevated Notepad the item stays on the clipboard and a message says so.            | UNVERIFIED |
| M5-SHELF-WIN      | Preview, sections and queue (FR 18 to FR 27)    | Press `Ctrl+Shift+V`. With the taskbar at the bottom, top, left and right press Space on a picture, then → and Esc. Press `Ctrl+E` on a screenshot. Create a section and put an item in it with `Ctrl+S`. Add items with `Ctrl+K`. Open the shelf with 5,000 items, 20 sections and a queue of 100.                             | The preview grows the window inward without a jump of the docked edge and stays outside the taskbar. The editor opens with the picture. The section and the queue work as on the Mac. Write down the time from the shortcut to the shelf.                                    | UNVERIFIED |
