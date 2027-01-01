# Companion pages

**Status:** shipped, except the Tip page (section 5), which is not built. Tonight, Map vote, the page keys and the page switching are in 0.7.0, Bans and picks content is in 0.7.1-alpha.4, and Matchup is in 0.8.0-alpha.1.

Short spec for the 0.7 multi-page companion. Overlay size follows the current code (`overlay.rs`): 360 px wide, 24 px screen margins, exclusive zone 0, click-through, keyboard none, height to content (clamped 200 to 900). No em or en dashes. Call the game Overwatch. Copy must never say "should ban" or "best ban".

This stays consistent with the 779 When banned view: all read bans count (own and enemy), "Your ban" is text plus tint, rates are historical hints, and the all-maps floor in the tracker stays 10 decided games. The companion uses a lower per-map floor, below.

## 1. Pages

Pages build on the swappable panels in the companion design notes, section 1. They do not replace that idea: today's tonight card is page 1, later pages are the other panels, and the "next panel" shortcut becomes next page. Automatic switching by game phase is the same framework.

| Page | When | What |
| --- | --- | --- |
| Tonight (stream page) | Default, and whenever the match is on | The current companion, unchanged in content except the tonight result strip: each square has a W or L letter inside it (or D for a draw), so the result is not colour alone. Season line, last game (map, hero, win or loss, stats), tonight's results, top heroes tonight. No picks, bans, hints or death rates. |
| Map vote | During the vote, if the three maps were read | The three candidate maps, each with the player's best heroes on that map, as coloured pills (section 6). If the vote read fails, stay on Tonight. |
| Bans and picks | After the map is locked, through pick and ban | The locked map and mode, best picks on that map, and the ban hint card (section 4). |
| Matchup | After the match is going, if the player has left Tonight | The locked map, win rate with the current (or most played) hero on that map, and the same ban hints as a compact strip. Against-enemy and teammate-pairing sections stay hidden until that data exists (issues 780 and 782, 0.8). Do not show placeholder or "ship in 0.8" roadmap copy on the card; that note belongs only in this spec. |
| Tip | Before a match or between games only | The pre-match map tip (section 5). Never on Tonight. Not one of the in-match dots. |

## 2. Stream capture

The notes treat Tonight as a page that can be left up so viewers see the history. The companion is a Wayland layer-shell overlay, not part of the Overwatch window, so a game-window capture does not include it, and a display or output capture does. Design as if Tonight can be on stream. Nothing hint-related may appear there, including by an automatic page change.

## 3. Navigation

Clicks do not work: the overlay is click-through and takes no keyboard focus, same as today. Page changes use global shortcuts, in the same family as the existing hide bind (Super+Shift+C).

Three options:

1. **Automatic at map vote and pick/ban, with a manual override.** The page follows the stage, and next/prev still work. Fast return to Tonight is only manual (a safe-page key or stepping back). Risk: if the display is captured, hint pages can stay on stream into the match.
2. **Manual only.** Next-page and safe-page keys, no stage switching. Safest for stream. Easy to miss the vote or ban hint in the moment.
3. **Automatic with auto-return (recommended).** Auto-advance to Map vote when the three maps are read, then to Bans and picks when the map locks. When the match starts (loading, or the first live Tab of the game), auto-return to Tonight. Next/prev still work. A single safe-page key jumps to Tonight and holds there, suppressing auto-advance, until the next next-page press or the hold is cleared. Hide (the current shortcut) still hides the whole overlay.

Recommended, and the 0.7 default: option 3. Auto-advance is on by default, because it puts the right hint up during vote and ban. Auto-return at match start is always on, so Tonight is forced once the match is on (the moment most likely to be on stream). Auto-advance can still be turned off in Settings ("Hold the stream page") for a session that must never leave Tonight.

How the tracker sees the stages today (0.7.1). Detect publishes no loading or live-match phase to the companion (its loading-screen check feeds only the pre-game screen watcher), so the rules above run on what it can see:

- **Map lock:** a recognized hero ban screen is the lock the page jumps on, and the page auto-advances to Bans and picks. A current hero select does not advance the page: on ocr-v1, and on the default reader when the words pack has no `select_a_preferred_hero` mask and OCR is on (that detector then falls back to its OCR phrases), the hero select detector also confirms Assemble Your Team, the in-match hero select, and nothing tells the two apart. A hero select that is no longer current is still the match start. The tracker publishes the locked map name with this stage when the title was read (`locked-map-v1`, 0.7.1-alpha.4), and the card is titled with it. When it was not read, the page shows "The locked map was not read."
- **Match start:** the lock screen has gone and no other known screen followed it (the lock is no longer current in the status file). The page returns to Tonight, always, whatever the hold says. This errs toward Tonight: a long gap between Preferred Hero and the ban returns early. That early return does not set the in-match flag until a ban has been seen, so the ban that follows still auto-advances to Bans and picks. The return is not instant: it lands about 4.5 to 11.25 s after the hero ban or hero select screen leaves with the new reader at its automatic 1.5 s poll (the bound: the stage stays current for 10 s after its last `seen` time), and about 6 to 15.25 s with classic OCR at its automatic 4 s poll (bound 14 s). In general it is the bound less 4 s less one poll to the bound plus about 1.25 s: `seen` trails the last tick that saw the screen by up to 4 s, the screen leaves up to one poll after that tick, and the companion checks every 250 ms.
- **Match end:** a confirmed result (two agreeing reads of the end title, accolade or rank screen). The page returns to Tonight and the next game can auto-advance again, even with no map vote read in between.
- A current hero select never auto-advances, before or after match start. A hero ban seen after a ban has already been applied and the match has started (before match end or the next vote) does not auto-advance either.
- A missing, unknown or unparseable stage, or a stale stage other than a lock, leaves the page as it is, and never opens a hint page. A stale lock is the match start above, which only ever goes to Tonight.

The safe-page control is a new shortcut, Super+Shift+G, not a hold or double-tap of the hide bind. It uses the same modifier family as hide (Super+Shift+C), does not clash with that bind, and is remappable in Settings in the same way. The key jumps to Tonight and holds there, suppressing auto-advance, until the next next-page press or the hold is cleared. Hide still hides the whole overlay. Super+Shift+T is not used because T is bound to toggle-window-floating in FrozenTear's niri config (#1173). Super+Shift+C stays the hide bind. If the compositor already uses Super+Shift+G, pick another key in Settings; do not reuse C, and do not fold this into the hide bind.

How the active page is shown, on every in-match page: four dots plus the current page name in text ("Tonight", "Map vote", "Bans and picks", "Matchup"). Colour is never the only cue. The Tonight pip is labelled so it is obviously the stream page. When the safe-page hold is on, a "Held on the stream page" tag sits next to the name, and the footer also shows "Safe page with Super+Shift+G". The tip page shows the word "Tip" and the key hint "Super+Shift+G Tonight", not a button and not the four in-match dots. The map mode (for example Escort) is plain muted text, not a pill.

## 4. Ban hint card (Bans and picks)

Shown once the map is locked. Width of the card is the overlay (360 px, 12 px inset). Three rows, maybe a fourth if height allows. Sort by win rate among heroes that meet the floor, then by more decided games, then name. No "best ban" label and no Best / Worst rail.

**Floors.** Per-map ban rates need 5 decided games on that map. Reasoning: the per-map ban pool is thin (up to four bans per game, spread across many heroes and maps), so the tracker's 10 is too high here. 3 decided games can still swing 0% or 100% after one session and read as a strong hint. 5 is reachable on a map that comes up often, and is the lowest count that still feels like more than a single night. If this map is under 5, every under-min row also shows an all-maps line, which uses the app's floor of 10 decided games (the same 779 / Heroes-tab floor).

Per-map play and pick rates (map vote best heroes, "Picks on this map", the Tip play clause, and Matchup "on this map, this hero") also use 5 decided games on that map. That number was already set for map vote and the Tip play clause, and Matchup uses the same per-map play sample, so it stays 5 rather than rising to the app's 10. The Heroes tab still uses 10, including with a Map chip, because that view can draw on a longer hero-and-map history. The companion has to show a hint during a vote or a pick, when the per-map pool is thinner, so 5 stays. An all-maps fallback for play, if one is shown, uses the app's 10.

**Picks on this map.** This block uses the same coloured pills as Map vote. 55% or more is green with an up arrow, 45% or less is red with a down arrow, and 46% to 54% is neutral. The percent is always shown. The per-map floor is 5. Under the floor, the pill is muted and reads "Hero n of 5", with no percent. Ban hint rows are unchanged. FrozenTear chose this on 2026-12-08.

All read bans count, own and enemy, same as 779. Unread slots are ignored. `lobby_ban` counts when it is a known hero and not already in the four slots, with no team tag. Votes are not results.

Each row: hero, record, and a rate only from 5 decided games on this map. A "Your ban" tag (words plus accent tint) and the own-team count, never colour alone. Under the floor: no percent, and one small-sample phrase everywhere, "Not enough games (n of N)", with N the floor in force (5 on this map, 10 on all maps). Examples: "Not enough games (3 of 5)" as a standalone line, and on the all-maps line "All maps: 57%" or "All maps: not enough games (6 of 10)", with a lowercase "not" when the phrase follows a label mid-line. Do not hide the row when this map has any read ban. Map vote uses the same phrase when a candidate map has a hero under the per-map floor of 5.

Copy is a hint: "Past results when this hero was banned on Circuit Royal, not a suggestion of who to ban."

**Map context without clutter.** The locked map is the card title, so every row is already "banned on this map." Do not repeat the map on each row. Under the list, keep the one-line cue for the top row (or the first hero that has a clear other map): "Elsewhere: Kiriko is highest on Havana." A "More maps" disclosure under that opens a short list on this card in 0.7, not a fifth page. The list is for that hero: the top 3 to 5 maps, each with its rate or "Not enough games (n of 5)", and the locked map marked with a "This map" tag, never colour alone.

Clicks cannot open the list (the overlay is click-through). On Bans and picks, the next-page key opens the list first; a further next-page press goes on to Matchup. Prev closes the list if it is open. That avoids a third global bind. Hide and safe-page are unchanged.

Empty: "No ban reads on this map yet." If the reader is off, say so in that line.

## 5. Pre-match tip

**Status: not built (0.8.0-alpha.2).** The `Tip` page exists in `overlay_pages.rs`, but nothing opens it and it has no content. The text below is the design.

A later, between-games page, never Tonight. It uses only the player's own history on the locked or last-voted map. The death-rate sentence waits on Blizzard's OK and is an optional slot: design and ship the ban and play lines so they stand without it. Draw both states.

Tip opens automatically before the match, on map load or after the ban phase (the same auto-advance rule as in section 3: auto-advance is on by default, and Tip is the between-games page once the map is known and the match has not started). Next-page can also open Tip between games. Tip closes automatically at match start (auto-return to Tonight), or with Super+Shift+G, which jumps to Tonight and holds there. The footer is a key hint, "Super+Shift+G Tonight", not a button. The map mode is plain muted text, not a pill.

Full example, with the slot: "Circuit Royal. On this map you have a high death rate. Be careful. You win more often when Kiriko, Ana or Widowmaker is banned, and when you play Widowmaker, Ashe and Cassidy."

Without the slot: "Circuit Royal. You win more often when Kiriko, Ana or Widowmaker is banned, and when you play Widowmaker, Ashe and Cassidy."

"Is banned" means a ban by either team, which is what the rates count. FrozenTear chose this past-results wording on 2026-11-24. "When you ban" can come back once own and enemy bans are split. The tip frames ending in -alt and sheet 25b-companion-tip-alt.png show this wording; the older 25b-companion-tip.png sheet is superseded.

If there is too little data for a side, drop that clause rather than fill it. Ban and play each need 5 decided games on this map (the same per-map play and ban floor as in section 4). Both missing: "Circuit Royal. Not enough games (0 of 5) for a ban or play hint." Only play: "Circuit Royal. You win more often when you play Widowmaker, Ashe and Cassidy. Not enough games (n of 5) for a ban hint." And the other way around. Never invent heroes, and never say "should ban."

## 6. Map vote

The map vote page is pills plus colour. Each hero sits in a compact chip that wraps onto a second row. A short-name map is used first (Widowmaker to Widow, Reinhardt to Rein, Junker Queen to Queen, Soldier: 76 to Soldier, Wrecking Ball to Ball). Every other official name is used in full. The short-name map plus wrapping is enough that no name truncates at 360 px, so there is no cut-off fallback. The overlay is click-through, so there is no hover. The full name goes in the accessible name only. The accessible strings (record pill and hero pills) are built and tested but nothing reads them yet: iced 0.14 has no accessibility API, so they are kept for a later accessibility layer, and today the full names behind the five short names are not shown anywhere. Colour is still never the only cue (the percent plus an up or down mark, and "n of 5" under the floor).

Under-min pills stay muted and uncoloured, with no percent: "Sojourn  3 of 5", and the full "Not enough games (n of 5)" line in the accessible name. "Your ban" stays a text tag on the ban card, not a colour-only cue. Hint wording is unchanged: past results, not a suggestion.

Colour marks a high or low rate on top of the percent, which always stays visible, plus an up or down mark, so meaning never relies on colour alone. Thresholds: 55% or more is high (green), 45% or less is low (red), and 46% to 54% is neutral, with no tint and no mark. The band sits five points off 50%, so a coin-flip rate (and this player's all-time 47% in the frames) stays neutral, and 55% is a clear edge rather than a single extra win. Under-min rows never take colour.

Tints are a 16% mix of `OK` or `DANGER` on `SURFACE`. `TEXT` on those fills is above 4.5:1 (about 10.8:1 on the green tint and 12.2:1 on the red). The percent and mark use `TEXT` on a tinted pill, not green or pink on the tint. The sample set includes a low example (Ana 42%, down mark, red tint) so both ends show. A live card can still look very green when most rates are high; that is acceptable if neutral and under-min stay visually quiet.

**Record pill and empty state.** One card per candidate map, in the order the status file lists the names, never re-sorted. Each card has the map name with the map's record pill on the same row, the mode as muted text under it, then up to three hero pills. The record pill shows the record and the rate, for example "8-4 67%" with an up mark ("5-6-1 42%" with a down mark when there are draws). It takes the same bands, tints and marks as the hero pills, and neutral is the plain inner chip. Its rate needs 10 decided games on the map (the app's floor). Under that there is no pill, and a muted line under the mode reads "Your record: not enough games (n of 10)". Rates are wins over decided games (draws in the denominator) as a whole percent, halves rounded up. Hero pills follow one order: heroes with a rate first, by rate, then more decided games, then name; then heroes under the floor, by more decided games, then name. A hero with no decided game on the map is left out. The page draws cards only for exactly three distinct, known map names, from a current map vote stage of the live daemon or, once that stage is stale or gone, from the names remembered for this Overwatch game (`companion_game.json`, since 0.8.0-alpha.1). Auto-advance uses only the live stage. Anything else (no names, fewer, blank, unknown, repeated) shows one muted line under the intro, "Map names were not read for this vote.", and no cards. The intro reads "Your best heroes on the maps in this vote. Past results, not a suggestion." The under-floor line has a lowercase "not" after the label. Hero pills are unchanged. The record pill's accessible name is "Your record on <map>: 8-4, 67%" (with draws, "5-6-1, 42%"), so it is not read as a hero pill. Reference frames: `frames/companion-map-vote-record-pill.png` and `frames/companion-map-vote-record-under-floor.png`. The "Sample data" label on those frames is a mockup marker only and never ships in the product. FrozenTear chose the record pill on 2026-12-08.

**Limits (0.7).** The per-map records mix Quick Play and Competitive (there is no queue filter). The open game counts in a map's game total, though not in its rate, which needs a result; the Maps tab leaves the open game out. On ocr-v1 the vote names come only from the title crop (the middle half of the top quarter of the frame), so whether three card names are read there on a live vote is not yet verified. The default reader names the three cards from card art (`cv-v1`, pack `map-vote-v1`, since 0.7.1-alpha.3) and falls back to the vote OCR text when a card is not sure and OCR is on. It publishes names only when three distinct known maps were read, and the page then auto-advances to Map vote. When they were not read the page does not advance to Map vote (Bans and picks goes back to Tonight), and Map vote opened by key shows the not-read line.

**Considered.** Plain text, pills without colour, and colour on plain text were compared on sheet 25d. Plain text keeps density but runs long names together. Pills alone fix the names but are less glanceable. Colour on plain text shows high and low, with the percent and an up or down mark, but long names stay hard to read.

## 7. Placement

The overlay must never cover the hero-select or ban-phase map name that the tracker reads. The companion was a layer-shell surface anchored top right with a 24 px margin (`overlay_shell.rs`, `Anchor::Top | Anchor::Right`); since #896 it is anchored bottom right (`Anchor::Bottom | Anchor::Right`), with the same margin and size (`overlay.rs`, `OVERLAY_WIDTH` 360 and `OVERLAY_MARGIN` 24). A display or output capture includes that surface, and the tracker's own reads are output captures on the same output, so a top-right card can sit on the name.

On wip/0.6 (`9ec2bb6`) there is no separate measured crop yet for the pick and ban map name. The region to clear is the one in the companion design notes, section 3: on hero pick and hero ban, the map name and mode sit in the top right, with the flag to the left, the same spot on both screens. At 1440p (2560x1440) those boxes were eyeballed (not measured) as name y 60-100, mode y 110-135, right edge near x 2495. Until the tracker lands a measured rectangle, treat that block, with a little slack, as reserved: roughly the top 0.12 of the 16:9 playfield on the right side.

The tracker already crops a top-right map label for Tab and related reads in `crates/stat-tracker/src/frame/geometry.rs`: `MAP_NAME_X_RATIO` 0.68, `MAP_NAME_Y_RATIO` 0.022, `MAP_NAME_W_RATIO` 0.27, `MAP_NAME_H_RATIO` 0.040 of the 16:9 playfield (`map_name_rect` / `crop_map_name`). At 1440p that is about x 1740-2431, y 31-88; at 1080p, x 1305-1823, y 23-66 (518x43). That box is a different read (the in-match top bar), but it occupies the same corner, and the old top-right 24 px overlay overlapped it too.

Safe anchors, still with a 24 px screen margin: bottom right. Bottom right stays on the right and sits clear of the pick and ban name (even at the 900 px height cap, the card starts at y 516 on a 1440p 16:9 output, well below y 135). Top left is not safe: the tracker reads the accolade and the rank-screen result word there, and the default capture is the whole screen. Top right is only safe if the top margin grows so the card starts below the name and mode, at least 0.12 of the 16:9 playfield height (about 173 px at 1440p, 130 px at 1080p), not the current 24 px on all sides.
