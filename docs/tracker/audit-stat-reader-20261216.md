# Audit: Overwatch 2 stat reader (Scuffed Vision), 2026-12-16

Research and design only. No code, branch, PR, label or stored row was changed. Nothing was run on Soot or on any server.

- Code audited: fresh read-only clone of wip/0.7, commit 62b3ab3be451a4126f62f22f6975f5522d569874 (2026-12-16 07:48 +0100).
- Stored rows: stored rows export, local, not committed, 32768 rows. Audit population: the 14918 rows with recognizer cv-v8-noocr (2026-10-19 to 2026-12-15), which form 501 games (sessions). One row is one stored Tab capture of FrozenTear's own row.
- Postgame frames: 5864 unique postgame_*.png from pregame-daily, all 2560x1440, read with the scratch probe audit_cells (calls shadow::digits::read_board, same path as shadow_eval). Output probe/pg/cells.jsonl.
- Excluded: c535f2c8 (no training consent) and a crops review folder, local, not committed.
- Privacy: values and session id prefixes only. No names or BattleTags are written here.
- "Measured" means counted from these sources by script. "Guess" means not measured.

## 1. Headline

| stat | single-stat flagged cells (rows) | flagged cells incl. whole-row mark | final rows flagged incl. whole-row | final rows flagged, single stat |
|---|---|---|---|---|
| elims | 165 | 750 | 24 | 11 |
| assists | 73 | 658 | 13 | 0 |
| deaths | 8 | 593 | 13 | 0 |
| damage | 7 | 592 | 13 | 0 |
| healing | 139 | 724 | 16 | 3 |
| mitigation | 76 | 661 | 14 | 1 |
| total | 468 | | | 15 |

- 1323 of 14918 rows (8.9%) carry any flag.
- 585 rows carry the whole-own-row mark (hero plus all six stats), in 93 games. 582 of those 585 are monotonic-consistent with their neighbours, so the stored numbers are mostly plausible and the mark comes from the own-row lock, not from the digits.
- Displayed game = latest row of the session. 460 of 501 games (91.8%) have a final row with no flag at all. 41 final rows carry a flag: 13 whole-row, 15 single stat (elims 11, healing 3, mitigation 1), 4 hero only, 7 result only, 2 map only.
- Labelled digit benchmark at 62b3ab3b: 3240 cells on 45 boards (1440: 1440 cells, 1080: 1080 cells, oos: 720 cells). 3240 right, 0 wrong, 1 flagged (a right healing cell at conf 0.3446). The oos set includes 3 "friend" boards whose consent I could not confirm; without them it is 3024 cells on 42 boards, still 0 wrong.

Main finding: the unsure flags FrozenTear sees are mostly not digit misreads. On the labelled benchmark the digit matcher makes no errors, and on 78 unlabelled saved boards it flags 3 cells, all healing. Most stored flags come from the capture gate, held cells and the own-row mark (inference: the stored rows carry no flag reason and no confidence, so this cannot be split per row). The flags then stick, because the confirm rule never lets repeated agreeing unsure reads of a new value confirm that value.

## 2. Where unsure and suspect values come from

### By stat (single-stat flags, 468 cells)
Classification against same-hero neighbouring rows (out/flagged_cells.json):

| stat | flagged | equals a neighbouring stored value | between neighbours | other |
|---|---|---|---|---|
| elims | 165 | 143 | 14 | 8 |
| assists | 73 | 70 | 1 | 2 |
| deaths | 8 | 8 | 0 | 0 |
| damage | 7 | 7 | 0 | 0 |
| healing | 139 | 123 | 14 | 2 |
| mitigation | 76 | 69 | 6 | 1 |

Most flagged values equal a value stored on a neighbouring row of the same game, so they look like right values that were flagged, not wrong numbers. That is a consistency check, not ground truth.

Digit patterns in flagged values: elims value 2 in 79 of 165; assists value 1 in 56 of 73; mitigation contains a 3 in 74 of 76; healing contains a 3 in 53 of 139. On the labelled benchmark, cells with a 3 are not low confidence (elims cells containing 3: min conf 0.585), so the digit shape is not the main cause (guess: the gate's jump and rate caps or held cells cause these).

### By game end
15 final rows have a single-stat flag:

| session | stat | final value | stored rows in a row with that value at the end | value before |
|---|---|---|---|---|
| 3405b769 | elims | 39 | 3 | 35 |
| 3405be05 | mitigation | 535 | 14 | 0 |
| 9bb5a855 | elims | 33 | 1 | 30 |
| e4880d59 | healing | 2083 | 4 | 2060 |
| 8711a528 | elims | 39 | 2 | 36 |
| 04c77bc3 | healing | 1513 | 1 | 1313 |
| 15ebc43e | elims | 31 (wrong, board shows 39) | 1 (after a flagged 39) | 39 |
| e02793d1 | elims | 33 | 2 | 29 |
| ba41df8c | elims | 38 | 1 | 28 |
| d6c5e6dc | elims | 39 | 4 | 35 |
| 669d4c45 | elims | 32 | 2 | 31 |
| c766232a | elims | 38 | 1 | 37 |
| 2245be69 | healing | 6678 | 1 | 6669 |
| f2e8c38c | elims | 39 | 2 | 36 |
| 44a0ab7a | elims | 33 | 4 | 28 |

9 of 15 have 2 or more agreeing rows at the end, 5 of 15 have 3 or more.

### By time
Rows with any flag: October 540 of 2919 (374 whole-row), November 540 of 7556 (125 whole-row), December 243 of 4443 (86 whole-row).
Recent window, played 2026-12-11 to 2026-12-15: 45 games, 1398 rows, 68 rows with any flag. Final rows flagged: f2e8325e whole-row plus result, f2e83359 whole-row, f2e8c38c elims, 44a0ab7a elims, 44a17116 result, 44a012e6 result. So 2 of 45 recent games end with an unsure stat, both elims, both repeated (f2e8c38c 39 twice, 44a0ab7a 33 four times).

### By resolution, hero, screen type, position
- Resolution: all pregame-daily captures are 2560x1440 (FrozenTear, Soot). Stored rows have no resolution for other setups. 1080p evidence is only the labelled 1080 set (1080 of 1080 right) and 18 unlabelled 1080 boards (0 suspect cells).
- Hero: Wrecking Ball has 8740 of 14918 rows and 144 elims flags (1.6%). Other heroes have too few rows for a stable rate.
- Screen type: stored rows are Tab boards. Postgame frames labelled before_end or after_end sometimes contain a board (see section 6).
- Position in game (335 sessions mapped to folders): stat-flag rate 2.99% on the last row, 3.69% at 1 to 3 rows before the end, 3.78% at 4 to 9 before, 3.19% at 10 or more before. Flags are not concentrated at the end; what is different at the end is that there is no later Tab to settle them.
- Hero swaps: 257 hero changes within games; 19 were followed by a stat flag within 3 rows.
- team_size is recorded only from about 2026-12-01.

### FrozenTear's corrections
11 games have corrected stat fields. Only 1 differs from the stored final: 087e7b49, stored elims 28, corrected 38. The other corrections equal the stored final value.

## 3. How confirm, hold and steady logic works, and when it fails

- Digit matcher shadow/digits.rs (cv-v8 template matcher, OCR off): SUSPECT_CONF = 0.35, plus flags for grammar, digit count, leading zero, thousands separators, rival > 0.5, ink_left, obj < 0.55, MIN_INK_PER_GLYPH 0.15. pair_margin covers only 4 vs 6, 4 vs 1 and dim 0 vs 3.
- Capture gate capture_gate/: holds on Monotonic, RateCap, Jump, DigitInject, Unread. JUMP_MAX = [4, 4, 2, 4000, 2500, 2500]. A held cell stores the reader's best guess, flagged (daemon/tab/commit.rs, daemon/tab/cells.rs note_gate_suspects: "The flag stays when the stored number is the one the gate kept").
- Own row detect/own_row.rs: an unconfirmed or suspect own row marks all own-row fields (mark_own_row_suspect); a dimmed header gets the same mark.
- Confirm rule stat-tracker-core/src/unsure_rule.rs, confirm_stat:
  - A sure read at or above the confirmed value confirms it.
  - An unsure read confirms only if it equals the already confirmed value (AgreesWithSure).
  - Otherwise the read is unsettled. After UNSURE_AFTER_READS = 3 unsettled reads in a row the cell is Unsure; at game end any unsettled cell is Unsure (UnsureAtEnd).
  - It is applied only in the UI and only to the latest game (stat-tracker-ui/src/unsure_reads.rs, games/stat_reads.rs). Older games keep their stored flags.
- shadow/confirm.rs frame-to-frame confirmation (both neighbours sure and equal, within 120 s) is for the shadow log only.

### Double-confirmation finding
FrozenTear's guess is right in substance. There is a confirmation rule, but it cannot confirm a new value from unsure reads:
1. An unsure read of a new value never confirms it, however many later unsure reads agree with it. Only a sure read can confirm a new value.
2. At game end there is no later Tab, so a value first read near the end as unsure ends Unsure (UnsureAtEnd).

Examples (stored rows):
- 44a0ab7a, 2026-12-14: elims 28 sure, then 33 flagged on rows 32210 to 32213, four agreeing rows, final flagged.
- d6c5e6dc: elims 35 sure, then 39 flagged on four rows, final flagged.
- 3405b769: ends 39 flagged on three rows.
- f2e8c38c: 36 sure, then 39 flagged twice, final flagged.

Counterexample that limits any agreement rule: 15ebc43e, elims 31 sure on rows 22656 to 22658, then 39 flagged (22659), then 31 flagged at the end (22660). Correction (16 Dec, checked against the saved kit crop of the final capture, which shows 39): the 39 was right and the final 31 is the wrong read, a drop back to an old value. Also 9bb50f3f, assists 17, then 23 flagged once, then 17 flagged. Both wrong reads were single, not repeated.

Replay of the rule on stored rows (approximate: the rule uses pre-gate reader values, the stored rows hold post-gate values): 22 games get at least one stat Unsure. The rule clears 8 whole-row-marked finals per stat when the last unsure value equals an earlier sure value. Two games replay Unsure for elims while stored clean because of unflagged drops: 087e7b49 (33 then 28, 38 then 28) and 13c3fc57 (33 then 29). Commit be10bffb (#701, 2026-11-17) describes these. No stored drop inside a same-hero run after 2026-11-15.

Other flag behaviour, stored rows: the same value goes from unflagged to flagged on the next row e 18, a 18, h 13, mit 4, d 2, dmg 2 times; some are on an identical board (3405bbe3 rows 18106 to 18107, elims 2). Cause not established.

## 4. Per-stat confidence thresholds (scope addition)

### What can be measured
The labelled benchmark has 0 wrong cells, so the false-accept rate at any threshold cannot be measured directly. Every threshold accepts 0 wrong labelled cells. What the benchmark can measure is coverage lost: right cells that would fall below the threshold and stop being accepted on their own.

95% upper bounds (0 events): per stat 0 of 540, upper bound 0.55% wrong; all cells 0 of 3240, upper bound 0.093%. Cells on one board are not independent; at board level 0 of 45 boards wrong gives an upper bound of 6.4%. With the 3 friend boards removed: 0 of 504 per stat, upper bound 0.59%.

### Coverage lost on the labelled benchmark (45 boards, 540 cells per stat)
A cell is lost if its confidence is below the threshold or the current reader flags it.

| stat | current rule (0.35 + other flags) | 0.40 | 0.45 | 0.50 |
|---|---|---|---|---|
| elims | 0 (0.0%) | 1 (0.2%) | 2 (0.4%) | 6 (1.1%) |
| assists | 0 (0.0%) | 0 (0.0%) | 4 (0.7%) | 9 (1.7%) |
| deaths | 0 (0.0%) | 4 (0.7%) | 14 (2.6%) | 23 (4.3%) |
| damage | 0 (0.0%) | 1 (0.2%) | 6 (1.1%) | 16 (3.0%) |
| healing | 1 (0.2%) | 2 (0.4%) | 4 (0.7%) | 8 (1.5%) |
| mitigation | 0 (0.0%) | 2 (0.4%) | 8 (1.5%) | 14 (2.6%) |
| boards with at least one lost cell | 1 of 45 | 8 of 45 | 27 of 45 | 39 of 45 |

Lowest confidences of right cells: elims 0.368, assists 0.42, deaths 0.375, damage 0.352, healing 0.345, mitigation 0.353.

By resolution, cells lost (of 240 at 1440, 180 at 1080, 120 oos), thresholds 0.35 / 0.40 / 0.45 / 0.50:
- 1440: E 0/0/0/4, A 0/0/0/0, D 0/0/8/8, DMG 0/0/0/1, H 1/1/3/6, MIT 0/0/3/6
- 1080: E 0/1/1/1, A 0/0/2/6, D 0/4/6/11, DMG 0/1/5/12, H 0/0/0/0, MIT 0/0/2/2
- oos: E 0/0/1/1, A 0/0/2/3, D 0/0/0/4, DMG 0/0/1/3, H 0/1/1/2, MIT 0/2/3/6

Unlabelled saved boards, all rows, current reader (coverage cost only, no labels): 1440p 60 boards, 720 cells per stat, 3 suspect (all healing). Cells below 0.45: E 1, A 5, D 8, DMG 1, H 14, MIT 9. 1080p 18 boards, 216 cells per stat, 0 suspect. Cells below 0.45: E 1, A 4, D 6, DMG 6, H 0, MIT 3.

### Evidence that low confidence does mark bad reads, outside the labelled set
Postgame end boards, matched by session folder, best-matching row compared with the stored final row:
- Flagged final elims values matched the end board: 8711a528 (39, end-board elims conf 0.27, flagged) and e02793d1 (33, conf 0.25, flagged). Whole-row 15ebc501: end board agrees on all six, not flagged.
- 087e7b49: stored final elims 28 unflagged, corrected 38. The end board reads 38, conf 0.255, flagged. Here the wrong stored value was unflagged and the right end-board value was flagged.
- Wrong or unreadable end-board reads (dimmed, detected as team 5, or false board detections) had confidence 0 to 0.30 and were flagged in every case seen.
So on end boards the bad reads sit below 0.35. This is a small sample and not the Tab path.

### Recommendation
- Keep the per-read acceptance threshold at the current 0.35 for all six stats, together with the existing non-confidence flags (grammar, rival, ink, own row, gate). Raising it to 0.40 to 0.50 loses 0 to 4.3% of right cells per stat and makes 8 to 39 of 45 labelled boards lose at least one cell, with no measured drop in false accepts, because there are no wrong labelled cells to remove.
- False-accept rate at 0.35 on the labelled benchmark: 0 of 3239 accepted cells observed, upper bound 0.092% per cell; per stat upper bound 0.55% (540 cells each, healing 539 accepted).
- Do not use one threshold to decide the final value. Use the threshold only to decide whether a single read is sure. Decide the final value with the cross-frame rule in section 5.
- This recommendation holds only for the setups in the benchmark. It is not evidence for other UI scales, colorblind filters or languages.

### Below the threshold: flag, retry or drop
- Never drop a value silently. Dropping hides the problem and loses the number.
- During a game: retry on the next Tab. Stats only grow, so the next Tab is a fresh read of the same or a higher value. Until then show the last confirmed value, without an unsure mark if it is confirmed, as the current rule does while unsettled (fewer than 3).
- At game end: flag, do not drop. Keep the best value and mark it unsure only if neither cross-frame agreement nor an end-screen board confirms it.
- A held cell should keep the flag reason (gate, own row, digit) so later analysis can split the causes. Today stored rows do not record it.

## 5. Should agreement across frames count toward acceptance?

Yes, with guards. Measured on stored rows, cv-v8-noocr.

Flagged single-stat runs (consecutive flagged rows with the same value and hero), and what the next row of the same hero shows. "3" in the length column means 3 or more.

| stat | runs | runs of length 1: end / higher / lower / same sure | runs of length 2: end / higher / same sure | runs of length 3+: end / higher / same sure / lower |
|---|---|---|---|---|
| elims | 96 | 4 / 33 / 2 / 13 | 4 / 8 / 3 | 3 / 12 / 2 / 0 |
| assists | 32 | 0 / 4 / 2 / 5 | 0 / 3 / 4 | 0 / 1 / 8 / 1 |
| deaths | 8 | 0 / 4 / 0 / 1 | 0 | 0 |
| damage | 7 | 0 / 4 / 0 / 1 | 0 | 0 |
| healing | 60 | 2 / 16 / 0 / 3 | 0 / 12 / 3 | 1 / 18 / 3 / 0 |
| mitigation | 28 | 0 / 10 / 0 / 3 | 0 / 4 / 0 | 1 / 9 / 0 / 0 |

"Higher" means the stat rose later, which fits a right value but does not prove it. "End" means the run reaches the last row of the game. Some runs are also followed by a hero change (assists 2, healing 1, mitigation 1) or by the same value still flagged.

Known wrong reads were all single reads: 15ebc43e elims 31 at the end (the board shows 39), 9bb50f3f assists 23 once. No repeated wrong flagged value was found in the stored rows. The one known wrong stored final, 087e7b49 elims 28, was unflagged and repeated, and it was a drop below an earlier value (33, then 38). So agreement alone is not enough; it must also refuse a value below an earlier sure value of the same hero.

Final single-stat flagged cells, 15 in total: 9 have the same value on 2 or more stored rows at the end and are not below the previous value. A rule "accept at game end if the unsure value was read on at least 2 Tabs in a row, is not below the last sure value, and no later row shows a different value" would accept those 9 and leave 6 flagged: 9bb5a855 e 33, 04c77bc3 h 1513, 15ebc43e e 31, ba41df8c e 38, c766232a e 38, 2245be69 h 6678. Warning: 15ebc43e e 31 is the wrong value (the board shows 39), yet it would be accepted by the existing "unsure read agrees with the earlier confirmed value" path, since 31 was sure before the 39. Any rule must also refuse a value below a later unsure read that the board supports, so this case needs care before the end-of-game rule ships.

Caveat: these are stored post-gate values, and whether the 9 are right is not verified by labels, except 8711a528 (39) and e02793d1 (33), which the end board also reads. Small sample: 9 accepted, 0 known wrong, exact 95% upper bound on wrong accepts 28.3%. So the rule is promising but not proven.

Proposed design (not implemented):
1. A single read at or above 0.35 and not flagged by the other checks is sure.
2. Below that, the read is unsure and the next Tab is the retry.
3. At game end, an unsure value is accepted if it equals the confirmed value, or if it was read on 2 or more consecutive Tabs, is at or above the last sure value, and is not contradicted by a later row.
4. Otherwise flag it as unsure. Never drop it.
5. If a clean end-screen board exists, use it as an extra check (section 6), but only when it is read cleanly.

## 6. Postgame frames and end-screen boards

5864 frames scanned: 147 detected as a board, 5717 not a board (5614 "header labels not found", 91 "implausible header spacing", 12 "OverBudget").
- Boards by label: after_end 130, before_end 23, end_title 5, rank_update 1. In 75 session folders.
- Detected team size and dimmed header: 6 not dimmed 125, 5 not dimmed 14, 5 dimmed 6, 6 dimmed 2.
- On the 127 boards detected as team 6 and not dimmed, 1524 cells per stat, suspect cells: E 40, A 35, D 36, DMG 38, H 43, MIT 36. Most of these come from a few whole-board failures.

Reconciliation with stored finals, sessions mapped one-to-one to a folder (out/sess_folder2.json, which is imperfect):
- Clean end board (team 6, not dimmed): 54 games. The stored final six values appear on an end board in 53: 49 clean finals on the last board, 1 clean final on an earlier board but not the last, and 3 flagged finals. 1 clean final did not match: 087e7b49, where the end board has the corrected elims 38 and the stored final has 28.
- End boards detected as team 5 or dimmed: 12 games, 8 agree on all six values, 4 do not.
- 244 mapped games had no board frame in their postgame folder.

Flagged finals with an end board: 8711a528 elims 39 (end board 39, flagged at conf 0.27), e02793d1 elims 33 (end board 33, flagged at conf 0.25), 15ebc501 whole-row (end board agrees, not flagged). The end board reads the same value with the same reader, so it confirms that the value was on screen, but it inherits the same low confidence on values like 39 and 33.

### The mass-unsure boards
The boards with 58 to 59 suspect cells, 2 of them with dimmed headers, are false board detections: the frames show no scoreboard.
- 20261103_220057 postgame_06 (after_end, detected team 5, dimmed, 59 of 60 suspect, 32 cells with no value): the end lineup screen, no scoreboard.
- 20261112_221350 postgame_09 (after_end, detected team 5, dimmed, 58 of 60 suspect, 28 with no value): a dark postgame scene, no scoreboard.
- 20261107_212441 postgame_20 (after_end, detected team 5, not dimmed, 59 of 60 suspect, 26 with no value): gameplay view with the kill feed and score overlay, no scoreboard.
The values read are nonsense or empty (for example 71794618, 1472294, 10582, 100046), and confidences are 0 to about 0.15 for almost every cell. So the reader did flag nearly everything, which is the right outcome for the cells, but the board should not have been detected at all. The same pattern appears on 20261105_225743 postgame_07 to 09 (dimmed, 60 of 60), 20261115_225230 postgame_02 to 04 (end_title, dimmed) and 20261115_223738 postgame_11 (team 6, 72 of 72).

Correction (16 Dec, from Chief of Staff's check in a local capture check, not committed): these 3 detections came from the audit harness (examples/audit_cells.rs), which calls digits::read_board directly. That path needs only six header blobs and detect_team_size falls back to 5. The live Reader::read_board_timed rejects all three: postgame_06 returns team_size_unknown, postgame_09 and postgame_20 return not_found (has_stat_rows), and the Tab path also runs preflight_scoreboard first. All three were timed postgame_dump saves at 4.25, 9.01 and 22.51 s, not Tab captures. So the not-a-board guard already exists in the live reader; no new guard is needed. Consequence: run end-screen reconciliation through the live reader, not digits::read_board.

## 7. Ranked fixes

| # | fix | expected gain | effort | risk | how to prove |
|---|---|---|---|---|---|
| 1 | At game end, let an unsure value be accepted when it was read on 2 or more consecutive Tabs, is at or above the last sure value, and no later row disagrees | measured on stored rows: 9 of 15 final single-stat flagged cells would be accepted, 0 known wrong among them (upper bound 28.3%); in the recent window both unsure elims finals (f2e8c38c, 44a0ab7a) | small, in unsure_rule.rs | repeated wrong reads could be accepted; none seen, but sample is small | replay on the 501 games: count final unsure cells before and after, and check every newly accepted value against labels or corrections |
| 2 | Record the flag reason and the confidence with each stored cell | no accuracy gain by itself; makes the causes measurable | small | storage change, needs API agreement | count flags by reason on new captures |
| 3 | End-screen board reconciliation for the final values, run through the live Reader::read_board_timed (its existing guard rejects the 3 false boards) | measured: 53 of 54 games with a clean end board agree with the stored final; catches 087e7b49 | medium, spans Tracker capture | false board detections (section 6) and low confidence on 33 and 39 | label end boards of the games with flagged finals and compare |
| 4 | Clear a stored flag when a later sure read shows the same value | measured: cleared on next row with same value a 18, e 18, h 9, mit 3, d 1, dmg 1 | small | low | count stored flagged cells before and after on replay |
| 5 | Own-row lock: reduce whole-row marks | measured: 585 rows, 13 final rows | medium, Tracker owns own-row detection | marking the wrong row would store other players' stats | whole-row marks per game before and after |

Not recommended: raising the confidence threshold (section 4), and digit pair checks for 2 and 3 as a first step (labelled cells with a 3 are not low confidence).

## 8. Proof plan
- Benchmark: labelled digit sets, 3240 cells on 45 boards (3024 on 42 without the 3 friend boards), plus a game-level set built from the 501 cv-v8 games with their stored rows and FrozenTear's corrections.
- Held-out split: tune any rule on games before 2026-12-01, test on 2026-12-01 to 2026-12-15. Labels are never edited to change a number.
- Metrics per stat: wrong accepted cells, false-accept rate with 95% upper bound, coverage (share of cells accepted), final unsure games per stat.
- Needed before and after: final single-stat unsure cells per stat (now elims 11, healing 3, mitigation 1, others 0), wrong accepted finals (now 1 known, 087e7b49), labelled cell accuracy (now 3240 of 3240).

## 9. Gaps
- Stored rows are FrozenTear's 1440p captures only. Friends on Linux Mint X11 and KDE Wayland at 1080p are covered only by labelled boards, not by stored game rows.
- UI scale, colorblind filters and client language are not recorded in the data. Hero icons avoid language for heroes, but nothing here measures colorblind filters.
- Stored rows have no confidence and no flag reason, so per-row causes are inferred.
- Session to folder mapping is imperfect (ok 335, odd 27, none 139), so end-board comparisons cover part of the games.
- The 3 friend boards in the oos set have unconfirmed consent.
