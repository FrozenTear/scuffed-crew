# Tracker design specs

Read this file before building from `spec.md`, `switch-spec.md`, `companion-spec.md`, `ban-winrate.md` or `audit.md`. It records where the specs came from, what has shipped, a decision that overrides part of `switch-spec.md`, and the places where the specs no longer match the code.

## Provenance

| File here | Copy of | Written against |
|---|---|---|
| `spec.md` | UX Spec's status pill and pinned Settings bar spec, from the bot computer | `wip/0.6` at `9ec2bb662cbd3894d4e399006d3958351474e820` |
| `switch-spec.md` | Design System's Settings switch spec, from the bot computer | `wip/0.6` at `9ec2bb662cbd3894d4e399006d3958351474e820` |
| `companion-spec.md` | UX Spec's companion pages spec, copied in #892 | `wip/0.6` |
| `ban-winrate.md` | UX Spec's win rate when a hero was banned spec (issue 779), from the bot computer | `wip/0.6` at `9ec2bb662cbd3894d4e399006d3958351474e820` |
| `audit.md` | UX Spec's Settings and start/restart audit, from the bot computer | `wip/0.6` at `9ec2bb662cbd3894d4e399006d3958351474e820` |
| `frames/` | UX Spec's frames, phone review sheets and the switch state sheet, all sample data | see `frames/INDEX.md` |

Both were copied byte for byte in #895 (commit `2a7fb9dcda1beb0cfbe8055a9444169671196ef0`). Original sizes and MD5s (md5sum):

| File | Bytes | MD5 |
|---|---|---|
| `spec.md` (original) | 18369 | `ad61e73e3bd597ed6deb969fa075b02b` |
| `switch-spec.md` (original) | 9870 | `55406e7beb439821c991643a9132dc44` |

After #895, the copies differed from the originals only by a personal name redaction on line 3 of each file: a person's name became `FrozenTear` in the prose of `switch-spec.md`, and a directory name in a path in `spec.md` became the placeholder `<home>`. Sizes and MD5s after that redaction were `spec.md` 18369 bytes, `256592ab83360de9b3554d0684556bea`, and `switch-spec.md` 9874 bytes, `35f3214fc4a7b8ae33bdfb5d9fbd05e8`.

This move then updated the frame, sheet, and switch paths in `spec.md`, and the `run_verb` line reference. Later a status sentence was added at the start of line 3 in `spec.md` and `switch-spec.md`; no line number moved, and the rest of the text is as it was. Current sizes and MD5s:

| File | Bytes | MD5 |
|---|---|---|
| `spec.md` (in repo) | 18566 | `91e3bc46420252b1fe8fb77bc1653e50` |
| `switch-spec.md` (in repo) | 10087 | `cc91ec756b5ce74522fe69fe5caf00ef` |

No `cmp` against the external originals was possible when this README was written: the original files are not reachable from the repo or from the review. The original numbers above are the ones stated when the copies were made, and they match the files at `2a7fb9dc`.

## Status

- `spec.md` section 1 (status pill): shipped as #904 (for #775), merged into `wip/0.7` as `4aa6c41243aa068ab23111af960e1e9ee7e41631`.
- `spec.md` section 2 (pinned Settings bar): shipped as #921 (for #776, plan item T7), merged into `wip/0.7` as `c8dfcc67a1b47f4bc1f340af02e539e3bf50f500`.
- `switch-spec.md` (one switch control): #777, not built as of 0.8.0-alpha.2. It was planned for 0.7.1. `settings_rows::switch` is still the iced toggler with an On or Off word, and the overlay shortcut is still a checkbox.
- `companion-spec.md` section 3 (auto-advance and auto-return): wired for #1149, #1156, #1157 and #1158. A recognized hero ban is the lock the page jumps on. A current hero select does not move the page, because on ocr-v1 it can be the in-match Assemble Your Team screen. A hero select or hero ban screen going away with no known screen after it is the match start, and a confirmed result is the match end. See the "How the tracker sees the stages today" note in section 3.
- `companion-spec.md` pages: Tonight, Map vote (section 6), Bans and picks (section 4) and Matchup are built. Tip (section 5) is not: nothing opens it.
- `ban-winrate.md`: shipped as #911, in the top tabs layout only. The classic sidebar is #912.
- `audit.md`: a record of 19 Nov 2026. The status pill (#775) and the pinned bar (#776) came out of it.
- `teammate-pairings.md`: shipped as #1298 (0.7.1-alpha.1). Crew on the site is drawn disabled, and cards size to their content since #1306.
- `mobile-nav-1301.md` (website, not the tracker): shipped as #1304.

## Decided: Q7 = A, switches stay instant

FrozenTear decided on 27 Nov 2026 at 11:43 Oslo: switches stay instant in 0.7.0. `spec.md` holds as written (sections 1.5 and 2.1 to 2.5).

Not in force, do not build:

- `switch-spec.md` lines 112 and 113: "Flipping a switch marks the form dirty and waits for the pinned save bar" and "Discard on the save bar puts the switch back to the saved value."
- `switch-spec.md` line 51, the aside about the "dirty-and-save behaviour" going through `edit_switch`.

What this means:

- A switch flip writes at once, as it does today. It cannot be discarded; it is undone by flipping back.
- #776 counts and saves the three typed draft groups plus `changes_waiting`, as `spec.md` 2.2 and 2.3 say. No switch call site changes.
- #777 is look and keyboard only, with no tie to the Settings bar.

Apart from the status sentence on line 3, the spec text is left as copied. This section is the override.

## Known conflicts

The specs were written against `wip/0.6`. Some passages conflict with code merged since, or with each other. The full list (R3 to R26) and the evidence are in the #895 review: https://github.com/FrozenTear/scuffed-crew/pull/895#issuecomment-7216135399.

#921 resolved the three #776 items below. #881 records decisions D1 to D10, accepted on 27 Nov 2026. D1 to D5 settle these three: the bar is its own slot under the page and the fixed inset stays (D1), the toast sits above the bar (D2), Tab goes to the status pill and then to the bar buttons that are showing (D3; with nothing typed there is no Discard, and a plain Save can sit between Discard and Save and start), the two counts stay separate (D4), and a stopped tracker with changes waiting shows Start tracker (D5). Apart from the status sentence on line 3, the spec text is left as copied.

- **2.7 bottom padding against #894 / #806.** `spec.md` line 223 wants the page to gain bottom padding while the bar is visible. #894 (the fix for #806) made the bottom inset fixed and keeps the prompt layer always in the tree, because a layer that comes and goes resets the page scroll. A bar built as 2.7 reads brings #806 back. The bar also does not fit in today's inset alongside a toast and the restart prompt.
- **2.8 Tab order.** `spec.md` line 230 says Tab from the last Settings control moves to Discard, then the primary button. iced 0.14 buttons and togglers take no keyboard focus, and Tab with no field focused already goes to the status pill. The bar needs its own focus handling and an order against the pill; the spec gives none.
- **The count against the stopped-tracker rule.** `spec.md` line 136 counts the two kinds separately (copy at lines 147 to 151 shows N and M), but line 153 defines "the count" as their sum. A draft group counts as 1 but becomes one per key in `changes_waiting` once saved. With the tracker stopped and saved changes waiting, line 143 and line 203 keep the bar, line 181 hides it, and line 87 keeps the count.

## Still do not build this literally

This still applies to #777:

- **Stale line references.** Several `file:line` references in `spec.md` (`nav.rs`, `app.rs`) and all ten `settings_cards.rs` references in `switch-spec.md` no longer land on `wip/0.7`. `switch-spec.md` line 9 says to build against its file:line list; look the symbols up by name instead. The review lists the current lines.

## Moved into this folder

These were on the bot computer only. They now live here:

- `frames/`: the frames (`spec.md` line 3), listed in `frames/INDEX.md`.
- `frames/sheets/`: the phone review sheets (`spec.md` line 3).
- `audit.md`: the audit with file:line refs at `wip/0.6` `9ec2bb66`, cited by #775, #776 and #777.
- `frames/switch-spec.png`: the switch state sheet (`spec.md` line 243).
- `ban-winrate.md`: UX Spec's issue 779 spec, which #911 built from.

`spec.md` line 243 names Design System's switch spec, which is `switch-spec.md` in this folder.

The redesign shots that `switch-spec.md` line 9 cites are in the repo, at `crates/stat-tracker-ui/docs/redesign-shots/`.
