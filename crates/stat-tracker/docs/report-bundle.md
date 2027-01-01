# Tracker issue report bundles

This document is the contract. The tracker app, the API, and the site all build against it.

Revision 2 (2026-10-11) adds in-app sending with the tracker's sync token (section 8), the `crash` and `performance` categories with log-only bundles (sections 2 and 7), an optional `system` object (section 2), and `bundle_version` 2. It also fixes four places where revision 1 and the validator in `crates/types/src/stat_report.rs` disagreed (`team_size: null`, extra crop paths, the reports-off status codes, and the matcher id example). The server endpoints (#189) and the My reports pages (#192) are on main. The app's Report button builds against this revision.

Revision 3 (2026-10-12) adds `crops/outcome.png` and the first scoreboard allowlist. Revision 4 (2026-10-12) blanks the scoreboard with geometry measured on each board instead of fixed columns, and reads chat from the full frame (section 4). Revision 5 (2026-10-12, blank table 10) copies a portrait only when it matches the same row on an earlier capture of the game, and keeps portraits only at the 1440p and 1080p scales (section 4). Revision 6 (2026-10-13, blank table 11) keeps no portrait: every portrait cell is filled (section 4). Revision 7 (2026-10-13) adds two optional keys to `system`, `ocr` and `ocr_blocked_calls` (section 2). Blank table 12 (2026-10-15) also blanks 5v5 boards (section 4); 6v6 output is unchanged. Blank table 13 (2026-11-17) changes the name-column fallback: it keeps only the light grey pixels of a row right of the name column, on one flat colour, so nameplates behind the see-through 5v5 board are not kept. Blank table 14 (2026-11-17) also fills every portrait cell on the fallback. Blank table 15 (2026-11-17) keeps light pixels only inside the six digit cells of a row; the perk icons, light text drawn over the row outside those cells (such as a perk tooltip), and the strip past the MIT cell are filled (section 4).

Revision 8 (2026-11-13) adds the opt-in rank crops `crops/rank.png` and `crops/rank_banner.png` with screen class `rank_update`, and a per-file cap of 2 MiB on each (sections 2, 3, 4, 7, 8, and 9). `bundle_version` stays 2, so a tracker cannot tell a site from before revision 8, and such a site answers 400 `crop path is not allowed` to the whole report. The site ships revision 8 first; no tracker sends rank crops until it has. Old trackers on the new site are unaffected, because they send no rank crop.

Revision 9 (2027-01-01) sends less. `crops/rank.png` shows only the role line, the emblem with its tier, and the progress bar, and the rest is filled; `rank_banner.png` is not written any more (section 3). The log no longer names other programs' windows (section 6). `reason.text` is scrubbed before it is cut, and the preview says when its end was cut off (section 7). The zip format does not change.

The desktop GUI is `scuffed-stat-tracker-ui` (the binary is still `stat-tracker-gui`). The daemon is `scuffed-stat-tracker`. Blanking, the zip, and the preview live on the member's PC, in that app, before anything is saved or uploaded.

## 1. Purpose

A member sends a report so we can fix a tracker problem. A game report contains a scrubbed log and debug crops from one game. A crash or performance report contains a scrubbed log and the `system` object, and no crops (section 7).

Consent is recorded in the manifest, in the `consent` object. Sending the report records consent to use it for the fix. Training is a separate flag in that same object. The training box is off by default, so `training` is false unless the member ticks it. A report recorded with `training` false is deleted after 30 days. A report recorded with `training` true may be kept for training until the member deletes it or withdraws that consent.

The flags are independent. The training flag does not change which files are in the zip. Leaving it off does not block the fix. The member can send a report with training left off, and can still include or exclude their own name and wrong glyphs under section 5. Those boxes are also off by default, and their flags are recorded in the same `consent` object.

## 2. Bundle

One report is one zip file. The zip has this layout and nothing else:

```text
manifest.json
log.txt
crops/*.png
```

Paths inside the zip use forward slashes. There is no absolute path, no home directory, and no player name in any path. The zip has no extra directory entries, no hidden OS files, and no file whose name ends in `.jpg` or `.jpeg`.

Every zip entry uses the fixed date 1980-01-01 00:00:00. That is the earliest time a zip entry can store, so the member's clock is not in the file. Entries have no comment and no extra fields. There is no Unix owner field, no extra timestamp, and nothing else beside the path, that fixed date, and the file bytes.

`manifest.json` is UTF-8 JSON with no byte order mark. `log.txt` is UTF-8. Every image is a PNG crop that already went through blanking, except the optional own-name crop and the optional glyph crops, which are cut under section 5 before the frame is blanked.

The app builds the zip in a temp directory, then reads that same zip back for the preview. Save report copies that zip. It does not build a second one with different settings.

### Manifest fields

`bundle_version` is the integer `2`. A reader accepts `1` and `2` and rejects any other version. Version 1 is revision 1 of this document: it has no `system` object and no `crash` or `performance` category. A version 1 manifest that carries either is invalid. The app writes `2`.

`app_version` is the tracker version string of the build that made the zip, from 1 to 32 characters.

`recognizers` has two ids:

- `matcher` is the `RECOGNIZER_ID` constant compiled into that build (`crates/stat-tracker-core/src/model.rs`, re-exported as `shadow::digits::RECOGNIZER_ID`). On 2026-10-11 that constant is `cv-v5`. When the constant changes, the field reports the new id. It is not a second copy that someone updates by hand, and the server does not require a particular id.
- `ocr` is the string `ocr-v1`. That is the Tesseract read the tracker already stores.

`resolution` is the capture size in pixels, `width` and `height`, both positive integers. It is the full frame, not the 16:9 playfield inside it.

`ui_scale` is either `null` or a positive number up to 200. The unit is the game UI scale where 100 is the default. The tracker does not detect this today. If the member leaves it blank, the value is `null`. The app does not guess.

`reason` is the member's category plus free text:

- `category` is one of `wrong_stats`, `wrong_hero`, `wrong_map`, `wrong_mode`, `wrong_result`, `missed_game`, `crash`, `performance`, `other`. `crash` and `performance` are not about one game. They need `bundle_version` 2.
- `text` is a string of 0 to 500 characters. It may be empty. Before it is written into the manifest, it is scrubbed with the same rules as the log, and only then cut to 500 characters. The free-text box tells the member not to type other players' names (section 7).

`session_id` is the local session id, 1 to 64 characters. If the game has none, the value is `none`. A `crash` or `performance` report uses `none`.

`game` holds the match context:

- `map`, `mode`, and `result` are strings or `null`.
- `team_size` is `5`, `6`, or `null`. `null` means the app could not tell 5v5 from 6v6; such a board writes no scoreboard (section 4), so `null` shows up on a `missed_game` report without a kit. A board with any other team size writes no scoreboard either: its reads are kept with `team_size: null` and the tracker logs the size, so `null` can also show up on a game report that has reads and no scoreboard (before 0.7.0 such a board left no kit). Revision 1's validator took only 5 or 6, so a `null` was a 400. The validator accepts `null` from revision 2 on, for both bundle versions.
- In a `crash` or `performance` report, `game` is `null`. An `other` report (bundle version 2) may also have `game: null`; it is then a log-only report and follows the same rules as `crash` and `performance` (this section and section 7). An `other` report with a game follows the game report rules. `reads` keeps its usual shape: all nine keys, each an object with `value`, `confidence`, and `ocr_v1` set to `null` and `suspect` set to `true` (a null value is always suspect, as below). A read is never JSON `null` as a whole.
- `captured_at` is the frame time in UTC, RFC 3339, such as `2026-10-09T12:00:00Z`. For a game report, the log window in section 6 is measured from the session around this time. Crash and performance reports have no `game` object; their window follows section 6.

`reads` is one object per field. The keys come from the `suspect_fields` names map. The map is fixed:

| Key | Meaning | Column label in the tracker today |
| --- | --- | --- |
| `mode` | Game mode | |
| `result` | Win, loss, or draw | |
| `hero` | Hero | |
| `e` | Eliminations | E |
| `a` | Assists | A |
| `d` | Deaths | D |
| `dmg` | Damage | DMG |
| `h` | Healing | H |
| `mit` | Mitigation | MIT |

Healing uses the key `h`. There is no `hlg` key. Every bundle has all nine keys. A missing read is still present, with null values, so the shape does not change between reports.

Each read has:

- `value`: the primary read, as a string, or `null`. Numbers are decimal strings such as `"1204"`, not JSON numbers, so hero names and stats share one type.
- `confidence`: a number from 0 to 1, or `null`.
- `suspect`: `true` or `false`.
- `ocr_v1`: the read before the capture gate, as a string. Under `reader` `ocr-v1` that is the Tesseract value. Under `reader` `new` the six stats have no Tesseract value and the field holds the digit read instead (see below). For `mode`, `result`, and `hero` it is `null` when the field was not read. For the stats it is never `null`.

For `e`, `a`, `d`, `dmg`, `h`, and `mit`, `value` is the stat the tracker stored for the capture, and is never `null`. That is the matcher's (`RECOGNIZER_ID`) read when it ran; when it did not run, it is the value the capture gate kept, which can be an earlier capture's value that the gate held instead of this capture's read (a lower read, or a jump too fast to be real). What `ocr_v1` holds for a stat depends on the reader that took the capture:

- `reader` `ocr-v1`: the Tesseract read of the same capture, before the capture gate or the matcher changed it. The tracker stores stats as whole numbers, so a stat Tesseract did not read is `"0"`, never `null`.
- `reader` `new` (tracker 0.5.0-alpha.7 and later): Tesseract does not read the stat cells at all, so there is no Tesseract value. The field name stays, and it holds the matcher's own read of the cell before the capture gate. For a cell the matcher did not vouch for (suspect, or no number) it repeats `value`, the number the gate kept. It is therefore not a second opinion: where the gate held nothing, `ocr_v1` equals `value`, and agreement between the two says nothing about the reader. Anyone comparing readers, or building training data from reports, has to leave these reads out or treat them as matcher reads. `system.reader` in the manifest says which case a report is (`new`), together with `app_version`; it is the setting when the report was built. The kit the tracker keeps per capture (`reads.json`, not part of the bundle) also records `recognizer`, which is the matcher id (`cv-v5`) for a capture whose stats are the matcher's.

A capture is stored, and so has a kit, only when the game has a number for every stat (under `reader` `new` a game has no stored row until each stat has had a sure read). Under `reader` `new`, `confidence` is the digit reader's own confidence for that cell, from 0 to 1. It is `null` when the plausibility gate replaced the read (the stored `value` is not the read), when the reader did not attempt the cell, and for every read under `reader` `ocr-v1` (Tesseract gives none). `suspect` is `true` when the tracker flags the cell (for the matcher `cv-v5` that includes confidence below 0.35), or when `value` and `ocr_v1` differ, which includes a gate-held value and a stat Tesseract did not read when the stored value is not 0.

For `mode`, `result`, and `hero`, under `reader` `ocr-v1` the matcher does not read the field: `value` and `ocr_v1` are the Tesseract read (the same string twice when it exists). Under `reader` `new` the hero is the hero-icon read and the result comes from the result-word evidence, with no Tesseract value behind them; `ocr_v1` then holds the capture path's own value from before that read was merged, not a Tesseract string. Under `reader` `new`, `confidence` is the reader's confidence from 0 to 1: the board read for `mode`, the own row's hero-icon read for `hero` (`null` when the own row is not known), and the result-word evidence for `result`. Under `reader` `ocr-v1` it is `null`. The kit is written at Tab time, usually before the result screen, so its `result` is often `unknown`. When the report is built and the kit's result is unknown, `value` (and `game.result`) take the result the tracker stored when the game closed, `confidence` is `null`, `suspect` is `false`, and `ocr_v1` keeps the Tab-time read. A known kit result is never replaced. `suspect` is `true` when the tracker would not trust that read, or when the value is `null`.

With `system.ocr` `off` (tracker 0.5.0-alpha.7 and later) the tracker made no Tesseract read of any field. Off implies `reader` `new`, and `ocr_v1` holds what it holds under `reader` `new`, as described above: for the six stats the matcher's own read of the cell before the capture gate, or `value` again for a cell the matcher did not vouch for; for `mode`, `result`, and `hero` the capture path's own value from before that read was merged, or `null` when it had none. No string in such a report is a Tesseract read, so `ocr_v1` is never a second reader there. `system.reader` is `new` in every report with `system.ocr` `off`.

`system` is optional and only allowed in `bundle_version` 2. The app includes it on every report it writes. It describes the tracker setup, not the person. Every key except `ocr` and `ocr_blocked_calls` is required when the object is present, and unknown keys are invalid:

| Key | Type | Example |
| --- | --- | --- |
| `session_type` | `x11`, `wayland`, or `unknown` | `x11` |
| `capture_backend` | `x11`, `wayshot`, `portal`, or `none` | `x11` |
| `cpu_threads` | positive integer, the machine's available parallelism | `16` |
| `ocr_threads` | positive integer, the OCR worker count in use | `4` |
| `reader` | `ocr-v1` or `new` | `new` |
| `ocr` | optional: `on` or `off`, whether classic OCR (Tesseract) ran | `off` |
| `ocr_blocked_calls` | optional, only with `ocr` `off`: object, call site to count of OCR calls stopped there | `{ "main.rs:3966 recognize_scoreboard_cells_pre_cropped": 4 }` |
| `shadow_recognizer` | boolean, the Extra number reader setting | `false` |
| `update_channel` | `stable` or `prerelease` | `prerelease` |
| `daemon_running` | boolean, whether the daemon answered when the report was built | `true` |
| `last_exit` | `clean`, `crashed`, or `unknown` | `crashed` |

`ocr` and `ocr_blocked_calls` are the two keys that may be left out. Neither may be `null`. A manifest without `ocr` means `on`: that is every tracker from before the OCR on/off switch, and those manifests validate as before.

`ocr_blocked_calls` is allowed only when `ocr` is `off`; with `ocr` `on` or left out it is a 400, an empty object too. It has at most 64 entries. A value is an integer from 0 to 4294967295. A key is a place in the tracker's source and has this shape, at most 96 bytes in all:

- `<path>.rs:<line>`, optionally followed by one space and the function that was called there. Example: `detect/match_end.rs:1133 recognize_prepared`.
- `<path>` is relative to the tracker's source folder: segments of `a-z`, `0-9` and `_`, joined by `/`. No leading `/`, no `..`, no `~`, no drive letter, no `-`.
- `<line>` is 1 to 6 digits and does not start with `0`.
- The function is identifiers (`A-Z`, `a-z`, `0-9`, `_`, not starting with a digit) joined by `::`.

Anything else is a 400. The shape keeps an absolute path, a sentence and most names out; it cannot tell a folder name from a user name (`soot/main.rs:1` has the shape). That a key is a source location and never text read from a screen is the tracker's side of the contract:

- The tracker builds a key from the place in its own source that made the call, and cuts everything up to and including `crates/stat-tracker/src/` from the file. A place that is not below that folder is sent as `other.rs:1` and the function, never with its path. Places that share a key are sent as one entry, their counts added.
- It sends the 64 sites with the largest counts and leaves the rest out.
- It leaves out a key that does not have the shape or is over 96 bytes, so one key cannot make the whole report a 400.
- It sends a count above 4294967295 as 4294967295.

The server checks nothing between the counts and the rest of the report.

`last_exit` comes from the crash marker in section 7. There is no hostname, user name, GPU serial, path on the member's machine, or display name in `system` (the keys of `ocr_blocked_calls` are places in the tracker's source), and the app does not add one.

`corrections` is the member's edits, if any. Keys are a subset of the nine names above. Values are strings of 1 to 64 characters. An empty object means the member changed nothing. A correction does not replace the original read. The original stays in `reads`.

`consent` has three booleans:

- `training`: off unless the member ticked the training box.
- `own_name_included`: off unless the member ticked "include my own name".
- `glyphs_included`: off unless the member ticked the wrong-glyph box.

`files` lists every file in the zip except `manifest.json`. Each entry has:

- `path`: a relative path with forward slashes, no `..`, and no leading slash.
- `sha256`: 64 lowercase hex characters, the SHA-256 of the uncompressed file bytes.
- `bytes`: the uncompressed size, a positive integer.
- `role`: `log`, `crop`, `own_name`, or `glyph`.
- `screen_class`: the screen class from section 4 for a `crop`, otherwise `null`. `crops/outcome.png` has class `outcome`, and no other path has class `outcome`. `crops/rank.png` and `crops/rank_banner.png` have class `rank_update`, and no other path has class `rank_update`.

There is exactly one `log` entry, and its path is `log.txt`. A log-only report (`crash`, `performance`, or `other` with `game: null`) has no `crop`, `own_name`, or `glyph` entry, and its consent `own_name_included` and `glyphs_included` are `false`. A `glyph` or `own_name` entry exists only when the matching consent flag is `true`. A glyph path is `crops/glyph-<id>.png`. `<id>` is 8 lowercase hex characters from the operating system's cryptographic random source, unique inside the zip. It is not a counter, not a place in a name, and not shared by glyphs that came from the same name. The `files` array lists glyph entries in the shuffled order from section 5, and it is not sorted again by id, hash, or name. The own-name paths are `crops/own-name.png` and, only when the HUD plate is also included, `crops/own-name-hud.png`. Every other image is role `crop` and lives under `crops/`.

`debug/mapcrops/` is local only. Those files are never listed in `files`, and the zip does not contain them. If a manifest lists a path under `debug/mapcrops/`, the server responds 400 with `file missing` and stores nothing.

A glyph entry has the file fields above, with `role` set to `glyph` and `screen_class` set to `null`. The only per-letter labels on that entry are:

- `id`: the same random id as in the filename.
- `reader_guess`: one character, what the reader produced for that glyph.
- `confidence`: a number from 0 to 1.
- `correct_char`: one character, present only when the member knows the right letter. Omit the key when they do not.

No other letter field is allowed. There is no name, no name group, no index, and no position.

```json
{
  "path": "crops/glyph-a1b2c3d4.png",
  "sha256": "2222222222222222222222222222222222222222222222222222222222222222",
  "bytes": 800,
  "role": "glyph",
  "screen_class": null,
  "id": "a1b2c3d4",
  "reader_guess": "O",
  "confidence": 0.31,
  "correct_char": "0"
}
```

Leave `correct_char` out of the object when the member does not know the letter. The hash above is only the right width.

The manifest does not list a hash of itself. Unknown keys are invalid. A repeated key in one object is invalid. The schema test rejects both. The API responds 400 (section 8). It does not keep the last copy of a repeated key.

### Example

Hashes below are the right width and are not digests of a real file. `app_version` `0.0.0` stands in for the running build.

```json
{
  "bundle_version": 2,
  "app_version": "0.0.0",
  "recognizers": {
    "matcher": "cv-v5",
    "ocr": "ocr-v1"
  },
  "resolution": { "width": 2560, "height": 1440 },
  "ui_scale": null,
  "reason": { "category": "wrong_stats", "text": "elims looked high" },
  "system": {
    "session_type": "x11",
    "capture_backend": "x11",
    "cpu_threads": 16,
    "ocr_threads": 4,
    "reader": "new",
    "shadow_recognizer": false,
    "update_channel": "prerelease",
    "daemon_running": true,
    "last_exit": "clean"
  },
  "session_id": "sess-example",
  "game": {
    "map": "Busan",
    "mode": "Control",
    "result": "Defeat",
    "team_size": 6,
    "captured_at": "2026-10-09T12:00:00Z"
  },
  "reads": {
    "mode": { "value": "Control", "confidence": 0.97, "suspect": false, "ocr_v1": "Control" },
    "result": { "value": "Defeat", "confidence": null, "suspect": false, "ocr_v1": "unknown" },
    "hero": { "value": "Ana", "confidence": 0.95, "suspect": false, "ocr_v1": "Ana" },
    "e": { "value": "21", "confidence": 0.22, "suspect": true, "ocr_v1": "20" },
    "a": { "value": "8", "confidence": 0.9, "suspect": false, "ocr_v1": "8" },
    "d": { "value": "4", "confidence": 0.88, "suspect": false, "ocr_v1": "4" },
    "dmg": { "value": "8432", "confidence": 0.8, "suspect": false, "ocr_v1": "8432" },
    "h": { "value": "2100", "confidence": 0.77, "suspect": false, "ocr_v1": "2100" },
    "mit": { "value": "0", "confidence": 0.7, "suspect": false, "ocr_v1": "0" }
  },
  "corrections": { "e": "20" },
  "consent": {
    "training": false,
    "own_name_included": false,
    "glyphs_included": false
  },
  "files": [
    {
      "path": "log.txt",
      "sha256": "0000000000000000000000000000000000000000000000000000000000000000",
      "bytes": 24,
      "role": "log",
      "screen_class": null
    },
    {
      "path": "crops/scoreboard.png",
      "sha256": "1111111111111111111111111111111111111111111111111111111111111111",
      "bytes": 1000,
      "role": "crop",
      "screen_class": "scoreboard"
    }
  ]
}
```

## 3. Crops

Every image in the zip is a lossless PNG at native resolution. Native means one capture pixel becomes one image pixel. A crop may be smaller than the frame because it is a rectangle cut from the frame. It is not scaled down, and it is not scaled up. The app never writes JPEG. The app never recompresses a crop as JPEG and renames it.

Colour type is 8-bit truecolour RGB, or 8-bit RGBA when a glyph crop needs a mask. Interlace is off. All metadata is stripped. The only chunks allowed are `IHDR`, `IDAT`, `IEND`, and `PLTE` when a palette image cannot be avoided. The app should write RGB or RGBA and not a palette. Text chunks, EXIF, time chunks, colour profiles, and physical-pixel chunks are removed. The PNG magic bytes are `89 50 4E 47 0D 0A 1A 0A`.

The main scoreboard image is `crops/scoreboard.png`: the scoreboard rectangle of the frame, blanked by the allowlist in section 4. The rectangle is cut in memory and blanked before anything is written. The app may also include `crops/frame.png`, the full blanked frame, when the zip still fits the size cap in section 8. If the full frame would make the zip too big, the app leaves it out and says so in the preview. It does not shrink the frame to fit. On a scoreboard frame, `crops/frame.png` fills every pixel outside the scoreboard rectangle with the solid colour. That covers side panels and the part of the chat band (x 0 to 340, y 620 to 855 of the playfield) that falls outside the rectangle. Inside the rectangle, `crops/frame.png` uses the same allowlist as `crops/scoreboard.png` (section 4): only the kept portrait and digit cells show, and everything else inside the rectangle is filled. The app in this revision does not write `crops/frame.png`; the only pictures in the report kit are `scoreboard.png`, `outcome.png`, and `rank.png`. Revision 1 also allowed extra 1:1 crops of suspect digit cells. The validator only accepts `crops/scoreboard.png` and `crops/frame.png` for role `crop`, so those extra crops were a 400. Revision 2 drops them. A later change adds `crops/outcome.png`, and revision 8 adds the opt-in rank crops `crops/rank.png` and `crops/rank_banner.png` (below), so a `crop` path is exactly one of those five. The outcome crop is the competitive rank screen's result word box, x 10/1000, y 145/1000, width 240/1000, height 80/1000 of the playfield (the box `read_rank_screen_result` reads). It holds only the result word (Victory, Defeat, or Draw). Like every crop, it is cut from the blanked frame. On a rank screen frame, the `outcome` class fills only `overlay_top`, `overlay_bottom`, and the bands outside the playfield, and none of them reaches this box, so blanking does not paint it. It is cut only from a frame on which the rank screen detector (`OutcomeSource::RankScreen`) fired, from those same pixels, after that box held still across ticks (the detector's stability check), and only when the scoreboard detector (the capture preflight) did not accept that same frame: the preflight answers "not a scoreboard" and the row scan does not look like a scoreboard. The rank word match is loose (a title such as QUICKDRAW contains DRAW), so a Tab-held scoreboard can fire the rank screen detector. It is never cut from a frame on which only the accolade result word or the end title fired, and never from a different frame than the one that read the word. On other screens the same box is not name-free: on a scoreboard frame it holds the member's hero portrait, rank badge, and title, with their name a few pixels to the right. The accolade screen is excluded because the member's own name sits just below its word box. End title and scoreboard-header outcomes write no outcome crop. (The colour banner gave outcomes until 0.5.0-rc.9 and wrote no crop either.) A later revision can add a cell-crop path with its own validator change.

The rank crops are opt-in, through the "Include rank screen" switch (section 7). That choice is not in the manifest: there is no consent key for it, and the files in `files` are its only record. The server still accepts `crops/rank.png` and `crops/rank_banner.png` as role `crop` with screen class `rank_update`; that class is valid only on those two paths, and those paths carry only that class. This app sends `crops/rank.png` only. `crops/rank_banner.png`, the mode banner top right, is never sent, because voice overlays on the rank screen can show other people's names. Since revision 9 the tracker does not write it either, and it deletes the ones older versions kept when it starts.

`crops/rank.png` has the size of the rank update screen as the rank reader reads it, x 210/1000, y 83/1000, width 744/1000, height 827/1000 of the playfield (x 210 to 954, y 83 to 910). It is an allowlist. It shows only three parts, the same ones the rank training crops use, and every other pixel is the blank fill:

| Part | x0 | y0 | x1 | y1 | Shown when |
| --- | --- | --- | --- | --- | --- |
| Emblem, tier word, and division | 1070 | 340 | 1490 | 1020 | always |
| Role line | 1060 | 236 | 1500 | 326 | the reader finds its role icon, which it looks for only at 1920x1080 and 2560x1440; other ink there can be an overlay |
| Progress bar, its labels and tags | 540 | 1048 | 2040 | 1232 | the screen is 16:9 and no chat shows on a line beside the bar (`report::blank::chat_in_rows`) |

The edges are pixels of a 2560x1440 playfield, half-open. The chat box, the hero column with its hero names and SR digits, the mode banner, and the voice overlay list under it lie outside the three parts. Text that another program draws right over one of them can still show. The parts are checked on the full frame and the rest is filled before the kit is written (`src/report/rank_privacy.rs`). A `rank.png` that an older version stored shows more, and nothing says whether chat was on that screen, so a report sends only its tier part.

`crops/rank.png` is cut from the blanked frame (section 4), from the same frame as `crops/outcome.png`, and only under the same guard as `crops/outcome.png`: the rank screen detector fired on that frame, the result word box held still across ticks, and the scoreboard detector did not accept that frame. A frame that may not give `crops/outcome.png` gives no rank crop either.

`crops/rank.png` is the one exception to the native resolution rule above. It is scaled down so its longest side is at most 1280 pixels, aspect kept, when the cut is bigger than that. No other image in the zip is scaled. Apart from that, it follows the PNG rules above.

Each rank crop is at most `RANK_CROP_MAX_BYTES`, 2 MiB (`2 * 1024 * 1024` bytes), as declared in the manifest. That cap is a budget, not a measured size: nothing promises a rank crop fits under it, and both at the cap use 4 MiB of the 10 MiB bundle cap. A rank crop over 2 MiB, or one that would push the bundle over 10 MiB, is left out, and the preview says so. The rest of the report is still built; the app does not shrink a rank crop further to fit. The server checks each file's real size and sha256 against the manifest (section 8), so the declared size is the real size.

The scoreboard rectangle, the outcome box, and the rank crop are blanked in memory before they are written, and the scoreboard blanker reads chat from the rest of the frame. The only images cut from the unblanked frame are the own-name crop and the glyph crops, and only when their boxes are ticked.

Unblanked frames stay in memory while those crops are cut. If an unblanked frame has to be a file, that file is readable and writable by the owner only. The app deletes it when the zip is sealed, when the preview closes, and again at the next start if a crash left it behind. It is not written to the download directory or left in the data directory.

## 4. Blanking

Blanking runs on the member's PC, before the preview. The member never sees a preview of an unblanked enemy name, and that image is never written into the zip.

Name regions are filled with the solid colour RGB 32, 32, 32. The fill does not blur, pixelate, or sample nearby pixels. The same colour is used for every region.

Regions are fractions of `game_rect_16_9`, the centered 16:9 playfield the tracker already uses. The code keeps them in one table, in one module. The preview, the blanker, and the synthetic fixtures all read that table. Call sites do not repeat the fractions. If this document and the code table disagree, this document wins, and both are updated in the same change. A test checks that the code table matches the numbers here.

Pixel edges use the same truncation as the current scoreboard crop: scale by the fraction, then truncate toward zero. On an exact 16:9 frame, `game_rect_16_9` is the whole frame.

The bands outside the playfield (the letterbox or pillarbox) are filled with the same solid colour on every frame we keep. Those bands are the complement of the playfield, not a row in the table. Overlays and notifications sit there on ultrawide and 16:10 captures.

### Scoreboard (revision 6, measured)

The scoreboard crop, as fractions of the playfield, matches the crop the tracker already uses:

| Edge | Fraction of the playfield |
| --- | --- |
| x | 175/1000 |
| y | 150/1000 |
| width | 650/1000 |
| height | 700/1000 |

`crops/scoreboard.png` is an allowlist. It starts as the solid colour, and only two kinds of pixel are copied from the frame: a row's portrait cell and a row's digit glyphs. Each comes from a structure measured on that board and checked by a second cue. Nothing is placed by a fixed fraction of the crop. The in-match table sits at four widths and offsets (perk icons move it by up to 57 px at 1440p) and the post-match table is centred, so revision 3's fixed columns cut through portraits and left names visible. Everything that is not copied stays filled: the header, the name column with its badge, rank icon, name, and title, the ult and perk icons, the voice icons, the gap between the teams, the hero card, and the game world behind and beside the table, where in-world nameplates show.

Geometry, measured per board. Lengths are in the 1664 px crop of a 2560x1440 frame, times `s` = crop width / 1664.

- Board: the crop aspect is within 1% of 1664:1007 and `s` is between 0.70 and 1.60. The digit gates below have measured floors only for the 1440p and 1080p crops (`s` within 5% of 1 or of 0.75). A 6v6 board measured at any other scale in that range (a 2160p crop, 1.5, for example) fails them in every row, so it goes through the name-column fallback below: the light pixels of its digit cells are kept and every name and portrait is filled. The light header strip gives the table edges `L` and `R` and the header bottom. Only the measured layouts pass: the in-match table centred at 522 `s`, or the post-match table centred in the crop, with `R - L` of 930, 978, 994, or 1044 `s`. The stat header labels sit at their offsets from `R` (5 of the 6 must be found; the one-letter H can drop out of the label scan), with no other label between E and MIT.
- Rows: each team's grid is fitted to the 2 px separators between rows: team 1 from the header bottom, team 2 from 556 to 576 `s`, pitch 74.5 to 75.75 `s`. A team's grid is trusted when 3 of its internal separators show. A row is used only when its team's grid is trusted and the separators on both of its sides show, where the team's edges (above its first row and below its last) count as shown: the crop can cut off the separator below a team's last row, for example team 2's at 1440p. The digit gates still run on every used row.
- 5v5 boards draw the same table 88/75 larger, and the crop cuts its left edge off. The header strip has to start at x 0 and end at one of the four measured right edges, and `s` is 88/75 times the crop scale, so at 1440p and 1080p a 5v5 board fails the digit gates and goes through the name-column fallback. Any other team size, or an unknown one, keeps nothing. A board whose geometry fails keeps nothing at all.

**Portraits are not kept in this revision.** Every portrait cell (role bar and hero portrait) is filled on every board, and the digits are kept exactly as before. `COPY_PORTRAITS` in `src/report/blank/mod.rs` is off, and the daemon holds no portrait cell in memory. Attack round 3 (2026-10-13) showed two overlays that the earlier-capture check below cannot see: a faint overlay drawn on the current capture only (about 9% opacity or less, about 20 levels a channel or less), which can be read after subtracting the hero's clean art; and an overlay that stays within about 20 levels of the earlier capture, except about 20 px, for a minute or more (a pinned stream overlay, a menu held open). Both are listed under known limits. Alpha.7 plans to turn portraits back on with a native-template paste: hero templates at the board's own size (74 px at 1440p, 56 px at 1080p, from the game's 256 px portraits), where the output shows the template, not frame pixels.

The rule below stays in the code behind `COPY_PORTRAITS` and is tested with the switch on. With the switch on, a row's portrait cell runs from `L` to the measured portrait edge (`L + 104 s`), 1 px inside the row. A portrait is kept only when an earlier capture of the same game, at least 60 seconds older, matches it; with no such capture it is filled. It is copied whole only when all of these hold:

- the cell matches the same row's cell on an earlier capture of the same game, taken at least a minute earlier and at most 30 minutes earlier: of the difference between the two cells, minus its 15 `s` box mean (a team colour or world shift moves the whole bar or background and cancels), no channel may be off by more than 20 at more than 20 px (x `s` squared). Text, boxes and fades drawn on one capture and not the other, at more than about 10% opacity, differ at hundreds of px; a fainter overlay does not (known limits below). The daemon keeps the portrait cells of a game's last 8 captures in memory for this (never on disk), drops them when the game ends or is deleted, and when 8 are held always keeps the newest capture old enough to be a reference. The age is checked on the wall clock and on the monotonic clock, so a clock step never makes a seconds-old capture a reference, and a capture whose crop is byte-identical to the one checked (a frozen render) is never a reference. The first capture of a game, a hero swap, a death and a respawn keep no portrait until a matching earlier capture exists;
- the role bar is one opaque colour: 55% of its non-icon pixels sit within 40 of their median;
- the bar shows at most 2 sharp-stroke pixels (a channel more than 30 from its 5x5 median) outside the role icon, a role icon of at least 120 white px (x `s` squared), and white only inside the icon zone, with the icon centred and mirror-symmetric;
- the 6 px strip right of the portrait holds at most 2 white or grey or bright bar-coloured pixels and at most 30 sharp-stroke pixels of any colour, and the 8 px strip left of the bar at most 2 white or grey pixels (when the bar sits closer than 8 px to the crop's left edge, as in the wide perk layout, the strip is what the crop holds left of the bar plus the bar's own first 4 `s`, left of the icon zone);
- the portrait's right edge shows on at least 40% of the row's pixel rows (a menu box laid across it hides it);
- the row separators above and below the portrait square show: on at most 35% of its columns may a separator sit within 12 of the pixels 3 `s` above and below it on every channel (real rows: at most 26%); a separator the crop cuts off (the bottom row of a 1440p crop) cannot show, so that row keeps no portrait;
- no chat can be over the row (below).

With the switch on, on the member's 34 boards of 2026-10-11 and 10-12, blanked in time order as one member's captures (the daemon's case), the edge gates drop 67 of 408 portraits (39 rows with no hero picked, which show no role icon, and 28 bottom rows whose lower separator the crop cuts off) and the content check drops 244 more (195 differ from every earlier capture at least a minute older, 49 have none): 97 of 408 portraits are kept at 1664 px and 73 of 408 at 1248 px. Those captures are a few minutes apart, with deaths and hero swaps between them; the daemon sees every accepted Tab, so it finds a matching earlier capture more often.

Chat is read on the full frame. The chat box stacks lines upward from a bottom line below the crop, and each line starts left of the crop. When the strip at x 60 to 448, y 1250 to 1340 of the 2560x1440 playfield holds chat text (more than 12 pixels with a channel more than 40 from its 5x5 median; the member's chat-free Tab frames hold 0 to 2, frames with chat 282 to 2,071; at 30 instead of 40 two chat-free Tab frames would read as chat, with 91 and 93), the stack is followed upward line by line. Every row it can reach keeps no portrait, and at least the rows reaching below 85% of the crop height. Blanking a crop with no frame drops those bottom portraits too. Chat drawn in a role bar's own colour cannot be seen on the bar, so this is the gate that stops it.

A row keeps its numbers only when all six of its cells pass every gate; otherwise all six cells of that row stay filled. The cells are read by a copy of the tracker's digit reader (cv-v5, `shadow/digits.rs` at a9c01c0, in `src/report/blank/reader.rs`): segmentation, row text band, template beam, and field grammar. The gates:

- Board: the board's digit height is 11 to 15.5 `s`, its white level at least 150, each column's numbers centred within 3 `s` of `R` minus the column offset, the scale within 5% of the 1440p or 1080p crop, and the bundled letter templates loaded.
- Row: the team tint has a saturation of at least 0.30, from its own role bar or the team's other bars (a grey tint lets text behind the row look like white digits); the row has a text band.
- Cell: one ink group; a cell colour saturation of at least 0.30; no second ink layer; a grammatical reading with none of the reader's sanity flags; at most 2 digits in E, A, and D; no slanted cut; centred within 2.5 `s` + 0.5 px of the column's board consensus; the board's digit height on the row's baseline; all ink on the text line.
- Glyph: per-class floors for the template score, the calibrated margin, and the ink mass, set just under the member's real digits; not more letter-like than digit-like, by more than 0.04 of the template score at 1440p and 0.06 at 1080p, against 1,512 letter templates drawn from 18 openly licensed fonts (`assets/blank-letters`, built by `scripts/gen_blank_letters.py`; a missing set keeps no glyph); the digit height; commas below the line; consecutive glyphs 9 to 12.5 `s` apart, 6 to 9 `s` around a comma; touching glyphs cut apart only at a thin joint, at most 0.45 of the text height in ink; a lone 0 dim (0.55 to 1.05 of the white level), anything else at least 0.80 of it.

Copied from a kept cell are its glyphs' binarised pixels, plus the rim pixels around them that lie at least 12% of the way from their local background to the glyph colour and within 40 of the blend ray from the cell's smooth background. The cell is painted one flat colour first: the colour nearest its median that sits more than 2 levels from every source pixel of the cell, so no painted pixel equals a source pixel. Every kept row is read back from the output, and a row that does not read the same keeps nothing. Kept portrait and glyph pixels are byte-identical to the frame's pixels.

Measured on 2026-10-12 with the Rust blanker:

- The member's 34 real boards at 1664 px: 0 secret pixels kept, 97.5% of digit pixels, 407 of 408 rows of numbers (one row needed a slanted cut), and no portrait (blank table 11; 97 of 408 with `COPY_PORTRAITS` on, in time order). At 1248 px: 408 of 408 rows of numbers and no portrait.
- Both post-match fixtures keep all 12 rows of numbers.
- 118 forged attacks: 3 leak, 278 px in all, none readable.
- 219 further forgeries (menus, notifications, killcam banners, coloured text beside digits, chat in every channel colour): all closed, except a box drawn wholly inside one portrait.
- Blank table 11 copies no portrait pixel, so no portrait or overlay forgery leaks; what is left is the digit rim residue below. With `COPY_PORTRAITS` on:
- Attack round 2, re-run on blank table 10 (582 forgeries with the clean board as the earlier capture): every portrait and overlay forgery copies 0 drawn px (context menus opened inside a portrait, menus mid fade-in, coloured or faded text across the portrait edge, translucent boxes, tooltips over the portrait column, panels over the role bar, text in the icon zone, chat in the bar colour, a translucent board over in-world nameplates). What is left is the digit rim residue below (53 forgeries, 4,959 px) and one 2 px sample.
- The same forgeries with the overlay also on the earlier capture (it stayed within about 20 levels, except about 20 px, for a minute or more): the edge gates alone leave 124 forgeries leaking 96,398 px, besides the same digit rim residue. This is the pinned-overlay limit below.

Known limits:

- An overlay that stays within about 20 levels of the earlier capture, except about 20 px, over a portrait for a minute or more (a pinned stream overlay, a menu held open through two captures a minute apart, a fade of up to about 9%, or about 16 to 24 px of animated change) passes the content check, and only the edge gates judge it. A box or text drawn wholly inside one portrait, or one whose edges miss every gate, is then copied with the portrait. Fades and translucent boxes over the moving world change by more than that within a minute; opaque ones do not.
- A faint overlay on the current capture only, at about 9% opacity or less (about 20 levels a channel or less), passes the content check and every gate, and can be read after subtracting the hero's clean art: attack round 3 read a chat fragment drawn at 4% over the bottom-row portraits through the frame path. The chat gate misses chat fainter than about 17%. A lower content threshold (20 to 12 levels) only narrows this to about 5% and drops 29% of the matched rows, so it is not used.
- The two portrait limits above apply only with `COPY_PORTRAITS` on. It is off in this revision, so no portrait is kept.
- Pale text behind a translucent row can leave rim samples on digit rims: chains of up to about 60 px per component, unreadable.
- Text drawn exactly like the game's digits (same font, size, baseline, and spacing) is read as a number.
- A board whose table does not match a measured layout (another HUD scale, for example) keeps nothing until a real one is measured. 5v5 boards, boards at another scale in the range above, and 6v6 boards whose numbers the digit gates reject in every row are not dropped: they keep the light pixels of their digit cells through the fallback below.

Name-column fallback: when a measured board keeps no digit row and no portrait (every 5v5 board at 1440p and 1080p, and a 6v6 board whose digit gates reject every row, which is every 6v6 board at a scale other than 1440p and 1080p), each verified row that no chat can reach is kept from `L` to `R` with only its digits copied. The portrait cell (role bar and hero portrait) runs from `L` to the name column, which starts right after the portrait art. It is one flat colour, so the fallback keeps no portrait pixel either, and every portrait cell is filled on every board. The name column is filled. If the fallback cannot place the portrait cell, everything left of the row's first stat column is filled. From there to the end of the MIT cell the row is one flat colour, the median of the other pixels of its stat cells. Light grey pixels (every channel at least 150, spread at most 40) are copied only inside the row's six digit cells: the reader's column windows over its digit band (22 to 52 px below the row top at 1664 px, times the table scale). That keeps the white digits and the grey zeros. The perk icons have no measured cell, so they are not kept. Light text drawn over the row outside the digit cells, such as a perk tooltip, is not kept either, and nor is the strip from the end of the MIT cell to `R`, where the 5v5 rows end and the world shows. The 5v5 board is see-through, and in-world nameplates behind it showed in the stat columns while the fallback copied whole rows (blank table 12, 2026-11-14 kits). Through the board they are tinted and dark (no channel above about 70 on the 2026-11-14 kits, one 2560x1440 setup), so none of them is copied there. Known limit: light text drawn over a digit cell itself (a tooltip or overlay that reaches the numbers) passes the light test and is copied. Grey zeros lose the anti-aliased edge pixels darker than 150. On the committed real grey zeros (1440p crops in `test-data/vision-baseline`) the kept pixels still close the ring, and the reader reads them back from the fallback's output as 0 (test `real_grey_zeros_read_back_from_the_fallback`). The synthetic 5v5 test board draws its zeros the same way, a flat stroke at the real grey (RGB 172, the brightest pixel of those crops), and every number on it, zeros included, reads back from the fallback's output (test `the_fallback_output_reads_back_like_its_source`). The soft anti-aliased template zeros of the 6v6 test board, which never reach that grey, can lose their ring and read as 3; the light threshold is unchanged because real zeros do not. A board whose geometry fails keeps no picture, and the kit saves the reads only.

A kit stores the blank table version it was blanked with (`BLANK_TABLE_VERSION`, 15 for this revision), and a kit from another version is never reported.

### Other name regions

Fractions are of the playfield (`x`, `y`, `width`, `height`), in thousandths. The app uses only `overlay_top` and `overlay_bottom` today, to blank the rank screen before the outcome box and the rank crop are cut. The other rows are the plan for screen classes it does not send yet; the scoreboard crop needs none of them, because its allowlist keeps nothing outside the measured cells.

| Id | Class | x | y | w | h | Confirmed |
| --- | --- | --- | --- | --- | --- | --- |
| `overlay_top` | every kept frame | 0 | 0 | 1000 | 40 | no |
| `overlay_bottom` | every kept frame | 0 | 960 | 1000 | 40 | no |
| `kill_feed` | scoreboard | 700 | 40 | 300 | 105 | no |
| `chat_below` | scoreboard | 0 | 855 | 1000 | 145 | no |
| `own_name_hud` | gameplay | 360 | 860 | 280 | 90 | no |
| `chat` | gameplay, killcam | 0 | 620 | 340 | 300 | no |
| `kill_feed` | gameplay, killcam | 680 | 40 | 320 | 220 | no |
| `death_recap` | killcam | 180 | 160 | 640 | 560 | no |
| `potg_name` | potg | 20 | 550 | 500 | 300 | no |
| `accolade_names` | accolade | 150 | 180 | 700 | 620 | no |
| `party_list` | party | 0 | 100 | 240 | 800 | no |
| `lobby_left` | lobby | 40 | 140 | 300 | 720 | no |
| `lobby_right` | lobby | 660 | 140 | 300 | 720 | no |

What each region is:

- Scoreboard names: all 10 or 12 player rows, from the tables above.
- `own_name_hud`: the plate that draws the member's own name on the HUD.
- `chat` and `chat_below`: the chat box. On a scoreboard frame the strip below the board is used, so the fill does not cover portraits or digits. On gameplay and killcam the larger box is used.
- `party_list`: the party or group list.
- `kill_feed`: the kill feed.
- `death_recap`: names on the death recap and killcam.
- `potg_name`: the POTG name card. These fractions are the tracker's existing nameplate crop (20, 550, 500, 300 in thousandths of the playfield).
- `accolade_names`: name cards on the accolade screen.
- `lobby_left` and `lobby_right`: name slots in the custom game lobby.
- `overlay_top` and `overlay_bottom`: top and bottom overlay bars, including MangoHud and tools like it.

A row is confirmed only when this document records that the rectangle covered the name on members' local crops. That check includes other UI scales, 16:10, ultrawide, and colourblind filters. Synthetic fixtures that share the blanker's area table only prove that the fill paints those rectangles. They do not prove a real name sits inside them. No row is confirmed yet. `potg_name` matches a crop the tracker already measures, and that is not enough to mark it confirmed.

Until a row is confirmed, the app does not send that screen class, with two first-cut exceptions. Scoreboard frames may be sent: their name rows follow the crop the tracker already measures, and `kill_feed`, `chat_below`, and the overlay bars are filled as well. On those frames `crops/frame.png` also fills everything outside the scoreboard rectangle (section 3). POTG frames may be sent from the existing nameplate crop. Gameplay, killcam, accolade, party, and lobby frames are dropped until their rows are confirmed.

A kept frame of another class is blanked with the rows for its class, plus `overlay_top` and `overlay_bottom`.

### What is dropped

The app classifies the frame with the detectors it already trusts (scoreboard, POTG nameplate, and the other screen classes above). The `outcome` class is used only for `crops/outcome.png` and has no name region. The `rank_update` class is used only for `crops/rank.png` (the site also takes `crops/rank_banner.png`). It is the same competitive rank screen the `outcome` class uses: the app fills `overlay_top`, `overlay_bottom`, and the bands outside the playfield before cutting, `crops/rank.png` is cut from that blanked frame, and everything in it but the three parts of section 3 is filled. If no detector accepts the frame, the frame is dropped. If a system notification could cover the game, or the app cannot see that every name on that screen falls inside a blank region for that class, the frame is dropped. If the app is not sure whether the board is 5v5 or 6v6, the blanker keeps nothing of it, so it writes no scoreboard. A dropped frame is not blanked "as best we can" and then sent. It is absent from the zip and from the preview. If every frame is dropped, there is nothing to send, and Save report stays disabled.

## 5. Name read failures

The app never adds another player's whole name to a report: not in the log, the manifest, a file name, or a crop. The free text is the one exception. It is the member's own words, and only the names the app knows are removed from it (section 6), so another player's name the member types there is sent as typed unless the name reader read it. The box says so.

The member may tick "include my own name". That box is off by default. When it is on, the zip may contain only that member's own name, as a crop of the name rectangle and nothing around it. On a scoreboard frame this is the name rectangle of the row the tracker already treats as the member, cut before the frame is blanked, saved as `crops/own-name.png`. If the HUD plate region is on a frame we are allowed to send, that plate is `crops/own-name-hud.png`. The crop is allowed only when the name read on that row, or on that HUD plate, matches the configured player name. If the tracker does not know which row is the member, or the read on the chosen row does not match the configured name, the box cannot add a crop. The app says why. It does not guess a row, and it does not send the crop from a row that was identified wrongly. The BattleTag discriminator (the `#` and the digits) is part of the member's own name and is included only in that crop, only when the box is on and the read matches.

When the name reader gets a glyph wrong, the bundle may include that glyph by itself. This is a second box, also off by default (`glyphs_included`). A glyph image is masked pixel by pixel. A pixel stays only when it belongs to that one letter. Every other pixel, including a two pixel pad around the letter, is the solid blank colour. If the reader cannot separate the glyph from its neighbours, that glyph is left out. The image, the file name, and the manifest carry no board position, no row, no column, and no neighbouring character. Glyphs are cut from other players' names. The member's own name uses the own-name box, not the glyph box.

A report sends at most 2 glyphs from any one name. The cap is for the whole zip, so the same name on two frames still contributes at most 2 glyphs. If that name has more than two wrong glyphs, the app picks the same two letters every time for that game and that name. The pick is a stable rule of the session id and the name. A later report of the same game does not choose a fresh pair, so the reports cannot be laid side by side to collect more than two letters from one name. The rule is not written into the zip.

Those chosen glyphs, from every name, go into one pool. The app shuffles that pool across the whole bundle. The shuffle and the random ids both come from the operating system's cryptographic random source, not a seeded game shuffle. Zip entry order and the manifest `files` order follow the shuffle. They are not sorted by name, by character position, or by a counter. Two glyphs from the same name are not grouped, and nothing in the manifest or the filenames says they belong together. Each file uses its own random id, as in section 2. The bundle keeps no ordering, no index, and no name grouping for glyphs.

Each glyph entry in the manifest carries only these per-letter labels: the random `id`, `reader_guess`, `confidence`, and `correct_char`. `correct_char` is optional and is filled only when the member knows that letter. The entry does not say which name the letter came from, or where it sat in that name.

Both boxes can be off. That is the default. The zip then has blanked crops and the scrubbed log only.

## 6. Log scrub

The log in the zip is `log.txt`. It is not the raw `daemon.log`. The app reads `{data_dir}/daemon.log` and `{data_dir}/daemon.log.1`, keeps the lines inside this game's time window, scrubs them, and writes those lines only.

The window is the whole session: from 120 seconds before the first stored capture to 120 seconds after the last stored capture. For a `performance` report, or a `crash` report with no crash marker, there is no session, so the window is the 30 minutes before the report is built. A `crash` report with a crash marker uses the 30 minutes before the marker's `last_seen` through 2 minutes after it, so the lines just before the stop are always included even when the report is built a day later. It also keeps the 30 minutes before the report is built when that window does not overlap. The marker's start time is not a window edge. A line with no timestamp is left out. A line outside the window is left out. The `capture timing` lines the daemon writes once a minute are kept like any other line. They carry no names. Every name the reader produced inside the window is in scope, not only names from the single frame in the zip.

The app drops name fields from the reader's log lines. A field that holds a player name is not copied into `log.txt`. It also scrubs name text, because a name can sit in the message rather than in a field. The scrub list is every name read in the window: other players, the configured player and the other names saved in Settings, misreads, and short names of one or two characters. Under `reader` `new` the tracker reads no names from the board, so the list is then only the names saved in Settings.

These values are replaced with placeholders, longer matches first:

| What | Placeholder |
| --- | --- |
| The configured sync token, exact match | `[sync-token]` |
| A Bearer credential: the word Bearer in any case, then whitespace, then the credential | `[sync-token]` |
| Any other token-shaped run in the log or in `reason.text`: 24 or more characters from letters, digits, underscore, hyphen, or dot, or a base64 run of that length (letters, digits, plus, slash, and trailing equals signs) | `[sync-token]` |
| The configured server URL, and any URL on that host | `[server-url]` |
| The home directory prefix, wherever it lives, including paths under `/home/`, `/Users/`, and `/var/home/` | `[home]` |
| The account name, as a whole token or a path segment, including outside `/home` | `[user]` |
| The hostname, as a whole token | `[host]` |
| A BattleTag: 2 to 12 letters (any language, not only A to Z), digits, or underscores, then `#`, then 4 to 8 digits | `[battletag]` |
| Every name on the scrub list above, including misreads and short names | `[player]` |
| The `window=` field of a log line (the focused window's app id or `WM_CLASS`), unless it is Overwatch's own id, `none`, or `unknown` | `[other-window]` |

Token-shaped scrub does not apply to `sha256` fields in the manifest. The configured player name is scrubbed even when it has no `#` discriminator, and every name on the scrub list that has one is scrubbed without it too. Short names are scrubbed in the log as well as blanked in the image.

The config file is not attached. The sync token file is not attached. The shadow digit log is not attached. After scrubbing, the raw token, any Bearer credential, any token-shaped run, the raw URL, the raw home path, the account name, the hostname, the raw BattleTag, and every name on the scrub list do not appear in the zip, including in `reason.text` and in file names.

If the window has no lines, `log.txt` still exists and contains the single line `[no log lines in window]`, after the host line below.

Host line (tracker 0.5.0-rc.7 and later): the app puts one line before the log lines, in every report kind. It is read when the report is built, from files only, and scrubbed like the log:

`host desktop=KDE session=wayland drm_output_cards=card1 nvidia_drm_modeset=Y drm=card0:amdgpu[eDP-1:disconnected];card1:nvidia[DP-1:connected,HDMI-A-1:disconnected]`

`desktop` is `XDG_CURRENT_DESKTOP` (letters, digits and `:_.-` only), `session` is `system.session_type`. `drm_output_cards` names the cards with a connected output (`none` when no card has one). `nvidia_drm_modeset` is `/sys/module/nvidia_drm/parameters/modeset`, or `na` when it cannot be read. `drm` lists each card under `/sys/class/drm` with its kernel driver (the `device/driver` link name, `?` when unreadable) and each connector with its `status`. The line is at most 2048 bytes; `drm` is last, so a cut at that cap only shortens the card list. It is in `log.txt` and not in `system`, because `system` rejects unknown keys and a site from before this revision would refuse the report. It holds no serial, no path, and no display name.

When `live_snapshot.json` is present and cannot be read or parsed, a crash report, an other report, and a game report add one scrubbed line after the host line (or as the first line when there is no host line) with that read or parse error. The line uses the same text scrub as the log, so a name quoted in the error does not stay in the zip. The log also drops its name and OCR text fields; the line is free text and has no fields to drop. A Performance report does not add it. It carries the performance log and nothing else.

Reading the `perf.log` sample lines in a Performance report (tracker 0.5.0-rc.7 and later):

- Compare only lines with `window_s` close to 60. A window closes on the first `perf::record` (capture, poll analysis or Tab analysis) after a minute, so a line after an idle stretch (`window_s=900`) averages over that stretch.
- `cpu_pct` is the whole daemon. `cpu_pct` minus `capture_cpu_ms` and `ocr_cpu_ms` (both as a share of the window) is not zero: it includes PipeWire wakeups for buffers the tracker does not copy, the poll loop, the logs, and the other threads.
- `capture_cpu_ms` is the tracker's thread CPU in synchronous capture work on every route: the X11 readback, the portal PNG decode and crop, the stream buffer copy and RGB conversion, and wayshot. CPU spent waiting on an await is not in it.
- On the screenshot portal, the desktop side renders the desktop and encodes the PNG. On KDE, KWin draws and `xdg-desktop-portal-kde` encodes, so the cost is in `compositor_cpu_pct` and `portal_cpu_pct`. On GNOME, `gnome-shell` does both (`compositor_cpu_pct`). On wlroots desktops, `xdg-desktop-portal-wlr` runs `grim`, a short-lived process that no field counts. That time is in `portal_rt_*_ms`, and none of that CPU is in `cpu_pct`.
- `portal_decode_*_ms` is the tracker reading the PNG file and decoding it (one blocking-thread step since rc.7), so a slow disk shows there too.
- `portal_shots` counts every portal screenshot the daemon took, including the screenshots the debug-frames option takes beside stream frames for comparison. With debug frames on, `portal_*` does not describe the capture route alone.
- `compositor_cpu_pct`, `xwayland_cpu_pct`, `portal_cpu_pct`, `pipewire_cpu_pct`, `gui_cpu_pct` and `companion_cpu_pct` are percent of one CPU over the window, from `/proc/<pid>/stat`, for processes owned by the member's uid. `none` means no such process; `na` means it has no earlier sample to compare with. `xorg_cpu_pct` is only on an X11 session (any owner); on Wayland the field is left out, so a display manager's Xorg is never counted.
- `stream_fps` against `stream_cap`: a delivered rate far above the cap means the compositor does not keep the frame rate the tracker negotiated.

## 7. Flow

The GUI has two ways in:

- **Report** on a game card (in the Games tab and the game detail view). It builds a game report for that session. No category is picked when it opens: the member picks one before Send or Save. The list leaves out `crash` and `performance`.
- **Report a problem** in the app menu and in Settings. It builds a `crash` or `performance` report (the member picks one), or `other`. It has no game and no crops.

The dialog opens with nothing picked, each time it opens. One kind is picked at a time: picking `crash`, `performance`, or `other` in the top row clears the About a game row, the picked game, and its pictures, and picking a kind under About a game clears the top row. `crash` and `performance` never carry a game or pictures. The Send button names the picked kind and says whether pictures go with it, for example "Send Performance report (no pictures)" or "Send game report: Wrong stats (with pictures)". Send and Save only use a preview whose `reason.category` and `game` match the picked kind. The note box is optional on every kind. With `crash` or `performance` picked, its placeholder reads "What did you notice? Stutter, FPS drops, high CPU, which hero?"; on every other kind, and before a pick, it reads "What happened? (optional)". The note goes into `reason.text`: NUL characters are dropped, and the builder scrubs it and then cuts it to 500 characters. A game report also puts its extra answers in that same `reason.text`, because the site refuses unknown manifest keys. Wrong stats, Wrong hero, Wrong map, Wrong mode, and Wrong result add a `Right value:` line when the player typed one. Missed game adds `When:` and `Map:` lines. Other does not ask for a right value. The answers and the note share the 500-character budget. The dialog shows how many characters are left, or how many are over the limit and that the end is cut off. It hands the builder the whole text, because text cut before the scrub could end in half a token the scrub does not know. When the builder did cut the scrubbed text, the preview says "End of the note left out: over 500 characters." A box holds at most 4,000 characters; an edit or a paste that would go over that is ignored, and the text already in the box stays.

Crash marker: when the daemon starts, it writes `{data_dir}/run.marker` with its pid, its start time, and `last_seen`, the last time it was known to be alive. While running it rewrites `last_seen` once a minute (an atomic replace of the file, so a crash mid-write leaves the previous copy). A clean shutdown (SIGTERM, a normal exit, or an update restart) removes it. When the daemon starts and finds an old marker whose pid is not running, or is running but is not a `scuffed-stat-tracker` process (pids are reused), the last run did not exit cleanly. It moves the marker to `{data_dir}/last_crash.marker` (one file, overwritten) and logs one WARN line. The next time the app opens, if `last_crash.marker` exists and is newer than the last report or dismissal, the app asks once: "The tracker stopped unexpectedly. Send a report?" Yes opens Report a problem with `crash` picked. No or Send removes the marker. The marker holds only the pid, the start time, and `last_seen`. It is never uploaded as a file. `last_seen` sets the crash log window (section 6). The app shows the stop as "around `last_seen`", which is at most a minute before the real stop.

Report kit: while a game is captured, the daemon keeps what a game report needs in `{data_dir}/report-kit/<session_id>/` (directory 0700, files 0600, each replaced atomically). After each kit write the oldest kits are deleted until the rest fit three limits: 300 games (`report_kit_max_games`), 500 MB in all (`report_kit_max_mb`), and 14 days since the kit last changed. The newest kit always stays. `scoreboard.png` is the newest accepted scoreboard of the session that kept a picture, blanked at capture time under section 4, so no unblanked frame is ever written for a report. A board the blanker keeps nothing of writes no picture. The kit then saves the reads only, unless it already has a picture: then that picture and its reads both stay as they are. `names.json` lists the player names read on the session's boards, other players' too, at most 64. It stays on this PC, never goes into a zip, and is there so the log scrub can remove those names. `outcome.png` is the rank screen word box under section 3. The rank screen files (`outcome.png` and `rank.png`, blanked under section 3) are written only for a game that has a stored scoreboard, or one a start screen opened that still waits for its first scoreboard; a game a Tab opened with no scoreboard gets none. `reads.json` holds the reads of the capture `scoreboard.png` came from, in the manifest read shape. Those reads are the original reads; a later edit by the member does not change them, and the edit goes into `corrections`. `confidence` is the reader's per-field confidence as described in section 2 (`null` under `ocr-v1` and for a gate-replaced stat). A session id that is not 1 to 64 ASCII letters, digits, `-`, or `_` gets no kit. A game with no kit cannot be reported, except as `missed_game`, which then has a `game` object with null fields, the build time as `captured_at`, empty reads, and session `none`.

Both ways open a preview built by reading the zip that would be sent.

The preview lists every file: path, size in bytes, and sha256. It shows every image in that zip, including an own-name crop or a glyph crop when those boxes are on. The preview states each image's true pixel size. The on-screen fit may scale the display. A 1:1 view is available so the member can see the pixels that will be sent. The preview does not show a frame that was dropped, and it does not show an unblanked copy.

The preview has the consent boxes:

- Training, off by default. The label says the report is deleted after 30 days unless this is ticked, and that ticking it lets us keep the report for training. The choice is stored in `consent.training`.
- Include my own name, off by default.
- Include wrong glyphs, off by default.
- Include rank screen, off by default. Only when it is on does the zip carry `crops/rank.png` (section 3): the role line, the emblem, and the progress bar, with the rest filled. The label says so. `crops/outcome.png`, the result word of the same screen, does not depend on this box. The choice is not stored in the manifest; the rank panel file is its only record.

The free-text box has a hint beside it: do not type other players' names, only the member's own names saved in Settings are sure to be taken out. Scrubbing still runs on that text.

Changing a box rebuilds the zip and reloads the preview from the new zip before the member can save. The member can read the scrubbed log text in the preview.

The preview has **Send** and **Save report**. Send uploads that same zip (section 8). Save report writes that same zip to `XDG_DOWNLOAD_DIR`. The app reads that key from `$XDG_CONFIG_HOME/user-dirs.dirs`, or from `$HOME/.config/user-dirs.dirs` when `XDG_CONFIG_HOME` is unset. If the key is missing or the directory cannot be created, the app uses `$HOME/Downloads`. The file name is `scuffed-report-<UTC timestamp>.zip`, with the timestamp as `YYYYMMDDTHHMMSSZ`. If that name is already there, the app appends `-2`, `-3`, and so on. It does not overwrite an older report in silence. The home path is not stored inside the zip.

A saved zip may be handed to an officer, for example when Send fails or the tracker is not linked. The file is the preview zip, already blanked and scrubbed. Before the save, the app says that this is a private report, that the member should give it only to an officer, and that they should not post it in a public channel. Once the file has left the PC, the app cannot delete the copy they gave away. The same warning says that.

Send POSTs the zip to the server the tracker is linked to, and nowhere else. On success the preview shows the report id, its expiry, and a link to the site's My reports page (`/reports`), where the member can delete it or withdraw training consent. The app keeps no copy after a successful send, unless the member also pressed Save report. After a sent game report it also deletes that game's report kit, as deleting the game does. Each kit delete is logged and appended as one line (`removed_at`, `session_id`, `why`, `had_kit`) to `{data_dir}/debug/removed_kits.jsonl` (local only, never uploaded or put in a report; past 64 KiB only its newest 200 lines are kept), so a game whose kit is gone can be told from one whose kit was never written. If the tracker is not linked (no sync token), Send is disabled and the preview says to link the tracker in Settings or to use Save report. A 401 says the link is no longer valid and to link again. A 429 shows the daily cap message with the `Retry-After` wait when there is one. Any other failure keeps the preview open and says the report was not sent. The app does not retry on its own.

If the server has reports switched off, upload gets 503 with `{"error":"reports_disabled"}` (section 8). The app shows "Reports are off right now". It keeps the saved bundle. It does not retry on its own. The member can try the upload again by hand later.

## 8. API contract

This section is the contract the API in #189 builds against. The privacy rules and the status codes below are fixed. The desktop app does not hold a site session. It sends with the tracker's sync token (create only, below), and Send is disabled when the tracker is not linked (section 7).

Create accepts either of two credentials. Every other report route accepts only the site session.

- The site session for an org member (`OrgMember`), the same session the site already uses.
- The tracker's sync token, sent as `Authorization: Bearer <token>` (the same header the tracker uses for stats sync). The server resolves it to the member that owns it and applies the same membership checks as the session: an inactive, suspended, or banned member gets 403. The sync token authorizes `POST /api/stat-reports` and nothing else on this API. List, download, the manifest read, delete, and withdraw answer 401 to a sync token. The token goes only in that header. It is never in the zip, the manifest, the free text, or a file name, and the log scrub (section 6) still replaces it.

A report sent with the sync token is stored exactly like one sent with the session: the member id is the token's owner, and the daily cap counts both together. Officers see the member id, as for any report, and the member's display name beside it. Hiding the member id from officers is a later option, not part of this revision.

Routes:

| Action | Route | Who |
| --- | --- | --- |
| Create | `POST /api/stat-reports` | Signed-in member |
| List metadata | `GET /api/stat-reports` | Officer, or the member seeing only their own ids |
| Download the zip | `GET /api/stat-reports/{id}` | Officer only |
| Read the stored manifest | `GET /api/stat-reports/{id}/manifest` | Officer only |
| Delete | `DELETE /api/stat-reports/{id}` | Owning member, or an officer |
| Withdraw training | `POST /api/stat-reports/{id}/withdraw` | Owning member |
| Withdraw training | `PATCH /api/stat-reports/{id}` | Owning member |

`PATCH` does the same thing as `POST .../withdraw`. The My reports page is part of this contract. It has a Delete button and a Withdraw button for the member's own reports, wired to the delete route and to either withdraw route. That page is on main (#192).

Officer means `OfficerUser` (officer or admin). A member who is not an officer gets 403 on the zip bytes and on the manifest route. Ids are unguessable. A create response returns the id, the training flag, and `expires_at`. It does not echo the zip. The manifest route returns the stored manifest, after the hash recompute below.

An officer `GET /api/stat-reports` row includes `display_name` beside `member_id`. `display_name` is a string (the member record's display name) or JSON null when that member has no display name or the member record is gone. A member's own list omits `display_name` and `member_id`. The name is read from the member record when the list is built. It is not a column on the report. If that lookup fails, the list is still returned and every `display_name` on that response is JSON null.

Limits: the request body is at most 10 MiB (`10 * 1024 * 1024` bytes). The uncompressed files together are also at most 10 MiB. Either one over that size is 413. At most 30 files besides the manifest. The worst case under this spec is exactly 30 (the log; scoreboard, frame, and outcome; 2 own-name crops; 22 glyphs, 2 from each of 11 other names on a 6v6 board; 2 rank crops), so the app checks the count before it builds the zip. Over 30, it leaves out the rank crops first, then glyphs two at a time, those from the name seen on the latest frame first, until the count fits, and the preview says what was left out. It never leaves out the log, the scoreboard, the outcome crop, or an own-name crop to fit the count. No image edge is longer than 7680 pixels. `crops/rank.png` and `crops/rank_banner.png` are each at most 2 MiB (`2 * 1024 * 1024` bytes) as declared in the manifest; over that is 400 with `rank crop is over the size limit`. A member may store 10 successful reports per UTC day. A rejected upload does not count. Over the daily cap, respond 429.

The server checks the zip again. It does not trust the client. It responds 400 for a bad manifest, a path that escapes the zip, a repeated JSON key, JPEG magic (`FF D8 FF`), a file named as JPEG, or a PNG that is not a real 8-bit image (bad magic, bad CRC, interlace, or a critical chunk other than `IHDR`, `IDAT`, `IEND`, or `PLTE`). On that failure it stores nothing. It does not keep the last value of a repeated key. If a manifest lists a path under `debug/mapcrops/`, the server responds 400 with `file missing` and stores nothing. A file whose real size is not the manifest's `bytes` is 400 with `file size does not match the manifest`, and one whose sha256 is not the manifest's `sha256` is 400 with `file hash does not match the manifest`. Both are checked against the uploaded bytes, before PNG chunks are stripped, so a declared size cannot get a file past a per-file cap.

Text, EXIF, time, colour profile, and physical-pixel chunks are stripped. The server rebuilds each PNG, rebuilds the zip, and recomputes each file `sha256`, the byte sizes, and the zip `sha256`. The stored manifest uses those recomputed hashes. A missing or bad credential is 401. A signed-in user who is not a member is 403.

When reports are switched off, every report route returns 503 to an authenticated caller. The body is exactly `{"error":"reports_disabled"}`. That covers create, list, download, the manifest read, delete, and both withdraw routes. The server stores nothing for that response. It does not answer 404 or 200 instead. Authentication runs first, so a request with no valid credential is still 401 while reports are off. Revision 1 said reports-off never answers 401, which contradicted the 401 rule above.

Storage is private. The zip bytes sit outside the database and outside the git repo. They are not placed in the public upload directory and they are not served as static files. The database may store metadata only: id, member id, received time, training flag, expiry, byte size, zip sha256, reason category, app version, and recognizer ids. Free text is stored with that metadata for officers, not in a public response. Image bytes and log bytes are not columns in the database.

Retention: a report with training left off is deleted 30 times 24 hours after it was received, in UTC. A sweeper may run hourly. It deletes expired files, files whose metadata is gone, and metadata whose file is gone. Delete removes the file and the metadata now. Withdraw clears training. Expiry is then the original received time plus 30 days. If that time has already passed, withdraw deletes the report now. Withdraw does not extend the life of a report.

Reading the zip is officer-only. A member can list their own report ids, times, and consent flags, and can delete or withdraw. That list does not include display names. They cannot download the stored zip. An officer download, a create, a delete, and a withdraw each write an audit log entry. Audit is fire-and-forget: log an error, and do not fail the request because the audit write failed.

Contabo has no backups. A report stored on that disk is for testing this flow only. A lost disk loses the reports. The site does not tell a member that a training report is archived, and nobody treats that disk as the only copy of training data.

## 9. Tests required

Tests use synthetic images drawn for the test, including the post-match boards in `test-data/vision-baseline/`. They do not read or commit member frames.

Scoreboard fixtures: synthetic 6v6 boards in each measured layout (the four in-match widths and the centred post-match table), with the measured geometry, white strokes in every name cell, and digits drawn from the reader's own templates, including the committed post-match boards. After blanking:

- Every name stroke is the solid colour, and the header and the world are filled.
- This revision copies no portrait pixel: on every synthetic layout, after a matching earlier capture, every portrait cell is fill and no portrait cell is held in memory. With `COPY_PORTRAITS` on (the tests switch it on for the rest of this list), every portrait passes on a clean synthetic board blanked after an earlier live capture, except the bottom row whose separator the crop cuts off, and none passes on the first capture; on the post-match fixtures all 12 rows keep their numbers, read back the same.
- Each gate has a test that drops what it guards and copies none of the drawn pixels: a name in a stat cell, a notice across the columns, a grey row tint, a stroke over the role bar, a menu box laid across a portrait, touching glyphs joined by a thick stroke, chat on the frame (one line, and a stack), a crop with no frame, a board that is not 6v6, and a board whose header is gone.
- The portrait content check, each against a clean earlier capture: a dark menu opened inside a portrait, a menu caught mid fade-in, and orange, grey and blue text across the portrait edge copy nothing of the overlay; a changed portrait and an earlier capture under a minute old keep no portrait. With the overlay on both captures: a box over the portrait column hides the separators, and a panel in the bar colour hides the role icon. A board at another scale keeps no portrait.
- An ignored harness runs the blanker on a directory of member frames for retention, leaks, and read-back on the member's machine (`report::blank::port_check`).

One synthetic frame per other screen class, at both resolutions, paints the fake name into every name region of that class and checks that blanking removes it.

Classifier: a frame that no detector accepts produces no image in the zip. Gameplay, killcam, accolade, party, and lobby frames produce no image until this document marks their regions confirmed. Scoreboard and POTG frames may be included, and on a scoreboard frame the kill feed strip, the chat strip below the board, and both overlay bars are filled even though those rows are still a first cut.

Full-frame fixture: on a 1920x1080 scoreboard and a 2560x1440 scoreboard, paint a fake name outside the scoreboard rectangle, including in the band from x 0 to 340 and y 620 to 855 of the playfield and on a side panel. Build `crops/frame.png`. That name is gone. Portraits and digit columns inside the rectangle stay byte-identical.

Ambiguous team size: a board that is not clearly 5v5 or 6v6 keeps nothing. No picture is written, and the kit saves the reads only, unless it already has a picture (section 7).

Wrong-row fixture: the configured name is one fake name. The tracker is pointed at a row whose name read is a different fake name. With the own-name box on, the bundle has no `crops/own-name.png` and no `crops/own-name-hud.png`.

Log fixture: seed a log inside the session window with a fake sync token, a Bearer line that carries a different secret, a token-shaped run that is neither of those, a fake server URL, a home path under `/home`, a home path under `/var/home`, the account name and the hostname outside a `/home` path, a BattleTag that uses a non-ASCII letter, other players' names, a misread of a name, and a short name of one or two characters. Add one line before the window and one line after it. Also seed a reader log line that has a name field. Build a bundle. The zip does not contain the token, the Bearer secret, the token-shaped run, the URL, either home path, the account name, the hostname, the BattleTag, the other players' names, the misread, or the short name. The name field is not copied into `log.txt`. The out-of-window lines are absent. The in-window line is present with the placeholders from section 6.

Manifest: the bundle's `manifest.json` validates against section 2. A manifest with a repeated key is rejected. Every listed hash matches the file bytes. The zip contains those files and `manifest.json` only. Every zip entry is dated 1980-01-01 00:00:00, with no comment and no extra fields. Every PNG meets section 3. Training is false unless the test ticked it. With both name boxes off, the fake name does not appear as text anywhere in the zip, and there is no `own_name` or `glyph` file.

Glyph fixture: with the glyph box on, each glyph image holds one character and no neighbour, and neither the path nor the manifest records a row or a board position. Filenames use random ids, not a counter. With the box off, those files are absent. With the own-name box off, `crops/own-name.png` is absent.

Name rebuild fixture, required: seed at least three fake names. Each name is at least four characters, the names are distinct, and none is a prefix of another. Mark every character as a wrong glyph. Build one bundle with the glyph box on. From the zip alone, none of the seeded names can be rebuilt. In particular:

- Each seeded name contributes at most 2 glyph images.
- Each glyph entry has only the file fields plus `id`, `reader_guess`, `confidence`, and `correct_char` when the test filled it. It has no name, index, or position.
- No filename, manifest field, zip order, or `files` order groups those glyphs by name or by their place in the name.
- Reading `reader_guess` or `correct_char` in filename order, manifest order, or zip order does not spell a seeded name.
- No pair of glyphs that the bundle ties together spells a seeded name, because the bundle does not tie them together.

Repeat-report fixture: use the same session and the same seeded names, each with more than two wrong letters. Build two bundles with the glyph box on. Each name contributes the same two letters in both zips. The two zips together do not contain a third letter from that name. Ids and order may differ.

Revision 2 fixtures, required:

- Version: a `bundle_version` 1 manifest without `system` passes. A `bundle_version` 1 manifest with `system`, or with category `crash` or `performance`, is a 400. Version 3 is a 400.
- `system`: every key present passes. A missing key, an unknown key, `cpu_threads` 0, or a `session_type` outside the list is a 400.
- `system.ocr` and `system.ocr_blocked_calls`: a manifest without either passes. `ocr` `on` or `off` passes. `ocr` `null`, a boolean or any other word is a 400. `ocr_blocked_calls` passes only with `ocr` `off`: with `ocr` `on` or left out it is a 400. With 64 call sites it passes and with 65 it is a 400. The keys `main.rs:1`, `detect/match_end.rs:1133 recognize_prepared` and `tests/ocr_switch.rs:7 Reader::read_cells` pass. Each of these keys is a 400: a key longer than 96 bytes, an empty key, a bare word (`player`), a sentence (`PLAYER said hi`), an absolute path (`/home/alice/src/main.rs:3966 recognize_prepared`), a path with `..`, `~`, `-` or an uppercase letter, a host and port (`192.168.1.20:3030`), a line of `0`, with a leading `0` or with 7 digits, two spaces, a space at either end, and any of `#`, `=`, `!`, `@`, `~` anywhere. A negative or fractional count and a count above 4294967295 are each a 400.
- Log-only `other`: a version 2 `other` report with `game: null` follows the log-only rules below. A version 1 `other` report still needs a game.
- Log-only: a `crash` report with `game: null`, nine read objects whose `value`, `confidence`, and `ocr_v1` are null and `suspect` is true, `session_id: "none"`, only `log.txt`, and both name consents false passes. The same report with a `crops/scoreboard.png` file, or with `own_name_included: true`, is a 400.
- `team_size: null` passes on a game report.
- A `crop` path other than `crops/scoreboard.png`, `crops/frame.png`, `crops/outcome.png`, `crops/rank.png`, or `crops/rank_banner.png` is a 400. `crops/outcome.png` with a class other than `outcome`, or `crops/scoreboard.png` or `crops/frame.png` with class `outcome`, is a 400.
- `crops/rank.png` and `crops/rank_banner.png` with class `rank_update` pass. Either one with another class, or `crops/scoreboard.png`, `crops/frame.png`, or `crops/outcome.png` with class `rank_update`, is a 400. A rank crop of exactly 2 MiB passes; one byte more is a 400 with `rank crop is over the size limit`, not a 413. Both rank crops at 2 MiB in one report pass. A rank crop declared as 500 bytes that is really 3 MiB, with its true sha256, is a 400 with `file size does not match the manifest`.
- Sync token: a create with a valid tracker sync token stores the report under the token's member and counts toward that member's daily cap together with session uploads. The same token on list, download, manifest, delete, and withdraw is 401. A token whose member is suspended or inactive is 403. An unknown token is 401, also while reports are off.
- Crash marker: the daemon removes `run.marker` on SIGTERM. While running it rewrites `last_seen` at least once a minute. Starting with a stale `run.marker` (dead pid, or a live pid that is not the tracker) produces `last_crash.marker` with the old `last_seen` and one WARN line. A live tracker pid in `run.marker` does not.
- Crash window: with a `last_crash.marker` whose `last_seen` is 26 hours before the report, `log.txt` holds lines from 30 minutes before that `last_seen` and from the 30 minutes before the build, and no lines from between those windows.

Reports-off fixture, required: with reports switched off, each report route returns 503 to a caller with a valid credential (a site session, or the sync token on create) and the body `{"error":"reports_disabled"}`. Nothing is stored. On that response the app shows "Reports are off right now", the saved zip is still on disk, and no automatic retry is queued. A later upload happens only when the member tries again by hand.

## 10. Out of scope and open questions

Out of scope for this change, and out of scope for the first build unless a later spec says otherwise:

- Uploading anything the member did not see in the preview.
- Training a model, building a dataset, or a labelling tool.
- Blur, pixelation, JPEG, or downscaling as a substitute for the solid fill.
- Sending a frame the classifier is not sure about.
- Putting another player's whole name in the bundle.
- Using the sync token for any report route other than create.
- Keeping reports on Contabo as a long-term archive.
- Windows or macOS capture.
- Committing real game captures as fixtures.

Follow-ups:

- Portraits in alpha.7: a native-template paste. A hero pack built from the game's own 256 px portraits (heroes-v2), downscaled to the board's size (74 px at 1440p, 56 px at 1080p) and distributed by the server like the current pack. A row whose portrait matches a template gets the template pasted, so no frame pixel of the portrait is copied and neither a faint nor a pinned overlay can reach the output. The earlier-capture rule in section 4 stays behind `COPY_PORTRAITS` until then. The current 95 px pack differs from board portraits by 8 to 17 levels on average, too much to see a short name over the art.

Open questions:

- Confirmation is the local-crop check in section 4 (other UI scales, 16:10, ultrawide, colourblind filters). Scoreboard name rows and `potg_name` may be sent as a first cut before that check. The synthetic fixtures do not confirm them.
- Overlay thickness is a first cut (40/1000 of the playfield). If a real bar is taller than that strip, the measurement pass has to widen it or the frame has to be dropped.
- The 6v6 portrait width and digit start need the same synthetic check: the portrait rectangle must cover the portrait, and the digit rectangle must cover every digit, with the name fill in between and no shared pixel.
- UI scale is not read from the game. Until it is, the field stays whatever the member types, or `null`.
- The private directory path is chosen by the API. The routes, the 10 MiB cap, 413, and 400 for a repeated JSON key are fixed in section 8.
- Hiding the member id from officers. USER chose to keep it for now (2026-10-11). It can become an option later.
- A single glyph cut from a rare name can still be recognisable. The box stays off by default, and a report keeps at most 2 glyphs from any one name, shuffled, with random ids. Dropping glyphs entirely would not change the rest of this contract.
- Training copies need a disk that has backups before anyone relies on them. Contabo is not that disk.
