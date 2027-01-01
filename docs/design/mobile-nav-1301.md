# Mobile group sub-nav for #1301

UX spec for Scuffed Site. Written against `wip/0.7.1` at `914e8f89275c957de76eac9d63f84ad0e783a627`. **Status:** shipped in #1304. The text below is the spec as written before that. "Today" and "currently" mean the site at `914e8f89`.

Refs #1301.

## 1. Problem and scope (`<= 820px`)

Issue #1301: on a phone, tapping **Compete** in the bottom tab bar opens `/tournaments`, which currently renders `"No tournaments yet"`. Sibling Compete pages are missing from that screen. The same jump happens for **Community** (`/members`) and **Strategy** (`/strategy`). Sibling pages live in the bottom-right **Menu** drawer and the footer.

Two causes compound:

1. In `crates/app/src/layouts/shell.rs`, `@media (max-width: 820px)` hides `.d1-groups` and shows `nav.site-tab-bar`. Each group tab is a `<Link to={group.landing()}>`. `NavGroup::landing()` in `crates/app/src/layouts/nav.rs` returns `self.entries.first()`. Compete, Community, and Strategy have no in-page group sub-nav.
2. `nav_groups` puts `Route::Tournaments {}` first in Compete, ahead of Events, Scrims, Leaderboards, and Stats. `/tournaments` shows `"No tournaments yet"` when the list is empty, so the Compete tab can dead-end.

Desktop (`> 820px`) already lists those pages in the group mega menu (`.d1-groups` / `.d1-mega`). Keep that chrome unchanged.

Site implementation touches:

- `crates/app/src/layouts/shell.rs` (strip markup, phone CSS, `--group-subnav-height`, tests)
- `crates/app/src/layouts/nav.rs` (Compete order and the `nav.rs` tests named below)
- `crates/app/src/pages/strategy/patch_notes.rs` (CSS sticky-offset hook: `.pn-controls` `top` and `--pn-sticky-offset` add `var(--group-subnav-height, 0px)`)
- `patch_notes_sticky_offsets_follow_the_top_bar` in `shell.rs`, which pins those Patch Notes offsets
- `shell.rs` tests that pin Compete landing `/tournaments` (`shell.rs:2156`, `:2446`)

Compete order also flows into the mega menu, **Menu** drawer, and footer, because those lists render from `nav_groups`. Other page bodies stay as they are.

## 2. Decision 1: persistent horizontal group sub-nav (`<= 820px`)

Render one horizontal strip of the current group's pages under the sticky top bar.

This pattern gives 1-tap landing plus 1-tap sibling switch. A shared `/scrims` or `/forum` URL shows the same strip on load. Each item stays a native `<Link>`, so browser history stays intact. A bottom-bar popover would add backdrop, scroll-lock, and focus-trap modal state, and would sit on top of the **Menu** drawer. The strip avoids that extra state.

### Placement and visibility

- Render once in `SiteShell` (`shell.rs`), in the existing `subnav` slot between `header.d1-top` and `main#main` (`div.site-subnav`). Public pages currently pass no `subnav` (`layouts/public.rs`). Admin keeps `nav.admin-subnav` on admin routes.
- `.d1-top` is `position: sticky; top: 0; height: var(--nav-height-used); z-index: 100; background: var(--bg); border-bottom: 1px solid var(--nav-border)`.
- Make the strip sticky: `position: sticky; top: var(--nav-height-used); z-index: 20`. That sits below `.d1-top` (`z-index: 100`) and drawers/modals, and above page content and Patch Notes `.pn-controls` (`z-index: 8` at `patch_notes.rs:637-640`).
- Define shell CSS custom property `--group-subnav-height`. Default `0px` (including above `820px`, and whenever the strip is not rendered). At `@media (max-width: 820px)` when the strip is rendered, set it to `calc(var(--hit-target-min) + 1px)` (45px including the 1px border).
- When the strip is visible, add `--group-subnav-height` to `html { scroll-padding-top }` and to `--shell-chrome-height`.
- Show the strip only inside `@media (max-width: 820px)`. Hide it above `820px` (`display: none` by default, `display: flex` in the phone query).
- Reuse the admin phone strip as the model: `nav.admin-subnav` rules in `shell.rs`, overflow fades in `layouts/admin.rs`. `reveal_subnav_tab` (`admin.rs:157-168`) is private and keyed to `#admin-subnav`. Extract a small shared helper parameterized by container id (for example `#site-group-subnav` and `#admin-subnav`), or add an equivalent helper in `shell.rs`.

### Patch Notes sticky offsets

Verified on this SHA: `/patch-notes` sticks `.pn-controls` at `top: var(--nav-height-used)` with `z-index: 8` (`patch_notes.rs:637-640`). `--pn-sticky-offset` counts only the top bar plus those controls (`patch_notes.rs:630-633`). `patch_notes_sticky_offsets_follow_the_top_bar` pins that (`shell.rs:2868-2874`).

When Strategies is on, Strategy has more than one entry, so the strip shows on `/patch-notes` at `<= 820px`. Update Patch Notes so the two sticky layers stack:

- `.pn-controls { top: calc(var(--nav-height-used) + var(--group-subnav-height, 0px)); }`
- `--pn-sticky-offset` adds `var(--group-subnav-height, 0px)` to the current calc.
- Update `patch_notes_sticky_offsets_follow_the_top_bar` to assert the combined sticky offset (top bar plus `--group-subnav-height`).

When the strip is hidden (`> 820px`, or Strategies off so Strategy has one entry), `--group-subnav-height` is `0px` and Patch Notes keeps today's offsets.

### Show/hide predicate

Render the strip only when all three hold:

1. `section_of(&current_route)` is `Section::Group(group_id)`. That covers Community, Compete, and Strategy from `nav_groups(ctx)`.
2. That group has `entries.len() > 1`. When `strategies_enabled == false`, Strategy has only Patch Notes, so the strip stays hidden.
3. `!is_tool_route(&current_route)`. Full-height tools (`TeamChat`, `StrategyEditor`, `StrategyEditorNew`) keep the extra chrome off. The bottom tab bar and **Menu** still leave those pages.

`is_tool_route` also matches `DmInbox` and `DmThread`. Those routes are `Section::Account`, so predicate 1 already hides the strip there.

### Layout, tokens, and touch targets

- One horizontal strip: `display: flex; overflow-x: auto; white-space: nowrap; scrollbar-width: none; -webkit-overflow-scrolling: touch`. At `360px` and `390px` the page body must not scroll sideways.
- Tokens already used by the shell and admin strip, so light and dark stay consistent: `--surface`, `--bg`, `--nav-border`, `--border-strong`, `--nav-muted`, `--nav-fg`, `--accent-secondary-text`, `--nav-active-underline-width`, `--hit-target-min`, `--space-page`, `--space-1`, `--space-3`, `--space-10`.
- Strip chrome: `background: var(--surface); border-bottom: 1px solid var(--nav-border); padding: 0 var(--space-page); min-height: var(--hit-target-min)`.
- Each item: `min-height: var(--hit-target-min)` (44px), `color: var(--nav-muted)`, `white-space: nowrap`. Hover: `color: var(--nav-fg)`.
- Active item uses the existing accent treatment: class `is-active` from `is_current`, `color` and `border-bottom-color` of `--accent-secondary-text`, underline `var(--nav-active-underline-width)`.
- `aria-current` comes from `nav::aria_current(&entry.route, &current_route)`: `"page"` on an exact match, `"true"` on the parent of a detail route.
- Overflow hint: reuse the admin edge fades (`has-more-end` / `has-more-start`, `mask-image` with `--space-10`) so signed-in Community shows that the strip scrolls. Signed-in Community has up to 9 entries when the relay is on: Members, Forum, News, Blog, Wiki, Feed, Polls, Chat, Community hub. Guest Community has 5. Set `tabindex="-1"` on the `<nav>`, matching admin, so Firefox does not add an extra Tab stop.
- On route change, scroll the active item into view (`scrollIntoView({ inline: "nearest", block: "nearest" })` or the shared reveal helper) so a deep-linked entry near the end of the strip is visible on load. Clear the fade margin the same way admin does.

### Accessibility

```html
<nav id="site-group-subnav" class="site-group-subnav" aria-label="{group.label()} pages">
```

Example labels: `Compete pages`, `Community pages`, `Strategy pages`. Each strip link sets `aria-current` from `nav::aria_current`. The **Menu** drawer and footer keep their existing layout and behavior as secondary all-site navigation. Both render from `nav_groups` (`shell.rs:1518-1529` for the footer; the drawer uses the same group lists), so they automatically reflect the updated Compete order from Decision 2, alongside the desktop mega menu. The phone group tab keeps `section_link_current` (`shell.rs:1595-1598`, `:424-428`): `"page"` on the landing route, `"true"` on other pages in the section.

Detail routes:

- Parent `aria-current="true"` today (`is_current` in `nav.rs`): `/stats/member/:id`, `/stats/match/:id`, `/stats/tokens` under Stats; `/forum/b/:slug`, `/forum/t/:id` under Forum; `/tournaments/:id` under Tournaments; `/members/:id`, `/teams/:id` under Members; `/blog/:slug` under Blog; `/wiki/:topic` under Wiki; `/strategy/patch-notes` under Patch Notes; `/strategy/editor/:id` under Planner (tool route, strip hidden).
- `/matches/:id` (`MatchDetail`) is in Compete via `section_of` (`nav.rs:311-320`) with no parent in `is_current`, matching `shell.rs:2439-2447`. Keep the Compete strip visible. No strip entry is highlighted.
- `/strategy/meta` is hidden from the nav. If visited directly it is section-only (`Section::Group(Strategy)`). Keep the Strategy strip visible when Strategy has more than one entry. No strip entry is highlighted.

## 3. Decision 2: Compete default landing and entry order

Observed on this SHA. Access for all five Compete routes:

- `/leaderboards`: public. Fetches `/api/public/leaderboards` with no login wall. Empty copy is `"No ranked players yet"`.
- `/stats`: signed-in wall for guests. Gated by `!auth().loading && !auth().is_logged_in()` (`stats/mod.rs:1574`). The page header lead is `"Personal match history, role split, and form. Log in to see yours."` (`stats/mod.rs:1354-1356`). `signed_out_wall()` renders the wall title `"Log in to see your stats"` and the members/leaderboards lead (`stats/mod.rs:1358-1359`). A signed-in session gets `"Your stats"`.
- `/events`: public list (`GET /api/events` uses `OptionalOrgMember`; guests see public events). Empty copy is `"No events scheduled"`.
- `/scrims`: org-member gated. `GET /api/scrims` requires `OrgMember` (`crates/site-server/src/routes/scrims.rs:37-39`). Guests hit `member_pending(..., "scrims")` (`scrims.rs:390-391`): `"Log in required"` / `"Log in to view scrims."` (`member_gate.rs:142-150`). Signed-in non-members hit the membership wall. `"No open requests"` appears only on the loaded member board (`scrims.rs:461-462`).
- `/tournaments`: public list (`GET /api/tournaments` uses `OptionalOrgMember`). Currently empty, with empty copy `"No tournaments yet"`.

Keep `/tournaments` off the Compete landing. Keep Stats off the first slot: guests would land on the signed-in wall.

**Recommendation:** reorder Compete to **Leaderboards, Stats, Events, Scrims, Tournaments** for every visitor.

- Landing stays public `/leaderboards` (live data for both guests and signed-in visitors).
- Stats stays at slot 2, immediately visible without horizontal scrolling on `360px` / `390px`, one tap from the Compete tab for signed-in crew members.
- Public Events sits ahead of member-gated Scrims.
- Rarely populated Tournaments sits last.

`NavGroup::landing()` then sends the Compete tab to `/leaderboards`. Desktop mega menu, phone tab, drawer, and footer share that list. Use one Compete order for guests and signed-in visitors.

Update these tests:

- `guest_groups_match_the_public_frames_plus_wiki` in `nav.rs` (Compete ids today: `tournaments`, `events`, `scrims`, `leaderboards`, `stats`)
- `phone_tabs_land_on_each_groups_first_page` in `nav.rs` (Compete landing today: `Route::Tournaments {}`)
- `signed_in_groups_add_the_member_pages` in `nav.rs`: add the new Compete order
- `shell.rs` tests that pin Compete landing `/tournaments` (`shell.rs:2156`, `:2446`)

`strategies_off_keeps_only_patch_notes_in_the_strategy_group` compares Compete lists to each other (`nav.rs:632-636`). It does not hardcode Compete order.

Community landing stays `/members`. Strategy landing stays `/strategy` when Strategies is on, and `/patch-notes` when Strategies is off.

## 4. Edge cases and acceptance checklist

For Scuffed Site and Scuffed QA.

- Breakpoint: at `820px` the strip is visible and `.d1-groups` is hidden. At `821px` the strip is hidden and the desktop group dropdowns are the only group nav. No double nav, no missing nav.
- Narrow phones `360x800` and `390x844`, guest and signed-in, light and dark: zero body horizontal overflow. Every sibling in the current group is one tap from the strip. Stats is visible on the Compete strip without horizontal scrolling.
- Detail routes `/stats/member/:id`, `/forum/t/:id`, `/forum/b/:slug`, `/tournaments/:id`, `/strategy/patch-notes` keep the strip visible. The parent link has `aria-current="true"`. The exact list page has `aria-current="page"`.
- `/matches/:id` keeps the Compete strip. No Compete sibling is marked current.
- `/strategy/meta` visited directly keeps the Strategy strip when Strategy has more than one entry. No Strategy sibling is marked current.
- `/patch-notes` with Strategies on: strip visible, `.pn-controls` sticks below the strip, focused rows clear both layers.
- `strategies_enabled: false`: Strategy has one entry (Patch Notes) and the strip is hidden. `--group-subnav-height` is `0px`. Patch Notes sticky offsets stay at today's top-bar values. Compete and Community strips still show.
- Tool routes `TeamChat` (`/chat`), `StrategyEditor` (`/strategy/editor/:id`), and `StrategyEditorNew` (`/strategy/editor`): strip hidden. Tab bar and **Menu** still work.
- Compete tab, guest and signed-in: lands on `/leaderboards`, and the strip lists Leaderboards, Stats, Events, Scrims, Tournaments.
- Guest `/scrims` still shows the login wall. The strip is how a guest leaves that wall for Leaderboards, Stats, Events, or Tournaments.
- Community tab still lands on `/members`. Strategy tab still lands on `/strategy` when Strategies is on, and on `/patch-notes` when Strategies is off.
- Signed-in Community with the relay on: Chat is in the strip. Opening `/chat` hides the strip because that route is a tool.
- Admin pages keep `nav.admin-subnav`. The group strip stays off there (`Section::Admin`).
- Keyboard: Tab reaches each strip link. Focus-visible outline stays inside the item (`outline-offset` matching `.admin-subnav a:focus-visible`).
- Home (`/`), Account pages, Setup, changelog, and not-found: strip hidden (`Section` is not `Group`).
- Drawer open: strip goes `inert` with the rest of the chrome (`chrome_inert`), matching `div.site-subnav` today.
- Page modal open: same `inert` rule as the admin sub-nav.

## 5. Site implementation notes

- Build the strip from `nav_groups(ctx)` so guest, signed-in, relay-off, and Strategies-off lists stay in one place.
- Add shell tests for: strip present on `/leaderboards` at phone width markup, strip absent on `/`, `/chat`, `/admin`, and Patch Notes when Strategies is off, strip `z-index: 20` below `.d1-top`, `--group-subnav-height` is `0px` when the strip is hidden and `calc(var(--hit-target-min) + 1px)` when it shows, Patch Notes sticky `top` includes `--group-subnav-height`.
- Shown height keys off `html:has(.site-group-subnav)`. `:has()` is baseline; no fallback hack is required.
- QA pass: Playwright at `390x844`, `360x800`, `820x800`, and `821x800`, guest and signed-in, light and dark. Confirm Compete opens `/leaderboards` and each sibling is one tap from the strip. On `/patch-notes` with Strategies on, confirm the strip and `.pn-controls` stack with no overlap.
