# Design: Tab board hero reader (issue #780)

Status: built. The design is from 16 Dec 2026 (#1271). The `board-v1` reader and `teammate_heroes` shipped in 0.7.1-alpha.3 (#1309, #1311), and `enemy_heroes` in 0.8.0-alpha.1 (#1395). All of it is off by default and stays on this computer. The names extension (section 9) is not built. The text below is the design as written; where it differs, the code is right.

Code read at FrozenTear/scuffed-crew wip/0.7 62b3ab3b. Privacy rule from docs/api/stats-privacy.md at 189776e6.

Scope of this change of plan: the full board reader comes first. It reads every player's hero on the Tab board (10 players in 5v5, 12 in 6v6), each with a confidence, and labels each slot with its team (own or enemy) and its row. The enemy reader (0.8) is a selection of the enemy block from the same board read. Names stay out: nothing here reads, crops, stores or prints names or BattleTags. The names extension is a confirmed 0.8 target, local only (section 9).

Labels used in this doc: **measured** means a number from a run on the box, with the set named. **Guess** or **proposal** means not measured.

## 1. What the reader returns

One board in, one list of slots out:

| field | meaning |
|---|---|
| team | own (upper block) or enemy (lower block) |
| row | 1 to 5, or 1 to 6 in 6v6, top to bottom within the team |
| hero | hero key, or none |
| state | hero, skull (dead, hero hidden), placeholder, empty, unknown (below the gate) |
| confidence | match score of the best class, 0 to 1 |
| lead | best score minus second best score |

The own row is the member's own slot. It is kept in the board read (so the board can be checked against the own hero the tracker already stores) and left out of the teammate field (section 6).

Interface, same shape as the rest of Vision's work: a crop goes in, a value and a confidence come out. Here the crop is the scoreboard region and the value is the slot list.

## 2. Architecture

The reader reuses the tracker's own portrait matcher, shadow/heroes.rs (HeroSet::read_frame), with the 10 Dec hero packs (heroes-v2 20261210.1 for 1440p-scale boards, heroes-v2-1080 20261210.1 for 1080p-scale boards, heroes-v1 as fallback).

Pipeline per scoreboard frame:

1. **Board region.** The scoreboard frames the tracker already captures are the input (Tab boards during a game and the post-match scoreboard). A full screen is cut to the scoreboard region with the existing crop_scoreboard_rect; a saved scoreboard crop is used as is. If the header bar is clipped on the left (5v5 boards wider than the fixed crop), read_frame re-crops further left (clipped_header_pad). Vision owns this portrait cut.
2. **Header and rows.** find_header finds the light header bar. find_rows splits each team block into rows using the role-icon column. Pitch comes from the block itself, so match boards, Practice Range boards and history team screens share one path.
3. **Team size.** The tracker team-size scan (frame/layout.rs scan_rows) is not used, because it samples the name strip. Instead the matcher runs for team size 5 and 6, and the size with the higher mean slot score is kept. If 6 wins but the last enemy row has little role-icon brightness compared with the row above (relative value under 0.5), the board is taken as 5v5, because that sixth row then sits in the legend strip below the enemy block. The role-icon check reads only the role-icon column, never the name column. (Measured: on the 95 example boards the fit alone picked the size every time; the role-icon rule did not fire. It is a guard, not yet shown to be needed.)
4. **Portrait box.** portrait_box: right of the role-icon square, 0.46 * (row_h + 2) from the header's left edge, row_h square. This is the only part of a row that is cut.
5. **Match.** The portrait interior is area-resized to 40x40 colour and compared with each template by zero-mean normalised correlation over the template's foreground mask, with small shifts and scales 1.0 and 0.9. Classes: one per hero, plus placeholder, skull and empty.
6. **Gate.** Accepted when score is at least MIN_SCORE 0.65 and lead at least MIN_LEAD 0.10. Otherwise the slot is unknown and names no hero. Placeholder, skull and empty never name a hero.
7. **Slot labels.** Rows 0 to team_size-1 are own, the rest enemy. Row numbers restart at 1 for each team.

CPU cost: the matcher is already in the tracker as a shadow reader and runs per board, not per frame of gameplay. Not measured for this doc.

Ownership: Vision owns steps 1 to 7 behind the one interface. Scuffed Tracker owns capture, when a scoreboard frame is taken, per-game storage, sync and the app. Scuffed API owns the server fields.

## 3. Resolution handling

- The pack is picked by board height: boards above MAX_1080_CROP_H (881 px) use heroes-v2, smaller boards use heroes-v2-1080.
- Geometry is relative (header bar and row pitch), so other resolutions and UI scales move the boxes with the board rather than needing fixed pixels. Whether that holds outside 1440p and 1080p is a guess until measured.
- Aspect ratios other than 16:9: crop_scoreboard_rect is the existing full-frame cut. Not tested here.
- Colorblind filters change team colours. The matcher removes the team-colour background by mask and uses normalised correlation, which is less sensitive to colour shifts, but this is not measured.
- Non-English clients: heroes are read from icons, so client language should not matter. Names are not read at all.
- Covered by data today: 2560x1440 (Soot, DP-3) and 1920x1080. Not covered: other resolutions, UI scales, colorblind filters, friends' setups (Linux Mint X11, KDE CachyOS Wayland), non-English clients.

## 4. Mid-game swaps

- Each Tab press gives one board read. A slot's hero can change between reads when a player swaps.
- The agreed field keeps one hero per slot: the last seen, with the final scoreboard winning (section 6). The reads count says how many board reads fed the slot.
- Limit: a slot is a board row, not a person. If the board re-sorts rows, or a player leaves and another takes the slot, the last seen hero of that row can belong to a different player. Measured hint: in daily session 20261101_213049 one postgame frame shows own rows 2 to 4 in a different order than the other frames of that session, with the same heroes. So row order is not always stable across frames of one session. The final scoreboard is the tie breaker by design.
- Skull slots (player dead when Tab was pressed) do not change the stored hero: the slot keeps the last hero read on that row.

## 5. Few Tab presses and 6v6

- Few Tab presses: a game with no Tab board and no post-match scoreboard gives no read. The field is then None, and the game is still recorded with a warning. A game with one read stores that read.
- 6v6: find_rows splits each block into 6 rows when team size 6 is chosen. The teammate field then has 5 slots (own row excluded), against 4 in 5v5. The enemy block has 6 slots in 6v6.
- Measured: the example read 60 distinct 6v6 and 11 distinct 5v5 boards at 1440p, and 24 6v6 boards at 1080p. No 5v5 board at 1080p was in the example run.
- Lower last enemy row scores: on 6v6 boards the enemy row 6 often scores lower (0.66 to 0.83) than other rows, while still passing the gate. Guess: the row sits near the bottom edge or under an overlay. It should be watched in the benchmark.

## 6. Per-game field (agreed with Scuffed Tracker, the teammate_heroes field writeup, local, not committed; still needs FrozenTear's confirmation)

    teammate_heroes: Option<BoardHeroes>   // serde default

    BoardHeroes {
        reader: String,              // e.g. "board-v1"
        slots: Vec<BoardHeroSlot>,   // board row order, own row excluded; Some always has 4 slots (5v5) or 5 slots (6v6), never empty
    }

    BoardHeroSlot {
        hero: Option<HeroKey>,
        confidence: f32,
        reads: u16,    // frames that agreed on the last-seen hero
        frames: u16,   // board frames read for this slot
    }

- The reader owns acceptance: the confidence threshold plus the frame rule in section 13. It writes `hero: None` for any slot that fails. Site and Tracker show a slot only if `hero` is Some. `reads` and `frames` are for transparency and audit, not a display cutoff.
- Tracker floated `reads >= 2` and a 0.65 gate as placeholders. Section 13 proposes values from measurements: slot gate 0.65 / 0.10 (unchanged), board gate 0.75, and `reads >= 1` (no minimum above one agreeing frame). Shipped as `reads >= 1` for teammates and enemies. No false-accept rate for single reads has been measured yet.

- `None` at the top level means the reader was off or failed, including when frames were captured but none passed the board gate or when the own row cannot be found. `Some` always has 4 slots (5v5) or 5 slots (6v6), never an empty `slots` list. The game is still recorded, with a warning.
- Each slot holds one hero, the last seen. The final scoreboard wins.
- Upload: none. The field stays on this computer. If an upload is added later, it may carry only hero keys, `reads`, `frames`, confidence rounded to 2 decimals and the reader tag. Never names.
- In 0.8, enemy_heroes reuses the same type. Enemy slots are 5 in 5v5 and 6 in 6v6, in board row order.
- The reader reads portraits from the scoreboard frames the tracker already captures. Vision does the portrait cut.

Open points for Tracker:
1. How is the own row found without names? own_row.rs finds it by name-seed correlation, highlight and career hero. That module says it compares pixels and does not know what a name says, but it does look at the name area. Proposal: prefer highlight and career hero (a team has one player per hero, so the own team row whose icon matches the career hero is the member's), and leave the name seed out of this path. Needs Tracker's view.
2. Which frame counts as the final scoreboard, and how is it told apart from an in-game Tab board?
3. Answered: `reads` counts frames that agreed on the last-seen hero (matching the definition above and `src/bin/board_heroes.rs`), while `frames` counts every board frame read for the slot.
4. A slot that is unknown, skull or empty on the last board: keep the last hero seen earlier, or store hero None? Section 13 proposes keeping the last hero that passed earlier in the game, and None only if none passed. The example does this.
5. Where the warning for None lives (log, per-game status field, or both).
6. Closed: always keep one entry per teammate slot in board row order, with failed slots written as `hero: None`, so the slot count (4 in 5v5, 5 in 6v6) stays usable as a size fallback.

Open points for API: whether teammate_heroes is uploaded at all in 0.7.1, and the privacy gate before any upload (section 7). Answered for 0.7.1 and the 0.8.0 alphas: it is not uploaded.

## 7. Privacy check

Rules from docs/api/stats-privacy.md at 189776e6, "Teammate hero data (planned, 0.8)":

> Teammate hero pairing stats use only the hero a player played, never a name, for any player whose stats are public.

> If the system can recognize a player as a crew (clan or team) member and tie a hero to that specific person, that player's data is used only with their opt-in consent. Opt-in is off by default.

> Without opt-in, their slot is dropped. It is not counted as a random teammate, because the system did recognize them.

> A private member's games are never used in another member's stats, even if the opt-in is on.

> Teammates who are not crew members (random teammates) appear with their hero only. These stats never read, store or show their names.

How the board reader meets them:
- Heroes only. The only pixels cut are portrait boxes. The name and BattleTag columns are never cut, decoded, stored or printed.
- The stored field holds hero keys, `reads`, `frames`, confidence and reader tag. No names, no crops.
- Crops stay on members' machines unless they opt in.
- The reader itself does not tie a slot to a person. Crew matching and opt-in are server side (API), using uploads of the same game. The reader must not add anything that would let a slot be tied to a person.
- Recognized crew members without opt-in: their slot is dropped server side. Private always wins.

Check before upload (proposal): the upload payload for this field is validated to contain only hero keys from the known hero list, or a null hero (`hero: None`) for a failed slot that is still kept so the slot count stays usable, a confidence in 0 to 1 with 2 decimals, non-negative integer `reads` and `frames`, and the reader tag. A strict validator must allow that null hero. Any other key or string fails the check.

## 8. Working example (box only)

Code: docs/tracker/examples/780-board-hero-example (binary board_heroes). It compiles the tracker's shadow/heroes.rs and frame/geometry.rs from the read-only checkout at 62b3ab3b through #[path]. Not product code. The older enemy_heroes binary in the same crate is left from the earlier enemy-only pass.

Usage: board_heroes <packroot> <outdir> [--crops] [--panel] <image.png>...

Outputs: local, not committed
- board_slots.csv: frame, game, resolution, team_size, board_fit, team, row, frame_hero, score, lead, frame_slot, game_hero, confidence, reads, frames, decision, game_slot
- reads.jsonl: the same per frame, with the team size attempts
- crops/: 1118 portrait crops, 54 to 86 px on a side. No full frames or boards.
- checks/: labelled set reads and slot comparison, and a portrait sheet of the 1080p frames

Sources, FrozenTear's Soot frames only. The 2026-10-30 session (borrowed account) is excluded. No member data was used.

| source | boards | resolution | slots |
|---|---|---|---|
| daily postgame frames, 31 Oct to 9 Dec 2026, one frame per distinct board | 71 (60 6v6, 11 5v5) | 2560x1440 | 830 |
| hudson-20261210/frames1080 | 9 (all 6v6) | 1920x1080 | 108 |
| new1080/full | 15 (all 6v6) | 1920x1080 | 180 |

Results (measured):
- Daily 1440p, 830 slots: 823 hero, 3 empty, 2 skull, 2 unknown. Both unknown slots are empty enemy slots whose best class was empty but below the gate (eye check of the portrait crops).
- Hudson 1080p, 108 slots: 108 hero.
- new1080, 180 slots: 155 hero, 10 skull, 15 unknown. Eye check: the unknown crops are skull overlays, so no hero was hidden behind a wrong name and no hero was lost to a wrong crop as far as the eye check goes.
- Accepted hero slots: lowest score 0.656, lowest lead 0.125.

Accuracy against labels (measured):
- Set: the row portrait label file, local, not committed, labelled by eye by Scuffed Vision on 2026-10-08. 55 Tab boards scored (52 at 1440p, 3 at 1080p). The 9 match history team screens in the label file were not run.
- 660 labelled rows: 473 hero rows, 187 special rows (127 placeholder, 59 skull, 1 empty).
- Hero rows: 473 of 473 correct. 1440p: own 268/268, enemy 181/181. 1080p: own 12/12, enemy 12/12.
- Special rows: 187 of 187 gave no hero.
- Not held-out. The labels were made before the 10 Dec packs, but it is not checked whether any of these boards were used to cut pack templates. Treat as in-sample until a held-out set exists.
- Coverage gaps: 37 heroes appear in the hero rows. Heroes missing from the labelled hero rows include Ashe, Baptiste, Brigitte, Echo, Genji, Hanzo, Hazard, Illari, Lifeweaver, Lucio, Mauga, Mizuki, Sojourn, Symmetra and Venture. 1080p has only 24 hero rows.

## 9. Names extension for the 0.8 clan opt-in (confirmed 0.8 target, local only; design only)

Status: FrozenTear confirmed this as a 0.8 target (relayed by Chief, 16 Dec 2026). It is local only. The app reads board names on the member's own machine and matches them against the crew roster for teammate pairings. It uploads only an opted-in member id or a drop per slot, never a name. Nothing changes for 0.7.1, which reads no names.

Nothing reads names now. This section only says how names could be added later without redoing the core.

- Keep the core as it is: board region, header, rows, team size, portrait box, match, gate, slot labels. Names would be a separate optional stage that takes the same header and row bands and produces a per-slot identity decision, not a name.
- The name stage would live behind its own switch, off by default, and only run when the member and the clan have opted in.
- Output of that stage would be a slot to clan-member mapping or "not matched", decided locally. Raw names and BattleTags would not be stored or uploaded. The stored field would gain at most an optional member reference per slot, and only for opted-in members.
- Privacy: a recognized crew member's slot is used only with their opt-in, and without opt-in it is dropped. Private always wins.
- Because the portrait stage does not depend on the name stage, adding names later does not change hero reads, packs or the benchmark for heroes.

## 10. Release plan (scope only)

- 0.7.1: board reader, all players' heroes on the Tab board, icons only.
- 0.8: enemy reader, after the board reader. It selects the enemy block from the board read and stores enemy_heroes with the same type as teammate_heroes.
- Names extension: confirmed 0.8 target, local only (section 9). Design only here.

0.7.1 milestones, small PRs in order, each a draft with HOLD-MERGE:

1. **Benchmark set.** Build a held-out labelled set of Tab and scoreboard boards (see section 11), with per-row labels for team, row, hero or special state. Record sources and consent. Freeze it before tuning.
2. **Recognizer.** The board reader behind the one interface: board region, rows, team size without the name strip, portrait cut, match with the 10 Dec packs, gate, team and row labels. Benchmark report per stat slot group: per hero, per team, per resolution.
3. **Per-game field.** teammate_heroes as in section 6, owned with Scuffed Tracker, additive with serde default.
4. **Privacy gate.** Check that the field and any upload carry hero keys, `reads`, `frames`, confidence and reader tag only, and that no name area is cut or stored. Test with a payload validator.
5. **Switch.** The reader runs behind a switch, off until it meets the bar in section 11, tagged in uploads with its reader tag (proposed "board-v1").

## 11. Accuracy bar for 0.7.1 (proposal)

Proposed held-out set: **board-heroes-holdout-v1**. Tab and post-match scoreboard boards from FrozenTear's Soot captures that were not used to cut templates or tune thresholds, labelled by eye per row. Member boards only where the member opted in to training use. No borrowed-account sessions.

Proposed minimum size:
- At least 60 held-out boards at 1440p and at least 60 at 1080p.
- At least 300 hero slots per team (own and enemy) at each resolution.
- At least 10 labelled hero slots for every hero that appears, and a list of heroes with fewer, reported as not covered.
- At least 20 special slots (skull, placeholder, empty) per resolution.

Bar, measured on board-heroes-holdout-v1, at 1440p and at 1080p separately:
- Overall hero accuracy: at least 98% of labelled hero slots read as the right hero.
- Per hero: at least 95% for every hero with at least 10 labelled slots.
- Confusable pairs: no pair of heroes with more than 1 wrong read in either direction, and the known close pairs (for example Hudson and Doctrine, reported earlier as misses on wip/0.7 member kits) listed with their counts.
- Unknown rate: at most 3% of labelled hero slots read as unknown. Special slots (skull, placeholder, empty) must never be read as a hero: 0 such reads.
- Team size and team labels: every board gets the right team size, and every slot the right team.
- Switch rule: the reader ships behind a switch, and only if it beats or matches the current reader on the same held-out set, overall and per hero. The current reader for this comparison is the shadow portrait matcher with the packs installed at the time, run on the same rows. ocr-v1 does not read other players' heroes, so it is not the baseline here.
- Every reported number names the set, its size, the commit SHA, and before and after values. Labels are never edited to raise a number.

The thresholds above are proposals, not measurements and not agreed with FrozenTear.

## 12. Risks and gaps

- The labelled set is small at 1080p (3 boards, 24 hero rows) and not held-out.
- No labelled 5v5 boards at 1080p in the example run.
- Row order can change within a session, so a slot is not a stable person.
- Enemy row 6 in 6v6 scores lower than other rows.
- Other resolutions, UI scales, colorblind filters, non-English clients and friends' setups are not measured.
- Skull overlays at 1080p often fall to unknown rather than skull. They name no hero, but they raise the unknown count if counted against hero slots. The benchmark must separate them by label.
- **Centered TEAMS scoreboard layout: known gap, unsupported in 0.7.1.** The post-match history TEAMS tab shows the board centered on the screen (header centred at x 0.5 of the frame and lower, at y about 0.19, against x about 0.38 and y 0.15 for the normal left layout), with no career panel. On the 3 such frames on the box (20261210_084021 postgame_30 to _32, 1440p, 6v6) the reader returns "rows not found", because the fixed scoreboard crop ends at y 1223 and cuts the enemy block, which runs to about y 1374. In the Hudson stress test these 3 boards had to be cut by hand. Checked by hand here: with a crop extended to the bottom of the frame, the reader finds all 12 rows on all 3 frames, 10 slots pass, and enemy rows 3 and 4 fall below the gate (unknown, no wrong hero). Those two portraits read as Widowmaker and Sojourn when the crop is shifted a few px, so the portrait box is slightly off on this layout. Proposal: 0.7.1 lists this layout as unsupported; a frame it cannot read gives no board read, so the field stays as it was or None, never a wrong hero. Supporting it later needs layout detection (header centre and top), a taller crop, and a portrait box check, measured on more centered boards.
- Own row: the teammate field excludes the own row, but finding the own row without names is still open (section 6, open point 1). The career panel cross-check (section 15) finds the own hero, and so the own row, on 142 of 157 board frames. On in-game Tab frames the bottom-left HUD portrait also shows his own hero (section 15.1), but the board hero templates do not read it yet.

## 13. Acceptance: threshold, below-threshold handling and frame agreement

### 13.1 Rules

1. **Board gate.** A frame counts as a board only if the mean best-class score over its rows (board fit) is at least **0.75**. Otherwise the frame is `not_board` and none of its slots is used.
2. **Slot gate.** A slot on a board frame passes when the best class is a hero, score is at least **0.65** and lead is at least **0.10**. This is the tracker's own gate (MIN_SCORE, MIN_LEAD), kept unchanged.
3. **Below the slot gate: drop on that frame, retry on another frame.** The frame gives no hero for that slot. The slot takes the last hero that passed on an earlier board frame of the same game. If no board frame of the game passed for that slot, the slot is dropped and the reader writes `hero: None`.
4. **Frame agreement (`reads >= 1`, shipped).** One passing frame is enough, for teammates and for enemies. `reads` and `frames` are stored for audit only (section 13.5).

### 13.2 Board gate, measured

Of the 5775 daily postgame frames (31 Oct to 9 Dec 2026, 1440p, borrowed-account day 30 Oct excluded), 5607 were unreadable (no header or no rows). 168 produced rows: 133 real boards and 35 frames that are not scoreboards (menus, hero select, gameplay, career screens; checked by eye on a contact sheet).

| frames | count | board fit |
|---|---|---|
| daily, not a scoreboard | 35 | 0.39 to 0.65 |
| daily, real boards, 1440p | 133 | 0.927 to about 0.97 |
| labelled boards | 55 | lowest 0.902 |
| Hudson 1080p boards | 9 | lowest 0.935 |
| new1080 boards, some with skull rows | 15 | lowest 0.804 |

The 35 non-board frames still produced **20 accepted hero slots** at the slot gate (scores 0.662 to 0.828). Raising the slot gate would not remove them: 3 of the 20 score 0.80 or more. The board gate does: at 0.75 all 35 are rejected and every real board above is kept. 0.75 sits between 0.65 and 0.804.

### 13.3 Slot gate, measured

Score and lead of accepted hero slots:

| set | accepted hero slots | lowest score | 5th percentile score | lowest lead |
|---|---|---|---|---|
| labelled boards, hero rows (in-sample) | 473 | 0.712 | 0.875 | 0.138 |
| daily 1440p, 5v5 | 116 | 0.801 | 0.92 | 0.273 |
| daily 1440p, 6v6 | 1445 | 0.656 | 0.848 | 0.125 |
| Hudson 1080p, 6v6 | 108 | 0.741 | 0.826 | 0.148 |
| new1080, 6v6 | 155 | 0.717 | 0.792 | 0.164 |

The daily, Hudson and new1080 slots are not labelled. The 84 daily slots with score under 0.85 or lead under 0.20 were checked by eye on a portrait sheet, and each showed the hero it was read as. That is an eye check, not a label.

Threshold sweep, accepted hero slots kept:

| gate score / lead | labelled 473 | daily 5v5 116 | daily 6v6 1445 | Hudson 1080p 108 | new1080 155 |
|---|---|---|---|---|---|
| 0.65 / 0.10 | 473 | 116 | 1445 | 108 | 155 |
| 0.70 / 0.10 | 473 | 116 | 1442 | 108 | 155 |
| 0.75 / 0.10 | 472 | 116 | 1431 | 105 | 150 |
| 0.80 / 0.10 | 471 | 116 | 1407 | 105 | 145 |
| 0.65 / 0.15 | 472 | 116 | 1440 | 107 | 155 |
| 0.65 / 0.20 | 471 | 116 | 1422 | 107 | 148 |

Labelled set at 0.65 / 0.10: 0 wrong of 473 hero rows, and 0 of 187 special rows (placeholder, skull, empty) read as a hero.

**False-accept rate.** No wrong accepted hero was seen on the labelled set, so the rate cannot be measured directly. With 0 wrong out of 473, the 95% one-sided upper bound is about 3/473 = **0.6%**. These rows are in-sample and repeat boards, so the true bound is weaker. To support a 0.1% bound at 95% with 0 errors, about 3000 independent labelled hero slots are needed; for 1%, about 300. No wrong accepted hero was found in these sets.

**Coverage given up.** At 0.65 / 0.10 every accepted hero slot in these sets is kept. Raising the score gate to 0.75 would drop 1 labelled, 14 daily 6v6, 3 Hudson and 5 new1080 correct slots, without removing any measured wrong read. So the slot gate stays at 0.65 / 0.10.

**Hudson stress test** (Hudson stress test notes, local, not committed; 10 Dec packs, **in-sample**: the 10 Dec Hudson templates were cut from the 9 Dec Hudson rows). With the 10 Dec packs, Hudson was read as Hudson on 27 of 27 FrozenTear board crops (24 left layout, 3 centered and hand-cut) and 15 of 15 consented member career panel icons. Lowest Hudson score 0.891, lowest lead 0.562, so raising the score gate up to 0.85 or the lead gate up to 0.50 loses no Hudson read. 0 of 1595 non-Hudson crops were read as Hudson. Bounds: 0 missed Hudson out of 9 distinct games gives a 95% upper bound of about **28%** on a missed Hudson; 0 false Hudson out of 1595 crops (with repeats) gives about 0.2%. With the 9 Dec packs, 0 of 42 Hudson samples were accepted. Member scoreboard portraits: 0 usable, because the kit boards are blanked.

### 13.4 Why drop and retry, not flag

The agreed field has no flag for a failed slot: `hero: None` is the failed state, and downstream shows a slot only if `hero` is Some. A flag would need a new field. Retrying on another frame of the same game costs nothing extra, because the tracker already captures every Tab board and the post-match scoreboard. Dropping to None only when no frame passed keeps coverage without accepting weak reads.

### 13.5 Frame agreement (`reads >= 1`, shipped)

Daily 1440p, 66 games with board reads, 771 slot sequences over board frames (each session folder counted as one game):

- 403 of 771 slots (52%) have the last-seen hero on only one frame, mostly because the game has one board frame.
- 8 slot sequences show a different hero on the same row later in the game. Checked by eye on two games (20261101_213049, 20261101_221844): the own-team rows were re-sorted between boards while the enemy block stayed the same. A slot is a row, not a person.
- 7 slots with 2 or more frames have their last-seen hero on only one frame.

A rule of `reads >= 2` would drop about half the slots, and would drop rows whose hero changed by re-sort even when the last read is clear. Shipped: accept on one passing frame (`reads >= 1`) and keep `reads` and `frames` for audit. No false-accept rate for single reads has been measured yet, and this data is in-sample and 1440p only.

## 14. Working example: acceptance table

The example (board_heroes) now applies section 13 and writes, per frame and slot, `frame_slot` (passed, below_gate, not_board), and per game and slot the side, hero, confidence, reads, frames and `decision` (passed, retried, dropped). `--panel` adds the career panel cross-check (section 15). Usage: `board_heroes <packroot> <outdir> [--crops] [--panel] <image.png>...`

Outputs: local, not committed
- reads_all.jsonl: 5799 frames (5775 daily 1440p, 9 Hudson 1080p, 15 new1080)
- board_slots.csv: one row per frame and slot, with frame_slot and the game decision
- game_slots.csv: one row per game and slot, with side and decision
- portrait crops and career panel portrait crops only

Game grouping for the tables: daily frames by session folder; Hudson 1080p by the session prefix of the file name; new1080 by map name (a, b, c frames of one map).

Measured, per game and slot (78 games: 9 in 5v5, 69 in 6v6):

| mode | team | passed | retried | dropped | slots |
|---|---|---|---|---|---|
| 5v5 | own | 45 | 0 | 0 | 45 |
| 5v5 | enemy | 44 | 0 | 1 | 45 |
| 6v6 | own | 405 | 8 | 1 | 414 |
| 6v6 | enemy | 408 | 4 | 2 | 414 |
| all | | 902 | 12 | 4 | 918 |

The 3 dropped enemy slots in the daily games are empty enemy rows (class empty on every board frame). The dropped new1080 slot (nepal, own row 3) was below the gate on both frames. All 12 retried slots are new1080 at 1080p, where the last frame had a skull or unknown slot and an earlier frame had passed.

Frames: 157 read as boards, 35 rejected as not_board, 5607 unreadable.

Labelled set with the updated reader: 473 of 473 hero rows correct, 187 of 187 special rows with no hero, unchanged.

## 15. Own hero icon and non-player UI

### 15.1 Bottom-left HUD own-hero portrait: confirmed on in-game Tab frames

FrozenTear pointed out the bottom-left own-hero icon, and it is there. It is the in-game HUD hero portrait: the hero's face in its HUD frame, bottom left, with the health bar and health numbers ("550 550" on these frames) to its right. On an in-game Tab frame it shows under the dimmed Tab overlay. It shows only on in-game Tab frames, not on postgame, replay or history screens, which is why the earlier check on those screens did not find it. This replaces the earlier version of this section, which missed it.

Checked by eye on 9 full 1440p in-game Tab frames on the box: the 8 daily frames frames_raw/rejected/rejected_noplayerrow_20261007_235146, _235218, _235303 and 20261008_001024, _001036, _001358, _001409, _001434, plus the test-data frame ban-phase/06_scoreboard_midgame_wreckingball_panel (a different Wrecking Ball skin). All 9 are 6v6 and all show Wrecking Ball on the HUD. On 3 of them (235303, 001358, 001409) the HUD portrait is greyed, and own row 1 reads as skull on the same frames, so the player was dead when Tab was pressed. Chat lines cross the portrait on most frames (for example "... (Kiriko): Understood." on 235146).

**Region** (relative to the full frame, 16:9):

| | portrait with its HUD frame | health bar and health numbers |
|---|---|---|
| 1440p, measured by eye on the 9 frames | x 0.008 to 0.098, y 0.826 to 0.948 (about px 20 to 250, y 1190 to 1365 of 2560x1440) | x 0.094 to 0.172, y 0.813 to 0.885 (about px 240 to 440, y 1170 to 1275) |
| 1080p, guess | same relative values, assuming the HUD scales with the frame height | same relative values |

The 1080p region is a guess: no 1080p in-game Tab frame was found on the box in this pass. The whole HUD region lies left of x 0.175, so it is outside the scoreboard crop (crop_scoreboard_rect starts at x 0.175) and outside every row band. It is never counted as a slot.

**Use: cross-check on FrozenTear's own row only.** The HUD portrait is FrozenTear's own hero. On in-game Tab frames it can confirm which own-team row is his, and which hero he plays, alongside the career panel, which is the cross-check on postgame frames (section 15.2). It never adds a slot and never changes a teammate or enemy slot. This region must never be uploaded or shown unmasked: chat lines with names cross the portrait area, and the masked name strip below the HUD portrait covers the player's Battle.net name, not the hero name.

**Measured on the 9 frames (1440p, 6v6):**

| check | result |
|---|---|
| HUD portrait present (by eye) | 9 of 9 |
| career panel reads Wrecking Ball | 9 of 9 (score about 0.977) |
| panel agrees with the own row it picked | 6 of 9 (own row 1 is Wrecking Ball) |
| panel disagrees with the own rows | 3 of 9 (235303, 001358, 001409: own row 1 is skull, so no own row has Wrecking Ball) |
| HUD template match against the hero icon set agrees with the panel hero | 0 of 9 |
| HUD template match disagrees (accepted a different hero) | 0 of 9 by best box; some off-position boxes passed the slot gate as jetpack-cat or juno on 3 frames (001358, 235218, 235303) |
| HUD template match unreadable | 9 of 9 |

The template match used the board reader crops (crop_bench) with packs heroes-v1, heroes-v2 and heroes-v2-1080, over 360 square boxes per frame and tighter face boxes, with and without the chat band blacked out. No box read Wrecking Ball. Best scores were about 0.44 to 0.83, and the top class was jetpack-cat, juno, skull or others, never Wrecking Ball. Likely cause, a guess: the HUD portrait is a different drawing from the board and panel portraits (full face with goggles and ears, in a decorative frame), it is dimmed under the Tab overlay, and chat crosses it. So the HUD portrait is confirmed by eye, but reading it needs its own templates, cut from HUD portraits, or a separate classifier. Until then it is not a working cross-check. A HUD template built from these frames would be in-sample, because all 9 frames show one hero.

Measured: presence by eye, the panel and own-row reads, the template match results. Guessed: the 1080p region, and why the board templates fail on the HUD portrait.

#### HUD portrait as a hero-swap signal (possible use)

FrozenTear's idea. A 0.8+ idea, no measurement yet.

- What it covers: only FrozenTear's own hero. His own swap can be seen on any captured gameplay frame, not only on the next Tab board, so the swap time is more precise than a Tab-to-Tab interval.
- What it does not cover: teammate and enemy swaps still need the Tab board. The kill feed shows a hero only when that player is in a kill or death, so it is partial and late.
- Cost: today the tracker captures on Tab and at game end. Using the HUD between Tabs needs light periodic sampling of just that small region, which belongs to Tracker.
- Before it can be used, the HUD portrait needs a reader that works (see the template result above), and it must handle the greyed dead portrait and equipped skins.

Equipped skins: the HUD portrait changes with the equipped skin (the midgame test-data frame shows a different Wrecking Ball skin from the daily frames). HUD templates would need the skins seen in play, the same way the board packs collect skins.

The career panel portrait, right of the table, stays the cross-check on postgame frames. On a 1440p frame it sits around x 1510 to 1740, y 207 to 437; on a 1080p frame around x 1132 to 1305, y 156 to 329. It is outside every row band, so slot geometry never counts it as a slot. The centered TEAMS layout has no career panel.

### 15.2 Cross-check with the own team rows

Proposal: read the career panel portrait with the tracker's HeroSet::read_panel (panel gate 0.85 / 0.20) and compare it with the own-team rows. Agree means exactly one own-team row has that hero. This also tells which own row is the member's, without names, because a team has one player per hero.

Measured on the board frames of the example run:

| set | mode | agree | panel abstain | disagree |
|---|---|---|---|---|
| daily 1440p | 6v6 | 121 | 0 | 0 |
| daily 1440p | 5v5 | 12 | 0 | 0 |
| Hudson 1080p | 6v6 | 9 | 0 | 0 |
| new1080 | 6v6 | 0 | 15 | 0 |

142 of 157 board frames agree, 0 disagree, 15 abstain. On the new1080 frames the panel reader found no panel portrait (its best box is on the background right of the table), so the cross-check is not available there. When the panel abstains, the own row must come from another source.

### 15.3 Non-player UI the reader must ignore

Seen on the checked captures. Slot geometry excludes each one, because the reader cuts only the portrait box of each row band: right of the role-icon column, inside the row.

| element | where | how it is excluded |
|---|---|---|
| performance overlay (FPS, GPU) | top edge | above the header bar, outside all row bands |
| team HUD hero portraits | top left | above the header bar |
| mode, map name and timer | top right | above the header bar |
| SUMMARY / TEAMS / PERSONAL tabs | top, history screens | above the header bar |
| column headers (E, A, D, DMG, H, MIT) | header bar | the header bar is above the first row |
| role icons | left column of each row | left of the portrait box; used only to find rows |
| player names, titles, rank badges | right of the portrait | right of the portrait box; never cut |
| perk icons | middle of the row | right of the portrait box |
| stat numbers | right part of the row | right of the portrait box |
| career panel (own hero portrait and stats) | right of the table | right of the table, outside row bands; used only for the cross-check |
| VS and team score | between the team blocks | between blocks, not in a row band |
| chat lines and voice chat button | bottom left | below the board |
| bottom-left HUD own-hero portrait and health bar (in-game Tab frames) | bottom left | left of the scoreboard crop (x below 0.175), below the board; used only as a cross-check on the own row (section 15.1) |
| endorse button | bottom centre | below the board |
| replay controls | bottom, replay Tab | below the board |
