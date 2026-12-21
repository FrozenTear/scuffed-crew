# Mobile group sub-nav for #1301

UX spec for Scuffed Site. Written against `wip/0.7.1` at `914e8f89275c957de76eac9d63f84ad0e783a627`. Implementation is a later Site PR. This file is the spec only.

Refs #1301.

## 1. Problem and scope (`<= 820px`)

Issue #1301: on a phone, tapping **Compete** in the bottom tab bar opens `/tournaments`, which currently renders `"No tournaments yet"`. Sibling Compete pages are missing from that screen. The same jump happens for **Community** (`/members`) and **Strategy** (`/strategy`). Sibling pages live in the bottom-right **Menu** drawer and the footer.

Two causes compound:

1. In `crates/app/src/layouts/shell.rs`, `@media (max-width: 820px)` hides `.d1-groups` and shows `nav.site-tab-bar`. Each group tab is a `<Link to={group.landing()}>`. `NavGroup::landing()` in `crates/app/src/layouts/nav.rs` returns `self.entries.first()`. Compete, Community, and Strategy have no in-page group sub-nav.
2. `nav_groups` puts `Route::Tournaments {}` first in Compete, ahead of Events, Scrims, Leaderboards, and Stats. `/tournaments` shows `"No tournaments yet"` when the list is empty, so the Compete tab can dead-end.

Desktop (`> 820px`) already lists those pages in the group mega menu (`.d1-groups` / `.d1-mega`). Keep that chrome unchanged.

Scope of the Site implementation PR: `shell.rs`, `nav.rs`, and the `nav.rs` unit tests named below. Page bodies stay as they are.

## 2. Decision 1: persistent horizontal group sub-nav (`<= 820px`)

Render one horizontal strip of the current group's pages under the sticky top bar.

This pattern gives 1-tap landing plus 1-tap sibling switch. A shared `/scrims` or `/forum` URL shows the same strip on load. Each item stays a native `<Link>`, so browser history stays intact. A bottom-bar popover would add backdrop, scroll-lock, and focus-trap modal state, and would sit on top of the **Menu** drawer. The strip avoids that extra state.

### Placement and visibility

- Render once in `SiteShell` (`shell.rs`), in the existing `subnav` slot between `header.d1-top` and `main#main` (`div.site-subnav`). Public pages currently pass no `subnav` (`layouts/public.rs`). Admin keeps `nav.admin-subnav` on admin routes.
- `.d1-top` is `position: sticky; top: 0; height: var(--nav-height-used); background: var(--bg); border-bottom: 1px solid var(--nav-border)`.
- Make the strip sticky as well: `position: sticky; top: var(--nav-height-used)`. That is the same offset other pages already use under the top bar.
- When the strip is visible, add its height (`var(--hit-target-min)` plus the 1px border) to `html { scroll-padding-top }` and to `--shell-chrome-height`, so focused controls stay clear of both sticky bars.
- Show the strip only inside `@media (max-width: 820px)`. Hide it above `820px` (`display: none` by default, `display: flex` in the phone query) so desktop dropdowns stay as they are.
- Reuse the admin phone strip as the model: `nav.admin-subnav` rules in `shell.rs`, overflow fades and `reveal_subnav_tab` in `layouts/admin.rs`.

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
- On route change, scroll the active item into view (`scrollIntoView({ inline: "nearest", block: "nearest" })` or the admin `reveal_subnav_tab` helper) so a deep-linked entry near the end of the strip is visible on load. Clear the fade margin the same way admin does, so the active item is not left under the fade.

### Accessibility

```html
<nav class="site-group-subnav" aria-label="{group.label()} pages">
```

Example labels: `Compete pages`, `Community pages`, `Strategy pages`. Each link sets `aria-current` from `nav::aria_current`. Keep the **Menu** drawer and the footer unchanged as secondary all-site navigation. The phone tab for the current group keeps `section_aria_current` (`"true"` while any page in that group is open).

Detail routes that keep a parent current today (`is_current` in `nav.rs`):

- `/stats/member/:id`, `/stats/match/:id`, `/stats/tokens` under Stats
- `/forum/b/:slug`, `/forum/t/:id` under Forum
- `/tournaments/:id` under Tournaments
- `/members/:id`, `/teams/:id` under Members
- `/blog/:slug` under Blog, `/wiki/:topic` under Wiki
- `/strategy/editor/:id` under Planner (tool route, so the strip is hidden)

## 3. Decision 2: Compete default landing and entry order

Observed on this SHA:

- `/stats` (`crates/app/src/pages/stats/mod.rs`): a guest (`!auth.is_logged_in()`) gets `signed_out_wall()`: title `"Log in to see your stats"`, lead `"Personal match history, role split, and form. Log in to see yours."`, plus Log in and a link to Leaderboards. A signed-in session gets `"Your stats"`. Guests hit a login wall on `/stats`. The page is personal match history after login.
- `/leaderboards` (`crates/app/src/pages/leaderboards.rs`): public board. It fetches `/api/public/leaderboards` with no login wall. Empty copy is `"No ranked players yet"` when the board has no rows.
- `/events`: public list. Empty copy is `"No events scheduled"`.
- `/scrims`: public board. Empty copy is `"No open requests"`.
- `/tournaments`: public list. Empty copy is `"No tournaments yet"`.

Keep `/tournaments` off the Compete landing. Keep Stats off the first slot: a guest tapping Compete would land on the login wall.

**Recommendation:** reorder Compete to **Leaderboards, Stats, Scrims, Events, Tournaments** for every visitor. `NavGroup::landing()` then sends the Compete tab to `/leaderboards`. Desktop mega menu order and phone tab landing stay the same list. Stats stays one tap away on the strip for signed-in members. Guests who open Stats still see the existing wall, with Leaderboards as the way on.

Use one Compete order for guests and signed-in visitors. Leaderboards is the public live-data page guests can use, and signed-in members still reach Stats in one tap from the strip.

Update these unit tests in `crates/app/src/layouts/nav.rs`:

- `guest_groups_match_the_public_frames_plus_wiki` (Compete ids today: `tournaments`, `events`, `scrims`, `leaderboards`, `stats`)
- `phone_tabs_land_on_each_groups_first_page` (Compete landing today: `Route::Tournaments {}`)
- `strategies_off_keeps_only_patch_notes_in_the_strategy_group` (compares Compete lists; keep that assertion, with the new order)

`signed_in_groups_add_the_member_pages` does not assert Compete order today. Add the new Compete order there so signed-in coverage matches guests.

Community landing stays `/members`. Strategy landing stays `/strategy` when Strategies is on, and `/patch-notes` when Strategies is off.

## 4. Edge cases and acceptance checklist

For Scuffed Site and Scuffed QA.

- Breakpoint: at `820px` the strip is visible and `.d1-groups` is hidden. At `821px` the strip is hidden and the desktop group dropdowns are the only group nav. No double nav, no missing nav.
- Narrow phones `360x800` and `390x844`, guest and signed-in, light and dark: zero body horizontal overflow. Every sibling in the current group is one tap from the strip.
- Detail routes `/stats/member/:id`, `/forum/t/:id`, `/forum/b/:slug`, `/tournaments/:id` keep the strip visible. The parent link has `aria-current="true"`. The exact list page has `aria-current="page"`.
- `strategies_enabled: false`: Strategy has one entry (Patch Notes) and the strip is hidden. Compete and Community strips still show.
- Tool routes `TeamChat` (`/chat`), `StrategyEditor` (`/strategy/editor/:id`), and `StrategyEditorNew` (`/strategy/editor`): strip hidden. Tab bar and **Menu** still work.
- Compete tab, guest and signed-in: lands on `/leaderboards`, and the strip lists Leaderboards, Stats, Scrims, Events, Tournaments.
- Community tab still lands on `/members`. Strategy tab still lands on `/strategy` when Strategies is on, and on `/patch-notes` when Strategies is off.
- Signed-in Community with the relay on: Chat is in the strip. Opening `/chat` hides the strip because that route is a tool.
- Admin pages keep `nav.admin-subnav`. The group strip stays off there (`Section::Admin`).
- Keyboard: Tab reaches each strip link. Focus-visible outline stays inside the item (`outline-offset` matching `.admin-subnav a:focus-visible`).
- Home (`/`), Account pages, Setup, changelog, and not-found: strip hidden (`Section` is not `Group`).
- Drawer open: strip goes `inert` with the rest of the chrome (`chrome_inert`), matching `div.site-subnav` today.
- Page modal open: same `inert` rule as the admin sub-nav.

## 5. Site implementation notes

- Build the strip from `nav_groups(ctx)` so guest, signed-in, relay-off, and Strategies-off lists stay in one place.
- Add shell tests for: strip present on `/leaderboards` at phone width markup, strip absent on `/`, `/chat`, `/admin`, and Patch Notes when Strategies is off.
- QA pass: Playwright at `390x844`, `360x800`, `820x800`, and `821x800`, guest and signed-in, light and dark. Confirm Compete opens `/leaderboards` and each sibling is one tap from the strip.
