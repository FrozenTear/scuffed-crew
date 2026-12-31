# Scuffed Tracker UX audit (Settings and start/restart)

**This is a record of 19 Nov 2026, not the app today.** The status pill (#904) and the pinned Settings bar (#921) have since shipped. See `README.md` in this folder.

Audited `wip/0.6` at `9ec2bb662cbd3894d4e399006d3958351474e820` (Europe/Oslo, 19 Nov 2026).
Crate: `crates/stat-tracker-ui` (Iced 0.14). Default chrome is top tabs and the 0.6 Settings page (`NavStyle::TopTabs`). `SCUFFED_TRACKER_LAYOUT=classic` keeps the 0.5 sidebar and the old Settings cards with a Save button.

This audit follows the code on a read-only checkout. Demo shots in `crates/stat-tracker-ui/docs/redesign-shots/` are byte-identical, all 860 px tall, and stale against this SHA: they still show a Save settings button, the legend "Changes apply when you save", radio-like dots on Website account, and "Tracker running" in the 1280 px top bar. No `INDEX.md` was present when this was written.

Restart never restarts the GUI. Capture runs in a separate daemon (`scuffed-stat-tracker`). Start, Stop and Restart call `daemon::run_verb` (`daemon.rs:627`). With the systemd user unit `scuffed-stat-tracker.service` that is a stop then `systemctl --user start`. Without a unit the GUI stops any identity-checked tracker and spawns the daemon. The GUI stays open.

## A. Settings inventory (0.6 page)

Apply timing uses the code's own words:

- Instant: written to `config.toml` as soon as the control is used (`settings_update` / `SaveFrom::Page(Commit::Control)`). The tracker still reads most keys only at start, so an After restart tag and the "changes waiting" count apply.
- Enter or Apply: typed drafts are not written until Enter (timings, shortcut) or the Website connection Apply button (`Commit::Timings`, `Commit::Shortcut`, `Commit::Sync`).
- App only: keys in `APP_ONLY_KEYS` (`settings_model.rs:67`) never wait for a tracker restart (session window, update channel, setup flag, unused pack URL, Report pictures).
- Not read yet: `share_stat_pictures` and `share_report_pictures` (`NOT_READ_KEYS`). The row says so. No After restart tag, not counted as waiting.
- Hidden: `live_upload` (`HIDDEN_KEYS`). Upload games after each match is not drawn. PR 560 is meant to wire it later.

Validation: sync URL is checked with `validate_sync_server_url` and blocks Apply/Save (`settings.rs` `sync_url_problem`). Player names must pass `own_name` (trim, no #1234, at least 3 characters). Numeric timings parse on commit; empty poll interval means auto (1.5 s with the new reader, 4 s with classic OCR). Classic OCR off is refused if packs or this build still need Tesseract. Save reloads rather than overwrite if `config.toml` changed on disk or does not parse. Demo mode draws the page but writes nothing (`DEMO_NOTE`).

### Everyday cards (left column, or the first block in one column)

| Setting | Control | Default (as the page shows it) | Section | When it applies | Errors / notes |
| --- | --- | --- | --- | --- | --- |
| In-game names | Chip list, + Add name | Empty (capture still runs) | Player and sessions | Instant write, After restart (tracker reads names at start) | Invalid names are ignored. `#1234` is stripped. |
| Session window | Dropdown: 15 min, 30 min, 1 hour, 2 hours, 3 hours, 6 hours, plus the stored value if it is not a preset | 30 min (`1800` s) | Player and sessions | Instant, app only, no restart | Groups games on Overview and Games. Also the live-game window for Companion. |
| Show Companion during games | On/Off switch | Off unless previously enabled | Companion | Instant for this app (bar, tray, shortcut). No tracker restart | Gates the overlay for one game. Off turns the bar, tray and shortcut off too. |
| Keyboard shortcut to hide or show the overlay | Checkbox, then a text field | On, `Super+Shift+C` | Companion | Checkbox and Enter in the field commit `Commit::Shortcut`. No tracker restart | Only app-level shortcut. "Super = Windows key. Join with +." |
| Website connection status | Read-only, plus a link into Advanced | Not connected. Games stay on your PC. | Website account | n/a | Refused token (401): amber warning, points at Website connection or `SCUFFED_TOKEN`. |
| Upload games after each match | Hidden | Key still loads and saves | Website account | Hidden (`live_upload`) | Code already uses a switch, not radios, for when this row returns. |
| Share stat pictures | On/Off switch | Off | Website account, Sharing | Instant, not read yet | "Waits for the tracker update" copy was in older shots. Current help plus a not-read note. "What leaves your PC" link. |
| Training crop section | Shown when signed in | n/a | Website account | See `training_card.rs` | Only when a website is connected. |
| Version / Check now | Text plus button | Installed version | Updates | Check now is immediate | Failure: "Could not check for updates at {time}. Try again later." Checking… while in flight. |
| Get alpha updates | On/Off switch | Ticked for an alpha or rc install if `update_channel` is unset | Updates | Instant, app only. "This app checks again when you save" is classic-page copy; the 0.6 switch applies at once | No tracker restart. |

### Advanced: Capture and reading

Tagged After restart as a section (`after_restart()`), because it holds keys the tracker reads at start.

| Setting | Control | Default | When it applies | Errors / notes |
| --- | --- | --- | --- | --- |
| Capture method | Segmented: Automatic, Screen stream, Screenshot, and KDE direct where it can work | Automatic | Instant write, After restart. A new screen or route on the classic page auto-restarts the tracker; the 0.6 page does not, it counts the change and offers Restart tracker | Env `STAT_TRACKER_CAPTURE` locks the chips. X11 hides Wayland-only methods. Notice if the saved method cannot run here. |
| Monitor | Dropdown, Auto (first monitor) plus detected outputs | Auto | Instant write, After restart | "Looking for a capture method…" until the backend is known. |
| Check the picture | Capture now button, preview image, error line | Idle label "Capture now" | Runs in the GUI, not the daemon | Disabled while capturing or before a backend is ready. Errors stay under this row. They do not turn the top bar red (0.6). |
| Game processes | Chip list, + Add | Default Overwatch process names from config | Instant write, After restart | Empty list turns the process gate off. |
| Pause between grabs | Switch or locked line | Auto, where this desktop handles it | Instant write, After restart | Screen stream only. Env can lock it. |
| Stream frame rate | Dropdown or similar | 4 per second (default) | Instant write, After restart | Screen stream only. Clamped to the config min/max. |
| Only capture while Overwatch is in front (focus gate) | Segmented Auto / Off | Auto | Instant write, After restart | Unreadable desktop shows a note. The top bar's "?" pill scrolls here. |
| Read bans and picks | On/Off switch | Off? file default; After restart | Instant write, After restart | 2560x1440 only. Env can force off and lock. |
| Reader | Radio list: New reader only, New reader with OCR backup, Classic OCR only | New reader with OCR backup (classic OCR on plus new reader), unless saved otherwise | Instant write, After restart | Off for classic OCR is refused if packs or this build still need Tesseract. Refusal plus OK. |
| Name reader | On/Off switch | On (default) | Instant write, After restart | Off uses classic OCR for names. |
| Reading model | Status plus Install reading model | Installed, or a warning if missing | Install is a one-shot action | Missing: classic OCR falls back to generic English. Working… while busy. |
| OCR workers | Auto or 1 to 8 | Auto; about 23 MB each, max 8 | Instant write, After restart | Env `STAT_TRACKER_OCR_THREADS` locks the row. |
| Extra number reader (test) | On/Off switch | Off | Instant write, After restart | Private log only. Env lock is not written to the file. |
| Read my rank after Comp games | On/Off switch | Off | Instant write, After restart | Needs rank-v1 and queue-title-v1 packs. Env can lock it. Pack warning if on with no pack. |
| Report pictures | On/Off switch, New in 0.6 | Off | Instant, not read yet, no After restart tag | Separate from Share stat pictures. |

### Advanced: Tracker service

| Setting | Control | Default | When it applies | Errors / notes |
| --- | --- | --- | --- | --- |
| Tracker running / stopped | Status text, plus Stop when running. Start and Restart are in the Settings strip, not this row | From the live pid file | Start / Restart load the saved config. Stop does not | "Working…" and buttons disabled while `daemon_busy`. No confirm. Demo: "Start and Restart are at the top." |
| Start on login | On/Off switch | On if the user unit is enabled | Immediate systemd enable/disable | Hidden or disabled if no unit is installed. Help: "No login service installed. Start launches the tracker directly." |
| Watch for match start and end | On/Off switch | On (typical default) | Instant write, After restart (`auto_detect`) | Reveals the timing fields when on. |
| Check every (seconds) | Text field | Empty = auto | Enter (`Commit::Timings`), After restart | "Press Enter to apply." 4 also means auto. |
| Wait after detection (seconds) | Text field | 120 | Enter (`Commit::Timings`), After restart | "Press Enter to apply." |

### Advanced: Stored data, Website connection, Troubleshooting

| Setting | Control | Default | When it applies | Errors / notes |
| --- | --- | --- | --- | --- |
| Compact stored data | Button | n/a | Immediate, only when the tracker is stopped | "Stop the tracker before compact or delete." Compacting… |
| Delete all local match data | Button, then Cancel / Yes, delete everything | n/a | Confirm required. Local only, not the website | "Really delete all local match history? This cannot be undone." |
| Website URL | Text field | Blank (uploads off) | Apply (`Commit::Sync`), After restart for the tracker | Unsafe URL blocks Apply and is shown in red. Both URL and token are required. |
| Account token | Password field | Blank | Apply (`Commit::Sync`), After restart | `SCUFFED_TOKEN` locks both fields. Blank either and Apply turns uploads off. |
| Save debug images from each capture | On/Off switch | Off | Instant write, After restart | Env can force on and lock. Help warns about other players' names, local only. |
| Save screens around each game | On/Off switch | Off | Instant write, After restart | Large disk use, other players' names, local only. |
| Report a problem, About, Uninstall | Buttons | n/a | Open dialogs | Uninstall has its own confirm. Demo draws them without actions. |
| Run setup again | Accent link under the status strip, not in this fold | n/a | Opens the setup guide | Proposed move: into Troubleshooting. |
| KDE compare frames | No row on the 0.6 page | File key `debug_portal_frames` | n/a | The closed Troubleshooting summary still names it on KDE, with no control to change it. |

The 0.6 page has no Save settings control. The legend is: "Changes apply as you make them, except those tagged After restart." A purple "changed from default" dot is documented next to that legend.

## B. Issues

### High

1. Stop and Restart kill the daemon at once, including mid-game, with no confirm. `stop_running` says an explicit Stop does not wait for a game to finish (`daemon.rs:639`). The only wait-for-game path is Restart GUI after an update (`app.rs:1604`, `game_file_in_progress`). The Settings Stop button and the strip's Restart tracker have none. File: `settings_cards.rs:315` (Stop), `settings_page.rs:221` (Restart / Start), `app.rs:1131` (no confirm before `run_verb`).

2. Start, Stop and Restart are not in the top bar. The 0.6 status slot is read-only, except the focus-unknown pill, which opens Settings (`nav.rs:421`). Restart and Start live on the Settings status strip (`settings_page.rs:178`). Stop lives only inside Advanced, Tracker service (`settings_cards.rs:315`). From Overview, Games or a running match there is no header control to start or restart capture. The tray menu has Show, Hide, overlay and Quit, not Start or Restart (`tray.rs:86`).

3. The same idle-but-up state uses two wordings. Top bar Waiting is "Ready" (short, under 1200 px) or "Tracker ready" (long, 1200 px and up) (`tracker_status.rs:138`, `145`). The Settings strip and the Tracker service row say "Tracker running" (`tracker_status.rs:161`, `settings_page.rs:135`, `settings_cards.rs:314`). The 1280 px demo shots say "Tracker running" in the bar too; current code does not. Pick one set of words and use it in the bar, the strip (if the strip stays) and the service row.

### Medium

4. The Settings status strip repeats the top bar (running or stopped, last game time, a colour mark) and also holds Restart or Start. Version is already on the Updates card and in About. GUI Review is right to drop this strip once the top bar is the control and a pinned bar takes Restart / pending changes.

5. The Wayland companion notice is not in the Companion card. A failed quick spawn becomes the toast "Companion overlay needs a Wayland compositor with layer-shell" (`overlay.rs:520`). In the 0.6 chrome, toasts float at the bottom, at most 640 px (`chrome.rs:158`). The demo shots still draw it as a full-width banner under the heading. Folding the copy into the Companion card is right on Settings. The Overview filter row also has the Companion switch, so a compact form of the same notice should remain there (or in a shared notice under the heading) when the overlay cannot run. Dismiss should keep today's `overlay_spawn_blocked` behaviour (do not keep respawning).

6. Uncommitted typed drafts have no dirty bar and no leave warning. Timings, the shortcut string, and Website URL/token stay typed until Enter or Apply (`settings_save.rs:50`). Navigating away, quitting, or hitting Restart tracker does not ask about them and does not commit them. Website connection at least has its own Apply, and the button is dimmed until the fields differ. Timings and the shortcut only say "Press Enter to apply."

7. Keyboard and focus are uneven. A comment on the bans/picks switch states iced 0.14's toggler is mouse and touch only, with no keyboard focus, so Space cannot flip it (`settings_cards.rs:496`). The same widget is used for every On/Off switch. iced has no accessibility API; the status words and tooltips are the whole message (`nav.rs:423`). There is no app shortcut for Start, Stop or Restart. The only shortcut system is the overlay bind.

8. Advanced closed-row summaries are not reliably one line. Tracker service and Troubleshooting join several clauses and wrap, especially at 1000 px (`settings_model.rs:210`, `241`). Stored data and Website connection are shorter. Tighten to one line each (current values only, no action lists like "Compact, Delete" or "report a problem, about, uninstall").

9. "Run setup again" sits under the strip, beside the legend (`settings_page.rs:287`), not in Troubleshooting, where Report, About and Uninstall already live.

### Low

10. Card titles are mostly distinct from field labels in the current code ("Show Companion during games" under Companion, "In-game names" under Player and sessions). Older shots used "Companion showing", which clashed with the card title. Keep titles as section names, not a repeat of the first switch.

11. The Companion shortcut is still a checkbox, not the On/Off switch used everywhere else (`settings_cards.rs:96`). Reader correctly uses a radio list because it is a three-way choice, not an on/off (`capture_reading.rs:534`). GUI Review's radio-dot issue on Website account is already fixed in code (those rows are switches; `live_upload` is hidden). The demo shots are out of date.

12. Troubleshooting's closed summary can say "KDE compare frames on/off" (`settings_model.rs:246`) but the open fold has no control for `debug_portal_frames`. Either add the row or drop it from the summary.

13. Notice width at 1000 px: the one-column page caps at 760 px and centres (`SINGLE_COLUMN_MAX`). The Wayland toast in current code is capped at 640 px and should fit. Watch long help (Save screens around each game, classic OCR, missing reading model) and the setup/legend row. The legend already wraps by design (`settings_page.rs:287`). No code change is required for the toast cap; do still check any full-width heading notice at 1000 px if one is put back.

14. Demo mode and `daemon_busy` disable Start/Restart but the top bar still looks idle or ready, with no "Starting…" or "Restarting…" state. Failures are a toast only (`app.rs:1146`). There is no remembered error state on the bar.

15. Classic layout (`SCUFFED_TRACKER_LAYOUT=classic`) still has a always-visible "Save settings" footer (`settings.rs` `SAVE_LABEL`) and a 0.5 header status line. If classic stays as a fallback, do not let it drift further from 0.6 wording, but do not block the 0.6 work on it.

## C. Current start / restart flow and state machine

What the GUI actually has:

- Daemon process: running (pid in `daemon.pid` passes the identity check) or stopped. `DaemonView::status_label` is "running" or "stopped" (`daemon.rs:49`).
- In flight: `daemon_busy` is a boolean with no stored verb (`app.rs:1135`). The Settings strip shows "Working…" and disables the button. The top bar does not change.
- Game open: `game_running` is true when the process session key is set (Overwatch is running, menus included). `live_game_session` / `game_file_in_progress` mark an actual match in progress. Header Capturing, CapturingAnyWindow, Paused and FocusUnknown all require `daemon_running && game_running` (`tracker_status.rs:74`).
- Waiting / Ready: daemon up, Overwatch not open (or demo, which always shows Waiting).
- Down / Stopped: daemon not running.
- Token rejected: 401 for the saved pair. Takes over the top bar colour and words. The Settings strip still says whether the tracker runs, and turns the mark amber (`settings_page.rs:108`). A 403 (a suspended member, a firewall) leaves the top bar alone: Overview (under the title, or in Tracker health on the classic layout) and the Website account card give the site's reason.
- Focus variants only apply while capturing: any-window, paused (grey ring, no time), unreadable (amber pill that opens Settings).
- Test capture (`Check the picture`) does not drive the 0.6 bar. Errors stay under that row.

Start and Restart both load the saved config (`DaemonVerb::applies_saved_config`, `daemon.rs:667`). Stop does not. Demo ignores all three. A second click while busy is ignored (`app.rs:1132`). Success or failure becomes a toast: "Tracker started", "Tracker stopped", "Tracker restarted", or the error string.

There is no confirm, no mid-game guard, and no pill menu. The GUI is not relaunched.

## D. Recommendation (short): top bar pill as the control

Make the existing top bar status slot the Start / Stop / Restart control. Keep the current status words and colours (after the wording fix in issue 3). A click (and Space / Enter when focused) opens a small menu: Start when stopped or after an error; Restart and Stop when the daemon is up. While Starting or Restarting, show that on the pill and keep the menu closed. Confirm Restart and Stop only when a match is in progress (`game_file_in_progress` / `live_game_session`), with "Stop now? The current game won't be recorded." Do not confirm when idle or Ready, and do not confirm merely because Overwatch is open on a menu. If uncommitted Settings drafts or After restart changes exist, the menu's Restart path goes through the pinned bar rules in `spec.md`.

No daemon backend change. Needs a little UI state: which verb is in flight, and the last start/restart error (today only a toast). Full rules, keyboard, labels and the pinned save bar are in `spec.md` in this folder.

## GUI Review proposals, checked against the code

1. Pinned bottom save bar, only when dirty, e.g. "2 unsaved changes  Discard  Save", replacing Save and Restart at the top. Partly outdated. This SHA's 0.6 page has no Save; switches and chips apply at once. The shots still show Save settings and Restart tracker together at the top of Settings. What does exist: uncommitted typed drafts (issue 6) and a count of already saved After restart changes on the strip. Do not bring back a Save for instant switches. Do move pending drafts and the After restart / Restart action into a pinned bottom bar, as specified in `spec.md`.

2. Fold the Wayland notice into the Companion card and drop the status strip that repeats the top bar. Agree, with the Overview note in issue 5, and drop the strip once the pill and the pinned bar exist (issue 4).

3. One switch control for all on/off settings; Website account currently uses radio-like dots. Already fixed in code. Website account and Sharing use On/Off switches. `live_upload` is hidden. Leftover: the Companion shortcut checkbox (issue 11). Keep radios only for exclusive multi-choice (Reader).

4. Card titles distinct from field labels, and one-line Advanced summaries. Titles are already distinct in code (issue 10). Summaries exist but wrap (issue 8). Tighten them to one line.

5. Single status wording (the top bar says Ready while the page says Tracker running), a notice width that fits at 1000 px, and move "Run setup again" into Troubleshooting. Agree on wording (issue 3) and on moving Run setup again (issue 9). Notice width is mostly already handled in current chrome (issue 13); still check any heading-level notice at 1000 px.

## Top five issues (one line each)

1. Stop and Restart can kill the daemon mid-game with no confirm, unlike the update path that waits for `game_file_in_progress`.
2. Start, Stop and Restart are not in the top bar; Stop is buried in Advanced, Tracker service, and the tray cannot start the tracker.
3. Idle-but-up wording disagrees: the bar says Ready / Tracker ready, the Settings strip says Tracker running.
4. Typed Settings drafts (timings, sync, shortcut) are unsaved until Enter or Apply, with no dirty bar and no leave warning.
5. The Settings strip repeats the top bar, Run setup again is not in Troubleshooting, and the Wayland companion failure is a toast rather than a Companion-card notice.

## Switch control used in the frames

No tracker switch spec was available when the frames were drawn (Design System was still writing one). The frames use the existing Settings / Companion toggle from the code and from the 19 Nov 2026 rc1 shots:

- Track height 20 px (`toggler` size in `settings_rows.rs` and `overlay_toggle`), track width 36 px, 1 px border, fully round.
- On: track and border `ACCENT` `#8F73FF`, knob `TEXT` `#F2F2F7`.
- Off: track `SURFACE` `#1C1C25`, border `BORDER` `#2A2A36` (hover border `TEXT_3`), knob `TEXT_2` `#C9C9D6`.
- Disabled: the same colours at 40% opacity (`switch_style` in `settings_rows.rs:212`).
- Focus: a 2 px `ACCENT` ring, 2 px out (iced has no documented focus style for this toggle). Check this against Design System's spec when it lands.
- Settings label placement: row title and help on the left, the switch and the word On or Off on the right, 8 px gap, 13 px semibold (`settings_rows.rs:187`).
- The keyboard shortcut under Companion is drawn as this switch, not as a checkbox, so every on/off control matches.

