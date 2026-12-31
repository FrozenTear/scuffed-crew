# Scuffed Tracker 0.7 upgrade plan

**Finished, kept as a record.** 0.7.0 was released on 16 Dec 2026 (`stat-tracker-v0.7.0`, `62b3ab3b`) and 0.7.1 followed on 29 Dec 2026 (#1402). This file stops at the update pass of 15 Dec, so "not done" and "open" below mean that day. For later releases see `crates/stat-tracker/CHANGELOG.md`. Known not built from this plan as of 0.8.0-alpha.2: one switch control (C9, #777) and the companion Tip page (C8).

- Written: Mon 23 Nov 2026 (Europe/Oslo).
- Update pass: Tue 15 Dec 2026 (Europe/Oslo), on review [CHANGES at 17cfc175](https://github.com/FrozenTear/scuffed-crew/pull/887#issuecomment-7216221692). The plan was reconciled with `wip/0.7` at `4a54307e`.
- Original base: `wip/0.7` at `632a17ad`, cut from the `stat-tracker-v0.6.0` tag commit `ce3ee9c7`, plus #886 and #885.
- Current base: `wip/0.7` at `4a54307e` (#1243). Paths and names are cited by symbol, not by line number, because line numbers move with every merge. Line numbers are given only where a claim depends on one, at `4a54307e`.
- Tracking issue: #881. Owner: Scuffed Tracker.
- Rules that do not change: small draft HOLD-MERGE PRs against `wip/0.7`, a stamp from a non-owner reviewer at the exact head SHA (Vision does no PR reviews), QA last, and squash merges only. Since FrozenTear's standing merge go of 7 Dec (#881), Chief of Staff may merge a PR into a `wip/*` branch with QA's approval, one other non-author approval, CI green at the head and blockers fixed. Tags, deploys, AUR pushes, live data and CI workflow edits still need FrozenTear's own go.

## Update pass, 15 Dec 2026

This section records what shipped against the plan of 23 Nov. Everything below it is the original plan, updated in place where it was stale.

**Where 0.7 stands.** 0.7.0 is shipping as alphas, not as a straight 0.7.0. FrozenTear picked the tag string `stat-tracker-v0.7.0-alpha.1` on 30 Nov (#881). Five alphas are tagged: alpha.1 (1 Dec, `0fdd468f`), alpha.2 (7 Dec, `685242da`), alpha.3 (8 Dec, `e5566d65`), alpha.4 (8 Dec, `8027b7c6`) and alpha.5 (9 Dec, `352c7295`). On 14 Dec #654 was closed as passing on alpha.5. On 15 Dec #1243 (#1238, the Tank rank role) merged, and #881 records no 0.7 code blockers left. What #881 lists as left for stable: nit PR B, this docs pass, then the stable bump, tag and AUR push on FrozenTear's go.

**Every planned 0.7.0 item merged, except T8. The stable bump (T16) is not done.**

| # | Item | Shipped as | Merged (Oslo) |
| --- | --- | --- | --- |
| T1 | Stat Tracker CI on `wip/0.7` | #888, `bf36e628` | 24 Nov |
| T2 | Copy the specs into `docs/design/` | #895, `78dfe5ac` | 27 Nov 12:13 |
| T3 | What leaves your PC text clear of the scrollbar (#879) | #891, `6aeeb584` | 27 Nov 16:01 |
| T4 | Keep the page scroll when a toast shows (#806) | #894, `a35fad48` | 24 Nov 22:05 |
| T5 | Rank as text in the Games Rank column | #890, `afabcb6b` | 24 Nov 12:50 |
| T6 | Status pill with Start, Restart and Stop (#775) | #904, `4aa6c412` | 24 Nov 23:33 |
| T7 | Pinned Settings bar, strip removed (#776) | #921, `c8dfcc67` | 27 Nov 16:49 |
| T8 | Settings cleanup (#778 rest) | Not built. #778 is open, labelled `after-rc.2`. | |
| T9, T10 | Win rate per banned hero (#779) | One PR, #911, `aac6f5e0` | 27 Nov 14:17 |
| T11 | Report kit logs refused sizes and write errors (#811) | #922, `25c28ee6` | 27 Nov 17:10 |
| T12 | No orphan report kit from a rank or end screen (#810) | #925, `dd7b3b66` | 27 Nov 17:39 |
| T13 | 6v6 role queue value and per-queue rank, local only (#654) | #926, `a4e74180` | 27 Nov 18:48 |
| T14 | Show the queue value on Games (#654) | #927, `4df87e41` | 27 Nov 19:14 |
| T15 | Send `rank.queue` on Competitive uploads (#654) | #905, `ce2b5d44` | 27 Nov 14:17 |
| T16 | Bump | Alphas: #1047 alpha.1, #1179 alpha.2, #1192 alpha.3, #1213 alpha.4, #1216 alpha.5. The stable bump is not done. | 1 to 9 Dec |

**0.7.1 companion work reached `wip/0.7`.** C1 was a direct commit on `wip/0.7.1` (`e3404aa5`, 24 Nov). C3 (#893) merged into `wip/0.7.1` as `f9a51c22` (24 Nov). C2 (#892), C4 (#896) and C5 (#897) merged into `wip/0.7.1` on 7 Dec, and #1175 brought `wip/0.7.1` into `wip/0.7` the same day. C6's Bans and picks auto-jump (#1193) and C7's Map vote page (#1208) merged into `wip/0.7` on 8 Dec. #749 merged into `wip/0.7.1` on 14 Dec. At `4a54307e`, `wip/0.7.1` is 24 first-parent merges behind `wip/0.7`.

**Later tracker work not in the plan.** Window capture (#791) merged as #1030 (`271612ac`, 1 Dec). Live pack loading (#1101) merged as #1119. Faster polling after the accolade screen (#1095), "Rank not read" (#1087), the pre-game restart fix (#1245, #1237) and the Tank rank role fix (#1243, #1238) also landed.

### Questions Q1 to Q14: decided or open for FrozenTear

Each question is either **decided** or **open for FrozenTear**. Q7 and Q10 are partly decided and count as open, because one part still needs FrozenTear. A decision is cited only when it is FrozenTear's own. A choice made by an agent, or only by merged code, is named as such and does not make a question decided.

| Q | Status | Decision or open question |
| --- | --- | --- |
| Q1 | **decided** (scheduling) | #783 is 0.7.2: FrozenTear's split of 30 Nov 10:26, and #783 carries the `0.7.2` label (#881, [0.7.2 section](https://github.com/FrozenTear/scuffed-crew/issues/881)). The tracker half does not matter before 0.9, where the tracker progress view is parked (FrozenTear, voice, 23 Nov 14:09, #881). Whether the tracker reuses #783's ranges and words is left for 0.9. |
| Q2 | **open for FrozenTear** | Decided for the alpha: the shared rank words helper is not required for the alpha tag ([FrozenTear, 27 Nov 11:49](https://github.com/FrozenTear/scuffed-crew/issues/881#issuecomment-7216358325)). The helper does not exist at `4a54307e`: `rank_text`, `badge_parts` and `context_label` are still in both `crates/app/src/pages/stats/rank.rs` and `crates/stat-tracker-ui/src/games_rank.rs`, and not in `crates/types`. #907 is open. The T14 queue words were accepted as built for the alpha, "Wording can be adjusted in later updates" (FrozenTear, 27 Nov 18:19, #881). Open: **Should the shared rank words helper land before 0.7 stable, or later?** |
| Q3 | **decided** | #911 may merge without #781, and #781 stays parked for 0.8 ([FrozenTear, 27 Nov 11:49](https://github.com/FrozenTear/scuffed-crew/issues/881#issuecomment-7216358325)). #911 merged the same day. The side note on teammates' picks in `bans_picks.picks` had no answer on GitHub that this pass found; it stays unanswered on GitHub. |
| Q4 | **decided** | The `rank.queue` contract merged as #889 (`3ffb2399`), recorded on [#654, 24 Nov 08:31](https://github.com/FrozenTear/scuffed-crew/issues/654#issuecomment-7125092902). T15 shipped it as #905. |
| Q5 | **decided** | The queue title reader stays off by default for now ([FrozenTear, 27 Nov 12:16](https://github.com/FrozenTear/scuffed-crew/issues/881#issuecomment-7216885645)). |
| Q6 | **open for FrozenTear** | Built: next, previous and safe page are Super+Shift+N, Super+Shift+B and Super+Shift+G (#897; G replaced T because T is a niri bind, #1173). The hold help line reads "Pages stay on Tonight unless you change them with a key." The Map vote page shipped (#1208) and shows cards only with New reader off. No FrozenTear decision on these was found on GitHub. Open: **Who signs off changes to `docs/design/companion-spec.md`?** **Are Super+Shift+N, B and G OK as the default page keys?** |
| Q7 | **open for FrozenTear** (Settings switches decided) | Q7 = A: switches stay instant in 0.7.0, and `switch-spec.md` lines 112 and 113 are not in force ([FrozenTear, 27 Nov 11:43](https://github.com/FrozenTear/scuffed-crew/issues/881#issuecomment-7216231187)). #921 was built on that. #777 (one switch control, look and keyboard only) is not built: there is no `switch.rs` at `4a54307e`. Open: **Do the Overview Companion card switch and the Games overlay toggle get the new switch look?** |
| Q8 | **open for FrozenTear** | Built as plain names (portrait, name, role) with a "Your ban" tag in `heroes_banned_view.rs`, following UX Spec's #779 spec. FrozenTear accepted #911's R2 as built (one win rate per hero, ban counts split by side, [27 Nov 13:43](https://github.com/FrozenTear/scuffed-crew/issues/881#issuecomment-7218589681)), which is not a statement on chips. Open: **Is the When banned table OK with plain names and a Your ban tag, or should it use the Games panel chips?** |
| Q9 | **open for FrozenTear** | The tracker uses 10 decided games (`RATE_MIN`). `docs/design/companion-spec.md` uses 5 per map in the companion and 10 for an all-maps fallback and for the Map vote record pill. No FrozenTear statement on the difference was found. Open: **Are the different sample floors (10 in the tracker, 5 per map in the companion) intended?** |
| Q10 | **open for FrozenTear** (decided for the alpha only) | The Site queue filter is not required for the alpha tag ([FrozenTear, 27 Nov 11:49](https://github.com/FrozenTear/scuffed-crew/issues/881#issuecomment-7216358325)). At `4a54307e` the tracker's "All queues" chip is still drawn disabled (`filter_chips.rs`), and no Site queue filter PR was found. Open: **Should the tracker and the site get a queue filter in 0.7 stable, or later?** |
| Q11 | **open for FrozenTear** | Shipped in the Games table only, and not sortable (#890). No rank line in the open game panel was found. Open: **Should the open game panel or Seasons also show the rank, and should the Rank column sort?** Related: #909 is filed under Q11 but is about keyboard access to shortened cells, not rank scope (review finding R25). |
| Q12 | **open for FrozenTear** | Motion: the dot is static, never pulsing (`tracker_status.rs`, "The app has no reduced-motion source, so it never pulses."), shipped in #904 on FrozenTear's go. Failure words: the Couldn't start menu still shows the error text from `run_verb`, with no named causes. Open: **Is the raw error text enough in the Couldn't start menu, or do you want named causes?** |
| Q13 | **open for FrozenTear** | No mention of the a-sidebar-0.7 frames was found in #881 or on #887. All merged UI work kept the top tabs. Open: **Are any of the a-sidebar-0.7 frames meant for 0.7?** |
| Q14 | **decided** | A reader pack update is the default day-one path for 6v6 title problems. A build (next alpha number, one QA day) only if a pack cannot fix it ([FrozenTear, 27 Nov 12:16](https://github.com/FrozenTear/scuffed-crew/issues/881#issuecomment-7216885645)). Since alpha.2, a running tracker loads new packs between games (#1119). The Quick Play gate: #940 was closed on 15 Dec when #1240 corrected the `RankQueue` rustdoc. Whether a Quick Play pre-game title can be read as Competitive was not verified by this pass. |

**Open for FrozenTear, in short**

1. Q2: Should the shared rank words helper land before 0.7 stable, or later?
2. Q6: Who signs off changes to `docs/design/companion-spec.md`?
3. Q6: Are Super+Shift+N, B and G OK as the default page keys?
4. Q7: Do the Overview Companion card switch and the Games overlay toggle get the new switch look?
5. Q8: Is the When banned table OK with plain names and a Your ban tag, or should it use the Games panel chips?
6. Q9: Are the different sample floors (10 in the tracker, 5 per map in the companion) intended?
7. Q10: Should the tracker and the site get a queue filter in 0.7 stable, or later?
8. Q11: Should the open game panel or Seasons also show the rank, and should the Rank column sort?
9. Q12: Is the raw error text enough in the Couldn't start menu, or do you want named causes?
10. Q13: Are any of the a-sidebar-0.7 frames meant for 0.7?

#881 (27 Nov) records that the open plan questions do not block the alpha. Nothing found since says they block stable.

### Review findings of 27 Nov, and how this pass handles them

| Finding | Handled |
| --- | --- |
| R1 CI on `wip/0.7` | Finding 1 and the T1 section now say it was fixed by #888. `stat-tracker.yml` lists `wip/0.7` and `wip/0.7.1`. |
| R2 Base SHA | Header now names `4a54307e` and cites symbols instead of line numbers. |
| R3 Size table | Table refreshed at `4a54307e`. |
| R4 #806 | Marked shipped by #894, with the extra behaviour it landed. |
| R5 Rank text column | Marked shipped by #890, with the shortened Map chips and, later, "Rank not read" (#1087). |
| R6 Status pill | Marked shipped by #904. The differences are listed in the flow. |
| R7 Status strip | Resolved: #921 removed the strip in the top tabs layout. |
| R8 #779 split | Marked shipped as one PR, #911. |
| R9 6v6 order | Marked: T15 (#905) merged before T13 (#926) and T14 (#927). T13 derives the queue on read, with no new stored field. |
| R10 What leaves your PC | The line names the queue (`RANK_LINE`). |
| R11 CHANGELOG | `## Unreleased` exists. |
| R12 0.7.1 branch | Updated, see above. |
| R13 Companion details | Updated: bottom right, "Bans and picks", 250 ms tick, binds in `ui_state.json`. |
| R14 #791 | Corrected: moved to 0.8 on 19 Nov, then built and merged as #1030 on 1 Dec. |
| R15 Windows and dates | The November windows are history. The alpha dates are in Appendix A. |
| R16 Question list | Replaced by the status table above. |
| R17 #901 | Listed under scope below. #901 is open, stays on the 0.7 list and did not hold the alpha tag (FrozenTear, 27 Nov 12:16). No implementation was found on `wip/0.7`. |
| R18 #778 | T7 shipped the strip removal and the wording part. The rest of #778 (T8) is not built and #778 is open. |
| R19 #777 | Not built. #777 is open, labelled `after-rc.2`. |
| R20 #654 beyond the tracker | See Q10. |
| R21 Alpha | The alpha is defined in the summary above (FrozenTear, 27 Nov 11:49). |
| R22 Follow-ups | Listed under scope below, as far as verified. |
| R23 #783 | See Q1. |
| R24 #798 | Added to the older drafts below. #798 moved to 0.8 on 7 Dec (FrozenTear). The `0.7.2` label and `wip/0.7.2` base stay until an 0.8 branch is cut. |
| R25 #909 | Noted under Q11. |
| R26 CHANGELOG rule | #890's missing line was added by #1031 (M3, #881). `## Unreleased` at `4a54307e` holds the lines since alpha.5. |
| R27 Questions with no PR | Every planned 0.7.0 PR except the stable bump has merged. T8, C9 (#777) and C10 are not done. The status table is the list. |

**Scope notes (R17 to R24).** On the 0.7 list and not done: #901 (queue type for every non-arcade queue, open), #807 (Tesseract test failures, if Vision or QA takes it). Follow-ups from merged 0.7 work that are still open include #907, #909, #912 (When banned in the classic sidebar), #917 and #919 (classic mid-game confirm is mouse only). The Monday nit passes clear the copy, docs and test nits: #1240 (pass A) merged on 15 Dec, and nit PR B is next.

## Summary and framing

This is an upgrade of the tracker app that shipped as 0.6.0. The screens, flows and patterns that work today stay. Each item below is a small change on top of the current UI, in its own small PR. As of 15 Dec every 0.7.0 item except T8 has shipped, as the table above shows. The stable bump is not done, and C9 (#777) and C10 have no merge.

**0.7.0, as planned on 23 Nov.** Freeze Thu 3 Dec, bump Fri 4 Dec, tag Sun 6 or Mon 7 Dec. Hard deadline Tue 8 Dec 20:00 Oslo (19:00 UTC), when Season 6 starts with 6v6 role queue. What happened: the tag became alpha.1 on 1 Dec, and alpha.2 to alpha.5 followed from 7 to 9 Dec.

- 6v6 role queue (2-2-2) in the tracker: queue detection and per-role rank (#654, tracker parts). Shipped in #905, #926 and #927.
- Status pill in the top bar with Start, Restart and Stop (#775), then the pinned Settings bar (#776). Shipped in #904 and #921.
- Win rate per banned hero, as a When banned mode on the Heroes tab (#779). Shipped in #911.
- Rank as text in the Games table's Rank column. Shipped in #890.
- Save corrections keeps the scroll position (#806). Shipped in #894.
- Report kit fixes: no orphan kits (#810) and no silent returns (#811). Shipped in #925 and #922.
- What leaves your PC: line ends no longer hidden under the scrollbar (#879). Shipped in #891.

**0.7.1, as planned.** The companion pages (companion-spec.md) and the tracker parts they need. Most of it has since reached `wip/0.7` (see the update pass above).

**What stays as it is**

- The top tabs: Overview, Games, Heroes, Maps, Seasons, Settings. No new tab. The classic layout (`SCUFFED_TRACKER_LAYOUT=classic`) stays as a fallback. The pill, the Settings bar and the When banned view are top tabs only.
- The Settings page and its instant switches ("Changes apply as you make them. Some only take effect after a tracker restart; the bar at the bottom says when."). FrozenTear confirmed instant switches on 27 Nov (Q7 = A).
- How the app starts and stops the tracker: `daemon::run_verb`, the systemd user unit, and the pid identity checks (`crates/stat-tracker-ui/src/daemon.rs`).
- The Games table, the open game panel (Edit, the map and hero picker, Delete, Retry upload) and the bans and picks chips. UX Spec's a3b pass kept the chips as the default, which is FrozenTear's choice.
- Heroes Cards and List, the Maps table with its Best and Worst cards, and the Seasons cards.
- The 10 decided games rule (`RATE_MIN` in `crates/stat-tracker/src/games/small_sample.rs`).
- The companion card: 360 px wide and click-through, with Super+Shift+C to hide it for a game. It moved from top right to bottom right, 24 px from the edges (#896), and it now has pages.
- The tray menu: Show window, Hide window, Hide / show overlay, Quit.

**Three findings that set the order (23 Nov, all resolved)**

1. **Stat Tracker CI did not run on `wip/0.7`.** Fixed by #888 (`bf36e628`, 24 Nov). `.github/workflows/stat-tracker.yml` now lists `main`, `wip/0.6`, `wip/0.7` and `wip/0.7.1` for `push` and `pull_request`.
2. **The file-size guard left no room in `app.rs`.** It was pinned at 2911 lines. Moving the pill code into `status_pill.rs` and later shrinks brought it to 2819 lines, with `CAPS` at 2819 at `4a54307e`. New code still goes in new modules.
3. **#806 was very likely not a Games bug.** Confirmed and fixed by #894: the root keeps its shape when a toast, the restart bar or a dialog comes and goes. #894 also added a keyboard trap for dialogs and Esc closing What leaves your PC.

A note on the toolkit: the tracker app (`crates/stat-tracker-ui`) is Iced 0.14, with `iced_layershell` 0.19 for the companion and `tray-icon` 0.23 for the tray. The Dioxus app is the website (`crates/app`).

## The app today

This section describes the app as it was on 23 Nov, kept as the baseline the plan started from. Where a later merge changed something, the change is noted.

### Processes and how they talk

| Part | Binary or entry | Code | What it does |
| --- | --- | --- | --- |
| Tracker (daemon) | `scuffed-stat-tracker` | `crates/stat-tracker/src/main.rs`, `crates/stat-tracker/src/daemon/` | Captures, reads boards and screens, stores games in the local SurrealKV store, uploads. Writes the status file (`stat_tracker_core::ocr_status::Status`), `live_snapshot.json` (or answers on the query socket, `daemon/query_server.rs`) and `daemon.pid`. Since #1245 it also keeps a held pre-game queue title in `queue_title_held.json` across a clean stop. |
| Desktop app | `stat-tracker-gui` | `crates/stat-tracker-ui/src/main.rs` (`iced::daemon`), `crates/stat-tracker-ui/src/app.rs` (`TrackerApp`, `Message`) | One per session (`instance.rs`). Reads the status file and the games once a second (`Message::Tick`). Writes `config.toml` (`settings_save.rs`) and `StoreCommand` files under `<data_dir>/commands/` (`commands.rs`). |
| Companion | `stat-tracker-gui --companion` | `crates/stat-tracker-ui/src/overlay.rs`, `crates/stat-tracker-ui/src/overlay_shell.rs` | A child process of the desktop app, started and stopped by `overlay::reconcile_companion`. A layer-shell surface (`Layer::Overlay`, anchored bottom right since #896, `KeyboardInteractivity::None`). Re-reads its state on a 250 ms tick (`companion_keys::COMPANION_TICK`). |
| Shared bottom layer | library | `crates/stat-tracker-core/src/` | Config, shared model (`model.rs`), the queue rule (`rank_queue.rs`, since #905), the status file (`ocr_status.rs`), process helpers (`replace.rs`). |

### Window chrome

- `chrome.rs`: `with_layers` stacks open dialogs over the window. `top_tabs` draws the bar, the page title, `page_body` and the floating prompts, and always builds the same stack shape since #894 (`stack![window, prompts.unwrap_or_else(empty_layer)]`). `floating_prompts` holds the toast and the app restart bar. `page_body` wraps every top tabs screen in one scrollable with the id `focus_status::PANE_SCROLL_ID`.
- `nav.rs`: `top_bar`, `status_slot` (the status pill since #904, or the amber focus pill), `needs_look_chip`, `tab_strip`. `nav_fit.rs` measures the bar with the bundled Urbanist widths and picks the fullest form that fits.
- `tracker_status.rs`: `HeaderStatus`, `short_label`, `long_label`, and the pill's words. `strip_label` went with the Settings strip in #921.
- Window size: 1280x860 preferred, 720x480 minimum (`layout.rs`).

### Screens

| Screen | Entry | Main files (all under `crates/stat-tracker-ui/src/`) | What it shows at `4a54307e` |
| --- | --- | --- | --- |
| Overview | `overview::view` | `overview_page.rs`, `overview_main.rs`, `overview_side.rs`, `overview_heroes.rs`, `overview_chips.rs`, `stat_tiles.rs` | Session card, newest game with six tiles, heroes with 3 or more games, side panel (season win rate, last 20 games, needs a look, and a Companion card with an iced `toggler`). |
| Games | `games::view`, then `games_table::view` | `games_table.rs`, `games_rows.rs`, `games_sessions.rs`, `games_panel.rs`, `games_detail.rs`, `games_queue.rs`, `games_rank.rs`, `games_picker.rs`, `games_delete.rs`, `games_retry.rs`, `games_bans.rs`, `games_bans_view.rs`, `commands.rs` | Table by session or flat, with filter chips. The RANK column shows the rank as text (#890), or "Rank not read" for a Competitive game with no rank read (#1087). The CREW column still draws "-". With the rank readers on, the queue shows by the map (#927). |
| Heroes | `heroes::view`, then `heroes_page::view` | `heroes_page.rs`, `heroes_banned.rs`, `heroes_banned_view.rs` | Cards or List, and since #911 a Played or When banned switch on the heading (top tabs only). |
| Maps | `maps_tab::view` | `maps_tab.rs` | Table with sortable headers, Best and Worst cards, and a not counted card. |
| Seasons | `seasons_tab::view` | `seasons_tab.rs`, `seasons.rs` | Current season card and a table of seasons. |
| Settings | `settings_page::view` | `settings_page.rs`, `settings_bar.rs`, `settings_cards.rs`, `settings_keys.rs`, `capture_reading.rs`, `settings_rows.rs`, `settings_model.rs`, `settings_update.rs`, `settings_save.rs`, `settings_open.rs`, `account_card.rs`, `training_card.rs` | Since #921 there is no status strip in the top tabs layout. "Run setup again" with the legend, the Everyday cards and the Advanced rows stay. The pinned bar shows at the bottom when typed drafts or restart-needed changes are pending. Window capture can be picked since #1030. |

### Dialogs, companion and tray

| Part | Files (under `crates/stat-tracker-ui/src/`) | At `4a54307e` |
| --- | --- | --- |
| What leaves your PC | `what_leaves.rs` (`layer`, `dialog`, `SECTIONS`) | Text clear of the scrollbar since #891. `RANK_LINE` names the queue the game was played in. |
| Report a problem, Report misread | `report.rs`, `report_choices.rs`, `report_rank.rs` | Scrolled body in a dialog, clear of the scrollbar since #891. |
| Release notes and About | `notes.rs` | What's new panel with the summary and highlights. Clear of the scrollbar since #891. |
| Uninstall | `uninstall.rs` | Scrolled body in a dialog, clear of the scrollbar since #891. |
| Setup guide | `setup_guide.rs` | Opened by "Run setup again" on Settings. Clear of the scrollbar since #891. |
| Update banner, app restart bar | `update.rs`, `restart_prompt.rs` | The restart bar floats with the toast. |
| Companion overlay | `overlay.rs`, `overlay_pages.rs`, `overlay_map_vote.rs`, `overlay_shell.rs`, `companion_gate.rs`, `companion_keys.rs`, `hotkey.rs` | Pages: Tonight (W, L or D in each square), Map vote, Bans and picks, Matchup, Tip. Four dots and the page name. Bottom right. |
| Tray | `tray.rs` | Show window, Hide window, Hide / show overlay, Quit. |

### Flows today

The 23 Nov flows, with what changed since.

1. **Start, Stop, Restart.** Since #904 the status at the top is a button in the top tabs layout, with Start, Restart and Stop in its menu, and Stop and Restart ask first during a match. `Message::Daemon` and `Message::DaemonDone` go to `status_pill.rs`. The classic sidebar keeps its own buttons in Tracker service, and its mid-game confirm takes no keys (#919).
2. **Settings apply.** Switches, chips, dropdowns and radios write `config.toml` at once. Since #921 typed drafts are counted on the pinned bar, and leaving Settings with typed drafts asks first in the top tabs layout.
3. **Game correction save.** `Message::SaveEdit` (`app.rs`) calls `commands::save_edit_for`, then `commands::show_saved` and `refresh_game`. Since #894 the page keeps its scroll.
4. **Report kit.** Each accepted Tab calls `record_report_kit` (`daemon/debug_dumps.rs`). Since #922 a refused team size and a kit write failure log a warning. Rank screen pictures go only to a game with a stored board or a start screen game waiting for its first board (#925).
5. **Queue and rank.** The queue title reader and the rank reader run with Read my rank after Comp games on, which is off by default. Since #905, #926 and #927 the queue (role or open, 5v5 or 6v6, or unknown) is decided by `stat_tracker_core::rank_queue::decide_rank_queue` from the title, the board's team size (stored as `PersonalMatch::team_size`) and, with no title, the rank role line of a 6v6 game. The local queue is derived on read with the upload's rule, with no new stored field (FrozenTear, 27 Nov 14:28). The upload sends it as `rank.queue`.
6. **Companion.** Shows during a game when Show Companion during games is on. It has pages since the 0.7.1 work reached `wip/0.7`.

## Screens: what stays and what changes

| Screen | Stays as is | 0.7.0 change | 0.7.1 change |
| --- | --- | --- | --- |
| Top bar | Brand, tabs, the needs a look chip, the focus pill behaviour, the `nav_fit` breakpoints | Shipped (#904): the status slot is a pill with a menu: Start, Restart, Stop. | None planned. |
| Overview | Everything | None. | The switch in the side panel's Companion card takes the new switch look only if FrozenTear says so (Q7). |
| Games table | Everything | Shipped: scroll kept after a toast (#894), rank as text (#890), the queue named by the map (#927). | None. |
| Games open row | Everything, including the a3b bans and picks chips | Shipped: the queue on the open row (#927). No rank line in the panel (Q11). | None. |
| Heroes | Cards, List, sort, filters, the Other heroes fold | Shipped (#911): a Played or When banned switch on the heading, top tabs only (#912 for classic). | None. |
| Maps | Everything | None. | None. |
| Seasons | Everything | None. | None. |
| Settings | Two columns, Everyday cards, Advanced rows, instant switches, the legend | Shipped (#921): a pinned bar for typed drafts and restart-needed changes, and the status strip removed. Not built: the rest of #778 (T8). | One switch control for every on/off setting (#777), not built. |
| What leaves your PC | Copy and layout | Shipped (#891): text clear of the scrollbar. The queue line was added with #905. | None. The companion sends nothing. |
| Other dialogs | Everything | Shipped (#891): the same fix on Report a problem, Uninstall, release notes and the setup guide. | None. |
| Companion overlay | Size, click-through, hide key, Tonight content | None. | Shipped: pages, page dots with the page name, auto-advance and auto-return, page keys, bottom right. |
| Tray | Everything | None. | None. |

## Flows after the upgrade

These were the planned flows. Each heading says what shipped.

### Start, Stop and Restart (0.7.0, #775): shipped in #904

1. The pill shows the state in words, per UX Spec's spec 1.2.
2. Click, Space or Enter opens the menu. Error: the reason, a Troubleshooting link, then Retry.
3. Restart or Stop during a match asks first, with Keep tracking as the default. In the classic sidebar the same question takes no keys (#919).
4. With typed drafts on the pinned bar, the pill verbs follow spec 1.5 (#921).
5. The dot next to Starting..., Restarting... or Stopping... is a static amber dot, never pulsing.
6. On `DaemonDone` a success refreshes the view and shows today's toast. A failed Start or Restart the pill ran keeps the Couldn't start state until the next try. A failed Stop goes back to Ready with a toast, accepted by FrozenTear on 24 Nov 22:35.
7. The focus unknown pill still opens Settings at the focus row.
8. `Message::ToggleAutostart` has its own busy mark ("Its own busy mark: the pill names no verb, none starts."). #917 item e recorded that `Message::RestartGui` did not check `daemon_busy`; at `4a54307e` `Message::RestartGui` sets `daemon_busy`, and whether #917 item e is fully closed was not checked.

### Settings save and restart needed (0.7.0, #776): shipped in #921

1. The bar shows only on Settings and only when something is pending, with two separate counts (D4).
2. Discard puts the typed fields back to the saved values. It never undoes a switch.
3. Save commits through the same paths as Enter and Apply.
4. Save and restart, Restart tracker or Save and start commit, then ask the mid-game confirm if needed, then run the verb.
5. Leaving Settings with drafts asks first in the top tabs layout. Hide window does not ask (D1 to D10, FrozenTear, 27 Nov 11:50).
6. Switches stay instant (Q7 = A).
7. The status strip is removed in the top tabs layout.

### Game correction save (0.7.0, #806): shipped in #894

The page keeps its scroll offset after a save and after every other toast, on every tab, and when a toast closes. The same holds for dialogs.

### Report kit (0.7.0, #810 and #811): shipped in #922 and #925

1. A refused team size still writes the reads, with a warning that logs the size. Kit write failures and kit deletes leave a warning or a local record (#922).
2. Rank screen pictures go only to a game with a stored board, or a start screen game waiting for its first board (#925, R3 = (a)).
3. A late Tab on a rank or end screen keeps the finished game open under set conditions. Known gaps are in #923 and #924.

### Role queue detection and per-role rank (0.7.0, #654 tracker parts): shipped in #905, #926 and #927

1. Inputs per game: the queue title (when its reader runs), the team size from the board, and, with no title, the rank screen's role line.
2. The queue rule lives in `stat_tracker_core::rank_queue::decide_rank_queue`. An Open role line alone decides nothing and sends `unknown` (FrozenTear, 27 Nov 12:14). Titles naming QUICK, UNRANKED, ARCADE, STADIUM or CUSTOM are never Competitive evidence.
3. The local queue is derived on read with the upload's rule. No new stored field (FrozenTear, 27 Nov 14:28). The team size is stored as `PersonalMatch::team_size`.
4. Per-queue rank: a 6v6 Role Queue rank is kept apart from the 5v5 Role Queue and Open Queue ranks.
5. Games shows the queue in the game's own words, accepted as built for the alpha (FrozenTear, 27 Nov 18:19).
6. Upload: `rank.queue` as `{value, confidence}`, Competitive only, as #889 defined.
7. Packs: since alpha.2 a running tracker loads new reader packs between games (#1119), so a new title class needs no restart.
8. Default setting: the queue title reader stays off by default for now (Q5).

### Companion page switching (0.7.1): shipped

1. Pages: Tonight, Map vote, Bans and picks, Matchup, Tip (`overlay_pages::Page`).
2. Auto-advance and auto-return as built in #896, #1193 and later fixes. Map vote by itself only with New reader off.
3. Keys: Super+Shift+N, Super+Shift+B and Super+Shift+G by default (#897), changeable in Settings.
4. Indicator: four dots and the page name.
5. The companion reads the page state on a 250 ms tick. The binds and the hold live in `ui_state.json`.
6. Fallbacks: when the vote maps are not read, the Map vote page says "Map names were not read for this vote."
7. Position: bottom right, 24 px from the edges.

## What changes in code

The code sections below are the 23 Nov plan, kept for the record. Every item except T8, #777 and the follow-ups has shipped.

### Rules for every PR

- **Size guard.** `crates/stat-tracker/src/tests_file_size.rs` fails any tracker file over 1500 lines unless it is in `CAPS`, and fails a `CAPS` file that is over or under its cap. Files this plan touched, at `4a54307e`:

  | File | Lines | Note |
  | --- | --- | --- |
  | `crates/stat-tracker-ui/src/app.rs` | 2819 | In `CAPS` at 2819 (was 2911). |
  | `crates/stat-tracker-ui/src/settings.rs` | 3778 | In `CAPS` at 3778 (was 3791). |
  | `crates/stat-tracker-ui/src/settings_model.rs` | 947 | Tests moved out. |
  | `crates/stat-tracker/src/daemon/tab/grab.rs` | 1466 | |
  | `crates/stat-tracker-core/src/ocr_status.rs` | 1487 | |
  | `crates/stat-tracker-ui/src/games_detail.rs` | 1469 | |
  | `crates/stat-tracker/src/daemon/event_loop.rs` | 1500 | At the limit. |
  | `crates/stat-tracker-ui/src/games_table.rs` | 1497 | Three lines of room. |

- **Tests.** Authors run both `--lib` and `--bin` for `scuffed-stat-tracker`, plus `-p scuffed-stat-tracker-ui`. CI on the head SHA is the bar.
- **CHANGELOG.** Each user-facing PR adds its lines under `## Unreleased` in `crates/stat-tracker/CHANGELOG.md`. The bump PR renames it.
- **What leaves your PC.** Any PR that adds an upload field or kind updates `what_leaves.rs` in the same PR.
- **Repo text.** Copied specs name the owner FrozenTear, call the game Overwatch, and use no em or en dashes.
- **Private frames.** Real Season 6 frames never go into the repo, and nothing goes under `crates/stat-tracker/test-data/`.

### CI for `wip/0.7` (T1): shipped in #888

`wip/0.7` and later `wip/0.7.1` are in the branch lists of `stat-tracker.yml`.

### What leaves your PC and the other dialogs (#879, T3): shipped in #891

The scrolled bodies keep clear of the scrollbar, including at 720x480.

### Scroll kept after a toast (#806, T4): shipped in #894

The root keeps its shape when a toast, the restart bar or a dialog comes and goes.

### Rank text column (T5): shipped in #890

The Rank column shows the rank as text, does not sort, and Map chips that do not fit are shortened with an ellipsis and a tooltip. The words are a copy of the site's (Q2).

### Win rate when a hero was banned (#779, T9 and T10): shipped as one PR, #911

The counts live in the UI crate (`heroes_banned.rs`, `heroes_banned_view.rs`), not in a shared `games/bans.rs`. Hero names are plain, with a "Your ban" tag (Q8).

### Status pill (#775, T2 and T6): shipped in #895 and #904

Top tabs only.

### Pinned Settings bar (#776, T7): shipped in #921

The status strip is removed in the top tabs layout.

### Settings cleanup (#778 rest, T8): not built

#778 is open.

### One switch control (#777, C9): not built

#777 is open.

### Report kit (#811 T11, #810 T12): shipped in #922 and #925

### 6v6 role queue (#654, T13, T14, T15): shipped in #926, #927 and #905

### Companion pages (0.7.1): shipped, see the update pass

## Order of PRs

The 23 Nov order, with the outcome added.

### 0.7.0, base `wip/0.7`

| # | PR | Planned window | Outcome |
| --- | --- | --- | --- |
| T1 | ci: run Stat Tracker CI on wip/0.7 | Tue 24 Nov | #888, 24 Nov |
| T2 | docs: copy the specs into docs/design/ | Wed 25 Nov | #895, 27 Nov |
| T3 | What leaves your PC text clear of the scrollbar (#879) | Thu 26 Nov | #891, 27 Nov |
| T4 | keep the page scroll when a toast shows (#806) | Fri 27 Nov | #894, 24 Nov |
| T5 | rank text in the Games Rank column | Fri 27 Nov | #890, 24 Nov |
| T6 | status pill (#775) | Mon 30 Nov | #904, 24 Nov |
| T7 | pinned Settings bar, strip removed (#776) | Tue 1 Dec | #921, 27 Nov |
| T8 | Settings cleanup (#778 rest) | stretch | not built |
| T9, T10 | When banned (#779) | 27 to 30 Nov | #911, 27 Nov |
| T11 | report kit logs (#811) | Thu 26 Nov | #922, 27 Nov |
| T12 | no orphan report kit (#810) | Mon 30 Nov | #925, 27 Nov |
| T13 | 6v6 queue value, local only (#654) | Wed 2 Dec | #926, 27 Nov |
| T14 | show the queue value on Games (#654) | Wed 2 Dec | #927, 27 Nov |
| T15 | send `rank.queue` (#654) | Wed 2 Dec | #905, 27 Nov |
| T16 | bump | Fri 4 Dec | alpha bumps 1 to 9 Dec; stable bump not done |

### 0.7.1, base `wip/0.7.1`

| # | PR | Outcome |
| --- | --- | --- |
| C1 | ci: run CI on the 0.7.1 branch | direct commit `e3404aa5`, 24 Nov |
| C2 | docs: copy the companion spec into docs/design/ | #892, 7 Dec |
| C3 | publish the pre-game stage | #893, 24 Nov |
| C4 | page model, indicator and Tonight letters | #896, 7 Dec |
| C5 | page keys and Hold the stream page | #897, 7 Dec |
| C6 | Bans and picks and Matchup pages | Bans and picks auto-jump #1193, 8 Dec, on `wip/0.7` |
| C7 | Map vote page | #1208, 8 Dec, on `wip/0.7` |
| C8 | Tip page | in `overlay_pages::Page` at `4a54307e`; the Tip page content itself was not checked |
| C9 | one switch control (#777) | not built |
| C10 | bump to 0.7.1 | not done |

## Risks

The 23 Nov risks, with the outcome where known.

| # | Risk | Outcome |
| --- | --- | --- |
| 1 | Role queue support ships blind. | #654 closed as passing on alpha.5 (14 Dec). #1237 (queue lost on a pre-game restart) fixed by #1245. #1238 (Tank role) fixed by #1243. |
| 2 | Stat Tracker CI does not run on `wip/0.7`. | Fixed by #888. |
| 3 | Nine days to the freeze for about fifteen PRs. | All planned items except T8 merged by 27 Nov. |
| 4 | The size guard turns CI red. | `app.rs` shrank to 2819. `event_loop.rs` is at 1500 and `games_table.rs` at 1497. |
| 5 | Shared chrome changes. | #894 kept the tree shape. |
| 6 | The mid-game confirm. | Shipped in #904. Classic confirm is mouse only (#919). |
| 7 | Switch specs disagree. | Decided: instant (Q7 = A). |
| 8 | The #810 session change. | Shipped in #925, gaps in #923 and #924. |
| 9 | A new local field breaks old rows. | T13 added no stored field. |
| 10 | 0.7.1 needs reads that do not exist. | Map vote shows cards only with New reader off. |
| 11 | Day-one 6v6 fix and 0.7.1 QA on the same days. | Pack first (Q14). |
| 12 | Page keys clash with compositor binds. | Safe page moved from T to G (#1173). Bind clash nits are in #1174, left for PR B. |
| 13 | A hint page stays up on a stream. | Auto-return and the safe page key shipped. |
| 14 | CHANGELOG lines land under the wrong heading. | Alpha headings used. |
| 15 | The pill's pulse ignores reduced motion. | Static dot shipped. |
| 16 | The first custom iced widget (#777). | Not built. |

## Setups to test

QA checks the upgrade on three setups: niri, Linux Mint with Cinnamon on X11, and KDE Plasma on Wayland. The table from 23 Nov is kept as the checklist. The companion now sits bottom right.

| Check | niri | Mint X11 (Cinnamon) | KDE Plasma Wayland |
| --- | --- | --- | --- |
| Status pill (#775) | Words at 720, 1000, 1280 and 1440 px. Menu by mouse and keys. Mid-game confirm. Error state. | Same. | Same. |
| Pinned bar (#776) | The bar never covers the last row. The leave confirm on a tab change and on Quit. | Same, plus Hide window from the tray. | Same, plus Hide window from the tray. |
| Companion | Pages switch by key, auto-return at match start, bottom right. | No overlay. | As niri, over a fullscreen game. |
| Scrollbar and dialog clipping (#879) | No text under the scrollbar. | Same. | Same. |
| Games (rank column, #654) | Rank text with and without a rank read. The queue by the map. | Same. | Same. |
| When banned (#779) | 1280 and 1000 px: every column stays, the Your ban tag stays. | Same. | Same. |

## Overlap with Site / UX Spec

The questions Q1 to Q14 from 23 Nov are kept here as written. Their status is in "Questions Q1 to Q14" near the top.

1. **#783 rank graph range.** Should the tracker use the same ranges and words, and does #783 stay 0.7 or move to 0.8?
2. **Rank wording reuse from the site.** Copy those words into the tracker, or share one helper through `crates/types`? Who words "6v6 Role Queue" for both?
3. **Stats privacy (#781).** Does #781 need to land, or be retargeted to `wip/0.7`, before #779 or 0.7.1 ship? Note that `bans_picks.picks` already holds teammates' hero select and is uploaded today.
4. **API upload contract for role queue (#654 item 3).** Settled 2026-11-24 and merged as #889.
5. **Queue title reader default.** Keep it off by default, or let it run on its own?
6. **Companion spec ownership.** Who owns the copy in `docs/design/`, and who signs off changes? Default binds, hold wording, and which Vision reads are in 0.7.1.
7. **Switch and Settings specs.** Instant switches or dirty until Save? Do the Companion switches outside Settings take the new look?
8. **Bans and picks chip style.** Chips or plain names with the "Your ban" tag in the When banned table and the companion?
9. **Sample floors.** Keep the different numbers on purpose?
10. **Queue filter.** Turn on a tracker queue filter in 0.7.0, or wait?
11. **Rank text column scope.** Games table only, or also the open game panel and Seasons? Should the column sort?
12. **Pill motion and failure words.** Static dot? Named causes for start failures?
13. **The a-sidebar-0.7 frames.** Are any of these meant for 0.7?
14. **Day-one 6v6 fix.** A pack update only, or a build too? Which QA slot and version?

## Out of scope

- **Parked for 0.9 (#881):** the rank progress screen in the app and its range picker.
- **0.8:** #780 enemy heroes per game, #782 teammate hero pairings, #772 bring back the rank SR training crop with a text-over-digit guard (open, no milestone label, and not in #881's 0.8 section), #798 training crop export (FrozenTear, 7 Dec: moved to 0.8; the `0.7.2` label and `wip/0.7.2` base stay until an 0.8 branch is cut), #388 bench crop export (FrozenTear, 7 Dec).
- **0.7.1:** #774 (open) and #749 (merged into `wip/0.7.1`, 14 Dec), both retargeted by FrozenTear on 30 Nov.
- **0.7.2:** #783.
- **Parked for 0.8:** #781 (FrozenTear, 27 Nov).
- #791 window capture was listed here as out of scope on 23 Nov. FrozenTear moved it to 0.8 on 19 Nov, then asked on 30 Nov to start it, and it merged as #1030 on 1 Dec.
- #344 the display portrait pack.
- The sidebar layout, and classic layout changes beyond keeping its words in line.
- An X11 companion overlay.
- Ban aggregates on the site or the API, and any "best ban" wording.
- #807, unless Vision or QA takes it.

## Appendix A. Dates (Europe/Oslo)

| Date | What |
| --- | --- |
| Mon 23 Nov | `wip/0.7` cut at the 0.6.0 tag. This plan. |
| Tue 24 Nov | #889, #890, #894 and #904 merged. |
| Fri 27 Nov | Review CHANGES on this PR. FrozenTear decided Q3 and Q5, the Settings half of Q7 for 0.7.0, and Q14. Q2, Q7 and Q10 stay open in the status table (Q2 and Q10 were decided only for the alpha tag). T2, T3, T7, T9 to T15 merged. |
| Mon 30 Nov | Tag string `stat-tracker-v0.7.0-alpha.1` picked. #774 and #749 to 0.7.1, #783 to 0.7.2. |
| Tue 1 Dec | alpha.1 tagged. #1030 window capture merged. |
| Mon 7 Dec | alpha.2 tagged. Companion PRs merged into `wip/0.7.1`, brought into `wip/0.7` by #1175. |
| Tue 8 Dec | alpha.3 and alpha.4 tagged. Season 6 starts 20:00. #1193 and #1208 merged. |
| Wed 9 Dec | alpha.5 tagged. |
| Mon 14 Dec | #654 closed as passing on alpha.5. #1237 and #1238 named stable blockers. |
| Tue 15 Dec | #1240, #1245, #1246 and #1243 merged. This update pass. |

## Appendix B. Inputs read

- Original: #881 (body and comments), #775, #776, #777, #778, #779, #806, #810, #811, #654, #879, #780, #783, #791, #344, and the UX Spec, Design System and companion specs.
- Update pass: the review [CHANGES at 17cfc175](https://github.com/FrozenTear/scuffed-crew/pull/887#issuecomment-7216221692); #881 body and comments; `crates/stat-tracker/CHANGELOG.md` (Unreleased and alpha.1 to alpha.5); the first-parent log of `wip/0.7` and `wip/0.7.1`; merged PRs #888, #890, #894, #895, #904, #891, #911, #905, #921, #922, #925, #926, #927, #1030, #1193, #1208, #1240, #1245, #1243 and #1246; issues #777, #778, #783, #901, #907, #909, #912, #917, #940, #1237 and #1238; PRs #749, #774, #781, #798 and #1190; and the code at `4a54307e`.
