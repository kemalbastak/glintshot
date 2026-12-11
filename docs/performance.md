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

Status: **pass (build part)**; the call from a real overlay webview follows with task 11.
Decision rule (technical design, Spikes): glob rejected → drop `overlay.json` and add the overlay
capability at runtime per label with `Manager::add_capability`. The glob is accepted, so
`src-tauri/capabilities/overlay.json` keeps `"windows": ["overlay-*"]` and no fallback is applied.

Method (2026-12-12, tauri 2.13.0, tauri-build 2.8.0): `build.rs` calls
`tauri_build::try_build` with `AppManifest::new().commands(&COMMANDS)` for the 21 commands, and
`tauri.conf.json` enables the four capability files through `app.security.capabilities`.

| Check                                                                                                | Result                                                                                         |
| ---------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------- |
| `cargo build` with the four capability files                                                         | accepted; every listed permission resolves                                                     |
| `src-tauri/gen/schemas/acl-manifests.json` › `__app-acl__`                                           | 42 identifiers: `allow-<command-with-dashes>` and `deny-<command-with-dashes>` per command     |
| `src-tauri/gen/schemas/capabilities.json` › `overlay.windows`                                        | `["overlay-*"]`                                                                                |
| Runtime authority from `generate_context!(test = true)` under the mock runtime (`tests/commands.rs`) | `overlay-1` and `overlay-2` reach exactly the overlay commands; an unlisted label reaches none |
