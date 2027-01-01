# Win rate when a hero was banned

**Status:** shipped in 0.7.0 (#911), top tabs layout only. What was built is under "Display rules" at the end. The dates below are history.

Spec for issue 779, Scuffed Crew 0.7. Against `wip/0.6` at `9ec2bb662cbd3894d4e399006d3958351474e820` and the rc1 shots. Frames are in `docs/design/frames/`. The review sheet is `docs/design/frames/sheets/24-ban-winrate.png`.

Dates, all in Europe/Oslo. Issue 779 itself names only the 0.7 target and does not state these clock times:

- The placement comment on issue 779 is due by 2026-11-26.
- QA needs this placement set before the head lands on 2026-12-02.
- The 0.7 release deadline is 2026-12-08 20:00 Oslo.

Planning and design only. No code in this pass. No schema change: each game already carries `bans_picks` (up to four `{hero, team: own|enemy}` slots, `lobby_ban`, votes and picks) and `bans_picks_status`, and the win, loss or draw is on the same record.

No em or en dashes in UI copy. Call the game Overwatch. Rates are historical hints, never recommendations: copy must never say "should ban" or "best ban".

## 1. Placement

The view lives on the Heroes tab as a **When banned** mode, next to today's win rate per hero played. It is not a seventh top-bar tab, and it is not a section on Overview.

One-line reason: it belongs beside win rate per hero played, it reuses the Heroes filters, and a new top-bar tab will not fit the 1000 px bar that already holds Overview, Games, Heroes, Maps, Seasons, Settings and the status pill.

### 1.1 How it sits on Heroes

Keep the page title "Heroes". On the heading row, a segmented control switches **Played** and **When banned**. Played is today's Cards | List view (`HeroView` in `heroes_page.rs`). When banned always uses the table in section 2. Cards | List is hidden while When banned is on, so the 1000 px heading row does not grow a third control.

The switch is remembered for the session, like Cards | List. Default is Played.

### 1.2 Filters it inherits

The same `stats_filter` as Played (`heroes_page.rs`): season, role and map. Outcome and hero chips stay off this page (a win-only filter would make every row 100%; a hero filter would leave one played-hero card, and it would filter by the hero FrozenTear played, not by who was banned).

Role means the role FrozenTear played in the game, not the banned hero's role. "All queues" is already on the chip row and is disabled until the queue title reader is on (`filter_chips.rs`). There is no working role-queue or mode filter today. When a queue filter ships, When banned inherits it. Do not add a separate mode control here.

The open in-progress game is left out, same as Played.

## 2. What is counted

All read bans count. Own-team and enemy-team slots both feed the hero's games, record and win rate. Do not drop enemy bans. Do not count `ban_vote` (votes, not results).

A slot counts only when the hero was actually read as a known pack key. An unread slot (`hero: null`) is ignored. A game with no read ban slot at all is left out of every row. The caption says how many games were left out (section 3).

If `team` was not read but the hero was, the game still counts in Games and in the rate, and not in the Your ban / Enemy split. A "Side not read" count appears in the split only when it is greater than zero.

`lobby_ban` counts when it is a known hero and is not already one of the four `bans` slots, so the same ban is not counted twice. It has no team, so it is not tagged Your ban or Enemy.

A game can count for more than one hero (up to four read slots, plus a distinct lobby ban). FrozenTear's result for that game is applied to each of those heroes.

Unknown or unread heroes never get a row. They are part of the left-out or unread counts, not an "Other heroes" fold. Unlike Played and Maps, this table does not fold heroes under 3 games into Other: a rare ban is still worth a row, and the small-sample rule in section 4 covers the rate.

## 3. Layout

One table, one row per banned hero, following the Maps table chrome (`crates/stat-tracker-ui/src/maps_tab.rs`): a `SURFACE` card, hairline rows, uppercase column labels, clickable headers.

A short caption under the heading states that these are past results, for example:

> Past results when this hero was banned in the game, not a suggestion of who to ban.

The stats line uses the same scope words as Played ("All time", or the selected season) and names the left-out games. It must stay on one line at 1000 px: drop "win rate from 10 decided games" (that rule already lives in the rate column and in section 4), and do not wrap a leftover "DECIDED GAMES" onto a second line.

> All time · 8 heroes · 212 games with a ban read · 48 games with no ban read left out

If the bans and picks reader is off for the current filters, say that plainly in the line or on the empty state, and point to Settings, Capture and reading. Do not bury it.

### 3.1 Columns

| Column | Content |
| --- | --- |
| Hero | Portrait, display name, role of the banned hero. |
| Games | Games in this filter where that hero had at least one read ban (or a counted lobby ban). |
| Decided | The decided count (wins + losses + draws), muted, with extra space before the record (`42  24-16-2`, or `W-L-D` when there is a draw). Undecided games stay in Games and are omitted from this count, same as `Record::undecided` on Maps. |
| Win rate | From 10 decided games: the shared win-rate bar and a whole percent. Below that, no bar and no percent (section 4). |
| Banned by | Split of those games: a "Your ban" chip (accent tint plus the words "Your ban" and the count) and a plain "Enemy" count. Colour is never the only cue. If a game banned the same hero on both sides, it counts once in Games and once in each side of the split. |

At 1280 px every column is on one row, and the win-rate bar is visible. At 1000 px keep every column, shrink the bar, and keep the Your ban chip as text plus tint so it still reads as a tag. Do not drop the split at 1000. If the row is tight, the split may wrap under the rate, still in the same row's cell.

### 3.2 Sorting

Click a header to sort, and keep a Games | Win rate | Recent segment like Maps and Played. Recent means the most recent game in which that hero was banned.

Default sort: **Games, descending** (most often banned first). That matches Played and Maps.

Ties, in this order: more decided games, then the hero display name A to Z. When the sort is Win rate, heroes without a rate (under 10 decided games) always come after the rated rows, then the same tie break. Ascending win rate does not pull those rows to the top.

The active header uses `ACCENT` and a chevron, like Maps. Changing the segment updates the header, and the other way around.

No Best / Worst side rail on this view. That pattern on Maps ranks "best maps" and would read as a ban recommendation here.

### 3.3 Draws and the rate

Decided games are wins + losses + draws, the same `small_sample::decided` used on Heroes and Maps. The rate is wins / decided, as a rounded whole percent (`Record::win_rate`). Draws sit in the denominator and in the `W-L-D` record. They are not wins. Undecided games (no outcome yet) count in Games only.

## 4. The under-10 rule

The rule is **per hero**, not overall, and it is the same `RATE_MIN` of 10 decided games as the rest of the app (`crates/stat-tracker/src/games/small_sample.rs`).

- 10 or more decided games for that hero: show the bar and the percent.
- Under 10 decided games: show the record, and in place of the rate the muted words **Too few games (n of 10)**, where n is that hero's decided count. Do not show a muted percent. Sort last when the sort is Win rate (section 3.2).
- If no hero in the current filter has 10 decided games, the table still lists every row this way. There is no empty state for "not enough overall".

Do not use a different threshold on this page.

## 5. States

### 5.1 Loading

Same as Heroes and Maps, before the game list is ready (`games_state::loading`): the empty surface with "Waiting for your games." and "They show up here once the tracker has saved its game list." No filter row and no table.

### 5.2 Empty

Use the Maps-style empty card (title plus a line), not a blank table.

| Situation | Title | Line |
| --- | --- | --- |
| No games saved at all | No bans yet | They show here once the tracker saves a game with a ban read. |
| Games exist, but none in this filter have a read ban slot | No bans read yet | "{n} games in this view have no ban read. They are left out of this table." Add a second sentence when the reader is off: "The bans and picks reader is off in Settings, Capture and reading." |
| Filters leave no games | No games match these filters | Clear a chip above to see when a hero was banned. |

When there are no rows, hide the Sort segment and the stats line (the 0-count caption). The past-results sentence may stay. The empty card carries the left-out count. The empty frame in this pass is the second case (games exist, no ban reads). If some games have bans and filters hide them, that is the filter row, not a third visual style.

### 5.3 Error

Heroes, Maps and Overview have no page-level "failed to load games" surface today. Do not invent one here. Per-game reader failures (`BansPicksStatus::ReaderFailed`, `FrameSize`, `NoFrames`, `PackMissing`, and the rest) are not a page error: those games are the left-out count in the caption or the empty line in 5.2. If a games-list load error is added for the other tabs, reuse that surface here.

## 6. Accessibility

- The list is a table: a caption (the past-results sentence), column headers, and one row per hero. Sortable headers are buttons inside `th`, with `aria-sort` set to ascending, descending or none.
- On a sort change, announce in an aria-live region, for example: "Sorted by win rate, descending. Heroes with fewer than 10 decided games are listed after the rest."
- The own-team highlight is the words "Your ban" plus the tint, never colour alone. The split cell's accessible name includes both counts, for example: "Your ban 18, Enemy 24."
- The under-10 line is real text, "Too few games (n of 10)", not a colour-only faded percent.
- iced 0.14 has no accessibility API (`nav.rs`). Keep every state in visible words now, and wire the table semantics and live announcement when the toolkit can expose them. Colour is never the only cue.
- The Played / When banned control and the sort headers are in the tab order. Space or Enter activates them.

## 7. Copy rules

- Never "should ban", "best ban", "best bans", or "who to ban" as advice. The caption may say "not a suggestion of who to ban."
- "Your ban" is the own-team tag. "Enemy" is the other side. Do not say "good ban" or "bad ban".
- "Too few games (n of 10)" for the small sample, so it stays in family with the existing "Too few games" on Played and Maps.
- Scope and middle dots follow the rest of the app ("All time · 8 heroes · ...").
- No em or en dashes.

## 8. Out of scope

- The same aggregate on the site API or personal stats page.
- Companion "best bans" for the locked map at hero pick (that name is already disallowed here).
- Changing how bans are stored, or backfilling old games.
- A queue or mode filter of its own.

The caption's "games with no ban read left out" is how this view answers the open question on issue 779 (how many past games carry a ban read). A separate pre-count is useful for planning, not for the UI.

## 9. Frames

All frames use the 0.6 top-bar chrome (Heroes selected), Design System tokens, and fake hero data with real Overwatch names. 860 px tall. Width is in the file name.

| File | State |
| --- | --- |
| ban-winrate-filled-1280.png, ban-winrate-filled-1000.png | When banned, enough decided games, default Games sort, Your ban chips visible. |
| ban-winrate-under10-1280.png, ban-winrate-under10-1000.png | Mixed list, sorted by win rate, under-10 rows use "Too few games (n of 10)" and sit last. |
| ban-winrate-empty-1280.png, ban-winrate-empty-1000.png | Games exist, no ban reads yet. |

Sheet: `docs/design/frames/sheets/24-ban-winrate.png` (1080 wide, under 2400 tall).

## Display rules (built in #911)

What #911 shipped, checked against `crates/stat-tracker-ui/src/heroes_banned_view.rs` and `crates/stat-tracker-ui/src/heroes.rs` on `wip/0.7.1` (`9454d1c7`).

- A segmented control, Played | When banned, is on the Heroes heading in the top-tabs layout only. The classic sidebar layout still shows the older hero cards, with no switch and no When banned table. That layout is a follow-up (#912).
- Your ban and Enemy always show, even at 0. Your ban is the accent-tinted tag only when the count is above 0. At 0 it is plain, the same as Enemy.
- Lobby N and Side not read N use the neutral muted style.
- Parts at 0 are hidden, except Your ban and Enemy. The order is Your ban, then Enemy, then Side not read, then Lobby.
- The Banned by cell's accessible name lists every part shown, in that order, and ends with a full stop. The same string is the cell's tooltip. For example, "Your ban 0, Enemy 0, Lobby 3."
- Under 10 decided games, it shows "Too few games (n of 10)".
