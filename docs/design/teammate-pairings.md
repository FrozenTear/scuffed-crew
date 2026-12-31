# Heroes: teammate hero pills

**Status:** shipped in 0.7.1-alpha.1 (#1298). Since 0.7.1-alpha.3 the setting Read teammate heroes from the Tab board (off by default) fills it. Not built: Crew on the site, which is drawn disabled. The text below is the spec from before that, except the card height rule, which was corrected after #1306.

UX spec for teammate hero pairings on the tracker Heroes page. No em or en dashes. Call the game Overwatch. Heroes only, never player names.

Builds on issue #782 (teammate hero pairing win rates) and the Dec 16 sketch of the Heroes cards with a Teammates panel. Privacy follows issue #781 and `docs/api/stats-privacy.md` (heroes only, never names). Decided by FrozenTear on 2026-12-19.

## Context

The 0.6 Heroes page lives in `crates/stat-tracker-ui/src/heroes_page.rs`. Today it draws the filter row, then the header "ALL TIME · N HEROES WITH 3 OR MORE GAMES · WIN RATE FROM 10 DECIDED GAMES", Sort (`Games`, `Win rate`, `Recent`) and Cards | List. Cards are five across, and two across below a 1100 px window. Heroes with 10 or more decided games show their own win rate on the shared bar (`crate::winrate_bar`). Heroes under that floor sit under "Too few games" (`TOO_FEW` in `crate::small_sample`). Heroes under 3 games fold into "Other heroes". The page has no teammate pairing UI yet.

The Dec 16 sketch adds a bare `Teammates` button on each hero card and an extended panel titled "Teammates with Lucio". This spec replaces that bare button on Cards with an inline preview of the top 3 teammate heroes, and keeps the extended panel for the full table and filters.

Heroes page filters that already apply, and that pairing counts follow: Season (`All time` or a season name), one role (`Tank`, `Damage`, `Support`), and `Map`. The page hides the Hero and result chips (`HIDDEN` in `heroes_page.rs`). `All queues` is drawn disabled on the filter row today: there is no page-level queue filter yet. Pairing pills and the extended panel follow the page's active season, role, and map until the panel's own Map filter takes over (section 5).

The companion Matchup page still hides teammate-pairing sections until that data exists (`docs/design/companion-spec.md` section 1, issues 780 and 782). This spec is the Heroes page only.

### Privacy

- Show teammate **heroes** only. Never a player name, BattleTag, member id, or a list of individual shared games.
- Local "Your games" counts come from scoreboard slots the tracker already stored on this computer. Crew counts, when shown, follow `docs/api/stats-privacy.md`: aggregates only, opt-in for recognized crew members, `private` still wins, random teammates as heroes only.
- A hidden name is not anonymity in a crew this size. The 10 decided game floor is what stops a row from describing one or a few games.

### Pairing sample

A pairing row is one own hero plus one teammate hero. Draws are not counted in pairing records or pairing win rates (`docs/api/stats-privacy.md`: decided games in the pairing floor means wins plus losses). Pairing records read as `15-9`, never with a draw suffix. The hero card's own rate still uses the page rule in `crate::small_sample` (that rule is unchanged).

A pairing win rate is wins over pairing decided games, as a whole percent, halves rounded up. The rate and any green or red tint need 10 pairing decided games (`RATE_MIN`). Under that floor the row shows the record and no percent.

## 1. Hero card inline teammate pills (Cards view)

Replace the bare `Teammates` button in the hero card footer with:

1. A footer header row: left label `Top teammates`, right toggle `All (N)` (section 4).
2. An inline preview of the **top 3 teammate heroes** as small Companion-style pills.
3. The same `All (N)` toggle as the expand affordance for the full extended panel.

The Dec 16 sketch still shows the bare `Teammates` button. Cards in this spec use the pill preview.

### Why 3 pills

These are independent 1-on-1 hero pairings across games. Each pill is one teammate hero played alongside this hero. Four or five pills would read as a full 5v5 or 6v6 team around the hero.

The 3-column sketch widths FrozenTear checked are about 277 px inner card width at a 1000 px window and about 370 px inner width at a 1280 px window. Frames 1 and 2 are that 3-column sketch layout. They are not the live Heroes grid. This spec does not change the live grid. Any live-grid column-count adjustment is separate from this spec.

The live Heroes grid is 5 cards across from 1100 px upward and 2 cards across below 1100 px (`TWO_ACROSS_BELOW` in `heroes_page.rs`), with 12 px gaps (`GAP`) and 12 by 16 px padding below 1440 px (16 px from 1440 px, `card_metrics`). That gives roughly 169 px inner card width at 1100 px and 205 px inner width at 1280 px (5-across), and roughly 438 px inner width at 1000 px (2-across).

On the live 5-across grid (169 to 205 px inner), 3 full-name pills wrap to 2 or 3 rows. Longer names like `Junker Queen 3-4` take a full row on their own. Below 1100 px, all 3 pills fit on 1 row from about 940 px, while narrower windows (720 to 940 px) can wrap to 2 rows. The 720 px minimum window is `WINDOW_MIN_W` in `layout.rs` (about 298 px inner). At 1000 px the 2-across inner width is about 438 px. A 3-row card is taller than its neighbours (section 3). That wrap is why the cap stays at 3 pills, not 4 or 5. Pills wrap. They do not truncate.

### Pill content and colouring

Match Companion hero pills (`docs/design/companion-spec.md` section 6):

- Content: hero name plus win rate percent, for example `Reinhardt 63%`.
- Use the official hero name in full (`display_hero_name`). The Companion short-name map (Reinhardt to Rein, Junker Queen to Queen, and the rest) is for the 360 px overlay. Heroes cards have room for the full name.
- Thresholds: 55% or higher is high (green tint), 45% or lower is low (red tint), 46% to 54% is neutral, with no tint.
- Tints are a 16% mix of `OK` or `DANGER` on `SURFACE`. Pill text uses `TEXT` on the tint. Neutral pills use the plain inner chip (`SURFACE_2` or the same quiet chip as other tracker pills). Corner radius follows `RADIUS_CHIP`.
- The percent stays visible, so colour is never the only cue. Companion Map vote pills also carry an up or down mark; Heroes pairing pills keep the percent and the tint, and do not need the overlay mark.
- Colour never appears on a pairing under 10 decided games (section 2).

Hero role colours (`ROLE_TANK`, `ROLE_DAMAGE`, `ROLE_SUPPORT`) stay on the card's own role label. Pairing pills do not take role colour.

### Ordering

Default order matches the Heroes view default sort `Games`:

1. Teammates that meet the 10 pairing decided game floor, most games played together first.
2. Then teammates under that floor, most games played together first.
3. Ties go by hero name.

The inline preview takes the first 3 rows of that order. Changing the page Sort (`Games`, `Win rate`, `Recent`) reorders hero cards. It does not reorder teammate pills. Pairing pills stay on games played together, with the 10-game floor first.

Page season, role, and map filters apply to the pairing counts behind the pills, the same games the hero card itself counts (`stats_filter` in `heroes_page.rs`, open game left out).

## 2. Strict 10 decided game floor and under-10 states

Never show a percentage or a win-rate colour tint under 10 pairing decided games. Draws are not counted in pairing records or win rates.

Fill rules for the inline preview, when the hero card itself is in the rated tier (10 or more decided games on that hero):

| Teammates at 10+ pairing decided games | Inline pills |
| --- | --- |
| 3 or more | Top 3 as coloured or neutral percent pills (`Reinhardt 63%`). |
| 1 or 2 | Those percent pills, then muted neutral record pills until 3 total. Record pills show the record only, for example `Junker Queen 3-4`, with no percent and no green or red tint. |
| 0, but some teammate games exist | Up to 3 muted neutral record pills (no percent, no tint). |
| No teammate slots read | Section 3 empty line, no pill chrome. |

If fewer than 3 teammate heroes exist in total, show only the pills that exist. Do not invent placeholders.

Heroes under their own 10-game floor (the "Too few games" section) and folded "Other heroes" never show a percentage or a coloured teammate pill. If those cards show a footer at all, it uses muted record pills or the empty line, never a pairing percent.

The extended panel uses the same floor: a row under 10 pairing decided games shows Games, Record, and the muted words `Too few games` in the Win rate column, as on the Dec 16 sketch. From 10 decided games the Win rate column shows the percent.

Crew on the site (`docs/api/stats-privacy.md`): the server does not return a pairing row under 10 shared decided games. Crew pills and crew table rows are therefore always at the floor. Under-10 record pills appear only for `Your games` on this computer.

## 3. Real tracker states

Cards size to their own content, so heights in a row can differ. Do not make a card fill the row height: the row sits in an unbounded scrollable and the cards collapse to 0 px (#1306). Empty, loading, and error treatments occupy the same footer slot as the pills.

### Starting and loading

- Page still waiting for the game list: keep the current Heroes loading surface (`Waiting for your games` / `They show up here once the tracker has saved its game list.` from `crate::games_state`). No teammate chrome.
- Tracker starting, or the game list already on disk: local games render immediately when available. Hero cards and `Your games` pills do not wait on the network.
- Fetching remote pairings (`Crew on the site`): show compact skeleton placeholders in the pill area and, if the panel is open on that source, in the panel table. Local `Your games` stays usable while the crew fetch runs.

### Empty, reader off, 0 teammate slots

When this hero has no teammate slots read (reader off, no scoreboard teammate heroes stored, or 0 slots for this hero in the active filters), the footer shows one muted line, `No teammate data yet`, in `TEXT_3`. No empty pill chrome.

If the reader is off, the same line is enough on the card. The extended panel, if opened, repeats that line and does not invent heroes.

### Error

If remote crew data fails to load:

- Local `Your games` data stays usable, including card pills when Source is `Your games`.
- The extended panel shows a non-blocking inline error and a `Retry` button (same `Retry` wording as other tracker retry actions). The rest of the Heroes page stays up.
- Card pills do not switch to a blocking error. If the card preview was showing crew data, fall back to local pills when local data exists; otherwise keep `No teammate data yet` and leave the error in the panel.

An unreadable game list still uses the existing page warning (`Can't read your game list...` in `crate::snapshot_notice`). Pairing UI does not replace that.

## 4. Expand affordance and interactions

### Footer header row

Above the pills, one header row:

- Left: `Top teammates` (`TEXT_2`, label size).
- Right: toggle button `All (N)`, where N is the number of teammate heroes with at least one pairing game in the current card scope.

When the extended panel is open for that hero, the toggle reads `Hide`, and both the card and the button take the active accent border (`ACCENT`). Closing the panel restores `All (N)` and the resting card border.

Keeping the toggle in a fixed top-right footer position stops it from jumping when pills wrap. It also keeps the extended panel's filters reachable when there are 3 or fewer teammates, including when N is 0 (the empty line still has `All (0)` so Source, Queue size, and Map stay reachable).

### Pill click

Clicking any teammate pill opens the extended Teammates panel for that hero if it is not already open, then scrolls to that teammate's row in the table and highlights the row. If the panel is already open for this hero, the click only scrolls and highlights.

### List view parity

List rows keep a compact `Teammates` toggle button in the trailing column, after `Last played`. That button opens the same extended panel below the list. List view does not draw the 3-pill preview: the row stays a table row. The trailing button uses the same `aria-expanded`, `aria-controls`, and accessible name as the Cards toggle (section 6). When the panel is open for that hero, the List button reads `Hide` and takes the accent border.

## 5. Extended Teammates panel

Only one extended panel is open at a time, below the grid or the list. Opening another hero swaps the panel to that hero. Close, the open hero's `Hide` toggle, and Escape all close the panel. On iced 0.14, returning focus to the triggering control is a no-op until buttons are focusable (section 6).

Panel chrome, matching the Dec 16 sketch:

- Title: `Teammates with <hero>` (full hero name).
- Subtitle for `Your games`: `From the scoreboards of your games on this computer`.
- Subtitle for `Crew on the site`: a short line that the counts are crew aggregates, heroes only.
- `Close` at the top right of the panel.
- Coverage line, for example `Teammate heroes read in 41 of 47 games with Lucio. 9 teammate slots not read.`
- Table columns: `TEAMMATE HERO`, `GAMES`, `RECORD`, `WIN RATE`. Rated rows may also draw the shared win-rate bar. Under-floor rows show `Too few games` in the Win rate column.
- Fold: `Other teammates (N)` with `Show` / `Hide`, same pattern as `Other heroes` on the page. The fold holds pairing rows under the floor when the default table is showing rated rows first. Exact fold threshold can follow the sketch: small leftover rows fold, rated rows stay in the main table.
- Footer note: `5v5 and 6v6 games are mixed under All. Draws are not counted in records or win rates. Rows under 10 decided games show the record and "Too few games".`

### Panel controls

| Control | Values | Notes |
| --- | --- | --- |
| Source | `Your games` / `Crew on the site` | Default `Your games`. |
| Queue size | `All` / `5v5` / `6v6` | Default `All`. Mixes 5v5 and 6v6 until a later page-level split (below). |
| Map | Map dropdown | Seeded from the page's active `Map` filter on open. Independent afterwards: changing the panel Map does not change the page Map chip, and changing the page Map while the panel is open does not override the panel Map. |

Source, Queue size, and Map on the panel filter the table and, while the panel is open, the open hero's card pills. Other cards keep the page filters.

`Crew on the site` is available only when the member is signed in to the site from the tracker and pairing aggregates can be fetched. If the tracker has no site session, keep `Your games` selected and disable `Crew on the site` with a short reason.

### Future 5v5 / 6v6 separation

FrozenTear requirement: the roadmap goal is to separate 5v5 and 6v6 stats at the tracker and page level, aligned with #1261 queue buckets (`role_5v5`, `open_5v5`, `role_6v6`, `open_6v6`, plus unknown and not reported).

Until the Heroes page has an active 5v5 / 6v6 scope, card pills follow the page season, role, and map, and mix queues. The panel Queue size control is the only 5v5 / 6v6 split.

Once the Heroes page supports an active 5v5 / 6v6 scope:

- The hero card's top 3 pills MUST respect that active 5v5 / 6v6 scope, alongside season and map. Do not mix queues on the card preview.
- The extended panel keeps its own 5v5 / 6v6 filter, pre-seeded from the page scope when opened, then independent, the same way Map is seeded.

## 6. Accessibility and keyboard

iced 0.14 has no accessibility API (`docs/design/companion-spec.md` section 6). In locked `iced_widget` 0.14.2, `Button` is not focusable (`docs/design/README.md` around line 59). On the 0.6 Heroes page, Tab currently stops at the status pill (`status_pill.rs`). The keyboard contract has two tiers.

### On iced 0.14 (now)

- Mouse and pointer activation for pills, `All (N)` / `Hide`, List `Teammates`, and panel controls.
- Escape closes the extended Teammates panel only when no dialog is open (`app.rs:766-772`) and the status pill does not own keyboard focus (`app.rs:774-779`). A dialog takes Escape itself, and page key listeners stay off while one is open. While the status pill owns keys, Escape drops pill focus or acts as Keep tracking in the confirm. Stock `iced_widget` 0.14.2 `pick_list` ignores Escape, so this spec does not require Escape to close the panel Map dropdown.
- Focus return to the triggering control is a no-op until buttons are focusable.
- Visible words carry the meaning: percent on rated pills, record on under-floor pills, `Too few games` in the table, and `Hide` on the open toggle. The open card's accent border repeats that the panel is open.
- Build and keep the accessible names below for the later layer, and put the same words in tooltips where the toolkit allows.

### Future focusable-button / accessibility layer

Scope Tab traversal, Enter or Space activation, visible focus rings on buttons and pills, and returning focus to the triggering control on close to when iced supports focusable buttons, or if a page-owned focus ring is added later.

- The Cards toggle and the List `Teammates` button have `aria-expanded`, `aria-controls` pointing at the extended panel, and accessible name `"Teammates with <hero>"`. When expanded, the visible label is `Hide`; the accessible name stays `"Teammates with <hero>"`.
- Each pill is a real button. Accessible name includes the teammate hero, the win rate or the record, the games count (or the under-10 note), and the action. Examples: `"Reinhardt, 63 percent, 24 games with Lucio. Open teammates with Lucio."` and `"Junker Queen, record 3-4, 7 games with Lucio, too few games. Open teammates with Lucio."`
- Colour is never the only cue: rated pills keep the percent; under-floor pills keep the record and stay muted.
- Future Tab order matches visual and document order across the full page: top bar (including the status pill), `Played | When banned` (where present, in the page heading above the filters), page filters, Sort, `Cards | List`, then each card's `All (N)` / `Hide` toggle followed by its pills, or each List row's `Teammates` button, then the `Other heroes` `Show` / `Hide` button, then the open panel's Close, Source, Queue size, Map, table, fold, and Retry if shown.
- Escape still closes the panel. Focus then returns to the triggering control (the `All (N)` / `Hide` toggle, the List `Teammates` button, or the pill that opened it).
- Enter or Space activates the focused pill or toggle.
- Focus stays visible on pills, toggles, and panel controls.

## 7. Out of scope

- Companion overlay teammate sections (still hidden per companion-spec until the data exists).
- Site My Stats pairing views.
- Reading or showing player names.
- Implementing the scoreboard teammate-hero reader, the crew pairing API, or the page-level 5v5 / 6v6 scope. This file specifies the Heroes UI those pieces feed.
- Changing the hero card's own win-rate bar, the 10 decided game floor for the hero's own rate, or the Other heroes fold.

## Reference frames

GUI Review ALIGN pass. All sample data, heroes only, no player names. The "SAMPLE DATA" label on the frames is a mockup marker only and never ships in the product.

Frames 1 and 2 are the 3-column sketch layout, matching the Dec 16 sketch (about 277 px inner at 1000 px and about 370 px inner at 1280 px). They are not the live 5-across grid.

- [3-column sketch layout at 1280 px](frames/teammate-pairings/1-heroes-cards-1280.png) (`docs/design/frames/teammate-pairings/1-heroes-cards-1280.png`)
- [3-column sketch layout at 1000 px](frames/teammate-pairings/2-heroes-cards-1000.png) (`docs/design/frames/teammate-pairings/2-heroes-cards-1000.png`)
- [Phone crop of card pill states](frames/teammate-pairings/3-phone-crop-cards.png) (`docs/design/frames/teammate-pairings/3-phone-crop-cards.png`)

## References

- Issue #782: teammate hero pairing win rates, heroes only.
- Issue / docs PR #781 and `docs/api/stats-privacy.md`: privacy, 10 shared decided games, draws not paired.
- Issue #1261: queue buckets for a later 5v5 / 6v6 page scope.
- `docs/design/companion-spec.md` section 6: pill colour bands, tints, `OK` / `DANGER` / `SURFACE` / `TEXT`.
- `crates/stat-tracker-ui/src/heroes_page.rs`: Heroes filters, sort, Cards | List, grid, `RATE_MIN`, `TOO_FEW`, Other heroes.
- `crates/stat-tracker-ui/src/theme.rs`: `OK`, `DANGER`, `SURFACE`, `SURFACE_2`, `TEXT`, `TEXT_2`, `TEXT_3`, `ACCENT`, `RADIUS_CHIP`.
- `crates/stat-tracker/src/games/small_sample.rs`: `RATE_MIN` 10, `TOO_FEW`.
