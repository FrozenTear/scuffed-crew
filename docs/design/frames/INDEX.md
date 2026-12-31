# Tracker UX frames

Pill, Settings bar, and ban-winrate frames are 860 px tall, and their width is in the file name (1280 or 1000). Companion frames are 360 px wide, with height to content. Sheets are 1080 px wide. `switch-spec.png` is 960 by 484.

These are interaction specs, not a screenshot of the running app. Every on/off switch follows Design System's switch (`../switch-spec.md`): 40 by 24 px track, 20 px thumb, radius 12. The keyboard shortcut under Companion is this switch, not a checkbox. The Reader radio list and the Auto/Off segmented control are unchanged (and are not shown in these frames). Settings chrome follows the rc1 shots, not the stale 04-07, 09 and 11 shots.

## Top bar pill

| File | State |
| --- | --- |
| pill-stopped-menu-1280.png, pill-stopped-menu-1000.png | Stopped, menu open: Start tracker |
| pill-starting-1280.png, pill-starting-1000.png | Starting..., amber pulsing dot, menu closed |
| pill-ready-menu-1280.png, pill-ready-menu-1000.png | Ready, menu open: Restart and Stop, no confirm |
| pill-live-menu-1280.png, pill-live-menu-1000.png | Live (Watching Overwatch / In game), menu open |
| pill-live-confirm-1280.png, pill-live-confirm-1000.png | Stop confirm: Stop tracker in danger style. Body is only "The current game won't be recorded." |
| pill-live-confirm-restart-1280.png, pill-live-confirm-restart-1000.png | Restart confirm: Restart tracker in accent. Same body. |
| pill-restarting-1280.png, pill-restarting-1000.png | Restarting..., amber pulsing dot, menu closed |
| pill-error-menu-1280.png, pill-error-menu-1000.png | Couldn't start, menu open: reason plus Troubleshooting, then Retry. At 1000 the chevron is dropped so the pill stays at least 16 px from the Settings tab. |

## Settings pinned bar

The Settings status strip is removed in these frames. The Wayland notice sits in the Companion card as a notice (icon, tinted fill, no input border). After restart tags appear only on items that actually changed; the bar carries the count.

| File | State |
| --- | --- |
| settings-savebar-1280.png, settings-savebar-1000.png | 2 unsaved changes, Discard and Save. No After restart tags. |
| settings-save-and-restart-1280.png, settings-save-and-restart-1000.png | Unsaved plus waiting: Save and restart. Tags on Capture and reading and Tracker service only. |
| settings-restart-waiting-1280.png, settings-restart-waiting-1000.png | After restart only: Restart tracker. Same two tags. |

## Phone review sheets (1080 wide, at most 2400 tall)

In `sheets/`:

- 23-tracker-pill.png (1080x1617)
- 23b-tracker-pill-busy.png (1080x1829)
- 23c-tracker-save-bar.png (1080x2330)

## When banned (issue 779)

Heroes tab, When banned mode. 860 px tall. Width is in the file name. Fake hero data, real Overwatch names.

| File | State |
| --- | --- |
| ban-winrate-filled-1280.png, ban-winrate-filled-1000.png | Filled table, default Games sort, Your ban chips |
| ban-winrate-under10-1280.png, ban-winrate-under10-1000.png | Mixed list, Win rate sort, Too few games (n of 10) last |
| ban-winrate-empty-1280.png, ban-winrate-empty-1000.png | Games exist, no ban reads yet |

Sheet: `sheets/24-ban-winrate.png`

## Companion pages (0.7)

360 px wide, height to content, matching `OVERLAY_WIDTH` in `overlay.rs`. Fake data, real Overwatch names.

| File | State |
| --- | --- |
| companion-page1.png | Tonight, the stream-safe page (current card, no hints) |
| companion-map-vote-pills-colour.png | Map vote (chosen): pills plus colour |
| companion-map-vote-map-winrate.png | Superseded: muted map record line |
| companion-map-vote-record-pill.png | Map vote record (chosen): tinted pill on the right of the map name row |
| companion-map-vote-record-tint.png | Superseded: option B, tinted percent on a text line |
| companion-map-vote-record-under-floor.png | Reference: under the floor of 10, muted "Your record: not enough games (n of 10)" |
| companion-map-vote.png | Considered: map vote, plain text |
| companion-map-vote-pills.png | Considered: map vote, pills only |
| companion-map-vote-colour.png | Considered: map vote, colour on plain text |
| companion-ban-hint-filled.png | Bans and picks, filled hints on the locked map |
| companion-ban-hint-more-maps.png | Bans and picks, More maps list open for Kiriko |
| companion-ban-hint-under-min.png | Under 5 decided games on this map |
| companion-matchup.png | Matchup. Against-enemy and teammate rows stay hidden. |
| companion-tip-with-death.png | Superseded wording: pre-match tip, with the optional death-rate line |
| companion-tip-without-death.png | Superseded wording: pre-match tip, ban and play only |
| companion-tip-too-few.png | Pre-match tip, not enough games |
| companion-tip-with-death-alt.png | Pre-match tip (chosen wording, page not built), with the death-rate line |
| companion-tip-without-death-alt.png | Pre-match tip (chosen wording, page not built), ban and play only |
| companion-nav-held.png | Tonight, held on the stream page |

Sheets in `sheets/`: 25-companion-pages.png, 25b-companion-tip.png (superseded), 25b-companion-tip-alt.png, 25c-companion-nav.png, 25d-companion-map-vote-compare.png, 25e-companion-map-vote-map-winrate.png (superseded), 25f-companion-map-vote-record-options.png (option B on this sheet is superseded; option A is the chosen record pill).

Switch state sheet: `switch-spec.png` in this folder, for `../switch-spec.md`.

## Teammate hero pills (issue 782)

In `teammate-pairings/`, for `../teammate-pairings.md`. Sample data. Frames 1 and 2 are the 3-column sketch layout, not the live Heroes grid.

| File | State |
| --- | --- |
| 1-heroes-cards-1280.png | Heroes cards at 1280 px (1280x1511) |
| 2-heroes-cards-1000.png | Heroes cards at 1000 px (1000x845) |
| 3-phone-crop-cards.png | Phone crop, four card states: panel open, mixed pills, all under 10 decided games, no teammate data (1080x800) |
