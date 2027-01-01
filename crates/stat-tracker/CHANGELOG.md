# Stat Tracker changelog

User-facing notes for `stat-tracker-v*` GitHub Releases. The release workflow
prepends the section whose heading matches the tag version (for example
`## 0.4.15` for `stat-tracker-v0.4.15`).

Each release section starts with a short summary for players: one to three
sentences in plain language, before any technical detail. That summary is
the first paragraph under the `## X.Y.Z` heading (a blank line ends it).
After the summary, a `### Highlights` list gives two to four short
player-facing bullets. Each bullet adds a concrete change the summary
does not already say. The rest of the section is technical detail.
Keep the `## X.Y.Z` headings and the `### Install` blocks. The release
workflow copies from the matching heading through the next `##` heading,
including `### Install`. The desktop app hides `### Install`, shows the
summary, then the highlights, and tucks the remaining text under Details.

## Unreleased

- While the Overwatch stats window is open, `live_snapshot.json` updates with less CPU. The tracker still rebuilds the file from scratch every 10 minutes and when it shuts down.

## 0.8.0-alpha.2

0.8.0-alpha.2 is a test build of the tracker and desktop app for Overwatch, dated 2026-12-30. The tracker can keep newer scoreboard stats even when it is unsure which row is yours, and Report a problem is easier to fill in. Startup no longer waits to compact the local store.

### Highlights

- With Read my hero from the HUD on, a portrait the colour matcher rejects can still be named, and the reader can keep up to 40 portrait variants per hero. Companion Matchup can show that hero.
- The tracker keeps every learned in-game name when you switch accounts, and a clear own-row read is no longer marked unsure just because the highlight or career hero is missing.
- Saving a Tab no longer stalls the tracker while `live_snapshot.json` is rewritten.
- With Local mouse telemetry on, the per-match mouse summary is saved as soon as the match outcome is confirmed. A good current game also counts toward learning your usual. Those stats stay on this PC.

A 0.8.0-alpha.1 install is offered this build only when Get alpha updates is on in Settings.

Every change in this build:

- When the tracker is unsure which scoreboard row is yours, it can still keep newer stats from that row if they continue the last sure row of the open game. Those numbers stay flagged, and a later sure read replaces them (#1436).
- With Read my hero from the HUD on, a portrait that the colour matcher rejects can still be named by an edge fallback. That fallback uses the same confirmation as a normal match, so Companion Matchup can show the hero. It does not learn new pictures from those frames. Nothing new is stored with a game or uploaded (#1434).
- The opt-in HUD hero reader can keep up to 40 portrait variants per hero, up from 6. Learned pictures are stored as compact bytes in `private/hud-own-hero/cache.bin`. An existing `cache.json` still loads and is left in place. An older build that only reads `cache.json` keeps the portraits from before the upgrade (#1423).
- The tracker keeps every learned in-game name when you switch accounts, and a clear own-row read is no longer marked unsure just because the highlight or career hero is missing (#1424).
- Saving a Tab no longer stalls the tracker while `live_snapshot.json` is rewritten. The file is written in the background, repeated rewrites of the same data are skipped, and a burst of changes becomes one follow-up write (#1422).
- Report a problem is easier to fill in: game reports ask what the right value should have been, a missed game asks roughly when and which map, the newest game is picked for you, and Send stays off until a game is chosen. The preview uses plain names, and Include rank screen sends the rank panel only, with the queue banner kept on this PC. On the default layout, Report a problem is on the Settings page without opening Troubleshooting (#1420, #1386, #1074, #954).
- Settings help under Read my rank after Comp games now says the rank screen is read at 1920x1080 or 2560x1440 (#1418, #968).
- Startup no longer waits for auto-vacuum, so the tracker can read pre-game screens right away. Compaction runs later, only while Overwatch is confirmed not running. If the game starts, or the game state cannot be read, the live store is kept. A crash between the two vacuum renames is recovered at the next open. The growth needed before the next auto-vacuum is at least 8 MB and a quarter of the size the last vacuum left, so a large store is compacted less often (#1411, #1410).
- With Local mouse telemetry on, the per-match mouse summary is saved as soon as the match outcome is confirmed. Games and Overview can show it without waiting for the next map vote or the quiet-period close. If no outcome is confirmed, the summary is still saved when the session retires. A later retirement does not replace that early summary. If a confirmed outcome is withdrawn and the game continues, the early summary is dropped and the same match recording continues. Mouse summaries stay on this PC (#1416).
- With Local mouse telemetry on, Mouse stability learning progress counts a good current game. Comparisons still use only earlier games. After 10 good games the panel says your usual is ready and comparisons start with the next game (#1412).

This branch also carries website and API work that is not part of the tracker install: per-account Overwatch stats on the API and site (#1419, #1429), and site tracker changelog entries for v0.6.0, v0.6.1, v0.7.0 and v0.7.1 (#1418, #1421).

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/stat-tracker-v0.8.0-alpha.2/crates/stat-tracker/dist/bootstrap.sh | STAT_TRACKER_TAG=stat-tracker-v0.8.0-alpha.2 bash
```

Or extract the tarball and run `./install.sh`.

## 0.8.0-alpha.1

0.8.0-alpha.1 is a test build of the tracker and desktop app for Overwatch, dated 2026-12-29. Companion can show how you do on the current map, and stats pages can split games by saved account name. Optional local mouse stats stay off until you turn them on.

### Highlights

- Companion Matchup shows the current map, your win rate with the current or most played hero there, and the ban hints. With Read my hero from the HUD on, it uses that confirmed hero first.
- With two or more saved names, games are tagged with the matching name, one account is main in Settings, and Games, Heroes, Maps, Overview and Seasons can switch accounts. Untagged games count toward main.
- Local mouse telemetry stays off until you turn it on. Overview then shows a Mouse stability card, and an opened game compares Smoothness, Steadiness and Corrections with your usual from the last 20 usable games. Until 10 usable games it shows a learning state, and Show numbers opens the raw values. Those stats stay on this PC.
- When you page by hand, Companion Map vote and Bans and picks keep this game's content for the whole game, including after you reopen Companion. They reset on a new game or a new map.

A 0.7.1-alpha.4 or 0.7.1 install is offered this build only when Get alpha updates is on in Settings.

Every change in this build:

- Companion Matchup now draws the current map, win rate with the current or most played hero on that map (per-map floor of 5 decided games), and the same ban hints as Bans and picks. Against-enemy and teammate-pairing sections stay hidden. Stadium games stay out of Matchup averages. There is no automatic switch to Matchup. When Read my hero from the HUD is on and has confirmed a hero for this game, Matchup uses that hero first. The HUD hero is not uploaded (#1384, closes #1377).
- With two or more saved names, a trusted own-row name read tags the game with the matching saved name. Settings shows Main account and Playing on. Games, Heroes, Maps, Overview and Seasons share an account switcher. Untagged games count toward main. Companion is unchanged. Until the API ships, uploaded account fields are ignored by the server (#1391, refs #1333).
- Opt-in local mouse telemetry: Slice 1 added the local capture module, and Slice 2 wires it into the daemon, Settings, and Games. Off by default. With it off, no mouse device is opened. Samples stay in RAM. Only a per-match summary is stored under `mouse-summaries/`, and it is not uploaded, exported, or shown on Companion. Each match uses only the mouse that moved most. Linux only (#1368, #1387, refs #1365).
- With Local mouse telemetry on, Overview shows a Mouse stability card. An opened game compares Smoothness, Steadiness and Corrections with the player's usual from the last 20 usable games. Until 10 usable games the panel shows a learning state. Show numbers opens the raw values. With the telemetry toggle off, the Overview card stays hidden (#1394, refs #1365).
- Companion keeps the current game's Map vote and Bans and picks pages available for the whole game when paging by hand, including after reopening, and resets on a new game or new map. Auto page switching still uses only the live stage (#1389).
- With Save enemy heroes and the Tab board hero reader both on, a game stores which enemy heroes were on the Tab board. One passing hero read is enough. Heroes only, never player names. The field stays on this computer: no upload, no export, nothing in report bundles. Saving stays off by default (#1395, refs #780).
- Companion Bans and picks opens sooner when hero bans start. The companion overlay switches to that page on its own quarter-second tick, and the tracker looks at the pre-game screens a bit more often so the second confirming read comes sooner. The two-read confirm is unchanged (#1381, closes #1376).
- A running tracker waits while Overwatch is in a game before the hourly pack check, retries a pack whose outer size or checksum does not match, refuses hero and bans-picks packs whose pictures do not open, and keeps the old pack in memory when a reload fails. An unfinished game left idle no longer holds pack reload (#1379, closes #1121 through #1132).
- Monday Wave 2 tracker nit sweep: vacuum backup names, store `wal` mode, Companion and queue copy, and related tests (#1374).
- Complete four-ban results frames are kept when an accepted roster or the wait window ends the ban-results wait. Incomplete or unconfirmed candidates still drop (#1371).

This branch also carries CI work that is not part of the tracker install: checks now run for `wip/0.8` (#1370).

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/stat-tracker-v0.8.0-alpha.1/crates/stat-tracker/dist/bootstrap.sh | STAT_TRACKER_TAG=stat-tracker-v0.8.0-alpha.1 bash
```

Or extract the tarball and run `./install.sh`.

## 0.7.1

0.7.1 is the stable release of the tracker and desktop app for Overwatch. With Read my rank after Comp games on, the rank screen is read at 1920x1080 as well as 2560x1440. Companion Bans and picks now fills in per-map hints when hero bans start, and Heroes cards can show teammate hero pills.

### Highlights

- After a Competitive result, Games Rank keeps "-" until the rank screen settles. A Competitive game can also keep a rank from one sure late read when the rank screen never gave two matching reads.
- Read teammate heroes from the Tab board and Read my hero from the HUD are opt-in and start off. Pairings name heroes only, never player names.
- Heroes > Played > Cards keeps each hero card visible. When Random wins the map vote, a sure map read is kept, including with OCR off.
- A stale Preferred Hero screen no longer blocks the jump to Bans and picks. Settings help for Read my rank after Comp games now says the rank screen is read at 1920x1080 or 2560x1440.

New since 0.7.1-alpha.4:

- Settings help for Read my rank after Comp games now says the rank screen is read at 1920x1080 or 2560x1440 (#1388, #968).
- Mechanical Clippy fixes for rustc 1.101. They do not change tracker behaviour (#1385).
- Vision docs and the board hero reader example picked up review nits from #1285. No tracker install change (#1372, #1291).

Also in 0.7.1, from 0.7.1-alpha.1 to 0.7.1-alpha.4: Heroes cards can show teammate hero pills (#1298). Heroes > Played > Cards keeps a real card height (#1306). A Competitive game can keep a rank from one sure late read (#749). Stats no longer drop below a higher value already stored in the same game (#1287). The digit reader is cv-v9 (#774). Read my hero from the HUD is an opt-in setting, off by default (#1278, #1280, #1282, #1290). Read teammate heroes from the Tab board is an opt-in setting, off by default (#1309, #1311). With New reader on, map vote cards can be named from card art (#1318). Companion Bans and picks now draws the locked map and per-map hints (#1354, #1357, #1361). The tracker records Quick Play, Unranked, Stadium and other non-arcade queues when the title is read. Stadium maps still upload as Stadium. Live Quick Play, Unranked and Stadium title reads wait on the 0.8 queue-title-v1 templates (#901, #1336). A Tab on a rank or end screen no longer opens an empty game (#923, #1326). With Read my rank after Comp games on, rank-v1 reads 16:9 frames at 1080p as well as 1440p (#1319).

The notes for each step, from 0.7.1-alpha.1 to 0.7.1-alpha.4, are in the full CHANGELOG. If you stayed on the stable channel, this is the first 0.7.1 build the app and bootstrap.sh offer you.

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/stat-tracker-v0.7.1/crates/stat-tracker/dist/bootstrap.sh | STAT_TRACKER_TAG=stat-tracker-v0.7.1 bash
```

Or extract the tarball and run `./install.sh`.

## 0.7.1-alpha.4

0.7.1-alpha.4 is a test build of the tracker and desktop app for Overwatch, dated 2026-12-24. Companion Bans and picks now fills in real per-map ban and hero pick hints when hero bans start, including when OCR is off and when Random wins the map vote. Queue tracking now covers Quick Play, Stadium, and other non-arcade modes alongside Competitive.

### Highlights

- Bans and picks titles the locked map and lists Picks on this map plus ban hints, using `locked-map-v1` when OCR is off.
- A stale Preferred Hero screen no longer blocks the automatic jump to Bans and picks.
- A sure top-bar map read is kept when Random wins, even if that map was not one of the three vote cards.
- Quick Play and Stadium games send `rank.queue`. Live Quick Play and Stadium title reads still wait on Vision templates in `queue-title-v1`.

A 0.7.1-alpha.3 install is offered this build only when Get alpha updates is on in Settings.

Every change in this build:

- Companion Bans and picks now draws the locked map, Picks on this map, and ban hints instead of only the page indicator and footer (#1354).
- A stale Preferred Hero screen no longer blocks the automatic jump to Bans and picks when hero bans start (#1353, closes #1202).
- When Random wins the map vote, a sure top-bar map read is kept even when that map was not one of the three vote cards, including with OCR off (#1359, closes #1358).
- New zero-OCR `locked-map-v1` title reader names the locked map from the top-right title, so the map can still be read when OCR is off (#1361).
- The tracker publishes the live locked map name when hero bans start, so Companion Bans and picks can title the card and show per-map hints, including a Random map that was not on the vote cards (#1357).
- Queue tracking now records Quick Play, Unranked, Stadium, and other non-arcade modes alongside Competitive. Arcade and Custom still send no rank. A confident Arcade or Custom title on a Stadium map stays on the machine. Live Quick Play and Stadium title reads still wait on Vision templates in `queue-title-v1` (#1336).
- The desktop app Games queue labels now include the Quick Play and Stadium queue names (#1336).
- Wave 1 nit sweep for docs, licenses, readers, and the Tab board (#1347).

This branch also carries website and docs work that is not part of the tracker install: stats queue filters on the site and API (#1332, #1337, #1341, #1343, #1344), Wave 1 app and API nit sweeps (#1349, #1350), and moving tracker UX specs into docs/design (#1270).

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/stat-tracker-v0.7.1-alpha.4/crates/stat-tracker/dist/bootstrap.sh | STAT_TRACKER_TAG=stat-tracker-v0.7.1-alpha.4 bash
```

Or extract the tarball and run `./install.sh`.

## 0.7.1-alpha.3

0.7.1-alpha.3 is a test build of the tracker and desktop app for Overwatch, dated 2026-12-22. A new opt-in setting, Read teammate heroes from the Tab board, can read teammates' hero portraits from the Tab scoreboard, and it starts off until you turn it on. After a Competitive game the Rank cell stays "-" until the rank screen settles, and a Tab on a rank or end screen no longer opens an empty game.

### Highlights

- Read teammate heroes from the Tab board stays off until you turn it on. After a tracker restart, Heroes cards can fill Top teammates from those Tab scoreboard portraits. Enemy portraits and player names are never kept.
- After a Competitive result, Games Rank keeps "-" while the tracker still has that game open, instead of flashing "Rank not read".
- A Tab on a rank or end screen leaves the finished game open, so a later rank read still belongs to it.
- With New reader on, map vote cards can be named from card art. Read my rank after Comp games can also read 16:9 frames at 1080p as well as 1440p.

A 0.7.1-alpha.2 install is offered this build only when Get alpha updates is on in Settings.

Every change in this build:

- New `board-v1` Tab board hero recognizer. It reads portrait boxes on the Tab scoreboard and names a hero only when the match is sure enough. Names and BattleTags are not read (#1309).
- When Read teammate heroes from the Tab board is on, each stored Tab or post-match scoreboard is handed to a background `board-v1` worker. Capture never waits. Teammate slots keep heroes only, with the member's own row left out. The last passing hero wins per slot (#1311).
- Payload privacy validator in `stat-tracker-core` checks stored `teammate_heroes`: allowed reader tag, slot count, canonical hero keys, finite confidence, and a JSON key allowlist. A failed check logs a warning and drops `teammate_heroes`. The game is still recorded. The upload path runs the same check. This field stays on this computer; the site is unchanged (#1311).
- Settings > Capture and reading > READERS has Read teammate heroes from the Tab board beside Read my hero from the HUD. Off by default. The tracker reads the key at start, so a change takes effect after restarting the tracker. `STAT_TRACKER_BOARD_HERO_RECOGNIZER` overrides the setting (#1311).
- After a Competitive result is stored, the Games Rank cell keeps "-" while the tracker still has that game open and the rank screen can still settle, instead of flashing "Rank not read" and then the rank (#1099).
- The faster poll after the accolade screen opens only after a confirmed result word, and only when rank-v1 can read the frame size, 16:9 at 1080p or 1440p (#1110, #1113).
- A Tab on a rank or end screen no longer opens an empty session, including more than 120 s after the last board and when the map was not trusted. The finished game stays open so a later rank read still belongs to it. A board, or a rejected frame with no result read on that frame, still starts the next game, even when a result is only pending from an earlier poll (#923).
- With New reader on, the map vote cards are named from card art (`cv-v1`, pack `map-vote-v1`) so the companion Map vote page can show the three maps. A card the art reader is not sure of still falls back to the vote OCR text when OCR is on. Classic `ocr-v1` is unchanged (#1318).
- Read my rank after Comp games now reads 16:9 frames at 1080p as well as 1440p. Ultrawide and 16:10 stay unread (#1319).
- SELECT A PREFERRED HERO is detected from role icons and the portrait grid, without OCR (#1314).
- Play of the Game nameplate bands were retuned so the end-of-match scan is less likely to miss that screen (#1317).
- The tracker reads the pre-game phase before end-of-match scans, so a leftover end screen is less likely to hide the next game's pre-game (#1324).

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/stat-tracker-v0.7.1-alpha.3/crates/stat-tracker/dist/bootstrap.sh | STAT_TRACKER_TAG=stat-tracker-v0.7.1-alpha.3 bash
```

Or extract the tarball and run `./install.sh`.

## 0.7.1-alpha.2

0.7.1-alpha.2 is a test build of the tracker and desktop app for Overwatch, dated 2026-12-21. In the default top tabs layout, Heroes > Played > Cards shows the hero cards again. In 0.7.1-alpha.1 those cards collapsed to blank space.

### Highlights

- On Heroes > Played > Cards, each hero card is visible again. In 0.7.1-alpha.1 the cards were laid out at zero height, so the view looked blank between the header, the TOO FEW GAMES divider, and Other heroes. List view was not affected.
- Cards in a row size to their own content, matching 0.7.0 and Overview hero cards. Uneven teammate footers can make neighbouring cards different heights.

A 0.7.1-alpha.1 install is offered this build only when Get alpha updates is on in Settings.

Every change in this build:

- Heroes > Played > Cards keeps a real card height again. PR #1298 set each card to fill the row height. Cards sit in a Shrink-height row inside the page scrollable, where that fill collapsed them to 0 px under unbounded vertical limits. This build drops that fill so cards size to their content, matching `stat-tracker-v0.7.0` and Overview hero cards. A headless layout test lays out the Cards grid and the Played page at 1300 px and 900 px and asserts each card height is finite and above 40 px (#1306).
- This branch also carries website work that is not part of the tracker install: phone group pages show a sub-nav strip of the active group's pages (#1304, spec #1302).

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/stat-tracker-v0.7.1-alpha.2/crates/stat-tracker/dist/bootstrap.sh | STAT_TRACKER_TAG=stat-tracker-v0.7.1-alpha.2 bash
```

Or extract the tarball and run `./install.sh`.

## 0.7.1-alpha.1

0.7.1-alpha.1 is a test build of the tracker and desktop app for Overwatch, dated 2026-12-21. In the default top tabs layout, the Heroes page can show teammate hero pills on each card, and a Competitive game can keep a rank from one sure late read when the rank screen never gave two matching reads. Stats no longer drop below a higher value already stored in the same game.

### Highlights

- On Heroes cards, Top teammates shows up to three teammate hero pills, All (N) opens the full table, and a card with no stored teammate heroes says No teammate data yet. List view has a Teammates toggle. Pairings name heroes only, never player names.
- New opt-in setting Read my hero from the HUD (Settings, Capture and reading, Readers), off by default. When on, the tracker learns the bottom-left portrait from heroes the scoreboard already confirmed and follows hero switches. For now it only writes the hero to the tracker log.
- Uploads, report kits and shadow logs now name the digit reader cv-v9. A correct 3 in a bright cell whose closest look-alike is an 8 can stop being marked unsure. Values read are the same as cv-v8.
- The tracker now treats SELECT A PREFERRED HERO as its own pre-game screen, keeps roster capture on after that screen, and no longer saves blank loading.png frames when Save screens around each game is on.

A 0.7.0 install is offered this build only when Get alpha updates is on in Settings.

Every change in this build:

- In the default top tabs layout, Heroes cards can show teammate hero pills. Stored games can carry optional teammate_heroes slots: heroes only, never player names, BattleTags, or member ids. Older game lists load with no teammate slots. Cards view shows Top teammates, the top 3 pills, All (N) / Hide, and No teammate data yet when there is no data. List view shows a compact Teammates / Hide after Last played, with no 3-pill preview. One extended panel is open at a time, with Source, Queue size, Map (seeded from the page Map, then independent), a coverage line, a table, an Other teammates fold, and a footer note. Draws stay out of pairing records and rates. A pairing win rate needs 10 decided games. Halves round up. Rated pairings come first. The page Sort does not reorder pills. Each teammate hero counts at most once per game. The Teammates panel closes when leaving Played, when Season or Role hide the open hero, or when those filters leave no Played games. Changing page Map does not close or reset the panel. Heroes under their own 10-game floor and Other heroes never show a pairing percent or coloured pill. Escape closes the panel only when no dialog is open and the status pill does not own the keys. Until a later reader stores teammate_heroes, cards show the empty state. Crew pairing on the site stays unavailable (#1298, spec #1284).
- Monotonic stats (elims, assists, deaths, damage, healing, mitigation) no longer drop unflagged below the highest board-supported value stored earlier in the same game, and an unsure read that matches an older lower confirmed value no longer confirms once a higher read has been seen (#1287, #1269).
- When the rank update screen gives no two reads in a row that agree, the rank can now still be kept from a read taken at least 12 seconds after the tracker first read that screen, when the reader was sure of it and no other read of the screen disagrees. Time the computer spends asleep, or a jump of its clock, does not count toward the 12 seconds. When the tracker pauses because another window is focused (the focus gate, where it can tell which window is in front), the first read after the pause starts the 12 seconds again, and reads from before the pause no longer count toward them. An alt-tab the focus gate does not see (on GNOME Wayland, where it cannot tell another window is in front, or with **Only capture while Overwatch is in front** off) is not a pause, and the time away still counts. A screen the tracker read only once, or only once since a pause, still gets no rank from a lone read (#749).
- Uploads, report kits and shadow logs now name the digit reader cv-v9 (cv-v9-noocr with OCR off). A correct 3 in a bright cell whose closest look-alike is an 8 can now stop being marked unsure; values read are the same as cv-v8 (#774).
- New opt-in setting **Read my hero from the HUD** (Settings, Capture and reading, Readers), off by default. When on, the tracker learns the hero portrait in the bottom-left corner of your screen from heroes your scoreboard already confirmed, then follows hero switches during a game. For now it only writes the hero to the tracker log; nothing new is uploaded and the site is unchanged. Its pictures stay on your PC under `private/hud-own-hero` and are removed on uninstall, with or without purge. If its pictures cannot be loaded or saved, it stops or skips with one warning in Tracker health and games still record. `STAT_TRACKER_HUD_OWN_HERO_RECOGNIZER` overrides the setting. The portrait crop now follows the 16:9 game area on ultrawide and 16:10 screens, and a linked `private` folder is refused. Dark live portraits that failed the old brightness gate can now be read (#1278, #1280, #1282, #1290).
- The tracker now treats SELECT A PREFERRED HERO, shown between map vote and hero ban in Competitive, as its own pre-game screen. After that screen, roster capture stays on, so the later roster can still be read. With Save screens around each game on, the tracker no longer saves blank loading.png frames, and held loading frames are dropped (#1288, #1286, #1289).
- This branch also carries website work that is not part of the tracker install: personal stats can be broken down by queue and role, History can filter by queue, and the privacy rule for teammate hero data is documented (#1264, #1268, #781). Design and vision notes for the teammate pills, the pre-game benchmark, and a board hero reader example are in the repo (#1284, #1285). Catching this branch up with 0.7.0 is #1262; those 0.7.0 notes stay in the 0.7.0 section.

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/stat-tracker-v0.7.1-alpha.1/crates/stat-tracker/dist/bootstrap.sh | STAT_TRACKER_TAG=stat-tracker-v0.7.1-alpha.1 bash
```

Or extract the tarball and run `./install.sh`.

## 0.7.0

0.7.0 is the stable release of the tracker and desktop app for Overwatch. It lets Settings capture the Overwatch window instead of a whole monitor, and shows which queue each Competitive game was played in when Read my rank after Comp games is on. The companion now has pages you step through with keys, and the tracker knows Hudson, the new Damage hero for Overwatch Season 6.

### Highlights

- In the default top tabs layout, the status at the top starts, restarts and stops the tracker and asks you before stopping or restarting during a match. Settings shows a bar while typed settings are not saved, and leaving Settings with unsaved typed changes asks you first.
- With Read my rank after Comp games on, Competitive games keep the queue they were played in (5V5 ROLE QUEUE, 6V6 ROLE QUEUE, 5V5 OPEN QUEUE or 6V6 OPEN QUEUE), and the Games Rank column shows the rank read after a Comp game as text.
- The companion has pages you change with next, previous and safe-page keys. It opens Bans and picks by itself when the hero ban starts, unless Hold the stream page is on, and has a Map vote page.
- The tracker knows Hudson: Hudson bans and picks are read once the updated bans and picks icon pack is installed, and games saved as Hudson upload to the site. Role Queue games played as Tank keep the rank role.

New since 0.7.0-alpha.5:

- Role Queue games played as Tank keep the rank role. Before, the role icon cut lost the tip of the Tank shield, the role was stored at confidence 0, and the site showed "Role unknown" (#1243, closes #1238).
- When the tracker restarts during pre-game, the queue title read before the restart is kept for that game, including when the new run holds pre-game frames that read weak or frames that are not this game (#1245, closes #1237, and #1251, closes #1248).
- If you allow hero icon training crops, a career panel portrait that no known hero name matches is now kept as an unlabeled crop, so it can be labelled on the website later. The website stores it and shows it as Unlabeled (#1217, #1218, #1220).
- The Linux release tarball now includes third-party license texts under share/licenses/scuffed-stat-tracker. It no longer bundles JBIG-KIT or the OpenMP runtime (#1011, #1246).
- Two Monday nit passes fixed small copy, docs, test and behaviour items, such as the tooltip after a failed Start or Restart and repeated log warnings when /proc cannot be read (#1240, #1251).

Also in 0.7.0, from 0.7.0-alpha.1 to 0.7.0-alpha.5: Settings can capture the Overwatch window instead of a whole monitor (#791). In the top tabs layout, the Heroes tab has a When banned view (#779). A running tracker picks up new reader packs between games, without a restart (#1101, #1119). An update that would install a tracker or desktop app which cannot load stops before it replaces what you have (#953).

The notes for each step, from 0.7.0-alpha.1 to 0.7.0-alpha.5, are in the full CHANGELOG. If you stayed on the stable channel, this is the first 0.7.0 build the app and bootstrap.sh offer you.

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/stat-tracker-v0.7.0/crates/stat-tracker/dist/bootstrap.sh | STAT_TRACKER_TAG=stat-tracker-v0.7.0 bash
```

Or extract the tarball and run `./install.sh`.

## 0.7.0-alpha.5

0.7.0-alpha.5 is a test build of the tracker and desktop app for Overwatch, dated 2026-12-09. The hero portrait packs published on 2026-12-09 include Hudson, so a full heroes portrait pack now has 55 portraits, Hudson included. The bans and picks reader is unchanged from 0.7.0-alpha.4.

### Highlights

- The published heroes portrait packs (heroes-v1, heroes-v2 and heroes-v2-1080, 20261209.1) ship hudson.png, and the tracker now counts 55 portraits for a full heroes portrait pack. In 0.7.0-alpha.4 it counted 54 and left Hudson out.
- An older bans and picks icon pack without hudson.png still loads, so Read bans and picks stays on, just without Hudson recognition.

A 0.7.0-alpha.4 install is offered this build only when Get alpha updates is on in Settings.

Every change in this build:

- Hudson is no longer left out of the heroes portrait pack count: the list of portrait pack stems left out is empty, so a full heroes portrait pack has 55 portraits, the full roster. The local pack parity check for hero portrait packs expects 55 (#1212).
- The doc for the bans and picks icon stems says hudson.png is optional in installed bans and picks packs until the published bans and picks pack is republished with it (#1214).

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/stat-tracker-v0.7.0-alpha.5/crates/stat-tracker/dist/bootstrap.sh | STAT_TRACKER_TAG=stat-tracker-v0.7.0-alpha.5 bash
```

Or extract the tarball and run `./install.sh`.

## 0.7.0-alpha.4

0.7.0-alpha.4 is a test build of the tracker and desktop app for Overwatch, dated 2026-12-08. The bans and picks reader now recognizes Hudson once the updated bans and picks icon pack is installed, and older icon packs without hudson.png keep working, just without Hudson recognition. Games saved as Hudson now upload, because the site was updated on 2026-12-08.

### Highlights

- Once the updated bans and picks icon pack with hudson.png is installed, a Hudson ban or pick is read as Hudson. In 0.7.0-alpha.3 it normally showed as Not read.
- An older bans and picks icon pack without hudson.png still loads, so Read bans and picks stays on. Hudson is just not recognized from that pack.
- Games saved as Hudson now upload to the site. The 0.7.0-alpha.3 notes said the site refuses them until the website's Hudson update. That update has been live since 2026-12-08. A game that was marked Upload rejected before the update can be sent with Retry all above the Games table or Retry upload on the game.

A 0.7.0-alpha.3 install is offered this build only when Get alpha updates is on in Settings.

Every change in this build:

- The bans and picks reader now looks for a Hudson icon. When the installed bans and picks icon pack has hudson.png, Hudson is one of the heroes the reader matches, so a Hudson ban or pick is read as Hudson instead of normally showing as Not read. hudson.png is optional: an older published pack without it still loads, and Hudson is then not recognizable from that pack. A pack missing any other hero icon is still refused, and the reader stays off for it (#1212).
- The site accepts games saved as Hudson since its Hudson update went live on 2026-12-08, so new Hudson games upload.

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/stat-tracker-v0.7.0-alpha.4/crates/stat-tracker/dist/bootstrap.sh | STAT_TRACKER_TAG=stat-tracker-v0.7.0-alpha.4 bash
```

Or extract the tarball and run `./install.sh`.

## 0.7.0-alpha.3

0.7.0-alpha.3 is a test build of the tracker and desktop app for Overwatch, dated 2026-12-08. It knows Hudson, the new Damage hero for Overwatch Season 6: with New reader off, a hero name read as HUDSON is saved as Hudson, while with New reader on, the default, your hero comes from hero icons and the hero icon packs have no Hudson icon yet. The companion now opens Bans and picks by itself when the hero ban starts, unless Hold the stream page is on, and goes back to Tonight once the match starts.

### Highlights

- In Games, Set hero now lists Hudson and Edit accepts him, so you can save a game as Hudson yourself. A game whose hero is still unknown stays on this PC until you set it.
- With New reader on, a switch to Hudson during a game can leave that game on the hero you played before, because the tracker keeps the last hero it named. Check the hero in Games after a game on Hudson.
- A Hudson ban or pick cannot be read yet and normally shows as Not read, even after a hero icon pack with Hudson ships. It also needs a later tracker build.
- Until the website's Hudson update, due shortly after this release, the site refuses games saved as Hudson, so Games normally marks them Upload rejected. Once that update is live, Retry all above the Games table sends them, and so does Retry upload on the game.

A 0.7.0-alpha.2 install is offered this build only when Get alpha updates is on in Settings.

Every change in this build:

- Hudson, the new Damage hero for Overwatch Season 6, is on the tracker's hero list with his role, so Set hero and Edit in Games accept him. With New reader off, a hero name read as HUDSON is saved as Hudson. With New reader on, your hero comes from hero icons only and the hero icon packs have no Hudson icon yet, so a game on Hudson is normally saved with an unknown hero, or with the hero the tracker named earlier in that game. The bans and picks reader does not look for a Hudson icon yet, so a Hudson ban or pick normally shows as Not read. Hero icon packs without a Hudson icon still load, so Read bans and picks stays on with today's packs (#1191).
- In What's new, the 0.7.0-alpha.2 summary no longer says the companion turns to the map vote by itself, its highlight says it does so only with New reader off, and the line on danger confirm buttons also cites #1021 (#1181).
- With Save screens around each game on (Settings, Advanced, Troubleshooting, off by default), the tracker saves screens from around each game into one folder per game. If the tracker restarts during the map vote or the hero ban, it now keeps using that game's folder instead of starting a second one, as long as it is the same session and its last screen was no more than 5 minutes ago. The saved ban results screen is now a frame that shows all four bans when there is one, instead of an earlier frame with fewer bans (#1196, closes #1189).
- The companion now opens Bans and picks by itself when the hero ban starts, and goes back to Tonight once the match starts. A game with no hero ban, such as Quick Play, or one where the tracker misses the hero ban screen, does not open Bans and picks by itself, and the page keys still switch pages. A new map vote takes Bans and picks back to Tonight, or to Map vote when all three vote maps are read (New reader off only), and map names that flicker during the vote no longer pull Map vote back up once you have moved on. After a game with a confirmed result, the next game's hero ban opens Bans and picks again (#1193, closes #1157, #1158 and #1149).
- The companion has a Map vote page. During the map vote it shows one card per map: your win, loss and draw record and win rate there once you have 10 decided games on it, and up to three of your heroes on that map, each with a win rate once that hero has 5 decided games there. With New reader on, the default, the vote map names are not read yet, so the page shows no cards, just "Map names were not read for this vote." (#1208).

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/stat-tracker-v0.7.0-alpha.3/crates/stat-tracker/dist/bootstrap.sh | STAT_TRACKER_TAG=stat-tracker-v0.7.0-alpha.3 bash
```

Or extract the tarball and run `./install.sh`.

## 0.7.0-alpha.2

0.7.0-alpha.2 is a test build of the tracker and desktop app for Overwatch, dated 2026-12-07. The companion now has pages you can step through with keys and shows W, L or D on each game of the night. The tracker now picks up new reader packs while it runs, between games, without a restart.

### Highlights

- The companion shows a row of four dots and the page name, and next, previous and safe-page keys (Super+Shift+N, Super+Shift+B and Super+Shift+G by default) change the page. Hold the stream page in Settings keeps it on Tonight.
- With Reader set to Classic OCR only in Settings (New reader off in the classic sidebar), the companion turns to Map vote by itself once the three vote maps are read, and goes back to Tonight when the hero ban or hero select starts. With either New reader choice (New reader with OCR backup is the default), it does not turn to Map vote by itself yet.
- A running tracker checks for newer reader packs about once an hour and loads a new rank, queue title, hero or bans and picks pack between games. If a new pack does not load, the tracker keeps the one it has.

A 0.7.0-alpha.1 install is offered this build only when Get alpha updates is on in Settings.

Every change in this build:

- While the tracker runs, it checks the website about once an hour for newer reader packs. A check does not start while a game is on. A new rank, queue title, hero or bans and picks pack is loaded between games, never in the middle of one, so you no longer need a restart to use it. If the new pack does not load, the tracker keeps using the pack it has and logs a warning (#1101, #1119).
- Each square in the companion's Tonight strip now shows W, L or D, so a result no longer reads from its colour alone. After 13 games in a day the strip shows the newest 13 and a +N for the rest. A row of four dots and the page name now sits at the top of the companion. The companion now sits in the bottom right corner of the screen, 24 px from the edges, clear of the map name on hero select and hero ban. Settings can hold the companion on the stream page, and next, previous and safe-page keys (Super+Shift+N, Super+Shift+B and Super+Shift+G by default) change the page. With Reader set to Classic OCR only (New reader off in the classic sidebar), the companion turns to Map vote by itself once the three vote maps are read, and goes back to Tonight when the hero ban or hero select starts (#893, #896, #897).
- Text on danger confirm buttons is now dark enough to read, and the keyboard ring on the Stop and Restart confirm buttons is now light, so it shows. A purple button that cannot be pressed uses faded text. A closed dropdown uses the same grey edge as a text field. Games hides a one-mark form strip the same way Overview does, leaving out the game still being played. What leaves your PC says the tracker sends no rank when it can tell the game is not Competitive. A damaged game list in a problem report is scrubbed and no longer sits on the first line of the log (#1021, #1098).
- Text on a purple button, a selected filter, or an "Update available" badge is now dark enough to read. A text field shows a purple edge while it is focused and a stronger grey edge when it is not; a field you cannot type in keeps the quiet edge. Selecting text in a field no longer paints it on a solid purple block. A one-game session no longer draws a single form mark, and a session that starts and ends on the same minute no longer says that minute twice or "0 min". On Maps, the Games, Win rate and Recent control wraps under the heading when the heading is too long for the row (#1021).
- If the saved game list cannot be read, every page says so, Tracker health says "Can't read games", and the status at the top is no longer "Tracker ready". Restart the tracker; if this stays, use Report a problem. That report includes the read error. A first run with no list yet is unchanged (#983).
- During the pre-game the screencast poll keeps reading if you switch to another window, so a map vote, hero ban or hero select that stays on screen can still be read. The pre-game flag also covers the loading screen, the roster, the ban results, and up to 3 minutes after the last of those while no scoreboard is stored. A frame is kept only when it is classed as an Overwatch pre-game screen. Anything else is dropped in memory: no picture, no text log, no outcome, no rank. A screenshot route, including Older screenshot, still pauses. A share of the Overwatch window follows the screencast rule, and a full-screen fallback in window mode is skipped like any other screenshot. On the screencast route, while another window is known to have focus, a grab that would fall back to a screenshot is skipped instead: a declined share, a stall, the start backoff, forced-stream GNOME, and a wayshot failure on niri or wlroots. No fallback screenshot is written to disk. Outside the pre-game the poll pauses as before. Tab still pauses. If the bans and picks stay incomplete, the game is still recorded and the usual warning shows. A kept pre-game screen can still be written as its own `rejected_<label>.png` when Save screens around each game is on (#1010).
- The first Tab while a text field has the caret only leaves that field, on every screen. With a caret, the next Tab reaches the status button when nothing else wants it. An open game that is not being edited takes every Tab for its ring, Delete game then no ring and back, so the status button never takes that Tab and Enter follows the row. It does not start or restart the tracker, and it does not delete the game. Enter twice after leaving a correction keeps what you typed. Esc after that first Tab cancels the correction. With the edit form open and no caret, from opening Edit, Esc in a field, or a click outside the fields, the first Tab reaches the status button. Enter, Enter can then run Restart or Start, or open Troubleshooting, which leaves Games and drops the correction. On the unreadable status, one Enter after that Tab opens Settings and drops the correction the same way. A map or hero search that is open keeps Tab, so with no caret Enter still picks the highlighted name. Tab from the row ring a delete leaves drops that ring. Enter opens the row only while the ring is still there, and the next Tab reaches the status button. Two Tabs in the same moment, with nothing focused, land and then leave. Two Tabs while a field has the caret leave the field and then land. A mouse or touch press drops the status button's keyboard focus and the Settings bar's ring. Choosing a status menu item drops the status button's focus. While the status menu is on screen, its tooltip stays hidden so the first item stays visible (#939, #982).
- Turning Start on login off no longer stops a tracker that is already running, and turning it on no longer starts one. The switch only changes whether the tracker starts the next time you log in. Start and Stop still start and stop it now, and Stop and Restart still ask first during a game (#942).
- A win or loss is kept only when the tracker can name the screen it read it from (the result word, the rank screen, the end title or the scoreboard). When none did, the game is still saved, its result shows as unknown and it asks for a look, and it is not uploaded until a later read names it or you set Win or Loss. Games saved before this change keep their result (#1025).
- A Competitive game with no rank read now says "Rank not read" in the Games Rank column, in place of "-". A game that is still being played keeps "-". The rank screen can be up for only a second or two, and the tracker keeps a rank only when two reads of that screen agree, so some games get none. The game is recorded as before. Games with no queue title, and modes that are not Competitive, keep "-" (#1087).
- With Read my rank after Comp games on, the tracker now checks the screen about twice a second (every 0.5 seconds) for up to 12 seconds after the end-of-game accolade screen, instead of at its usual pace (1.5 seconds with the default reader), so a short rank update screen can be read twice and the game keeps its rank. Two reads still have to agree before a rank is kept, and a short dark patch inside one rank screen no longer ends it early. Setups that take a screenshot for every check (KDE direct, the screenshot portal) keep their old pace (#1095).

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/stat-tracker-v0.7.0-alpha.2/crates/stat-tracker/dist/bootstrap.sh | STAT_TRACKER_TAG=stat-tracker-v0.7.0-alpha.2 bash
```

Or extract the tarball and run `./install.sh`.

## 0.7.0-alpha.1

0.7.0-alpha.1 is a test build of the tracker and desktop app for Overwatch, and Settings can now capture the Overwatch window instead of a whole monitor. With Read my rank after Comp games on, Competitive games now show the queue they were played in. In the default top tabs layout, the Games and Heroes tabs show more of what the tracker reads, and leaving Settings with typed changes not saved asks you first.

### Highlights

- With Read my rank after Comp games on, the Games tab in the top tabs layout names each Competitive game's queue (5V5 ROLE QUEUE, 6V6 ROLE QUEUE, 5V5 OPEN QUEUE or 6V6 OPEN QUEUE), the same queue the upload sends.
- In the top tabs layout, the Heroes tab has a When banned view: for each hero banned in your games, how often, your record and win rate in those games, and how many of those bans were your team's and the enemy's.
- In the top tabs layout, the Games Rank column shows the rank read after a Comp game as text, with ±0% when it did not move, and a map name or chip that does not fit is shortened, with the full words in a tooltip.
- In the default top tabs layout, the status at the top starts, restarts and stops the tracker, and it asks you before stopping or restarting during a match.

A 0.6.1 install is offered this build only when Get alpha updates is on in Settings.

Every change in this build:

- Settings can capture the Overwatch window instead of a whole monitor. In window mode, reading from the picked window does not pause when another window has focus. If capture falls back to a full-screen grab, that grab pauses while another window has focus, the same as a screen share (#791).
- Settings no longer shows the tracker process id next to the tracker status, in the default top tabs layout or the classic sidebar. In the default top tabs layout it is under Troubleshooting, only while the tracker is running, and the line says it is only needed if someone helping you asks for it. The classic sidebar has no Troubleshooting section, so the id is no longer shown there. In the default top tabs layout, Share stat pictures and Report pictures stay visible but cannot be turned on, because this build does not read them yet. If one is already on, its switch still turns it off (#986).
- In the default top tabs layout, on Overview and Seasons, the change over your last games names what it is compared with (all time or the season's name), Needs a look says "Nothing to check yet." until a game has finished, and the season dates note says the dates come from the website. The setup guide's Skip button now says Skip setup (#981).
- In the default top tabs layout, Needs a look on Overview and Seasons counts each game once, under one reason, so the parts add up to the total and both tabs show the same number of games missing only a map (#985).
- In the default top tabs layout, the Now badge in the Seasons table is easier to read (#984).
- Release builds no longer train the Overwatch font reading model each time. They ship the same model as 0.6.1, checked against a stored checksum, and a release with any other copy is not published (#946).
- An update that would install a tracker or desktop app which cannot load now stops before it replaces what you already have, tells you which library is missing, and reports failure. Uninstall, in the desktop app and from the terminal, also removes the temporary copy and any previous binaries an interrupted update left behind (#953).
- The desktop app keeps your place on a page when a toast, the restart bar or a dialog shows up or goes away, instead of jumping back to the top, in both the default top tabs layout and the classic sidebar. In the classic sidebar the toast and the restart bar now float over the bottom of the page, as in the top tabs, instead of pushing the page down. The page keeps a fixed reserved space at the bottom, enough for a few-line toast and the restart bar, so the last control can scroll clear of them. A longer toast (a systemd or copy-command error) scrolls inside the toast, with a gutter so the scrollbar does not cover the text, and dismissing it does not move the page (#806).
- While a dialog is open, the keyboard stays in it: it starts with the focus, Tab and Shift+Tab move only between its own fields, the page under it no longer takes typing or Enter, and Esc closes it (now What leaves your PC too) and puts you back in the field you were in, including when you opened the dialog with a click on a page button, not a field you had already left by clicking elsewhere on the page (#806).
- What leaves your PC, the first-run setup guide, Report a problem, Uninstall, and What's new no longer draw a scrollbar over the end of their lines. The text now stops a little short of the bar, as on the Settings page, including at the 720x480 minimum window, and a long path, link or message with no spaces wraps instead of running under the bar. What leaves your PC keeps its Close button in view and closes on Esc or a click outside the card (#879).
- In the top tabs layout, the Heroes tab has a When banned view: for each hero banned in your games, how often it was banned, your record and win rate in those games, and how many of those bans were your team's and the enemy's. The classic sidebar does not have it yet. Ban votes are not counted. The win rate needs 10 decided games for that hero (#779).
- In the default top tabs layout, the tracker status at the top of the desktop app is now a button. Click it, or press Tab and then Space or Enter, to start, restart or stop the tracker. While it works it says Starting..., Restarting... or Stopping... In the classic sidebar the top status is not a button (#775).
- In the default top tabs layout, Stop and Restart ask first during a match, because the current game won't be recorded. Keep tracking is the marked choice, and you can answer with the keyboard. In the classic sidebar the same question, opened from Tracker service, takes no keys, so Enter, Space, Esc and Tab do nothing there. In the classic sidebar, a Save that changes the screen or the capture method restarts the tracker at once, even during a match, without that question (#775).
- In the default top tabs layout, if the tracker could not start, the status says Couldn't start until you try again. Its menu shows why, links to Troubleshooting and offers Retry. In the classic sidebar there is no Couldn't start menu (#775).
- In the default top tabs layout, Settings, Tracker service now points to the status at the top for Start, Restart and Stop. In the classic sidebar, Tracker service keeps its own buttons (#775).
- In the default top tabs layout, a bar at the bottom of Settings shows while typed settings (Check every, Wait after detection, the website URL and token, the overlay Shortcut) are not saved yet, or while saved changes wait for a tracker restart. It counts them (the two timings count as one, and so do the URL and token) and offers Discard with Save, with Save and restart when the running tracker needs a restart, or with Save and Save and start when the tracker is stopped. With nothing typed it offers Restart tracker or Start tracker while saved changes wait. Switches still apply at once and never count as unsaved. A save the app refuses keeps your text and shows why on the bar, and the tracker is not restarted. The bar never restarts the tracker on its own (#776).
- In the default top tabs layout, leaving Settings with typed settings not saved (another tab, Run setup again, Uninstall, the app's own restart after an update, Quit, or closing the window without a tray) asks first: Discard and leave, Save (Save and restart when the tracker needs it), or Cancel, the default. Save and restart applies when you leave for a tab, Run setup again or Uninstall and the running tracker needs a restart. Stop on the status at the top asks "Save changes first?". Start and Restart save them first. In the classic sidebar those leaves do not ask, so changes not saved, switches included, are lost when the app quits, closes with no tray, or restarts itself. Moving to another tab keeps them. A newer copy of the app, or any copy started after this one's installed file was replaced, quits it without that question, so unsaved typed text is lost (#928). Any other copy only brings this window forward (#776).
- In the default top tabs layout, the status strip at the top of Settings is gone; the status at the top of the window has the tracker's state and its Start, Restart and Stop. After restart tags now show only on rows and folds with a change that waits for a restart (#776).
- With Read my rank after Comp games on, a Competitive game upload now also says which queue the game was played in: role or open queue, 5v5 or 6v6, or unknown when the tracker could not tell. It comes from the queue title read before the game, the number of players per team on your scoreboard, or, with no title, the role icon on the rank screen of a 6v6 game, and the upload carries no picture. The tracker sends no rank when it can tell the game is not Competitive. A title it reads as only Role Queue or Open Queue is still treated as Competitive (#654).
- With Read my rank after Comp games on, the tracker now keeps each rank with the queue it was played in on your PC, so a 6v6 Role Queue rank is never filed with your 5v5 Role Queue or Open Queue rank, and a game whose queue it could not tell stays apart as unknown. The queue is worked out from what is already stored, so nothing changes on disk and your rank history from 0.6 is kept as it was. Nothing new is sent (#654).
- With Read my rank after Comp games on, the Games tab in the top tabs layout shows that queue on the map line, in the list and on the open game, and in the Rank tooltip. When the upload could not tell the queue, it says Open queue, size unknown or Role queue, size unknown when the queue title named one but no team size could be used, 6V6 queue unknown or 5V5 queue unknown when there was no title but the scoreboard showed the team size, and Queue unknown otherwise. Games that are not Competitive, and every game with the reader off, show no queue. The open game's queue warning no longer shows when the queue is known anyway. The rank screen is read at 2560x1440 only. The queue title is read at other 16:9 sizes too, so a 1080p game can show a queue and still have no rank. The classic sidebar layout does not show the queue (#654).
- In the default top tabs layout, with Read my rank after Comp games on, the Games Rank column shows the rank the tracker read after a Competitive game: the tier and division on the first line, and the progress and the change for that game on the second. A change of zero is shown as ±0%, with a sign, the same as a gain or a loss. A game with no rank read still shows a dash, and Crew still shows a dash because Crew is not recorded yet. The column does not sort. The map name, or a mode or queue chip, that does not fit the Map cell is shortened to at least two letters and an ellipsis, and a chip is left out whole only when not even a two-letter name leaves room for it. Then the cell tooltip names the full map and mode, and the queue only when its chip was cut. Neither the name nor a chip is left as a bare ellipsis. The classic sidebar does not use this Rank column or this Map shortening (#890).
- A game's report kit (the blanked scoreboard and reads a game report is built from) now leaves a trace when it cannot be saved or is deleted. If the tracker cannot save the scoreboard, the reads, the player names or the rank screen pictures of a kit, the log now has a warning with the game's id, where it had only a debug line that the default log level drops. A scoreboard with a team size other than 5 or 6 still saves its reads, with no picture, and logs the size, instead of saving nothing and logging nothing. When a kit is deleted, because you deleted the game or sent it as a game report, the app's log or the tracker's log notes which game and why, whichever one deleted it, and `debug/removed_kits.jsonl` in the data folder records it either way. A kit removed because it is too old, too big, or past the count limit still goes with no note (#811).
- More than 75 seconds after the result, and no more than 120 seconds after the game's last scoreboard, pressing Tab on the rank screen or another end screen keeps the finished game open when that screen shows a result, the tracker read the map from the top bar or the accolade screen, and the tracker read the result itself. Within 75 seconds a Tab still joins the finished game, as before. In any other case the Tab still opens an empty game, as before, which takes any result the screen shows, and that empty game gets no report kit. Rank screen pictures are saved only for a game that already has a stored scoreboard, or one the tracker saw start and is still waiting for its first scoreboard. A game kept open keeps the result already stored. If the screen shows the other result, the log names the game and both results (#810).
- The desktop app no longer logs "game process detected: captures active" or "game process not found: captures paused until it starts" about once a second. It notes each only when the game starts or stops, at debug, so a normal log stays quiet. The tracker still logs both at info on that change (#1039).

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/stat-tracker-v0.7.0-alpha.1/crates/stat-tracker/dist/bootstrap.sh | STAT_TRACKER_TAG=stat-tracker-v0.7.0-alpha.1 bash
```

Or extract the tarball and run `./install.sh`.

## 0.6.1

0.6.1 brings bans to 1920x1080. With Read bans and picks on, the tracker now reads the bans and your ban votes in 1080p games too, so a 1080p game no longer ends up with no bans at all.

### Highlights

- Picks (the hero select) are still read at 2560x1440 only. A 1080p game gets its bans and ban votes but no picks, and Tracker health says why.
- Like at 2560x1440, only the values are sent with your game uploads, never a picture.
- A 1080p game recorded on 0.6.0 or older is not read again and keeps its empty bans. Your next 1080p game is the first to get them.

With Read bans and picks on, the bans and your ban votes are now read at 1920x1080 too, not only at 2560x1440. Before, a 1080p game got no bans at all. The tracker scales the ban screens up to 2560x1440 and reads them the same way. Picks (the hero select) are still read at 2560x1440 only, so a 1080p game stores its bans and votes with empty picks, and Tracker health says why. Like at 2560x1440, only the values are sent with the game, never a picture. Measured on 90 frames from 1080p videos, not yet on live 1080p captures (#931).

Also new against the 0.6.0 tag: the app menu entry, the service description and `scuffed-stat-tracker --help` say Overwatch instead of OW2 or Overwatch 2 (#884).

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/stat-tracker-v0.6.1/crates/stat-tracker/dist/bootstrap.sh | STAT_TRACKER_TAG=stat-tracker-v0.6.1 bash
```

Or extract the tarball and run `./install.sh`.

## 0.6.0

0.6.0 is the first stable release since 0.5.0 and brings together everything from the 0.6.0 alphas and release candidates. The desktop app has a new look with Overview, Games, Heroes, Maps and Seasons tabs and a rebuilt Settings page. With Read my rank after Comp games on (it starts off), the tracker reads your rank screen after each Comp game at 2560x1440 and sends the rank with your game uploads.

### Highlights

- Each game card shows the bans and picks the tracker read. With Read bans and picks on (it starts on), those values are sent with your game uploads, never a picture, and only at 2560x1440. Reads pause while another window is in front of Overwatch.
- Memory stays flat over days of running, instead of climbing past 1 GB, and you can save more than one in-game name so a game on an alt account still finds your row.
- If you allow training crops on the website, the tracker sends the kinds you turned on: the map banner, parts of the rank screen after Comp games, and with the New reader your hero portrait and your own stat cells once damage, healing or mitigation has reached 1000. Delete my training crops, in Settings, removes them from the website.
- A game the site refuses no longer holds up newer games, even at the head of the queue, and shows the site's reason next to Retry. The Games tab shows a game's real length when the tracker saw its start and its result. A game recorded on 0.5.0, or one whose start or result was missed, shows a floor such as 9:14+.

New since 0.6.0-rc.3: a new Overwatch game is much less likely to save an earlier game's final stats. When the first scoreboard of a game shows exactly the last scoreboard of one of the last ten games on the same map, the tracker now takes it as that game's scoreboard shown again and does not save it, so the new game starts from its own numbers. A scoreboard held over from the last game is also dropped when two of the new game's own elims, deaths and damage read lower than it (#809). Both checks look only at stats read for sure, so a scoreboard with too few sure stats is still saved as before.

The notes for each step, from 0.6.0-alpha.1 to 0.6.0-rc.3, are in the full CHANGELOG. If you stayed on the stable channel, this is the first 0.6.0 build the app and bootstrap.sh offer you, and the new desktop app, the rank reader and the bans and picks reader all arrive with it.

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/stat-tracker-v0.6.0/crates/stat-tracker/dist/bootstrap.sh | STAT_TRACKER_TAG=stat-tracker-v0.6.0 bash
```

Or extract the tarball and run `./install.sh`.

## 0.6.0-rc.3

A stat marked Check first whose read value is already right can now be confirmed: open Edit and save without changing anything, and the mark clears. A stat marked No read is the exception: there was no read to confirm, so a save without changes leaves it marked. The app names the stats it confirmed (for example "Elims confirmed") instead of saying "No changes to save". A save that corrects anything else leaves Check first stats as they were.

## 0.6.0-rc.2

If you turn on rank screen training crops on the website, the tracker now sends up to three small pictures from the rank screen after each competitive game in Overwatch: your role line, your rank emblem with its tier, and the rank progress bar with your "Higher ranked than" percentile and its change tags (which can say Victory or Defeat). Each is cut at full size from the place the rank reader reads, never the whole screen, the large result title, the mode banner, chat, hero names, the SR numbers or player names, but text another program draws over the game can still show in one. Nothing is cut or sent while the switch is off.

Two scoreboards opened close together no longer save the digit training crops twice for the same game. The same goes for the hero icon crop.

### Highlights

- The switch is off by default. Your games and your other training crops record the same way whether it is on or off.
- One set per game, even when the rank screen stays up for many seconds.
- While chat shows beside the progress bar, its picture is left out. Chat only in the bottom line, below the bar, no longer drops it.
- No picture of your top hero's SR number: chat or an overlay line drawn over the digits cannot be told apart from them, so it is left out on every screen.
- The role picture is taken only when the role icon shows, so an open queue rank screen, or an overlay that hides the role line, gives none. An overlay beside the role icon is not detected.
- Pictures are taken only from a frame showing the RANK PROGRESS label, so hero highlight art or the placement screen no longer use up the game's one set. This uses the rank reader's downloaded pack (the Read my rank switch can stay off); without it no rank picture is taken.
- Rank pictures come only from 1080p and 1440p screens in 16:9, the sizes the rank reader reads. At 4K, on ultrawide or 16:10 screens, below 1856x1056 or at any other size no rank picture is taken, and the log says so once per game. A picture too large for the website's limit is left out, never shrunk or sent.

## 0.6.0-rc.1

Digit training crops now wait for a Tab where your damage, healing or mitigation in Overwatch has reached 1000, instead of saving the first spawn board, which is mostly zeros. Training now keeps only the first map banner of a game.

### Highlights

- A short game that never reaches 1000 in damage, healing or mitigation still records as before. It just sends no digit set.
- A Tab under 1000 does not use up the game's digit set, so a later Tab of the same game can still send one. A game sends one set, though restarting the tracker mid game can let it send another.
- A game continued after a crash or rejoin, where your board in Overwatch starts again from zero, sends no digit set at all, even once a stat passes 1000 again. It still records as before.
- The second map banner of a game, a nearly identical crop taken a minute after the first, is kept only in the local debug folder and is no longer sent for training.

## 0.6.0-alpha.4

On the see-through 5v5 Tab board in Overwatch, names of other players behind the board could show in the stat columns of the report's scoreboard picture. The picture now keeps only the digits of each row (the white numbers and the grey zeros) on one flat colour. Hero portraits, perk icons, the edge of the board and anything drawn over a row outside its numbers, such as a perk tooltip, are filled. The nameplates behind the board are dark through it, so they are not kept. Light text drawn right over the numbers can still show. Report kits saved before this fix are no longer sent.

At 1440p, most hero icon training crops were dropped because their PNG was over the size cap. They are now kept at 171 px, the same size as a 1080p card. A 4K portrait is still skipped.

### Highlights

- If a hero icon crop still cannot be kept, a later Tab of the same game can try again.
- A final Overwatch scoreboard with a big jump in eliminations no longer falls back to an older count. A new count that is plausible from the unsure count already saved is saved, marked as unsure, the same whether the reader was sure of it or not; otherwise the unsure count already saved is kept, marked as unsure. A sure read below the older accepted count saves that accepted count, marked as unsure, and the unsure count stays the one later reads are checked against, through any further misreads, until a read is saved from it or the scoreboard confirms a new count, so a later real count is still saved.
- Report kits now keep up to 300 games by default instead of 50, so the 14 day limit is what normally clears them and a week of games is still there for review. The 500 MB total size limit stays, and `report_kit_max_games` in the config still changes the number. To keep the report dialog short, its game picker lists only the newest 50 games with a saved picture, plus the newest 8 without one and any game you already picked.

## 0.6.0-alpha.3.1

**Read my rank after Comp games** now works: with it on, the tracker reads your rank screen after each Comp game and sends the rank it read with your game uploads. Every reader switch now sits together under one Readers heading in Settings, and the rank packs come from the site like the other reader packs.

### Highlights

- Upgrade note: if you turned **Read my rank after Comp games** on in an earlier build, it did nothing then and takes effect now. From the next tracker start your rank fields are read and uploaded with your games. Turn the switch off if you do not want that.
- Readers is under Settings, Advanced, Capture and reading. Read my rank moved there from Website account, and the extra number reader moved there from Troubleshooting. The rank packs are optional: until the site lists them, any folder you placed by hand stays in use, and when the site's pack replaces it, your folder is moved to `templates-kept/` in the data folder, not deleted.
- A rank screen seen right after you alt-tab back to the game is no longer lost, and stopping the tracker while the rank update screen is still up now stores the rank on its game, where it was dropped before.
- Bans: a ban results frame taken before the bans show is no longer stored as four empty bans.

Technical detail. The two packs land in `templates/rank-v1/` and `templates/queue-title-v1/` under the data folder, each holding one `templates.json` and nothing else; a pack with any other file is refused and the old folder stays. Both readers stay off by default (the **Read my rank after Comp games** switch below) and load their pack once when the tracker starts, so a pack that arrives while it runs is used from the next start. Before the swap, a staged pack is loaded with its reader's template loader and refused if it does not load, so the old folder stays. A pack that does not load is logged as "The reader pack did not load, so it was not saved." and not fetched again until the list changes or a restart. After each install the tracker records the sha256 of the installed `templates.json` in `templates/pack-file-hashes.json` (`pack-versions.json` is unchanged). When a new version replaces one of these two folders, the old folder is kept unless it is exactly one regular `templates.json` with that recorded hash: a folder placed by hand, one installed before this record, one with an edited `templates.json` or one with an extra file is moved whole to `templates-kept/<pack folder>-<UTC YYYYMMDDTHHMMSSZ>-<pid>/` beside `templates/` (for example `rank-v1-20261114T065156Z-4242`, with `-2`, `-3` and so on added when that name is taken), and that path is logged as soon as it is moved. An unchanged official folder is replaced and nothing is kept. Where the kernel allows an atomic exchange, the new pack is swapped in first and the old tree moved out after, so the live folder is never missing; should the old tree then move neither to `templates-kept/` nor beside the live folder, the two are exchanged back and the pack is refused as not kept (if even that fails, the old tree goes beside the live folder under a free kept name; failing that, the pack is live with its hash recorded, the old tree stays at the staging path, the refusal has its own fixed message that says so, and the stale sweep never removes it: once it is an hour old, a later sync moves it to `templates-kept/`); without the exchange, the old folder is moved first and put back if the swap fails. If `templates-kept/` cannot be made, the pack is refused for a fixed reason, the folder stays, and it is not fetched again until the list changes or a restart. Only these two packs keep; the hero, map, word, name and ban packs replace their folder as before. Nothing removes `templates-kept/`: not the tracker, not the app and not `uninstall.sh --purge`; delete it by hand. At each daemon start, when it holds folders or a folder was kept beside a live pack folder, one log line per start names its path with both counts. A first install of all ten packs is eleven requests, inside the site's burst of 16. The rank screen's queue banner classes are named as the screen writes them (`COMPETITIVE: 6V6 OPEN QUEUE`, `COMPETITIVE: ROLE QUEUE`), and the local next mode hint now agrees with the next game's queue title (`OPEN QUEUE`, `ROLE QUEUE`), so it can be confirmed for both queues. The banner word is still stored and uploaded as read; only the hint handed to the queue title reader drops the leading `COMPETITIVE` and a team size word after it (`5V5`, `6V6`).

Rank screen reader as a Settings switch, still opt-in and off by default: with **Read my rank after Comp games** on in Settings (Advanced, Capture and reading, Readers; `rank_reader = true`) and a rank-v1 template pack, the tracker reads the rank update screen after a game (2560x1440 frames only, never the placement screen), keeps each field only when its newest read agrees with the read right before it (one tick that misses the screen does not end it), stores it on that game and uploads it in the `rank` object next to the queue title. The same switch turns on the queue title reader, which the Open role and the hand-on of the next mode banner need. Both readers apply after a restart. `STAT_TRACKER_RANK_RECOGNIZER` and `STAT_TRACKER_QUEUE_TITLE_RECOGNIZER` override the switch for their reader for one run when set to any non-blank value (Settings then shows the row as set outside the app): `on`, `1`, `true`, `yes` or `rank-v1` turns the reader on, and any other value, a typo too, turns it off. A reader that is on with its pack missing or unreadable reads nothing, games still record, and Settings shows which pack is missing or did not load under the switch: a missing pack needs a restart once the tracker has downloaded it, and a pack that did not load (a file edited or placed by hand) needs its folder replaced or removed, then a restart. The first tick after an alt-tab, whose rank word crop the stability gate holds back because the pause dropped its history (a tick whose analysis failed drops it too), no longer counts as the rank screen being gone: while a rank screen is held, rank-v1 reads that frame itself (log line `rank update: read a frame whose rank word was held back`), so a rank screen seen right after a focus pause is kept after one more agreeing read. A crop that only moved still counts as a miss, as before. Such a held-back frame never starts a rank screen: when the open game changed while a screen was held, that tick settles the old game's screen and the frame counts as no read. With it off nothing is read, stored or sent, and the upload is byte for byte the same as before.

Settings: every reader switch now sits under one **Readers** heading in Capture and reading (Reader, Name reader, Read bans and picks, Read my rank after Comp games, which moved there from Website account, and the extra number reader, which moved there from Troubleshooting), each with its own env lock line and pack warning; no setting key, value, default or env var changed.

Other fixes in this patch:

- Bans: a ban results frame is unrevealed when no ban slot reads a hero. The saved frame is kept when 3 or more of its 4 bans read; otherwise the tracker reads the earlier confirmed frames and the turned-down `rejected_ban_results.png` frames too, and stores the newest confirmed one with 3 or more, else the one with the most bans read. With none revealed the game gets no bans and the ban results count as missing. The lobby ban and the layout are not part of the check, and a hero read twice is kept as read. A game whose only ban results frames are earlier or turned-down ones is read too. Up to 2 earlier and 2 turned-down frames are held in memory until the game is read, the next game folder opens or the tracker exits. The saved PNGs are unchanged.
- Rank screen: at shutdown a held rank screen settles as when the game closes, is stored on its game and in `live_snapshot.json`, and uploads with the next sync. An update the store refused earlier gets one last try at shutdown.
- Startup: the auto-vacuum no longer runs at every start for a store whose live data sits near the 32 MiB threshold. It now also waits until the store has grown 8 MiB past the size the last vacuum left (kept in `vacuum.last-size` in the data folder, written by the auto-vacuum and by `--vacuum`). A missing or unreadable file, or a recorded size more than twice the live store, falls back to the threshold alone.
- Docs: the hero select read is each own-team player's preferred hero, not their pick (`docs/bans-picks-cv1.md`, `read_hero_select`).

## 0.6.0-alpha.3

This alpha adds real game lengths and queue chips on the Games tab, opt-in training crops and optional rank screen cut-outs in bug reports, and multi-Tab stat confirmation so single-Tab misreads stop flagging stats orange right away. Refused uploads now sit aside without blocking newer games behind them, classic multi-account matching sticks to a clearly highlighted row, and unsupported screen sizes prompt to share hero icons.

### Highlights

- **Fewer false Unsure flags:** a stat now flags as Unsure only after three Tabs in a row disagree with what is confirmed (or at game end), and the tile shows the reader's confidence (`Read N at X%`, `Read at X%`, or `No read`).
- **Real game length and queue chips:** on the **Games** tab, **Length** shows the true match length (such as `12:34`) when both start and result screens were seen, or `9:14+` with a warning otherwise; when the queue reader is enabled, the recognized queue shows as a chip on each row.
- **Refused uploads no longer stall the queue:** when the site refuses some games, the rest still upload and refused games sit aside on the Games tab with the site's reason and a Retry button, even when they are at the head of the queue.
- **Training crops and report rank cut-outs, opt-in:** if you allow map names, hero icons or stat digits on your website profile page, the tracker sends matching crops (never a player name; hero icons and stat digits only with the new reader), with **Delete my training crops** in Settings; Send report also offers an off-by-default tickbox for two rank-screen cut-outs (rank panel and queue banner).
- **Unsupported size prompt and multi-account fix:** Overview asks to share hero icons when no pack fits your screen size, and the classic reader (`reader = "ocr-v1"`) with multiple saved names keeps a clearly highlighted row when its name reads as one of yours.

Technical detail. The capture size ask needs a sync server, and sharing uses hero icon sharing in your profile on the website. Heroes may be misread or marked unsure at such a size. Only exact pack sizes count, so some 16:9 sizes the reader already handles, such as 3840x2160, can still be asked about. Nothing is cut or sent at a size you said no to. Close hides the ask until the app or the tracker restarts. A pack for a new size comes with a tracker update and takes the ask down on the next Tab once it is installed.

Technical detail. A refused row is still quarantined only after the site accepted another row: in the same sync pass, or in the last 10 minutes on the same server URL and token. So a refusal of every row from the start (such as a PC clock more than 24 hours fast, or a site bug) quarantines nothing and backs off as before. Inside those 10 minutes, a game the site refuses on its own and by name is set aside right away, whether or not an earlier pass held it and whether or not this pass uploaded anything, so refused games left alone after the good games went up (after a 429, a 5xx, or the request budget) no longer retry on every pass. Outside them, the old rule stands: the refused game is held until another game uploads in the same pass. A server-wide refusal that starts inside the window can set aside the games queued then; they keep the site's reason and a Retry button. The proof is used only when the site names the game, so a refusal of the whole request (such as a bad delete id) sets no game aside. The site allows 10 uploads per token in a burst, then answers 429; held rows are sent after the other queued rows on the next pass, so a few refused games at the head of the queue no longer use up every pass. That order and the time of the last accept are kept in memory for the tracker's run, both reset when the server URL changes, and the time is dropped when the token changes. The first start of a new tracker version puts set-aside games back on the upload queue once, so a site fix or a tracker update can let them upload. An older set-aside snapshot is left alone when a newer snapshot of the same game is already synced, so the site is not overwritten with older stats; Retry all does the same. Those games keep the site's reason, so the Games tab still shows it while they wait, and a game the site still refuses by name is set aside again at once with the new reason, even before another game uploads. A game the site still refuses for the whole request, not by name, stays queued with its old reason shown until another game uploads. The request budget per chunk is unchanged.

Rank screen reader, opt-in and off by default: with `STAT_TRACKER_RANK_RECOGNIZER=on` and a rank-v1 template pack, the tracker reads the rank update screen after a game (2560x1440 frames only, never the placement screen), keeps each field only when its newest read agrees with the read right before it (one tick that misses the screen does not end it), stores it on that game and uploads it in the `rank` object next to the queue title. The Open role and the hand-on of the next mode banner also need the queue title reader (`STAT_TRACKER_QUEUE_TITLE_RECOGNIZER=on`); with only the rank switch on, a log line at start says so. With it off nothing is read, stored or sent, and the upload is byte for byte the same as before.

Training crops follow `docs/api/training-crops.md`. The tracker reads your consent per kind with its sync token and never sets it. Only kinds you allow are kept on this PC and sent: `map_name` (the native map banner from a Tab the tracker keeps for its game (`prepare_capture_row` returns Store), so not from an untracked map with no open game, a PvE Adlersbrunn board, or a game of a mode the tracker never uploads (Practice, Workshop, Deathmatch and the like, also when the map name read was sure), with a random per-game token and the screen size), `hero_icon` and `stat_digits`. A `hero_icon` crop is the raw career panel portrait box of a stored Tab, only under the new reader and only when that read passed its gate and names the Tab's hero, with the hero key, the panel scores and the hero pack; ocr-v1 sends none. A `stat_digits` crop is one stat cell of your own row (no name column, no other row), cut under the header labels, only under the new reader when its own row verdict names that row and is confirmed (two voices agree on it, such as the seed and the highlight; a highlight alone, before any seed and without the career hero on its row, or a name fallback, keeps none), only when exactly the six header labels are found with the E/A/D then DMG/H/MIT spacing, and only when the chat stack walk and the reach rule show no chat line can reach the row (a board that cannot prove that keeps none). It carries the column name and the hero this Tab's own read named, never a held hero; ocr-v1 sends none, because its row is a name match or the brightest row, which a hover or a party tint can light on another player's row. One set per game (hero icons: per hero). Crops over the site's caps are dropped, not shrunk: at 4K the portrait box is over 256 px and is not sent. A crop lost to an error shows the training warning; the Tab and the game record either way. Sending runs on its own task with its own backoff, and its file work runs off the daemon's event loop, so a failing site never holds up recording or stats sync, and a refused token there never pauses stats sync. Each send uses the website and token the pass started with. Nothing is kept or sent while Upload games is off; signing out or turning Upload games off takes effect when the tracker next starts. When you delete your training crops while an upload runs, the tracker removes what that upload stored by id. Any it could not remove it tries again on each send, with a warning, until they are gone, also after a new token for the same website, but it gives them up when you sign out, turn Upload games off or change the website, and those crops then stay on the website until you connect the tracker to that website again and press Delete my training crops. When that upload got no answer at all (a timeout or a dropped connection), the tracker cannot know what was stored, so it asks you to press Delete my training crops again and keeps that warning until a delete you press there works, or until you sign out, turn Upload games off or change the website (then the tracker stops asking, and what that upload stored can stay on the website). Remove saved games in the uninstaller also removes the training crop folder.

Game length: the start is when the map vote, hero select or ban screen opened the game, so it includes the time on that screen before play. The end is when the tracker first saw the result it read itself, if that sighting is fresh: no progressed scoreboard after it, at most 2 minutes before the read that confirmed it, and not before the last scoreboard the game tracked. Otherwise the end is when the result was confirmed, and if even that is before the last tracked scoreboard there is no end. When the next game is detected (its start screen, a stat split, or a different-map end screen) and that seals a result that was seen but never confirmed, the end is the first sighting of that result at any age, as long as it is not before the last tracked scoreboard. A repeat read of the same result keeps its first sighting, so a misread result with no Tab after it, followed by one unconfirmed read of the real result and then the next game, stores the misread as the end with no warning. A result set by hand in the app is not an end, and keeps an end already read. Both are stored on the game's rows (`match_times`, local only, never uploaded) and kept across a restart. A stored length shorter than your Tab presses by more than 3:15 (the 75 s post-match grace plus the 2 minute oldest end mark) is not shown as the real length. A game a Tab opened, or one with no result read, still records as before, with the warning.

Queue in the Games list: when the queue title reader is on (off by default), a game's recognized queue (for example `OPEN QUEUE`) shows as a chip by the map in the Games list row, not only in the open game. A weak or failed read shows no chip, and the open game says the queue is not known. With the reader off there is neither. An unsure map's warning sign now sits right after the map name, before the mode and queue chips, so a narrow Map column cuts the chips first. The name of an unsure map is capped so it cannot squeeze the sign, and a long one wraps inside that cap like a sure one does, so the sign always keeps its full width. In the list row, a squeezed chip clips on one line instead of becoming a two-line pill. The note under the Games table says the queue shows only when the reader (off by default) recognized it.

Own row and saved names. With the classic reader and two or more saved names, a clearly highlighted row's own name read decides first (the same brightness lead the own-name seeds need; a faint highlight, such as a cursor hover or a party tint, does not). When it names one saved name, that row is the own row, by that name. When a saved name reads on it but none clearly wins (a misread close to two names, such as ALPHE2 for Alpha and Alpha2, or MAlN for Main and Alt), the highlighted row is kept with no name and the whole-board name match does not run. Only a highlighted row that no saved name reads on (a blank or garbled read included), a faint highlight, or no highlight still uses the whole-board match, which can then take another saved account's row as before. With an own row, the board text fallback tries only that row's name, where 0.6.0-alpha.2.3 tried every saved name; a row with no name gets no text fallback, and when its cells do not parse the Tab is skipped with the "stat cells unreadable" warning in the log (plus an info line when the row's name read names none of the saved names). The app shows nothing for a skipped Tab, and the game keeps recording. With no own row at all, every saved name is still tried. Overlapping saved names are told apart whatever order they are saved in, and a read such as ALPHAZ, where the shorter name is only part of a word that the longer name also reads close to, names neither; so does a read that splits the longer name, such as ALPHA 2 or ALPHA.2 for Alpha2. The name ranking is shared by both readers and also applies with one saved name: a whole word beats a substring, which beats a fuzzy read, and a tie between saved names names no row. So a board reading ALPHABET and ALPHA now gives the ALPHA row for the saved name Alpha, and the default reader's name fallback holds a capture on a tie between saved names instead of taking the first. The default reader's board text is empty, so the text fallback changes above do not apply to it.

Unsure confirm rule: `confirm_stat` in `stat-tracker-core` keeps a stat `Unsettled` until three consecutive Tabs disagree with the confirmed value (`UNSURE_AFTER_READS = 3`), restarts the count if the confirmed value is read again, and resolves at game end from the latest read. The daemon logs one read per own-row stat per taken board (`stat_reads.json`) using the reader's pre-gate `own_row_guesses` value and cell confidence; a fresh-match held board (`Effect::Defer`) pushes nothing onto the current game and carries over only when the split carries the board. The app replaces stored flags for the latest game when loading `live_snapshot.json` and shows the confidence line on Games panel tiles; the end verdict is not persisted in the game store, so older games fall back to stored `suspect_fields`.

Rank cut-outs in reports: ticking the rank box in Send report (off by default) includes `rank.png` and `rank_banner.png` as `rank_update` crops (2 MiB per-crop limit). When a report exceeds the 10 MiB or 30-file cap, rank crops leave first before stat-digit pairs, and each left-out file is listed in the report preview. Reports still send when no rank screen was seen.

Other alpha.3 fixes: wired 0.6 config keys into the daemon; kept capture running when no keyboard device is readable and showed the input-group troubleshooting hint; cleared a King's Row map warning when the scoreboard names the same map; emitted `heroban_last` on a one-tick hero ban; preserved stored unsure elims across held Tabs; refused edits on imported games with no session id; skipped Wrong hero reports on role-only edits; set the alpha.2.3 cutoff on misread training labels; kept ban/pick chips as default; and moved Read bans and picks to the end of Capture and reading in Settings. Not tested on niri, Linux Mint X11 or KDE CachyOS Wayland in this alpha.

Going back to 0.5.0: every match is kept. Running `--vacuum` in 0.5.0 and then coming back re-migrates the data, and dismissed hero-swap notes show up again.

## 0.6.0-alpha.2.3

This small alpha lets you save more than one in-game name, and the tracker now uses every saved name to find your row on the scoreboard. It also keeps a tracker started from the app running when an update cannot start, and fixes two things on the Games tab.

### Highlights

- **In-game names** in Settings now shows your extra names after the main one. "+ Add name" adds another name instead of replacing the main one, and names that differ only in capitals count as one name.
- The **Tab reader tries every saved name**, so a game on an alt account finds your row too.
- **Read my rank after Comp games**, **Share stat pictures** and **Report pictures** are visible again in Settings, each marked "Not read by this build yet, so this changes nothing for now."
- On the **Games** tab, Undo of a Dismiss on a run you confirmed by hand puts it back to Confirmed, and the new **Length** column shows the shortest the game could have run (for example `9:14+`).

Technical detail. Names are matched in lowercase, a whole-name hit for any saved name wins over a fuzzy one, and there is still one read per board. Bug reports scrub the extra names like the main one. When an update's new binary cannot start after the store has closed, the tracker tries it again while the kernel reports it busy, then starts this version again under the same pid and waits the usual 10 minutes before the next try; under systemd nothing changes. Undo uses a new `after_confirm` field on segment resolutions, which older builds ignore. Length is the span from your first to last Tab press, so it is a lower bound, and rank, queue and crew are still not recorded. Not tested on Linux Mint X11 or KDE CachyOS Wayland in this alpha.

## 0.6.0-alpha.2.2

This small alpha fixes two things on the game card. The Played row now lists every hero you played in the game, and your ban votes are read from your own vote slots instead of the lobby portraits.

### Highlights

- **Played** shows every hero you played, in the order you first played them, matching the hero bar. A hero you set by hand still shows as one chip.
- **Your ban votes** now come from your own three vote slots on the ban vote screen. Skipped votes show as Skipped, and a slot the tracker did not see shows as Not seen.
- The tracker also reads the team ban score strip (the three heroes and their vote counts) and sends the votes with your match uploads, values only.
- Games recorded on alpha.2.1 or older show "Your ban votes weren't read for this game." instead of the wrong votes they stored.

Technical detail. Each game record now always has `ban_votes` and `ban_score` (an array, or `null`) when the bans and picks reader runs. The card reads only `ban_votes`; the old flat `ban_vote` list is never used for your votes. The vote reader checks the slot borders, the strip title and the strip boxes first and reads nothing when they are not where they should be. The reader is still 1440p only. Not tested on Linux Mint X11 or KDE CachyOS Wayland in this alpha.

## 0.6.0-alpha.2.1

This alpha shows the bans and picks the tracker read on each game card in the app, sends them with your match uploads, and warns you when a game's bans and picks could not be read. It also writes a short log of the screens seen before each game, so missed screens can be tracked down.

### Highlights

- The open game card now has a **Bans and picks** block: bans by team, the lobby ban, ban votes, hero select and the hero you played. When the reader was off or read nothing, a short line says why, and a link opens the matching row in Settings.
- Each match upload now carries the bans and picks that were read, values only. Matches with nothing read upload exactly as before.
- The team side of each ban is worked out from how the ban bar colours differ, so custom colour schemes work too. When it is not clear, the ban is shown with no team instead of a guess.
- When the reader is on but a game had no pre-game screens, or the bans were read and the hero select was never seen, the app shows a notice. The game is recorded either way.
- The tracker logs each pre-game screen it sees, each save and skip with the reason, and each focus pause and resume, and keeps a one-line summary per game in `pregame-summary.log` in the data folder (last 200 games). It stays on this PC.

Technical detail. Each game record stores a `bans_picks_status` (ok, partial, no_frames, frame_size, pack_missing, pack_failed, reader_failed, reader_off); older rows read as none. The upload's optional `bans_picks` object holds up to 4 bans (team own, enemy or none), the lobby ban, up to 6 picks, up to 6 ban votes and the recognizer, with no confidences; servers that do not know the field ignore it. Ban team side: the bars must split two and two into hue groups, a bar near both groups goes to the nearer one, and the own-team ring on hero select or ban vote picks the own group; rings that disagree give no team. The bans and picks notice is published once per game. Not tested on Linux Mint X11 or KDE CachyOS Wayland in this alpha.

## 0.6.0-alpha.2

This alpha adds two things for everyone. The tracker now reads the bans and the hero picks before each game on 1440p screens and keeps them on the game record on this PC, and it pauses its reads while another window is in front of Overwatch. If either one cannot work on your PC, games are still recorded and the app tells you why.

### Highlights

- **Read bans and picks** (Settings > Troubleshooting, on by default) reads the ban results, hero select and ban vote screens once the game starts. It needs the `bans-picks-v1.tar` pack and a 2560x1440 screen. With no pack, an install not linked to a site account, another resolution or a failed read, the game is still recorded and the app shows a warning. Nothing from it is uploaded yet.
- **Only capture while Overwatch is in front** (on by default) pauses reads while another window has focus. A short alt-tab never ends or splits a game. Where the tracker cannot tell which window is in front, it keeps capturing and the top bar says so.
- The opt-in screen saves around each game (the **Save screens around each game** switch, off by default) catch the roster and the ENTERING GAME loading screen more reliably, at any resolution and for 5v5 and 6v6, and keep a screen seen before the game folder exists for the next game. They change nothing unless the switch is on, and the pictures stay on this PC.

Technical detail. Focus gate: `capture_only_on_screen` in `config.toml` is the switch. Poll and Tab reads pause while another window is focused; where the focused window cannot be read, capture goes on and the status file says `unreadable`. niri is read over its IPC socket, KDE Plasma Wayland through a small KWin script, X11 through `_NET_ACTIVE_WINDOW`. While a game runs, the top bar says Paused while Overwatch isn't in front, or Can't tell which window is in front (which opens the setting). Roster saves: the roster is checked before the other pre-game screens, so they no longer hide it, and it must show on two polls in a row (no missed poll between) before it is saved at the default 1.5 s polls; at polls 3 s or more apart (ocr-v1's 4 s) one poll is enough, since the roster is up only about 7 s. The interval is the median of the last three poll gaps, so one missed poll does not count as a slow cadence.

Technical detail. Bans and picks: the daemon holds the last ban-results, hero-select and ban-vote frame in memory (about 3 to 4 full frames, up to about 45 to 60 MB) and, at the game's first record, reads them once with cv-v1 and stores one JSON string (`bans_picks`) on the game. Frames only count for a game that started at most 30 minutes after they were seen. `bans_picks_reader` in `config.toml` is the switch; `STAT_TRACKER_BANS_PICKS_RECOGNIZER=off` overrides it. The result is not uploaded yet. Not tested on 1080p, other UI scales, colourblind filters or non-English clients. A tracker that now asks for eight packs makes nine requests on a first install. Against a site still on a pack burst of 8, the last pack gets one 429 and arrives after about 11.75 s; the site update that raises the burst to 16 removes that wait.

Technical detail. Roster rule: header bars searched from 0.15 to 0.31 of the height, left bar x 0.067 to 0.361, right bar x 0.64 to 0.93, at least 75 percent near-white rows, bar height 0.02 to 0.065 of the height, clean (non-white) above, below, between and outside the bars, header score at least 0.25; colour strips at x 0.386 to 0.404 and 0.596 to 0.614 under the header, at least 0.30 of their pixels with chroma (max minus min channel) over 55. Both parts must pass; the old bans and map banner parts are gone. Pending slot: the latest loading frame is held in memory (the one frame the saver already held for it) and the latest roster frame seen with no game folder is staged on disk as a hidden `.pending/.roster.png.staged`; each is saved into the next game folder at its first pre-game read (a map vote, hero ban or hero select, not a hero select between rounds; a loading frame saved at a map vote is replaced by a later pass before the game start), counts in the 20-game limit like any other screen, and is dropped (the staged file deleted) after 3 minutes with no game folder, when the game closes or capture stops, and at shutdown. The loading and roster checks now also run with no game folder open, for this slot, but not while a match is in progress (the open game has no result yet and its scoreboard was read in the last 3 minutes); the skip ends at once, until the next scoreboard read, on an outcome read, a sure end title, the end-reel hint or any map vote, hero ban or hero select read, so a missed result never holds the next game's screens off for more than 3 minutes. The 20 second wait for the game start after the loading screen is gone. A game start shows two loading screens: ENTERING PREGAME before the map vote or ban vote, and ENTERING GAME just before the roster. The ENTERING PREGAME screen splits into two words of near equal width (about 0.97 on one real frame), so the word rule turns it down like APPLYING UPDATE and it does not fill the loading slot; if it ever passed, it would be saved at the map vote and the later ENTERING GAME frame would replace it at the game start. Not yet checked on real frames from more PCs, other UI scales or colourblind filters.

## 0.6.0-alpha.1.4

This alpha improves the opt-in screen saves around each game (the **Save screens around each game** switch, off by default). The tracker now saves the ENTERING GAME loading screen and the roster and map screen as two separate pictures, keeps the frames it nearly saved so the checks can be tuned, and labels real Victory and Defeat titles after a match as the end title. Nothing changes unless the switch is on.

### Highlights

- The roster and map screen before a game is saved as `roster.png` when it first shows and `roster_last.png` as its last frame, once per game, next to `loading.png` for the ENTERING GAME screen. Neither one stands in for the other.
- The roster check looks at the layout, not at the number of player rows, so 5v5 and 6v6 rosters both match: at least 2 of 4 parts (the team headers, the role strips of the team columns, the bans, the map banner) must pass, and one of them must be the team headers or the bans.
- Frames that came close but were turned down are saved as `rejected_loading.png`, `rejected_ban_results.png` or `rejected_roster.png`, with a debug log line giving their numbers. A game folder holding only such frames has its own cap of 5 folders and never counts toward the 20-game limit, so it cannot push out a real game.
- After a match, real Victory and Defeat title frames are labelled `end_title` in `postgame.json`, from the title's first frame on, and so is a frame saved with no read just before an end title read.

Technical detail. The roster parts are measured as shares of the 16:9 game area: the white TEAM 1 and TEAM 2 header bars, level and about 0.047 of the height; the coloured role strips on the columns' inner edges just under them; the red ban icons or the BANNED HEROES label; the white map name or the orange logo ring. The columns and the map banner alone are not enough, since post-match screens pass those two. While the roster stays up, each poll stages a full-size `roster_last.png` through the writer queue (8 jobs, a job is dropped when the writer is busy), saved when a phase is read or no roster frame came for 4 seconds. The roster is tuned on one real 5v5 frame at 1440p; no 6v6 frame or other resolution is checked yet. The loading rule is unchanged: an ENTERING GAME frame caught mid-fade, with no text drawn yet, is turned down and kept as `rejected_loading.png`, and the APPLYING UPDATE band stays rejected. Turned-down frames get at most one debug line a second per label (the same numbers again only after 30 seconds) and are replaced at most every 10 seconds; a held loading or ban results frame that is dropped is always written. The `end_title` label now comes from a sure end title read on the frame itself, before the second read makes it the match end signal; the post-match summary page is still `after_end`.

## 0.6.0-alpha.1.3

This alpha fixes two mistakes in the opt-in pre-game screen saves and adds the screens after each match to them. The ban results picture can now come from later in the ban results screen, after more of the bans and scores have appeared, and the loading screen picture is only saved when the game starts after it, so the loading screen replaces a game update screen shown before it, and a loading frame with no game start after it is dropped. The loading screen check no longer asks for a minimum text width, which real loading screens failed, so `loading.png` is saved on real games again. Nothing changes while the switch is off, and the switch, Save screens around each game, can now be turned on in Settings.

### Highlights

- The picture is the newest ban results frame that a later frame confirms. When the newest frame might already be the hero select sliding in, the one before it is saved instead, so the picture can still miss the last bans to appear. A single ban results frame right before the hero select title is now saved too.
- New **Save screens around each game** switch under Settings, Advanced, Troubleshooting, so the saves no longer need a config file edit. It is off by default and takes effect after a tracker restart.
- The same switch also saves the screens after each match (the end title, the post-match summary, the rank update) in the game's folder: about one picture a second for the first 30 seconds, then one every 2.5 to 3 seconds, up to 60 a game. A picture that has not changed is skipped, but a still screen is saved again every 5 seconds and every picture is kept in the last 30 seconds, so changed numbers are not lost. The pictures stay on this PC only, under `debug/pregame` in the data folder, and are never uploaded or synced; the same 20-game limit covers them, and with the switch on the tracker can use up to about 144 MB of memory at 1440p and 323 MB at 4K while a game runs.

Technical detail. Ban results: each later poll that still shows the ban results title replaces the held frame and confirms the one it replaced, which is staged on disk as the frame owed a write (a hidden `.ban_results.png.staged` in the game's folder, replaced by each later one). The tracker holds one ban results frame at most, and `ban_results.png` is saved once per game when the next screen shows: the held frame when it is confirmed, the staged one otherwise (one rename), and the staged file is deleted in every other case. A frame showing the hero select title on the very next poll confirms the held frame, first or later (`reader = "new"`; that title is read with no lag, and a half drawn one counts, so a frame without it was still the results). So a single results frame right before the select title is now saved, where alpha.1.2 took it for the select's first frame. A first candidate is also confirmed by any later non-phase frame other than a select title, as before, and a later frame only by the next results frame. A plain frame after a later frame does not confirm it, since it may be the select sliding in under the results title, and neither does a hero select read, the game closing or capture stopping: then the staged frame is saved. So when a plain roster frame follows the results, the frame before the last results frame is saved. A lone results frame right before a hero select read, or before the game closes, is still dropped, since nothing tells it from the select sliding in. Staged and temporary files left by a run that stopped mid-game are deleted when the tracker starts with the switch on and when the next game folder is made, in the pre-game folder and in every game folder, together with a game folder they leave empty; a folder holding only such files never counts toward the 20 games and never pushes a saved game out. The title shape rule is unchanged: the title area is only the BAN RESULTS text, and the icons are below it, so a fully revealed screen passes it as before. The 15 seconds plus one poll interval run from the first candidate frame, so a replacement does not extend them, and both frames are dropped when they run out or the ban comes back. Loading: the pre-game saves now also check that the ENTERING GAME strip has one line of white text, centred across the screen and down the strip, at most 0.50 of the width and 0.10 of the height, with at least 24 glyph samples so that a strip with no text yet (the fade-in) fails. There is no minimum width: on real frames the ENTERING GAME text is about 0.17 of the width and an APPLYING UPDATE band about 0.19, too close to tell apart (an earlier 0.25 minimum failed every real loading frame). The text is split into words at gaps of at least 0.0045 of the width, and exactly two words whose second is at least 0.70 as wide as the first are rejected: APPLYING UPDATE is about 0.74, ENTERING GAME about 0.61. Of three clusters, the end one across the wider gap is left out as the spinner only when it is spinner-sized, at most 0.045 of the width and 0.10 of the height (about 1.5 times the test stand-in spinner, 0.03 wide and as tall as the text); the bound is width and height only, with no shape limit, since the real spinner is already about 1.38 as wide as tall and a partly drawn one can be flatter, while the real second words (GAME about 0.053 of the width, UPDATE about 0.065, measured on real 1440p frames) stay above the 0.045 width limit; otherwise the band is not two words and passes the word rule. Any other text passes, and an update band that passes is dropped by the game start rule when ENTERING GAME follows it. The word rule is tuned on the English texts; on other clients only the game start rule applies. So `loading.png` is no longer written at the first frame that passes: the latest passing frame is held in memory (one frame, replaced by the next one, nothing written per poll), and it is saved once, only when the game starts: a hero ban or hero select read within 20 seconds of it (real games read it about 13.5 s after the last pass at 1.5 s polls and 16 s at 4 s polls). So the ENTERING GAME screen after an update band replaces it, even with a frame between that fails the check. A loading frame with no game start after it is dropped and nothing is written: when 20 seconds pass with no hero ban or hero select read (the menu, a lobby), when the game closes, capture stops or the tracker stops (a clean shutdown drops it too), or when a map vote is read after it (a requeue's vote starts the next game). The loading screen is then still looked for, so a later ENTERING GAME frame in the same game is saved. If the tracker is killed, crashes or loses power between the loading screen and the game start, that game's `loading.png` is lost; the game's other screens are saved as they happen and are not affected. If the writer's queue is full at the game start, `loading.png` is lost like any other dropped screen and is not looked for again in that game. An update band that passes the word rule and is not followed by an ENTERING GAME frame before the game starts (the game starting right after it) is saved as `loading.png`: an accepted limit. The real-frame check is the opt-in `SCUFFED_LOADING_FRAMES_DIR` run, which now also prints the word count and ratio, and the same folder fails a test, printing the measured numbers, on a machine whose `entering_game*.png` frames fail the check or whose `applying_update*.png` frames pass it. The plain loading check is unchanged, and nothing else used it.

Post-game screens: with `debug_save_pregame_screens` on, a match end opens a save window when the poll confirms an outcome (two reads of the same word, as before; the match end detection is unchanged) or the open game gets its outcome. While a game runs the tracker keeps a ring of the last polled frames (5 s plus one poll interval, at most 5 frames, 2 to 3 with ocr-v1), because the confirming read comes a poll or more after the first end title frame, and the accolade screen lasts only about 20 seconds. With no game running (the tracker started mid-match, or no session opened), a frame read as an end is held the same way until the next poll confirms it or reads no end. When the window opens, the ring frames that young are saved first. Time zero is the first of them read as a match end (an outcome read or the end-reel hint), else the confirming poll. Then a frame is taken about every second for 30 seconds and about every 2.5 to 3 seconds after, until 90 seconds after time zero, 60 frames, or a map vote, hero ban, hero select or loading screen (the pre-game saves' ENTERING GAME check, which also runs while the window is open; the frame showing it is not saved). The sampling alone reaches about 54 frames in the 90 seconds, so the cap does not cut the rank update. Faster polling: with the switch on, the post-game window polls faster than the regular poll, about once a second for up to 90 seconds after each confirmed match end (the default poll is 1.5 s). These are ordinary polls: they run the same detectors as every other poll, so they also feed the match end and result reads, the stability gate and the rank crop. The poll loop brings its next tick forward to when the next frame is due, counted from that tick's poll so the steps do not drift by the grab and analysis time, only when the tick handed over a frame, never sooner than 250 ms, only while the window is open, and only where the route polls every tick then (a screenshot route's slower floor out of a match stays). A tick whose analysis panicked or that kept no frame is not brought forward: the next tick is the regular one, so a failing frame never polls again at once. In the slow part the 1.5 s poll therefore samples every second poll (3 s). With ocr-v1 (4 s polls) the window polls every second for 30 seconds, then every 2.5 seconds (the step from the last fast sample is already a 2.5 s one). With the switch off nothing changes: no ring, no thumbnails, no tick brought forward. Dedup: a frame is skipped when a 32 by 18 grey thumbnail of it differs from the last saved one's by at most 2 grey levels on average, unless the last saved frame is 5 seconds old (a still screen whose counters or rank values change too little for the thumbnail is saved again every 5 seconds), and from 60 seconds after time zero, the last 30 seconds of the window, every sampled frame is saved. Files: `postgame_01.png` to `postgame_60.png` at full size, in the game's pre-game folder when that folder is the game's own (the first game seen open that opened no earlier than 3 minutes before the folder was first seen, and not passed over by an earlier window), its last pre-game screen showed within 45 minutes, and no earlier window this run wrote to it, else a new folder; so a game with no map vote or ban folder of its own never lands in an older game's folder. Plus `postgame.json` with each written file's seconds from time zero and a label from the detector's own reads on that frame (`end_title`, `accolades`, `rank_update`, `end_reel`, else `before_end` or `after_end`; the rank word is read only once it held still since the poll before, so a frame with no read of its own saved on the poll right before a rank update read is `rank_update` too, and the sidecar notes after it carry that label), time zero as a UTC time (`time_zero_utc`), the confirming poll's time and why the window ended. The sidecar is written on the writer thread after the frames before it and lists only the PNGs on disk, so a failed write is not listed. The final note, with why the window ended, is never lost to a full queue: it is sent again on each later poll and, waiting up to the shutdown deadline, at shutdown. These labels and the dedup rules are not checked against real frames yet. Each frame is one job for the existing pre-game writer and its bounded queue; a full queue logs "saved screens dropped (pre- or post-game)". If the writer thread has ended, the post-game saves stop: no ring and no thumbnails. Each window logs one info line when it opens (folder, time zero) and one when it ends (folder, frames, why). The ring holds frames only while a game runs with no window open (or one frame read as an end with no game running), and is dropped when the window opens or the game ends; the open window holds no frame, only one thumbnail. With the switch on the ring and the writer's queue take up to about 144 MB of memory at 1440p and about 323 MB at 4K (5 ring frames plus up to 8 frames waiting in the queue, 13 in all; the ring alone about 55 MB and 124 MB; about 192 MB and 431 MB on capture routes that keep an alpha channel, such as X11). It is memory only: no post-game frame is staged on disk. The game closing and shutdown end the window and write the sidecar. A failed capture does not end it, since it may be one poll; the 90 seconds still do. The folders count for the same 20-game retention. The cleanup of the hidden staged pre-game files (`.ban_results.png.staged`) removes only hidden `.staged` and `.tmp` leftovers, never a post-game picture or sidecar. A post-game write goes through a hidden temporary file (`.postgame_NN.png.tmp`, `.postgame.json.tmp`) and a rename; after a crash those are deleted with the other leftovers at start and when the next game folder is made, and a game folder holding nothing but leftovers never takes one of the 20 places, so it never pushes a real game out.

Settings: the **Save screens around each game** switch writes `debug_save_pregame_screens` in `config.toml` at once. It is tagged After restart, since the tracker reads the key when it starts; until then it counts as a change waiting. The closed Troubleshooting row's summary says whether it is on (`screens around each game on`). Its help adds the screens after each match and the size: up to about 4 to 7 GB for 20 games at 1440p and about 9 to 15 GB at 4K (up to 60 post-game and about 8 pre-game frames a game, 3 to 5 MB each at 1440p, about 2.25 times that at 4K).

## 0.6.0-alpha.1.2

This alpha adds an opt-in switch that saves pictures of the pre-game screens on your PC, so we can tune the detection of them, and a Settings line that tells you who can see your stats on the website. Nothing changes unless you turn the switch on, and the Settings line appears only when you are signed in.

### Highlights

- New config switch `debug_save_pregame_screens`, off by default and local only. It saves PNGs of the map vote, hero bans, ban results, hero select and loading screens, and keeps the newest 20 games.
- The ban results screen is found by a built-in title shape check, or by your own example screenshots in `templates/pregame/ban_results/`.
- The Website card in Settings shows a read-only line saying who can see your stats, taken from the stats visibility setting on the site.

Technical detail. Pre-game saves: set `debug_save_pregame_screens = true` in the config file (there is no Settings toggle) and restart the tracker. Each game gets a folder under `debug/pregame/` named by its UTC start time, holding the first and last frame of the map vote, the hero ban and the hero select, one ban results frame and the loading screen. A small `.order` file remembers which folders are newest, so a wrong clock does not delete the latest games, and only real folders with an exact name are ever removed. The files are written by one background thread with a small queue: if it falls behind, frames are dropped and the poll loop never waits. Nothing uploads, syncs or reads the pictures, and they are not blanked, so they show other players' names. Expect about 0.5 to 0.8 GB for 20 games at 1440p. Turning the switch off leaves the folder as it is. With it off there is no extra work and no new files.

Ban results: the screen cannot be told by timing alone, so a frame counts only when its title area matches. With no examples installed, a built-in shape check on the title (bright, centred text on a dark ground) decides. Put regular `.png` examples of the screen in `templates/pregame/ban_results/` (restart after adding them, at most 16 are read, `.jpg` files and symlinks are ignored) and the title must match one of them instead. The frame is kept once one more non-phase screen follows it, within 15 seconds plus one poll interval, and dropped if the bans come back. The loading screen is found by the ENTERING GAME strip.

Settings: the Website card reads `stats_visibility` from the site's daemon-config route with your saved token and shows one grey line, for example that your stats are shown to signed-in crew members only. The line is hidden when you are signed out or uploads are off, and when the site does not answer, is an older version without the field, or sends a value the tracker does not know. A failed check never pauses uploads. Changing the setting happens on the site, and the line updates the next time Settings is opened.

## 0.6.0-alpha.1.1

The tracker uses far less memory over long runs and no longer does work for the desktop app while the app is closed. Each game's hero history is now stored once instead of on every capture of the game, so the stat store grows more slowly; your games, heroes and totals look the same as before.

### Highlights

- Memory stays flat over days of running, with or without games (it used to climb past 1 GB).
- The game list file the app reads is about 0.5 MB instead of about 10 MB, and is written only while the app is open, after each finished game, at start and at stop.
- On its first start, alpha.1.1 keeps a copy of your stat store next to it before it moves any hero data.

Technical detail. Memory: glibc allocator limits (at most 2 arenas, a 1 MiB mmap threshold, a 4 MiB trim threshold, `malloc_trim` every 5 minutes; a `MALLOC_*` or `GLIBC_TUNABLES` setting of your own wins, and `STAT_TRACKER_MEMTUNE=0` turns them off), no more rewrite of `matches.jsonl` on every capture, and a small `live_snapshot.json` (the newest row of each game, every session, pending deletes) written only while the app runs (also when it sits in the tray), after each finished game, at start and at stop.

Hero timeline: each game's hero timeline (swaps, confirmed and dismissed segments) is one record in a new `hero_timeline` table instead of a copy on every capture row, so a Tab capture writes one record, not every row of the game. On the first start the tracker copies `stats.surrealkv` to `stats.surrealkv.pre-timeline-<date>` (it needs twice the store size free; without the space or the copy, it keeps the old layout and tries again at the next start), then fills the table from the rows and writes a `store_meta:schema` marker last. Until the marker is there, the rows stay the source of truth. Rows are not changed, so games from before the update keep their own copy, and a game that never had a stored timeline keeps showing what it showed before. Saved-pack hero names are fixed in pages at start instead of loading the whole store. Once the move is done, only the newest `pre-timeline` copy is kept. "Delete all local match data" and the uninstaller also remove it.

Going back to alpha.1: games from before the update show as before; games played on alpha.1.1 show their raw hero and no swap history there. An alpha.1 vacuum (automatic at start when the store is over 32 MiB, or Settings, Stored data, Compact stored data) drops the new tables. Back on alpha.1.1 the tracker takes a new copy and rebuilds the timelines of older games from their rows; the timelines of games played on alpha.1.1 are lost (the `pre-vacuum` copy keeps them until the next vacuum). A segment confirm or dismiss made on alpha.1 for a game that already has a timeline record is not seen back on alpha.1.1 (the record wins). To undo the move completely: stop the tracker, move `stats.surrealkv` aside, and rename `stats.surrealkv.pre-timeline-<date>` to `stats.surrealkv`.

## 0.6.0-alpha.1

This is the first alpha of the 0.6 line. The desktop app has a new look with new Overview, Games, Heroes, Maps and Seasons tabs, and a Settings page rebuilt around the new config keys. It is an alpha: it installs on the alpha channel, and the stable channel keeps offering 0.5.x.

### Highlights

- New Overview tab with your session, newest game, season and top heroes, with filter chips to narrow them down.
- New Games tab with a table of your games, filter chips and a row you can expand for the full board.
- New Heroes, Maps and Seasons tabs, with win rates that wait for enough games before they claim anything.
- An alpha install is never offered a 0.5.x build, and Settings shows "No limit" under a Session window too big to matter.

Technical detail. The tab pages live in `stat-tracker-ui`. Update checks keep an alpha install on the alpha channel and compare prerelease versions by semver, so `0.6.0-alpha.1` is newer than every 0.5.x and the next alpha is offered. A package install (for example the `scuffed-stat-tracker-alpha-bin` AUR package) is told to update with its package manager. The Session window hint shows "No limit" from one year (31536000 s) up. The notes below this line were collected for the 0.6 line before this version was cut.

### Fixes

- Stopping the tracker, and its restart after an update, now waits for the stat store to finish closing, so the next start opens it straight away instead of replaying its log. An upload still running at the stop, or one the server is slow to answer, gets a short wait and is then stopped, so a stop takes under 2 s; any game it had not finished sending stays queued and goes up on the next start.
- Settings, Stored data, Delete all local match data now also removes the saved screen-share permission (`screencast-restore-token` and its `.tmp` file in the data folder). Before, the file stayed, so the next share opened without asking. Now the next share asks again. Settings, debug images and logs still stay, and nothing on the website is deleted.
- The low-RAM config example in the README now loads when copied. A `config.toml` must set `data_dir`, and the example left it out, so the tracker could not read the file. The example now sets it, the `data_dir` row of the Config table says it is required, and a test checks that every config example in the tracker and desktop app READMEs loads.
- When config.toml has a mistake in it, the error in Settings and in the tracker log no longer quotes the broken line. It names the line and column instead, so your sync token can no longer show up in an error message, a screenshot of Settings or a log you send in.
- Sync now follows a redirect only when it stays on the website address you set in Settings (same http or https, same host, same port). A redirect anywhere else stops the upload with a message to set the Website URL to the address the site uses, so your token and your games are never sent to a server you did not pick. The desktop app's token check, sign-in link and report upload follow the same rule. Before, such a redirect could also pause sync as if your token had been rejected.
- A `[sync]` section in config.toml without a token (or with an empty one) now just means sync is off. The rest of your settings load as usual, and the setup guide or Settings can add the token later. Before, the whole file was treated as unreadable: Settings would not save and the tracker would not start. A token with no website address is still reported as a mistake, so the token is never dropped. A token given with `--token` or `SCUFFED_TOKEN` uses the website address from that section, and the tracker log warns when a `[sync]` section has no token (for example a misspelled key).
- An empty `--token` or `SCUFFED_TOKEN` (for example `SCUFFED_TOKEN=` in a service file, or only spaces) no longer replaces the token in config.toml. Before, the tracker then sent an empty token, the site said no, and sync paused. A blank value now counts as not given, the same as an empty token in the file, so the token from config.toml is used. A blank `--server` or `SCUFFED_SERVER` is ignored the same way. A real token given with `--token` or `SCUFFED_TOKEN` still wins over the file.
- A token given with `--token` or `SCUFFED_TOKEN` now has spaces and line breaks around it removed, and so does a `--server` or `SCUFFED_SERVER` address. A token read from a file, for example `--token "$(cat token)"`, ends with a line break. Before, sync then could not send the token at all, and the first start wrote the token with the line break into config.toml. A token without spaces around it works the same as before.
- When the website redirects the desktop app to a different address, the setup guide's token check, the sign-in link and the report upload now say so and tell you to set the Website URL to the address the site uses. Before, they only said "Could not reach the site", which did not tell you what to fix.
- The redirect message now names where the site redirected to: its http or https, host and port, for example "The site redirected to https://www.example.com. If that is your site's new address, set the Website URL in Settings to it." The tracker log says the same. The rest of the address (any user name or password, the path and anything after it) is never shown. When the address is not known, or is longer than 200 characters, the message says "a different address" as before.
- In the setup guide, the redirect message now says "set the Website URL above", because the Website URL field is on the setup guide page itself. Before, it said "in Settings". The report upload still says "in Settings", where its address is set.
- The log warning that a `[sync]` section has no token now shows once per run. The desktop app reads config.toml again about once per game, and each read logged the same warning again. The tracker still warns once when it starts.
- A report now hides the site address in both its forms, with and without `www.`, and on any port. Before, when the site redirected sync from `crew.example` to `www.crew.example`, the log line in the report kept the `www.` part next to the placeholder, and a redirect from `www.crew.example` to `crew.example` was not hidden at all. Other names under the site, such as `api.crew.example`, are now hidden whole too (before, only the `crew.example` part was). The address is also hidden when it is written with the site's international (Unicode) name or its `xn--` form, when it is percent-encoded inside another link (`https%3A%2F%2Fcrew.example`), and when the Website URL in Settings ends in a dot. A Website URL with no real host in it, such as just `https://`, no longer hides every `https://` in the report. Names that only look like the site, such as `notcrew.example` or `crew.example.other.com`, are left as they are.
- A report now also hides the site address in more of the ways it can be written. This covers a link percent-encoded more than once (`%252F%252Fcrew.example`, up to eight layers), percent-encoded letters, including UTF-8 ones (`%63rew.example`, `cr%C3%ABw.example`), invisible characters inside it (zero-width characters, the word joiner, the byte-order mark, the soft hyphen and the like), fullwidth letters (`ｃｒｅｗ.example`), and dots written as `。`, `．` or `｡`. A link whose address is percent-encoded (`https://%63rew.example/page`) is now hidden whole. An international site name with combining marks, such as Thai tone marks, a Tamil or Devanagari virama or a decomposed `ë`, is now read whole, so the report hides it in both its own script and its `xn--` form, however it was typed in Settings. A Website URL typed with one of those dots works too. An encoded `www%2E` in front of the address and an encoded `%3A` port after it are hidden with it, where before they stayed next to the placeholder. A Website URL with fewer than two letters or digits in its address (such as `。`, `%` or `https://a。`) no longer hides every such character in the report. An IP address such as `http://[::1]:3030` is still hidden. Building a report is also much faster when the log names the site many times: the scrub of a log with 100,000 mentions went from about 17 seconds to under one second in a test build. Names that only look like the site are still left as they are.

### Technical detail

- Six new config.toml keys for the 0.6 Settings page: `player_names`, `live_upload`, `rank_reader`, `share_stat_pictures`, `share_report_pictures` and `capture_only_on_screen`. Only `live_upload` is read so far: off leaves the tracker with no upload client. Games stay queued, and edits and deletes made in the app wait too, until uploads are turned back on and the tracker restarts. Each is left out of the file at its default, so an older file loads and saves back unchanged. A 0.5 build ignores them, so after a downgrade `live_upload = false` stops no upload. Most 0.5 Settings saves rewrite config.toml without them, so after upgrading again they are back at their defaults. When `share_report_pictures` is wired, its default of off will change which pictures a misread report sends.
- The 0.6 Settings page shows no row yet for Upload games after each match (the tracker reads `live_upload` when it starts, so set it in config.toml by hand for now), nor for a key nothing reads yet: Read my rank after Comp games, Share stat pictures, Report pictures, Only capture while Overwatch is on screen, and more than one in-game name (In-game names keeps one name, and a new one replaces it). Their keys still load and save as before, and a value set by hand in config.toml counts toward no summary, After restart tag or "changes waiting". The other rows come back as the tracker or the app starts reading each key.
- Library split, first step (0.6 N4): config, parse, setup, perf, perf_log, host_probe, replace, proc_id, fs_mode, omp, sandbox, hero_auth, model, version, suspect and ocr_status now live in a crate of their own, `stat-tracker-core`. Their log target changed with it, from `stat_tracker::config` to `stat_tracker_core::config` and so on. The default log filter (`stat_tracker=info`) still shows them, because a filter target matches by prefix. A custom `RUST_LOG` that names one of these modules needs the new name: `RUST_LOG=stat_tracker::config=debug` becomes `RUST_LOG=stat_tracker_core::config=debug`.
- The unused `stats` module of the tracker library is removed. It held `compute_stats` (win rates, per-hero, per-role and per-map aggregates) for the old Dioxus desktop app; the Iced app computes its own aggregates (`stat-tracker-ui/src/aggregate.rs`), and nothing else called it. Nothing stored, uploaded or shown changes.
- Board layout moved (0.6 lane D): the row scan, team size, scoreboard preflight and highlighted own row moved from `detect::hero_portrait` to `frame::layout`. Their log lines (`row scan via saturation dips`, `spectral pitch rejected`, `detected player row via background brightness` and the others) now carry the target `stat_tracker::frame::layout`. The default log filter still shows them. A custom `RUST_LOG` that names the old module needs the new name: `RUST_LOG=stat_tracker::detect::hero_portrait=debug` becomes `RUST_LOG=stat_tracker::frame::layout=debug` for these lines. The portrait matcher keeps logging as `stat_tracker::detect::hero_portrait`.
- Capture modules split up (0.6 lane C): some capture log lines now carry a new log target. The screen stream moved under `stat_tracker::capture::stream`. `stat_tracker::capture::screencast` is now `stat_tracker::capture::stream`, with the share open and the portal-unavailable warning in `stat_tracker::capture::stream::session`, the decline warning in `stat_tracker::capture::stream::policy` and the debug compare pair in `stat_tracker::capture::stream::fit`. `stat_tracker::capture::stream_pause` is now `stat_tracker::capture::stream::pause`, and `stat_tracker::capture::portal_backend` is now `stat_tracker::capture::stream::portal_backend`. `stat_tracker::capture::pw` is now `stat_tracker::capture::stream::pw`, with the PipeWire thread and its callbacks in `stat_tracker::capture::stream::pw::thread` and the library load in `stat_tracker::capture::stream::pw::ffi`. Backend selection logs from `stat_tracker::capture::select` (was `stat_tracker::capture`), the output geometry cache from `stat_tracker::capture::outputs` (was `stat_tracker::capture::portal`), the KDE direct probe (its available, failed and retry lines, and the NVIDIA warning when the Plasma version cannot be read) from `stat_tracker::capture::kwin::probe` (was `stat_tracker::capture::kwin`), and the screenshot portal's warnings about an unanswered request (overdue, a possible permission prompt, the portal gone, given up) from `stat_tracker::capture::portal::answer` (was `stat_tracker::capture::portal`). The messages and their levels are unchanged, so the default log filter (`stat_tracker=info`) shows the same lines as before: the moved info and warning lines (such as the KDE direct probe's available line and the portal compare pair) still appear, and debug lines (such as the output geometry cache and the KDE direct probe's failed and retry lines) stay hidden unless a filter asks for debug. A filter target matches by prefix, so a custom `RUST_LOG` that names `stat_tracker::capture`, `stat_tracker::capture::kwin` or `stat_tracker::capture::portal` still covers the lines that moved into its submodules. Only a module whose prefix changed needs the new name. The old stream modules (`stat_tracker::capture::screencast`, `stat_tracker::capture::stream_pause`, `stat_tracker::capture::portal_backend` and `stat_tracker::capture::pw`) are now under `stat_tracker::capture::stream`: `RUST_LOG=stat_tracker::capture::screencast=debug` becomes `RUST_LOG=stat_tracker::capture::stream=debug`, which also covers its submodules. The output geometry lines left `stat_tracker::capture::portal` too: a filter for them names `stat_tracker::capture::outputs`.
- Tab key input and the game-process check moved out of `detect` (0.6 lane D): the keyboard reader now logs as `stat_tracker::input` (was `stat_tracker::detect`) and the game-process gate as `stat_tracker::game_running` (was `stat_tracker::detect::game_running`). That covers the keyboard lines testers send in, among them the WARN lines for a keyboard another program grabbed exclusively, `listening on keyboard device` and `keyboard set changed`, and the `game process detected` lines. The messages are unchanged, and the default log filter (`stat_tracker=info`) still shows them. A custom `RUST_LOG` that names the old modules needs the new names: `stat_tracker::input` for the keyboard lines and `stat_tracker::game_running` for the game-process lines.

## 0.5.0

0.5.0 is the first stable release since 0.4.24 and brings together everything from the 0.5.0 alphas and release candidates. The tracker now reads scoreboards with its own reader by default, with player names from the downloaded `names-v1` pack, and reads a board with classic OCR when its own reader finds nothing. Screen capture works on KDE Plasma and GNOME on Wayland, and you can report a game the tracker got wrong straight from the app.

### Highlights

- On KDE Plasma the screen is shared once with the cursor hidden, the stream pauses between grabs, and Plasma 6.8 or newer can use KDE direct with no share dialog. With two monitors on KDE you pick which one the tracker watches.
- The result comes only from the VICTORY or DEFEAT word on the end screens, a Tab is timed from the moment you press it, and a game you crash out of and rejoin stays one game.
- Sync sends a big backlog in smaller batches, a game the site refuses is set aside with a Retry button while the rest still upload, and a game you delete in the app is removed from the site right away.
- The first launch opens a setup guide. An update installed from the app switches over after the current game is saved, and AUR or other package installs are told to update with the package manager.

The tracker code in 0.5.0 is the same as in 0.5.0-rc.9; only the version number changed. The notes for each step are in the 0.5.0-alpha.1 to 0.5.0-rc.9 sections below. If you stayed on the stable channel, this is the first 0.5.0 build the app and bootstrap.sh offer you, and the new reader, the name pack and the capture changes all arrive with it.

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/stat-tracker-v0.5.0/crates/stat-tracker/dist/bootstrap.sh | STAT_TRACKER_TAG=stat-tracker-v0.5.0 bash
```

Or extract the tarball and run `./install.sh`.

## 0.5.0-rc.9

A red flash on screen during a match, such as Vendetta's effects, could be taken for the DEFEAT screen, and the game was then split in two. The tracker no longer reads a win or loss from screen colour at all: it reads the result word on the end screens, and a Tab that shows the same game still going on keeps it as one game.

### Highlights

- The result comes from the VICTORY or DEFEAT word on the end title, the accolade screen or the rank screen. If you skip all of them, set Win or Loss by hand in the app, as before when no result was read.
- If a game was given a result while it was still being played, and a Tab pressed after that result showed the board still going, the next Tab on the same map whose numbers have gone on rising keeps the game open and clears that result, so the real one is taken when the game ends. A result you set by hand is never cleared this way, also not one set while that Tab is being read.
- A Tab whose second look at the scoreboard fails no longer throws away the board and result the first look had.

### Technical detail

- Colour banner removed (R9-1): `detect_banner` (red or gold covering more than 35% of the middle band, 30 to 70% of the 16:9 frame) is gone, and so is `OutcomeSource::Banner`, which confirmed a result from one frame on the poll (`resolve_word_tick`, `poll_debug_hit`) and supplied a Tab frame's outcome. On 2026-10-22 one poll frame of a Vendetta game was read as Defeat this way, the first Tab after the 75 s grace window opened a new session ("superseded by Tab-opened game") for a board still at 9/8 then 10/9 on the same map, and the real Victory came later from the end title and accolade reads. The poller now confirms a result only on two agreeing word reads inside the 60 s confirm window, from the end title, the accolade screen or the rank screen. A Tab frame still takes its outcome from one read of its own frame, as before: the accolade or rank-screen word (only when the session is old enough), the end title, or the scoreboard OCR header line under ocr-v1. `OutcomeSource` was never stored, uploaded or written into a report kit (only its debug name appears in log lines), so the variant was removed rather than kept. The Tab frame's accolade and rank-screen word reads keep their 5-minute session age gate (`MIN_BANNER_SESSION_AGE`, name kept).
- Same game past the grace window (R9-2): a Tab more than 75 s after a finished game's result used to open a new session at once. When the finished game has a stored row, a top-bar or accolade map, a result the tracker read itself (not one set in the app, and not one restored from a previous run), no held fresh-match board and no rejoin carry, and its last accepted board is at most 120 s old, the Tab's board now decides. The 120 s run from the last accepted board, not from the result, so how often you press Tab decides whether a game is covered. The board is compared when the Tab's top-bar map names the game's map, the own row is identified and not suspect, elims, deaths and damage have a number on both boards, and the last board is mature (elims at least 4, deaths at least 2 and damage at least 1500, so a short quick-play backfill is never continued). It must have no column below the last board except at most one by an OCR-sized step (one count of elims, assists or deaths, or a tenth of damage, healing or mitigation), and growth under the rate ceiling. If two or more columns moved on and Tab was pressed for the last board after the result was recorded (the press counts, not when its report came back: a result can be confirmed while a capture runs), the game was still being played: the board is stored on that game, and its result is cleared on the game and in the store (rows and session go back to `unknown`) together with the result words read for it, so `reader = "new"` does not stamp the old result on later rows. The frame's own outcome is not taken on that Tab. The next confirmed result word sets the result; a word streak from at or before the cleared result is dropped, so a repeated misread needs two new reads. Words read while the false result was held were ignored and are not replayed, so an end screen already past is not read again, and the game then ends without a result unless you set one. If Tab was pressed for the last board before the result, a rise is the last fight before a real end, so it is not taken as evidence: the new session opens and the result stays. If nothing moved on, or only one column, it is a late look at the same board: the game keeps its result, and the board is not stored and does not restart the 120 s. Anything else (another map, no map, a board back near zero such as the next game on the same map, two drops, a missed or rejected frame, a failed capture) opens the new session as before, as of the Tab press, and the closed game is uploaded at once. The new session opens when the Tab's report lands instead of at the press, and only if the finished game is still the open one or no game is open. Known limit: rows already uploaded with the false result keep it on the site, because `unknown` rows are not uploaded, until a result is set on that game again. Logs: `Tab past the post-match grace window: the board decides whether this is the same game`, `Tab past the grace window: board compared with the finished game` (with the verdict), and a WARN `the board moved on after the result was recorded: the game is still being played, result cleared`.
- Failed retry grab (R9-3): when a Tab retry's screen grab fails with an error other than the portal and stream cases already handled, the retries end and the best earlier grab is kept (for example a board the reader refused, with the VICTORY or DEFEAT on its frame), with a WARN `Tab capture retry failed (screen grab or frame analysis): keeping the earlier result`, and no second "gave up after retries" line. The same holds when the analysis of a retried frame fails. Before, that error failed the whole capture and dropped the earlier grab. A failed first grab still fails the capture.
- Tests (R9-4): the missed-capture report for a Tab turned away by a paused or unanswering screenshot portal; a refused board with no outcome outranking an unsure team size that read VICTORY (the refused board is kept, as `tab_outcome_rank` says; its doc now says the unsure frame's outcome is lost then, and an outcome-aware tie-break is left for 0.6); and in the app, the doc comment of `tracker_note` is on `tracker_note` again.

## 0.5.0-rc.8

If the screenshot portal crashes, or stops answering once screenshots have been allowed, the Older screenshot capture method no longer stops all capture until the tracker restarts. A Tab whose scoreboard the new reader refuses is now tried again while you hold Tab. Installs from the AUR or another package are told to update with the package manager, and an update started from the app keeps going if the app quits part way.

### Highlights

- With an NVIDIA card, KDE direct now needs Plasma 6.8.1 or newer, because an older KWin can crash when a screenshot meets any app's screen share, such as Discord or OBS. On Plasma 6.8.0 with NVIDIA the tracker uses the automatic method instead, and Settings says why.
- On an X11 session, Settings offers Automatic and Older screenshot. A saved Screen stream or KDE direct is shown with a warning, and the tracker uses Automatic instead. There is no screen stream to fall back to on X11, so if X11 capture fails there, the app now says that nothing can capture.
- If an Older screenshot request is waiting on a screenshot permission prompt, the app now says a prompt may be waiting, possibly behind the game.
- An in-app update now installs the libraries before the programs, so one cut off part way never leaves new programs beside old libraries. If the app quits during the update, the install still finishes, and the tracker is started again when that update had stopped it and autostart is on. From now on, if you stop the tracker yourself before an in-app update, it stays stopped.

### Technical detail

- Older screenshot (#440): a request is now a direct `org.freedesktop.portal.Screenshot` call on a session bus connection of its own, with the same options (not interactive, not modal). ashpd's request could not be closed before it answered. Every 60 s without an answer the tracker looks again, and an answer that arrives during that look is still used. If `org.freedesktop.portal.Desktop` now has no owner, or a different one from the portal that took the request (a crash or restart), the request is given up. If the permission store says `yes` to screenshots for the tracker (app id `""`), or has no screenshot entry while a request of this tracker has already got a picture, no dialog can be what it waits for, so the request is given up and ordinary polls make no new portal request for a pause: 30 s after the first stall, then 2, 5 and 10 minutes after each later one (#442). Ordinary polls are also what wake the end-of-match result check, so during a pause the result screens are not read either, except by a check that was woken before the pause while a Tab capture runs. Once the given-up request's Close has been answered, a Tab may try during a pause. While that Close is unanswered, no request is made at all, Tab included, for the whole pause and for at least 2 minutes after the give-up, so two of the tracker's requests are never open at once in that time. An answered request ends the pause and starts the steps again at 30 s, and polls turned away during a pause do not count as poll failures. A Tab turned away by a pause, or whose own request is given up, is now a missed capture logged at INFO ("Tab capture missed: the screenshot portal is not answering") instead of an ERROR, and is not retried (#443). Otherwise (the permission is `no` or `ask`, there is no entry and no picture yet, or the store cannot be read) a permission prompt may be up, so the request keeps waiting as in rc.7 and the app shows "A screenshot permission prompt may be waiting, possibly behind the game. Screenshots wait for it." That notice goes away if the request ends without an answer. If the portal's owner cannot be read, the request keeps waiting and nothing changes. A request that is given up is closed with `Request.Close` (bounded at 2 s) and its connection dropped, so a late answer reaches nothing. A file the portal writes for it later is left in place, because the KDE portal names files to the second and removing it could remove another request's picture. After a stall, the app shows "No answer from the screenshot portal. It may have stopped; restarting the tracker or the portal can help." until a grab works on any route, a request is answered, or the route is decided again. These notices end with one period in the app, not two (#443). Only the wait for the answer is bounded: reading, decoding and cropping the file still run under the lock. Before, an unanswered request held the lock until the tracker restarted, so a portal that crashed mid-request stopped all capture.
- Refused Tab boards (#440): with the new reader, a Tab frame whose board the reader refuses (for example "board was not found") is now tried again while Tab is held, like a frame with no full scoreboard. Before, it counted as accepted, so a press queued behind it was dropped and the 3 s debounce started. It ranks below a board the reader takes and above every other result, including a frame whose team size is unsure, so a VICTORY or DEFEAT seen on the first Tab frame is kept when a retry is unclear, as in rc.7 (#443). It logs `Tab frame refused by the scoreboard reader` with the reason. Without the new reader (ocr-v1), or for a board read with the OCR fallback, nothing changes. The debounce and a queued press now follow what the capture did with the board: a board that was recorded, held as a fresh-match board, or kept pending starts the 3 s debounce and drops a press queued behind it; otherwise the queued press runs. A press while a capture reads a board the reader passed is now queued instead of ignored. A refused board can cost one more full read while Tab is held on Older screenshot, and two on other routes. A tap released less than 1 s after the press whose board the reader refused now logs its own hint (#442), "the scoreboard reader refused the board and Tab was released before another grab: hold Tab for about a second", at WARN at most every 10 minutes and at INFO in between, like the hint for a frame with no scoreboard.
- KDE direct on NVIDIA (#437): with the NVIDIA kernel driver loaded (`/sys/module/nvidia` or `/sys/module/nvidia_drm`), KDE direct is unavailable on a Plasma known to be older than 6.8.1, whether or not a screen share is open, because KWin there can crash when a screenshot meets any app's screen share (KDE bug 524840). Nothing is rendered, and the tracker falls back as for any other unavailability, with one WARN and the Settings notice; the reason reads "it needs Plasma 6.8.1 or newer on NVIDIA (found 6.8.0, KDE bug 524840)". Plasma 6.0 to 6.7 already refuse KDE direct, so in practice this changes only Plasma 6.8.0 on NVIDIA. When the Plasma version cannot be read, the rc.7 rule applies (no render beside the tracker's own share), and on NVIDIA the log warns if KDE direct is found available. Without NVIDIA the rc.7 rule stands: nothing renders beside the tracker's own share unless Plasma 6.8.1 or later is known.
- X11 sessions (#437): the session is X11 only on positive evidence, `XDG_SESSION_TYPE=x11` with no `WAYLAND_DISPLAY`. Wayland is detected as before, and anything else (the type unset, `tty`, or `x11` beside a stray `WAYLAND_DISPLAY`) is unknown and keeps rc.7's behaviour. A failed X11 probe is now logged at WARN with its error. On a known X11 session, automatic no longer falls back to the desktop portal, so when X11 capture fails nothing captures and the app shows "X11 capture is not available (<error>); no capture method works on this session". A saved KDE direct or Screen stream is ignored there and not probed: automatic runs, and the app's notice names the saved method and what is used instead. A saved Older screenshot still stands on X11, and `STAT_TRACKER_CAPTURE` is still a deliberate override that fails closed.
- X11 in Settings (#439): on a session the app knows is X11 (the same rule), the capture method row shows Automatic and Older screenshot, and its help line says Automatic captures with X11 there. A saved Screen stream or KDE direct stays visible and selected, with "<method> works only on Wayland. This is an X11 session, so the tracker uses Automatic instead." Older screenshot carries the note "Older screenshot captures the whole desktop on X11 with more than one monitor, so Automatic is recommended." KDE direct notes are not shown there. Wayland and unknown sessions are unchanged.
- Poll failures (#437): a poll grab that fails while the game runs is now a WARN on the first failure of a run, then at most one every 5 minutes, with TRACE in between. Before, every failure was TRACE and said "game may not be running". A held capture lock, a share still opening (every game start on KDE and GNOME), a declined share, a share closed until the game runs, and a poll with no fresh stream frame are not failures. The 5-minute clock is not reset by a success, so grabs that fail and work in turn do not warn every tick. A run that warned logs `poll capture works again` at INFO when a grab works, and the run ends when the game stops.
- Logs (#437): `perf.log` starts only after the single-instance guard is held and after a `--vacuum` run has exited, so a refused second start no longer writes a `setup` line into the running tracker's `perf.log`, and a `--vacuum` run writes none. The `screencast frames received per second` lines divide by the window's real length, fraction included: 19 frames in 1.9 s now reads 10, not 19. The once-a-minute timing line is now `screencast timing (totals since the share opened): ...`, because its counts are totals since the share opened. The `perf.log` compositor CPU also counts cinnamon, muffin, xfwm4, marco, picom, compiz, budgie-wm, gamescope (and gamescope-wl) and cosmic-comp, and finds Xorg when it runs as `X`.
- Site requests (#437): every request through the tracker's sync client (uploads, daemon config) and its reader pack client (pack list and files) now sends `User-Agent: scuffed-stat-tracker/<version>`. The app downloads reader packs through that same client, so it sends it too. The app's other site requests (token check, device link, reports, seasons) do not yet.
- Release list (#438): `bootstrap.sh` reads the GitHub release list 100 at a time, up to 5 pages, and stops once it has a stable release with the tracker download or a page comes back short. Before, it read only the newest 20, and site releases share that list, so the stable tracker release could drop off it and a fresh install would get a prerelease, or fail with `STAT_TRACKER_CHANNEL=stable`. If a later page fails, the pages already read are used; if they hold no stable release, the default and stable channels stop with a message instead of installing a prerelease. If no list can be read at all, the error says so.
- Interrupted installs (#438): `bootstrap.sh` and `install.sh` ignore SIGPIPE and never fail on a log write, so an install keeps going when the app that started it quits (an install run by a 0.4.24 app died when that app quit). `install.sh` installs the bundled libraries before the binaries, so an install cut off part way never leaves a new tracker or app beside old libraries; old libraries it replaces are removed after the binaries. `bootstrap.sh` puts SIGPIPE back to the default before it runs a tag's own script, so older tags print no `Broken pipe` lines, and `install_path_named` now reads its whole list for the same reason.
- Restart after an update (#438): when it installs the service, `install.sh` starts it again only when all of these hold: autostart is on, the service is stopped (not failed), the new tracker passed its `--version` check, it stopped no earlier than 2 minutes before `bootstrap.sh` began (`STAT_TRACKER_BOOTSTRAP_STARTED`) and not later than now, and the graphical session is up. That covers the in-app updater's own stop when the app quit before it could start the tracker again. A plain `./install.sh` run never starts it, and neither does an update started from the app while the tracker was stopped: the app tells the installer the tracker was not running, so a tracker the player stopped stays stopped (#443). An update started from an older app does not tell it, so there the 2-minute window above still decides. The start does not wait (`--no-block`), and a failed start only warns.
- Release notes (#438): the notes for a stable tag now list the commits since the previous stable tag, not since the last rc. The `Update from the terminal` text now says to prefer the Update button in the app, and to use the terminal if it fails or does not offer the release, because an older app shows these notes inside its own Update offer.
- Package installs (#439): at start the app asks once, off the window's thread, which package owns the running app (`pacman -Qo` or `dpkg -S`, given up after 5 s). For a package install, the update banner and the Settings row say "Installed from a package: update with your package manager, for example `paru -Syu` or `yay -Syu`." (on apt, `sudo apt update && sudo apt upgrade`), with no install command, no Copy button and no Update now. Until the check answers, the banner and the Settings row show "Checking how this app was installed…" in place of the command, with Update now and Copy off. Other installs are unchanged. Before, a package install was offered the curl installer, which adds a second copy in `~/.local` whose service and desktop entry hide the package's.
- Leftover app (#439): when an app becomes the one running instance, it stops (SIGTERM) older copies of the app run by the same user that do not take part in the single-instance lock, such as a 0.4.x app left running after an in-app update, together with their overlays. Before, such an app kept running beside the new one, and saving its Settings wrote an older config over the 0.5 keys. It leaves alone itself and the app that started it, an app started less than 5 s before it (or after it), `--fixture` and `--replace` runs, an app that has the lock file open (even one deleted since) or whose open files cannot be read, an app whose start time cannot be read, an app in the middle of a 0.4.x in-app update (its update folder exists, or its installer or `systemctl` runs as its child), other users' processes and the tracker service. Each process is checked again just before the signal, so a reused pid is skipped.
- New reader label (#439): the Settings switch "New reader (alpha)" is now "New reader".
- Version pin test (#437): the README and `bootstrap.sh` must pin `TAG=stat-tracker-v<version>` as a whole word on a line, and this changelog must have an exact `## <version>` line, so a `0.5.0` pin no longer passes against a `0.5.0-rc.7` line.

## 0.5.0-rc.7

On KDE Plasma 6.1 or newer and on niri, with PipeWire 1.4 or newer, the screen stream now pauses between grabs, so the desktop stops drawing frames for the tracker while it is not reading one. Settings has a new capture method, KDE direct, for Plasma 6.8 or newer: it asks KDE for the screen directly, with no share dialog, no screenshot file and no cursor, and hands the tracker a picture of the same kind and size as a stream frame. Older screenshot does less work, and reports now show where capture time goes.

### Highlights

- Pausing is off on GNOME, on Plasma 5 and 6.0, on other desktops, when the KWin version cannot be read, and with PipeWire older than 1.4. If a paused stream does not come back when the tracker needs a frame, pausing turns itself off for that stream. To turn it off yourself, put `screencast_pause_between_grabs = false` near the top of `config.toml`, above any `[section]` line.
- KDE direct is off unless you choose it in Settings. If KDE does not allow it, the tracker uses the automatic method instead (the screen stream on Plasma Wayland) and Settings says why.
- Older screenshot takes one screenshot at a time, retries a missed Tab once instead of twice, and looks about every 3 seconds outside a match. The end-of-match result check keeps working while you hold Tab. On GNOME, the app and the log warn that GNOME flashes the screen and plays a sound on every capture.

### Technical detail

- Stream pause (#431): the stream is set inactive (`pw_stream_set_active(false)`) whenever no grab holds it. A poll that resumes it waits up to the stream's reuse wait plus 400 ms (750 ms at 4 fps); a buffer ends the wait sooner. A Tab press takes a hold at its key event, resumes the stream at the press plus 300 ms minus one frame period (50 ms at 4 fps), and keeps it running until its retries end. A Tab that preempts a poll takes the stream over before the poll's grab is dropped, so it does not pause in between. While Overwatch is not running nothing grabs, so an open share stays paused. Paused, quiet and never-streaming times count only while the tracker wants the stream running.
- Where it is on (#431): decided once at startup and logged as `screencast stream pause between grabs: <why>`. On for KWin 6.1 or newer and niri. Off for Plasma 5 (`KDE_SESSION_VERSION=5`), KWin 6.0 and older (KWin connects `outputChange` on every Streaming transition), a KWin version that cannot be read, GNOME (Mutter connects a `monitors-changed-internal` handler on every resume and never disconnects it), wlroots portals and unrecognised desktops. The KWin version comes from D-Bus `supportInformation`, read once more after 3 s on a Plasma 6 session, then from `kwin_wayland --version`. `import-session-env.sh` now carries `KDE_SESSION_VERSION`. Pausing needs the exported `pw_loop_invoke`, so PipeWire 1.4 or newer; an older libpipewire keeps the stream running.
- Pause fail-safe (#431, #434): a resume is answered by a frame. On niri, which draws a cast only on damage, reaching Streaming again also answers it. Pausing stops for one stream, which then runs as in rc.6 with one WARN, when resumes stay unanswered for 1.5 s of active time twice with no answer in between, a Tab misses while its resume is unanswered, a pause that began as the tracker's is still Paused 1.5 s of active time after the resume, the stream fails while a resume is unanswered or within 2 s of a Paused that answered the tracker's own pause, or the stream is closed while a resume is unanswered. Unanswered active time adds up across resumes: it starts at the first resume that goes unanswered and keeps counting through later short grabs, it is checked when a grab ends or the stream is paused, and after each count of 1.5 s the next one starts at the next resume. A lost PipeWire connection (Unconnected with the core's error message, caught in `on_state`) never counts for any of these, and neither does a closed portal session the tracker has already seen close when it checks; a stream that fails just before the tracker sees its portal session close can still count. A grab on a lost connection ends at once (#434). The WARN for a stream that ended just after a pause says it can also be an output or monitor change, or the compositor ending the share. A new share or reopen may try again; after two tripped streams pausing stays off until restart.
- Pause switch (#431): `screencast_pause_between_grabs = false` turns pausing off everywhere. `STAT_TRACKER_SCREENCAST_PAUSE=0` turns it off and `=1` forces it on on any desktop, for testing only (on GNOME, Plasma 5 and KWin 6.0 it brings back the leaks above, and on damage-driven portals such as xdg-desktop-portal-wlr a still screen may trip the fail-safe). The env var wins over the key and is not written back. With pausing off the tracker makes no `pw_stream_set_active` call and starts no timer, as in rc.6. The once-a-minute `screencast timing:` line gains `resumes=`, `avg_resume_ms=`, `max_resume_ms=` and `resumes_without_buffer=`. The pause decision, which on KDE can wait a few seconds for the KWin version, runs alongside the capture-route probe, and no stream opens before both finish (#434).
- KDE direct (#432): a new route, `CaptureBackend::Kwin`, chosen with `capture_route = "kwin"`, `STAT_TRACKER_CAPTURE=kwin` or `kde-direct`, or the Settings chip KDE direct (shown on KDE, or when it is the saved route). Each grab calls `org.kde.KWin.ScreenShot2` `CaptureScreen` for the chosen output (`CaptureActiveScreen` when the output layout cannot be read), with the cursor off and native resolution on. The pixels come over a pipe widened to 1 MiB, and the read must get exactly stride × height bytes and then EOF, and the call and read together must finish within 2 s. QImage formats 4 to 6 and 16 to 18 are converted to RGB8. The picture is never resized: a size more than 1 px off the cached output re-reads the geometry once (at most once a minute while a size keeps differing, #433), and is otherwise used as KWin rendered it. The screen stream is never opened on this route. A Tab waits up to 2 s for a running call and keeps two retries. The report manifest still names this route `portal`.
- KDE direct probe (#432): at startup the tracker renders a 1×1 `CaptureArea` at the top-left pixel of the output Auto would capture (`CaptureActiveScreen` when the layout is unknown). `Error.NoAuthorized`, or the empty reply Plasma 6.0 to 6.7 send, means unavailable and is kept for 60 s. A timeout, no bus, or KWin not yet on the bus at login is tried again on KDE after 1, 2, 4 and 8 s; each retry looks at the tracker's share again before it renders, and a D-Bus connect that does not finish within 2 s counts as a timeout (#433). If KDE direct is still unavailable, the tracker falls back to the automatic route with one WARN and a notice that Settings shows; it never switches route while running, and a restart tries again. Anything that renders beside the tracker's own screen share needs Plasma 6.8.1 or later, known for sure (KDE bug 524840): this gates the app's check and the `debug_portal_frames` compare half. The app renders its check only when KDE direct is the saved route or the chip is chosen; otherwise it reads the version only. That is one rule, which also follows the default-on constant (#433). `KWIN_DIRECT_DEFAULT_ON_KDE` stays `false`, so automatic still picks the stream on KDE.
- Older screenshot (#432, #433): every portal screenshot in the process runs under one lock. The KDE portal names its file to the second, so two requests in one second could share a file and one could delete the other's. A request the portal has not answered keeps the lock until it answers, with a warning at 20 s and every 60 s after. A poll that finds a request running is skipped, except the end-reel outcome-only poll, which waits up to 1 s for the lock while a Tab holds it (#433), so a held Tab no longer costs the ticks over the result banner. A poll turned away by a Tab does not restart the slow-cadence count, so the next tick polls again, and a poll's zero wait takes a free lock with `try_lock` instead of yielding first (#433). A Tab waits up to 4 s for a running request to end and then takes its own screenshot. If the request is still running after 4 s, the Tab does not take one beside it: it counts as busy, is retried while Tab is held and is ranked below any frame already grabbed. The PNG is read and decoded in `spawn_blocking`. Tab retries are capped at one on this route. Out of a match (no open or a finished game, no end-reel wake, no pending boundary), Older screenshot and KDE direct poll about every 3 s; mid-match slow mode is unchanged. The app's Capture now runs in its own process, so it and a daemon poll in the same second can still share one portal file, and one of them can fail; the README says to press Capture now again (#433).
- Output geometry (#432): the output layout is cached for 30 s (5 s when the read came back empty) and used by the screenshot crop and by the stream's `fit_stream`, including the automatic KDE stream. The cache is dropped and read again when it cannot explain a captured image. The monitor picker always reads fresh.
- GNOME (#432): forcing Older screenshot logs a startup WARN, and Settings shows "Older screenshot: GNOME flashes the screen and plays a sound on every capture."
- Compare frames (#432, #433): with `debug_portal_frames` on KDE at Plasma 6.8.1 or later, each of up to four Tab pairs also saves `NNNN-kwin.png` next to `NNNN-stream.png`. That half has to pass the same Plasma 6.8.1 gate as a fresh render beside a share, even when a probe made with no share open found KDE direct available (#433).
- Capture cost telemetry (#430), measurement only: the per-minute `sample` line in `perf.log` now fills `capture_cpu_ms` on every capture route (before, X11 only), measured as thread CPU around synchronous sections. On the screenshot portal it adds `portal_shots`, the round trip, PNG size, decode (including the file read), output-geometry and crop times (p50 and max). On the screen stream it adds `stream_delivered`, `stream_fps`, `stream_copied`, `stream_copy_ratio`, the negotiated or configured cap, and the last buffer's type, size, format and dimensions. Every line ends with the CPU % over the same window of the busiest compositor, Xwayland, the desktop portal, PipeWire, Xorg (X11 sessions only, whoever owns it) and the tracker's own GUI and overlay. Apart from Xorg, only processes owned by the user's real uid count. Each line covers only its own window. `perf.log` rotates at 512 KiB (was 256 KiB), about 20 hours across `perf.log` and `perf.log.1`. At shutdown the daemon waits up to 500 ms, or less when the shutdown deadline is nearer, for queued lines to reach `perf.log` (#433).
- Host line (#430): every report's `log.txt` starts with a `host` line, read without running any command: desktop and session type from the environment, and which DRM card drives a connected output, `nvidia_drm` modeset, and each card's driver and connectors from sysfs. It is scrubbed and capped at 2048 bytes with the card list last. The report manifest is unchanged, so deployed sites accept it.

## 0.5.0-rc.6

A Tab is now timed from the moment you press it and no longer waits behind the tracker's background check, and the screen stream runs at 4 frames a second, so the scoreboard is caught sooner. A result the tracker has already decided is no longer turned back into unknown by a late scoreboard read, a scoreboard read that finishes while the tracker is stopping is no longer lost, and the tracker tells the site about a game you delete in the app right away, instead of at the next game or restart. An in-app update that hangs no longer leaves the tracker stopped.

### Highlights

- A second Tab after a missed scoreboard is read instead of dropped, and the tracker stops retrying once you let go of Tab.
- The screen stream runs at 4 frames a second by default. To go back, put `screencast_max_fps = 2` near the top of `config.toml`, above any `[section]` line.
- A screen stream that stalls again later in the same game is reopened again, with a longer wait each time (1 minute, rising to 5). On niri and other wlroots desktops a stalled stream takes a direct screenshot instead, and no screenshot file is kept.
- A game that was uploaded and then turns out to be on a mode or map the tracker does not count is removed from the site too. A game that did not upload is retried on its own: about once a minute at first, slowing to every 5 minutes while the site stays down.
- If an in-app update hangs, it is stopped after an hour, the previous version is put back and the tracker is started again. Quitting from the tray during an update waits for it to finish. The app checks for updates again every 6 hours.
- On an AUR install, Install reading model puts back the model that came with the tracker instead of training one on your computer. Installs from the curl installer or an in-app update keep no copy of that model, so there it shows the command to reinstall. The Rebuild button is gone. The site sign-in step has a Copy code button, and Copy no longer freezes the window.

### Technical detail

- Tab timing (#422): the keyboard task sends each Tab press and release with the kernel's evdev time. evdev uses CLOCK_REALTIME, so the event's age is subtracted from `Instant::now()`. An age up to 1.5 s is used as is. An older or future event time means the wall clock stepped, and that press counts as now. Auto-repeat is not sent. The 400 ms overlay wait on a direct capture counts from the key event too. A Tab press preempts a running poll grab and its analysis. A release does not. A dropped poll leaves no state behind: the stability history is written back and the stream frame marked as seen only when a read completes. The next tick polls again.
- Tab retries (#422): a press while a capture without an accepted board runs cancels that capture's retries, ends a retry wait that is running, and is queued. It runs when that capture reports. A queued press whose grab starts more than 0.3 s after its key takes the next buffer from when the grab starts, as a retry does, so a press queued past its 1.2 s deadline does not miss at once. If the capture accepted a board, the queued press is dropped. A capture task that dies without a report no longer holds later presses. The 3 s debounce starts only at an accepted board. A retry takes the first buffer that arrives after the retry starts (press = now minus 300 ms, hard stop now plus 900 ms), instead of waiting another 300 ms plus a frame. Retries stay capped at two and start only while Tab is held. A release ends a running retry wait. A release from before the capture's own press is ignored. When Tab was released less than 1 s after the press and the kept frame showed no scoreboard, the log says `Tab was released before the scoreboard could be captured: hold Tab for about a second`, at WARN at most every 10 minutes and at INFO in between. It is not shown in the app. The retry log line now says "the frame shows no full scoreboard".
- Stream rate (#422): `screencast_max_fps` defaults to 4. The 1 to 5 clamp is unchanged, and 2 goes back to the old rate. Frames are still copied only while a grab waits. The poll's reuse wait follows the rate (350 ms at 4 fps).
- Stream reopen (#420): the once-per-game reopen cap is gone. Reopens are spaced 1 minute after the previous reopen, then 2, then 4, capped at 5 minutes, so a stream that keeps dying is reopened for as long as the tracker runs, never in a loop. A stall inside the gap reopens on the first poll after it. A new game resets the gap to 1 minute and keeps the clock. Reopens still run only on a poll, retire the old share before the new open, close the portal session of a failed open, and are skipped without a saved restore token.
- Stall fallback (#420): a stall is a dead stream, one waiting for its reopen, or a quiet one (no PipeWire buffer for 8 seconds). On niri and wlroots desktops a Tab or poll grab on a dead stream, or on one waiting for its reopen, takes a screenshot, and a poll on a quiet stream does so at most once every 10 seconds. GNOME with a forced stream does the same except for quiet polls. KDE, and GNOME on the automatic stream, never take one. On niri, sway, hyprland, wayfire, river and labwc with `WAYLAND_DISPLAY` set, every fallback screenshot, including the Tab timeout, tries wayshot first (one output, no file) and uses Older screenshot only if wayshot fails. The log line names which. `portal::capture` runs the portal request on its own task, so a request whose caller gives up still removes its PNG. A runtime shutdown in the middle of a request can still cut it short. The stall warning is logged once per 10 minutes, then at debug.
- Decided outcomes (#419): a Tab capture that was running when the result was decided, by the end-reel poll or an edit in the app, no longer writes `unknown` over it. A row with an unknown outcome takes the session's decided outcome, in the store and in `matches.jsonl`. A stored capture whose outcome differs from the finished game's re-seals the game, which re-queues its rows for upload once. A capture that lands after its game was deleted in the same run does not bring the game back.
- Shutdown (#419): the report of the capture that shutdown drained is applied before the game is saved. The stages run in a fixed order: capture drain, session save, screencast close (its own 1 s limit), final upload, snapshot export. The drain is bounded to the 5 second deadline minus 1.5 s. A stuck capture is detached and logged, and the game is saved without its report. A deadline overrun log names the stage that was running and the stages not reached.
- Game split (#419): the fresh-reset check measures its age from the baseline board (or the gate when there is no baseline), not from the last stored row of any kind. An unidentified row between two fresh own-row boards no longer merges two games into one. A fresh-shaped board on the baseline's row never replaces a mature baseline, its streak or the held board.
- Deletes (#423): a delete from the app schedules an upload on the same 3 second command tick, so its tombstone is sent then instead of at the next 5th-Tab sync, game close or restart. `delete_session` runs its three statements in one checked transaction, so a failed tombstone write leaves the local rows in place. A row written while its game was being deleted is removed again.
- Untracked games (#423): each session is decided by its newest unsynced row. If that row is local-only (an untracked map or mode), every unsynced row of the session stays local, and when any snapshot of it was a tracked read, raw or edited, a server delete is queued before the rows are marked synced. A plain Deathmatch game makes no request. A session whose newest snapshot is untracked no longer uploads its older tracked snapshot. A pending tombstone for a session that is uploaded again in the same pass is cleared locally and not sent.
- Idle sync (#423): every 60 seconds the command tick schedules a sync when none is in flight, the sync backoff allows it, and unsynced rows or tombstones exist. An edit in the app is sent by this tick within a minute.
- In-app update (#425): the installer runs under a 60-minute limit, in its own process group that is killed on timeout, and the existing rollback then puts the previous binaries back and starts the tracker. `curl_https` in `bootstrap.sh` passes `--connect-timeout 15 --speed-limit 1024 --speed-time 60`, so a dead connect or a transfer below 1 KiB/s for a minute gives up. The installer downloads into the app's own work dir (`STAT_TRACKER_DIR`), which the app removes. Its output goes to `{data_dir}/update-install.log`, overwritten each update, which both uninstallers remove. A failed Start after an install or a rollback is named in the final message, and "The tracker was started again" is only said when the Start worked.
- Quit during an update (#425): tray Quit, or closing the last window with no tray, while an update runs hides the window and exits when the update ends. Show cancels a waiting quit. A quit while the update still waits for the open game cancels the update before it stops, installs or starts anything.
- Update re-check (#425): every 6 hours, never before the start check, during an update, or in fixture mode. A re-check replaces the offer only for a different version, so a failed check keeps the banner, and a new version clears an old error.
- Reading model (#425): the Rebuild reading model button is removed. Install reading model restores `koverwatch.traineddata` from `PREFIX/share/scuffed-stat-tracker/tessdata`, then `/usr/share/scuffed-stat-tracker/tessdata` (the AUR package's copy), and keeps a differing existing model as `.bak`. With no bundled copy it shows the pinned reinstall command. A curl or in-app-update install keeps no bundled copy under PREFIX yet (`install.sh` copies the model straight into the user tessdata dir), so it gets the command. Training writes into a temp dir, and the installed model is replaced only after training succeeds. The missing-model status no longer says the model is needed to read the scoreboard.
- Copy (#407): the setup guide's site sign-in step has a Copy code button. It copies only the short code, never the device code, and the note under it never shows the code. Copy closes the tool's stdin after writing, sends its stderr to a temp file, and waits at most 3 seconds. After that the copy is reported unconfirmed, the app clipboard is written too, and the tool keeps running so a slow clipboard owner keeps the selection. This applies to all three Copy buttons.
- Release workflow (#418): the release and stat-tracker workflows run read-only, and only the job that creates the release can write. Actions are pinned to commit SHAs, checkouts do not keep credentials, and tracker builds use `--locked`. Release notes drop `HOLD-MERGE` markers from PR titles.

## 0.5.0-rc.5

On KDE Plasma Wayland the tracker now shares the screen once, with the cursor hidden, instead of taking a new screenshot every time it looks. That stops KWin crashing when a voice app is also sharing your screen. If you install an update while a game is open, the tracker switches to the new version on its own after that game is saved. Start, Stop, Restart, and Start on login work for an AUR or deb install as well as the curl installer, and they stop a leftover tracker instead of leaving two running.

### Highlights

- KDE capture hides the cursor and keeps one screen share open. The allow prompt is once, including after a reboot. The share closes when Overwatch quits, once that permission has been saved, and the next game opens it again without asking.
- If you cancel or close the screen-share prompt, the tracker stops asking. On KDE it takes no captures until you start Overwatch again, and the app says why.
- A Tab on the screen stream waits for a frame from after the key press, so a 2 fps share does not read the scoreboard before it is drawn.
- Stop and Restart find the tracker that is actually running, including one left over from an update, and leave a single copy.
- After an update, a running tracker restarts into the new version once the current game is saved.
- Settings has Automatic, Screen stream, and Older screenshot. An existing `STAT_TRACKER_CAPTURE=portal` keeps the new stream.

### Technical detail

- Service detection asks `systemctl --user show` for `LoadState` and `FragmentPath`, so a unit in `~/.config/systemd/user`, `/usr/lib/systemd/user`, or `/etc/systemd/user` counts. If systemctl cannot answer, those directories are scanned. Start on login, Stop, Restart, and the updater use that answer, not a remembered flag. `reset-failed` runs before start and before enable, which clears a start-limit-hit unit.
- Stop and Restart stop the unit when it exists, then signal every identity-checked process holding the pid file or the store lock. A process whose executable is not `scuffed-stat-tracker` is not signalled. If one is still alive, the error names its pid and another copy is not started. When the unit exists, Start only starts the unit. The unit sets `STAT_TRACKER_REPLACE_STRAY=1`, so that start replaces a same-binary stray before it takes the pid file. A start without that variable only replaces a different binary (the leftover from an update). `--vacuum` and a second start of the same binary do not signal the live daemon. A replace waits for `active_game.json` to go stale (up to an hour) so an open game is saved first. An explicit Stop does not wait.
- About once a minute the daemon compares `/proc/self/exe` with the binary on disk. If it was replaced and no game is open, a service exits 75. `SuccessExitStatus=75` treats that as success, and `RestartForceExitStatus=75` starts the new `ExecStart`. A process that is not a service re-execs the on-disk path. One log line says which. The restart remembers the stamp of the binary it exec'd, so a later update is still picked up, and a failed exec keeps the old process running. `STAT_TRACKER_SYSTEMD=1` in the unit is what counts as a service. `=0` on the stray-replace flag leaves it off. Restart now in the app waits until the current game is saved, and gives up that wait after an hour.
- Startup logs the resolved capture route, whether environment, Settings, or automatic won, and the desktop. A forced method that does not match the desktop is a warning (wayshot on KDE or GNOME, x11 on Wayland KDE or GNOME, a stream forced off Wayland). `portal-screenshot` on KDE is not a mismatch. `portal` and `screencast` are the new stream. `portal-screenshot` and Settings "Older screenshot" are the previous portal. A non-empty `STAT_TRACKER_CAPTURE` wins over `capture_route`. For the service, set the variable in `~/.config/environment.d/*.conf`. Settings names that file when it is overriding the choice.
- The stream is one xdg-desktop-portal ScreenCast session with cursor mode Hidden. Cursor metadata is never requested. The restore token is created mode 0600 at `{data_dir}/screencast-restore-token` and is not logged. A backend that rejects persistence is asked again without a token, still with a persistent grant. Cancelling or closing the share prompt stops asking until Overwatch is started again, and the restore token stays unless the portal rejected it. On KDE there are no captures in that time, and no screenshot fallback. The log and the app status say `Screen share was declined: no captures until Overwatch is restarted` once per decline, not on every Tab. A desktop where a screenshot fallback is already safe keeps that fallback. A dialog that times out is a No for this launch only when no restore token was sent: no captures where a screenshot is not already safe, one warn line, and the reason in Tracker health. The next Overwatch launch asks again. A timeout after a token was sent is not a No. It waits 30 seconds and tries again, with no decline notice. A compositor that reports cursor modes and omits Hidden is logged as not offering a hidden cursor. If the portal cannot be reached, or `AvailableCursorModes` cannot be read or comes back empty, the log says the portal is unavailable on the first failure, again only when the failure kind changes (the portal proxy, the cursor-mode read, or empty cursor modes) or after 10 minutes, and at debug in between. A successful open clears that warning, so a later outage inside 10 minutes still logs. That failure keeps the restore token and waits 30 seconds before the next open, so a saved KDE grant comes back without a prompt. On KDE that backoff does not open the screenshot portal. That skip is logged at info once per backoff window, then at debug. The portal-unavailable warning, including the cursor-mode read, follows that same rule. The poll remembers the last frame sequence together with the stream that produced it, so a reopened share whose frame numbers start again is still read. PipeWire older than 1.4 does not export `pw_loop_iterate`, so those versions run `pw_main_loop_run`. One log line names which path is used. A failed or timed-out open closes its portal session before the next try, so KWin does not keep a second share. PipeWire is loaded with dlopen, not linked. Stream properties are created from an empty `spa_dict`. `pw_properties_new_dict` is not called with a null dict. The offer is framerate 0/1 plus max-framerate N/1. `screencast_max_fps` sets N (default 2, clamped 1 to 5) and the tracker's own throttle. The frames-per-second debug line prints one decimal, so a rate under one frame a second is not shown as 0. Only the newest buffer is kept, and it is copied only when a grab is waiting. A poll waits one frame period plus 100 ms for a new buffer before it reuses the previous frame (600 ms at 2 fps, 350 ms at 4 fps). A grab with no new buffer can hand back the previous frame, marked as already seen. The poll ignores that frame. That skip is logged at debug once per 30 seconds, then at trace. A wait that ends with no new buffer is not a read, so one reused picture cannot confirm Victory or Defeat. The image stays at the stream's own pixel size, and is cropped only when the stream covers more than one monitor. The configured monitor is matched by position and size. Pixels are copied in the negotiated order (BGRx, BGRA, RGBx, RGBA, xBGR, and the other raw formats) using the buffer stride and offset, so a red pixel stays red. The stream is created on the portal's PipeWire connection and targets that node id, with no fallback to another camera. The share closes when the game process gate goes from running to not running and a restore token is saved, and on shutdown. A Tab that is still retrying cannot open it again until the next game is seen. Without a token it stays open so the next game does not ask again. The daemon writes whether the share is open into `ocr_switch.json`. On KDE, Capture now and the setup guide read that and do not take a portal screenshot while the share is open. A status file whose pid is not the live daemon counts as closed. The log names the portal backend from the `.portal` files and `portals.conf`, and the running `xdg-desktop-portal*` executable, not `comm`.
- A Tab on the stream does not sleep 400 ms. It takes the first buffer whose arrival is at least 300 ms after the key press, and stops waiting 1200 ms after the press. A buffer from the first 300 ms does not end the request and is not copied. The first Tab of a game waits up to 5 seconds for a fresh frame from a share that is still opening, instead of dropping the key while the dialog is still opening. A share that takes about 4 seconds still keeps that Tab. If the open uses up the 1.2 second frame budget, the grab runs again from the moment the share opens. A later Tab retry starts a new 1200 ms frame deadline from its own press. It does not repeat the 5 second open wait. While the share is still opening, that retry is not logged as a missed frame. On KDE a timeout, a backoff, or a dead stream does not open the screenshot portal: the grab is skipped and logged as a stream miss, not as a rejected scoreboard, and no placeholder image is saved. On niri, wlroots, and GNOME when the stream was forced, that timeout takes one screenshot. Each Tab grab logs the delay from the press to the frame. Poll grabs use a new stream frame only. A share that never starts streaming is closed after a few seconds, then the 30 second backoff applies. Three grabs in a row with no usable buffer do the same. A quiet stream that stays in Streaming is not reopened, and polls do not count toward a reopen. The stream is reopened when PipeWire reports an error, when it stays unconnected after it had been streaming, when a pause lasts 2 seconds, when the portal session closes, or when the connection faults, and when two Tab waits in a row get no PipeWire buffer. That reopen happens on the next poll, so the Tab that noticed it keeps its result. It happens once per game, and at least 5 minutes after the previous reopen. A new game clears the miss streak and the once-per-game cap, and leaves the 5 minute clock. Without a saved restore token the stream stays up and one warning is logged. Where a screenshot fallback is used, the log names it Older screenshot. The permission dialog times out and a shutdown cancels it. `auto_detect.poll_interval_ms`, when set, overrides `poll_interval_secs` and the automatic 1.5 s or 4 s interval (clamped 500 to 10000). SIGTERM and SIGINT share one 5 second deadline from the moment the signal arrives. A self-restart after an update has no signal, and that shutdown gets the same 5 seconds. The loop polls that signal first, and also wakes when the background listener has already seen Ctrl+C. A poll capture already running is raced against that signal and is dropped when it wins. The OCR task is detached when the signal wins: it may finish in the background and does not write a match row. A poll write that has started, including the sealed outcome in `retire_active_game`, runs to completion inside whatever of that deadline is left, and is not dropped mid-write. The runtime then stops with whatever of that deadline is left, even if a capture is still running.
- A scoreboard row whose every cell is suspect, or whose own-row identity is suspect, does not save those numbers and does not raise the running totals. One later clean read replaces a low-trust total even when the clean number is lower. A total a clean read already confirmed still does not go down. When the scoreboard header strip is missing, the error names how many rows were wide enough and how long the longest run was.
- `debug_portal_frames` or `STAT_TRACKER_DEBUG_PORTAL_FRAMES=1` saves up to four Tab pairs under `{data_dir}/debug/portal-compare/`. They stay on this machine. The screenshot half can hit the KWin cursor crash while a voice app is sharing the screen, so leave it off for normal play.

## 0.5.0-rc.4

Screen capture now works on KDE Plasma on Wayland without any workaround. In rc.3 the tracker still tried a capture method that KDE does not support, so "Capture now" and game recording failed with "Cannot find required wayland protocol". It now tests that method with a real screenshot and moves on to your desktop's screenshot prompt when it fails. With two monitors on KDE you can pick which one the tracker watches, instead of getting both screens in one image.

### Highlights

- Fixed screen capture on KDE Plasma Wayland. The tracker uses your desktop's screenshot prompt, so allow it once.
- With two or more monitors on KDE or GNOME Wayland, the monitor picker now lists your screens, and the tracker only reads the one you chose (Auto uses the first one).
- If you added a `STAT_TRACKER_CAPTURE=portal` override for rc.3, you can keep it or remove it. It picks the same method.
- On Auto, the tracker now prefers the external monitor. You can still pick one in Capture.
- Picking another screen in Capture and saving now restarts the tracker for you, so the new screen is used right away.
- When a capture fails because the desktop lacks wlroots screenshots, the message now names the missing protocol and the portal override.

### Technical detail

- wayshot probe: KWin exposes wl_outputs but neither wlr-screencopy nor ext-image-copy-capture, so the old probe (connect and require one output) passed and every real capture failed with libwayshot `ProtocolNotFound`. The probe now takes one real screenshot of the first output on a short-lived connection and discards it, so auto-detect falls through to the portal. The portal is probed at most once, and the chosen method is logged as "capture method chosen". The daemon and the app share `detect_backend`, so both get the fix.
- Portal crop: the XDG screenshot portal returns the whole desktop. Output names and logical rectangles come from xdg-output (via libwayshot, which KWin serves without screencopy). The chosen output's rectangle is mapped into image pixels by the ratio of image size to the logical desktop's bounding box, which covers outputs at different heights and offsets and fractional scales, and is clamped to the image. One output, or no readable geometry, keeps the full image. `list_outputs` now returns those names for the portal backend. When the portal draws the desktop above an output's real mode (a 1920x1080 monitor at scale 1 next to a laptop at 1.25 comes out 2400x1350), the cut-out is resized back to the mode size with Lanczos3; within 1px it is left alone.
- Auto output (portal and wayshot): with several outputs, external monitors win over built-in panels (eDP, LVDS, DSI), then the largest real pixel area, ties in list order. A single output is unchanged. X11 Auto is unchanged.
- The tracker reads `capture_output` only at start, so the app now restarts a running tracker (through the same path as the Restart button) when a save changes it.

## 0.5.0-rc.3

Screen capture now works on KDE Plasma and GNOME on Wayland. The tracker used to pick a capture method that cannot see the screen there, so setup said "Could not capture the screen". It now asks your desktop for a screenshot instead, and KDE shows an Allow prompt the first time (#411). If capture still fails, setup shows the reason so you can send it to us.

### Highlights

- Fixed screen capture on KDE Plasma and GNOME Wayland desktops. Allow the screenshot prompt once (#411).
- niri, Hyprland and Sway on Wayland, and X11 desktops like Linux Mint, keep the capture method they used before (#411).
- When the capture test in setup fails, the message now ends with the real reason (#411).
- If you added a `STAT_TRACKER_CAPTURE=portal` override as a workaround, you can keep it or remove it. It picks the same method (#411).

### Technical detail

- Backend order (#411): on a Wayland session (`XDG_SESSION_TYPE=wayland`, or `WAYLAND_DISPLAY` when the type is missing) the automatic order is wayshot, portal, then X11 as a last resort. KWin and Mutter have no wlr-screencopy, and the X11 probe passed through XWayland, so X11 was picked and could not see the screen. X11 sessions keep wayshot, X11, portal. `STAT_TRACKER_CAPTURE` still forces a backend. The daemon and the app share `detect_backend`, so both get the fix.

## 0.5.0-rc.2

The name reader now really switches on after you update: once the `names-v1` pack downloads, from the tracker itself or from the app's setup guide, the tracker starts reading names with it right away, with no restart. Starting or restarting the tracker takes a few seconds again instead of about a minute (#401). When two of your accounts are in the same lobby, games show fewer unsure stats (#404).

### Highlights

- When two of your accounts are in the same lobby, games show fewer unsure stats: a clear highlight on your row that matches your hero now counts as sure (#404).
- If you updated to rc.1, you do not need to do anything. The tracker sees that the name pack was saved without one of its files and downloads it again by itself (#401).
- A pack that does not check out is never switched in. The tracker keeps reading with what it has (#401).
- Fixed the slow start on Wayland and X11 desktops: the step that finds your desktop session runs in under a second, and its log line now says which session it found and how long that took (#401).

### Technical detail

- names-v1 manifest (#401): rc.1 unpacked `names-v1.tar` without its inner `manifest.json`, which the name reader needs (canvas, glyph and mark counts, params, per-file sha256). It logged `names-v1 pack refused: missing manifest.json` and stayed on `ocr-v1`. Pack sync now keeps the verified manifest in `templates/names-v1/`. The other packs' folders are unchanged.
- rc.1 folders (#401): a names-v1 folder without `manifest.json` counts as not installed, so the next sync downloads the pack again, even though `pack-versions.json` already names it.
- Reload after install (#401): the name reader loaded once at startup, about a second before the pack keeper installed names-v1. The keeper now reports each install, and the daemon reloads the name reader on a background thread. Before the swap it checks that the manifest sha256 on disk is the one sync verified (before and after the load), every file against that manifest, and the version against the server list. The cached pack is then replaced in one step, so a scoreboard read in flight keeps the pack it started with. A pack that fails a check leaves the current reader running. The next game after the pack lands is stored with `name_recognizer = names-v1`.
- App installs (#401): when the app's setup guide installs names-v1 while the tracker runs, the tracker reloads it with the same checked path once the install is complete: the live folder's manifest version matches `pack-versions.json` and its sha256 matches the one pack sync now records in `templates/pack-manifests.json`. Staging and backup folders are ignored, nothing reloads between the swap and the record writes, and a version-only record still has every file checked against the folder's manifest. A failed check keeps the current pack. A folder changed by hand with no matching record is used from the next start.
- Session environment (#401): `import-session-env.sh`, the oneshot before every daemon start, walked all of `/proc` once per compositor name with two commands per process (about 60 s on a busy niri desktop). It now reads each process name once with the shell's own `read`, skips unreadable or exited processes without a message, stops after 5 s and falls back to the process environment as before.
- Own row with several accounts (#404): when two or more rows match saved names (several of the member's accounts in one lobby), no single row leads by 0.10, so before this every board fell back to the highlight alone and marked all 7 own-row fields. Now a strong highlight (lead at least 1.30) with the career hero read on that row is a sure own row (`highlight_and_hero`). A weak highlight, the hero on another row, or no career panel stays unsure. A seed that leads by the margin (0.97 vs 0.84) is still a normal seed match. Learning a new name crop from the career hero alone needs 4 boards, 3 games and 2 heroes, and only on boards where no row matches a saved name. Games already stored keep their flags.
- Session lookup (#401): `plasmashell`, `kwin_x11` and `cinnamon` are added, so Mint Cinnamon on X11 takes `DISPLAY` and `XDG_CURRENT_DESKTOP` from the Cinnamon session. One log line names the session source, the processes scanned and the time taken.

## 0.5.0-rc.1

This is the first release candidate for 0.5.0. The name reader is on by default and is used once the `names-v1` pack has downloaded from the site; until then the tracker keeps using the current reader. Syncing sends a big backlog in smaller batches. If the site refuses one game, only that game is set aside, marked "Upload rejected by server" on its card with a Retry button, and the rest still upload (#386, #370, #378).

### Highlights

- Classic OCR in the downloaded Linux release uses Tesseract 5.5.3, and Linux Mint 21 and other systems with glibc 2.35 still run it. An update or uninstall removes a leftover libtesseract.so.4 from an older install (#360).
- Uninstall in the app no longer removes anything while the tracker is still running, and says so (#395).
- Better reads: header labels are found on smaller and dimmed scoreboards (cv-v7), an unsure stat now saves what the board showed, flagged, instead of an older number (cv-v8), and the last hero portrait on 5v5 boards is no longer cut off (#363, #391, #382).

Technical detail. Name reader (#371, #386): `name_reader` is on unless `config.toml` sets `name_reader = false`. Once a `names-v1` pack has downloaded (an optional pack sync entry, installed to `templates/names-v1/` and checked against the sha256 in the server's pack list), it supplies the configured player's row when that row meets the pack's own `min_confidence`. A blank or low-confidence row falls back to Tesseract for that row only. With no pack loaded, the match keeps the Tesseract rows already in hand and is tagged `ocr-v1`. The match stores `name_recognizer` (`names-v1` or `ocr-v1`) and sends it on every upload and resend; the server stores it from #373. Sync caps (#370, #396): each upload carries at most 200 matches and 500 deleted sessions, now taken from the shared `scuffed_types` caps added in #372. HTTP 413 `batch_too_large` shrinks the caps and resends in the same pass, a 429 stops the rest of the chunks and keeps `Retry-After`, and 401 `token_expired` pauses sync and asks the app to relink. Learned caps reset when the server URL changes. Quarantine (#378): a 400 or 422 whose body names a row bisects that chunk until the bad rows are sent alone. A row that fails alone is quarantined only when another row in that chunk was accepted; if the chunk accepts nothing, every row stays queued and sync backs off. Editing the game, the per-row Retry button, or **Retry rejected uploads** on the Games page clears the flag and queues the game again. A future 409 `stats_delete_pending` does no splits, pauses upload, and keeps every row queued locally; automatic sync stays off until a new token is saved.

Release build (#360). The release is still built on Ubuntu 22.04. Tesseract 5.5.3 is compiled on that runner with OpenMP on, without -march=native, and without libcurl or libarchive. Leptonica stays Ubuntu 22.04's 1.82. The daemon loads the bundled libtesseract.so.5. The koverwatch model is still trained with Ubuntu's Tesseract 4.1.1 tools, and the same size check still applies. How this library reads that model has not been measured yet.

Also since alpha.12: the saved own-row review crop now includes the hero portrait (#379). Dimmed headers mark own-row suspects on the ocr-v1 fallback as well as the cv reader, rank results are logged on the first value and again only when it changes, and a report uses the stored defeat when the kit result is unknown (#383). Tests pin the icon reader on a cut 5v5 last row and the ocr-v1 own-row name match on a synthetic board (#384, #364). Uninstall retries transient stop errors and treats a missing unit or an already-stopped process as stopped (#395). Report bundles use zip 9.0.5, and rustls and ammonia are patched for current advisories (#374, #365).

## 0.5.0-alpha.12

The new reader is now the default, and when it finds nothing on a scoreboard the tracker reads that board with the old reader (ocr-v1) instead of skipping it (#333). Your last game now uploads right away even when a late Tab closes it, and capture on X11 is much lighter on bigger screens (#320, #330).

### Highlights

- If you already chose `reader = "ocr-v1"`, nothing changes for you. To go back to the old reader, pick it in Settings or put `reader = "ocr-v1"` in `config.toml`. If you had chosen the old reader, check Settings after updating: an older bug could drop that choice when several settings were saved at once.
- Alpha installs are now offered newer alphas in the app even if you never ticked "Get alpha updates", and every release page has a pinned "Update from the terminal" line (#321, #322).
- Report a problem picks one kind at a time, Performance and Crash reports never send pictures, and the note box asks what you noticed (#323, #329).
- Smaller fixes: Proton VPN is no longer mistaken for the game's Proton, the setup line names your CPU, up to 60 debug crops are kept, and the app says when hero names need site sync (#327, #332).

Technical detail. `ReaderSetting` defaults to `New`; a config without a `reader` key loads as `new`, and `reader = "ocr-v1"` is still written out explicitly. Per-Tab fallback (`reader_apply::ocr_fallback_reason`): a board with status not found or team size unknown, or with no digit value in any stat cell, is read with ocr-v1's cell pass for that Tab when classic OCR is on, and stored with recognizer `ocr-v1`. A board the reader found but doubts (team size disagreement, unsure own row) is refused or held as before, and with `ocr = "off"` nothing falls back.

Also since alpha.11: a game closed at a Tab boundary schedules its own upload, and an empty Tab-opened game closes after 20 minutes instead of 6 hours (#320). X11 `image_to_rgba8` converts the common 32-bit ZPixmap layout a row at a time, about 48 ms to 3 ms per 2560x1440 frame on the build box (#330). Update checks treat an alpha install with no `update_channel` as the alpha channel (#321). `dist/release-notes.sh` adds a tag-pinned terminal update block to every release body (#322).

## 0.5.0-alpha.11

The tracker now keeps a small always-on performance log while it runs. Choosing Performance under Send report sends only that log, with no board pictures or crops (#318).

### Highlights

- The performance log notes your setup once (including Proton when it is running), then about once a minute records CPU, memory, screen grab time and read time, and how CPU is split between grabbing and reading.
- On X11 each grab also logs how long it took, its size, and whether it took the whole screen, so a slow full-screen grab shows up clearly.
- Performance reports stay small: only the scrubbed performance log goes up, as a no-game report the site already accepts.

Technical detail. New `perf_log` module writes `perf.log` in the data dir (rotates to `perf.log.1` at 256 KiB, about 512 KiB kept). Setup header covers app version, session type, kernel, CPU count, RAM and Proton version. Sample lines include daemon CPU% and RSS, capture p50/max, `capture_cpu_ms` / `ocr_cpu_ms`, poll analysis timing, and OCR run count with p50/max. X11 GetImage grabs record time, size and scope (`full` vs `output`) plus `x11_shm=no`. Wayland and portal grabs use the shared capture timing only. Report a problem, Performance: `log.txt` is only the scrubbed perf log (latest setup header first, newest lines); no daemon journal lines, pictures or crops. Manifest stays the no-game shape (`session_id` none, `game` null, empty suspect reads, one `log` file).

## 0.5.0-alpha.10

The daily report limit is now 10 (#284). A restart continues the game you were in only when it is clearly that same game, and a clipped 5v5 scoreboard no longer stores a hero the tracker is not sure of. A game report waits until you pick what was wrong. A game report's log now covers only that game. If you crash mid-match and rejoin, it stays one game with your stats added up (#293).

### Highlights

- Fixed a Wayland screen capture leak that made the compositor hold more and more memory while the tracker ran, causing frame drops and possible crashes (#306).
- If an in-app update fails, the tracker puts the previous version back and starts again, instead of staying stopped (#298).
- The tracker now has a memory limit, so it can no longer help push your PC into running out of memory (#298).
- Hero portraits now come from the downloaded hero pack instead of being built into the app (#299).
- Names read on a scoreboard stay on this PC and are used to blank those names in a report. They are never included in the report file (#290, #292).

Technical detail.

- The cap counts successful stores for one member since midnight UTC. A rejected upload does not count. Over the cap, the site responds 429 (#284).
- A 5v5 read whose header still starts at the left edge flags every row unknown and suspect. The hero log id is `hero-v1.2`. The own row's hero is stored only when the hero authority names that same hero. No authority known keeps the previous behaviour. A contradicting or abstaining authority keeps the earlier hero and adds `hero` to `suspect_fields`. Uploads still send `cv-v6` (#288).
- After a restart, an unfinished game with a stored board resumes only with a known map and a last capture at most 5 minutes old. Otherwise that game is retired and the next Tab starts a new game. A clock that moved back also starts a new game. A game that already saw a result is restored so the result and the post-match scoreboard stay on it, and the first Tab more than 75 seconds after that result starts a new game. A session with no stored board still uses the 20 minute bound (#289).
- After a crash, a scoreboard on the same map with reset stats within 5 minutes of the last heartbeat continues the restored game once. The stats from before the crash are carried and added to the new reads. The carry is saved in `active_game.json`, so a second restart neither double counts nor opens a new window. Outside the window a stat reset still splits (#293).
- A game report opens with no category selected, so no zip is built and Send and Save stay off until one is picked. The prompt after Edit stats still opens on Wrong stats. Each accepted capture appends the names read on its rows to `report-kit/<session>/names.json` (mode 0600, at most 64 names) only when that kit folder already exists. The file is pruned with the kit and passed to the scrubber. With the new reader no names are read, so the list stays empty (#290).
- A game report reads the journal from 120 seconds before the first capture through the end of that game's window, still capped at the newest 20,000 lines. When the game has no end time the read stops at now. A log-only report stays newest-lines only. No report zip contains `names.json` (#292).

Rejoin after a crash: within 5 minutes of a restart that resumed an unfinished game, a board on the same map (read on that Tab) from your own trusted row, where at least two of elims, deaths and damage fell, continues the resumed game. The stats from before the crash are added to every later board of that game, so stored stats never go down. It applies once per restart. A different map, a game that already had a result, or a drop more than 5 minutes after the restart splits as before. The restart resume window (5 minutes) now counts from when the crashed run was last seen alive (its heartbeat, at most a minute before the crash) instead of from your last Tab. The 20 minute limit since the last Tab still applies.

The tracker no longer ships hero portraits in the binary. The portrait matcher reads the installed hero pack (`heroes-v1`, `heroes-v2`, `heroes-v2-1080`). With no pack installed it names no hero. The portrait matcher has no recognizer id. With a pack installed it compares those pack pngs instead of the old bundled 32x32 art, so a portrait-only hero confirmation can differ. `hero-v1.2` is not bumped: that id is the template recognizer, which already read the same pack files, and its scores do not move. The digit recognizer stays `cv-v6`.

Updates and install: a failed in-app update restores the saved `scuffed-stat-tracker` and `stat-tracker-gui` binaries and starts the service again. The updater now also requires `python3` and `sha256sum`, and the install script refuses to install when `sha256sum` is missing instead of skipping the check. The prerelease channel only offers alpha and rc builds, so a test build such as `-test.1` is never offered or installed without a pinned tag. The systemd user unit sets `MemoryHigh=1200M`, `MemoryMax=1500M` and `MemorySwapMax=256M`; the daemon peaks at about 1 GB today, and over the limit only the tracker restarts.

## 0.5.0-alpha.9

Install this update between games, not during one. A Tab press that caught the scoreboard while it was still drawing no longer loses the game: the tracker now looks again a moment later.

### Highlights

- When a Tab scoreboard is turned down because the game had not finished drawing it, the tracker captures it again about 300 ms and about 700 ms later before giving up (#286).
- Report pictures now work for 5v5 games, with player names blanked (#285).

Technical detail. A Tab capture that the scoreboard preflight rejects as not a scoreboard is retried twice, at about 300 ms and 700 ms after the first rejection, and each retry is logged. Only that rejection is retried, and the best outcome of the attempts is kept, so a later rejected grab never replaces a useful one. The report blanker measures 5v5 boards with their own row geometry; the blank-table version is now 12 (#285).

## 0.5.0-alpha.8

Install this update between games, not during one. Report this game works again for every game in your history, and the report now says which game it is about.

### Highlights

- With the new reader, the tracker looks for Victory and Defeat screens every 1.5 seconds instead of every 4, so short end screens are no longer missed.
- A saved check interval of 4 seconds now means auto (1.5 s with the new reader). For slower checks on a low-power laptop, enter 5 or more in Settings.
- With classic OCR off, a game where one stat was never read clearly is saved with its best guess instead of being dropped. That stat is marked unsure, and clicking it opens Edit stats.
- An update waits until the game you are in is saved before it restarts the tracker.
- A game whose scoreboard picture could not be kept safely can still be reported. The report then carries the saved values and no picture.
- The report log now has the tracker's own lines from that game, taken from the system journal and scrubbed of player names and home folders.
- Game cards show the date as well as the time, the hero's role sits next to the hero name, and Delete session no longer gets cut off on a narrow window.

Technical detail. Report pictures stay in `report-kit/<session_id>/` in the data folder, outside `debug/`, written whether or not debug OCR is on, and pruned to the newest kits. When the board blanks to nothing or to plain fill (for example when its header strip is not found), no picture is saved and `reads.json` is still saved with an empty `scoreboard_sha256`, so the report links its `session_id`. A game with no kit at all is reported from its stored row. The manifest resolution is always landscape. After a report is sent, its heading reads Sent and the delete date is shown in local time with its UTC offset. The New reader (alpha) text now says what happens with classic OCR on and with it off. `auto_detect.poll_interval_secs` is now optional: missing, or 4 (the value older Settings always wrote), means automatic (1.5 s with the new reader, 4 s with classic OCR); any other value overrides both. The best guess is stored when the game closes, with the column in `suspect_fields`; mid-game no row is written while a column is unread. When the site's daily report limit is reached, the app shows the site's message and keeps the game's report pictures so it can be sent the next day. A report holds at most 30 files besides `manifest.json`, no picture over 7680 px on a side, and at most 10 MiB in total.

## 0.5.0-alpha.7

This alpha adds a switch in Settings that turns classic OCR (Tesseract) off, so the tracker reads the game with its own reader. The switch is opt-in: if you leave it alone, OCR stays on and the tracker reads as before.

### Highlights

- The switch is Settings → Scoreboard reading → Use classic OCR (Tesseract). Turn it off, save, and restart the tracker. It needs three reader packs from the site (heroes, maps and words). While one is missing, the tracker keeps OCR on and tells you which.
- Classic OCR off has limits. A game with a stat that was never read is not stored, and reading a result screen takes more time. The full list is further down.
- With classic OCR on, reading uses less CPU, with identical reads (#259). With the Tesseract 4.1.1 the release ships, a scoreboard read uses about 41 to 47% of the CPU it did. The cost: at 1080p one classic OCR scoreboard read takes about twice as long to finish, about 8 s instead of 4 s. At 1440p a typical read is a little faster, but the slowest ones take about twice as long.
- When an update changed the app while its window is open, the window asks: The app was updated. Restart now? (#255). Settings now uses the width of a wide window (#258).

The OCR switch (#261). In config.toml the setting is `ocr = "on"` or `ocr = "off"`. A config without that line means on, so nothing changes until you change it. Off means the new reader reads every screen and Tesseract is not started for reading. The tracker reads the setting when it starts, so restart it after you save. The tracker turns OCR off only when nothing would go unread: it needs a hero pack, the map pack and a current word pack. Settings shows Reader packs ready: N of 3. If a pack is missing, the tracker keeps OCR on for that run and says why, and Settings refuses the click with the same reason. If a pack goes away while the tracker runs with OCR off, what that pack reads is put on hold and the app says which pack it is. The tracker does not go back to OCR by itself. Turning OCR back on in the middle of a game keeps what the game has so far: a stat with no sure read yet stays open until a scoreboard reads it. While the tracker runs with OCR off it always uses the new reader. Settings then says so in place of the New reader (alpha) switch, and hides Install reading model and Rebuild reading model.

What classic OCR off costs. The counts are from the final test run on this version's code, with the OCR model an install uses:

- Stats. A stat the reader is not sure of is never stored as a guess: the game keeps the last sure number and marks the stat. A game shows up only once each of its six stats has been read. A game that ends with a stat never read is not stored (#266). On 30 test games, 22 got a stored row with the new reader against 23 with OCR, and 132 final stats had a number against 138. One game never had its healing read. A follow-up is planned before off can become the default: keep such a game on this PC and upload it when the stat is read or typed in.
- Time on a result screen. One check of a result screen takes about 61 ms with the new reader, against about 24 ms with classic OCR on Tesseract 5. With the Tesseract 4.1.1 the release ships, one OCR read of a result screen takes about 46 ms; the whole check was not measured. A scoreboard read is far faster with the new reader: about 26 to 34 ms, against about 0.6 s at 1440p and 7.3 s at 1080p for classic OCR as shipped.
- The map. With OCR off the map name on the scoreboard has no second reader. When no scoreboard and no end screen of a game gives the map, the game is saved without a map and stays on this PC until you pick one. The new reader read the map name on 18 of 19 of our own scoreboards at 1080p (OCR: 5), on 43 of 50 at 1440p with 1 more wrong and marked (OCR: 39), and on 80 of 87 scoreboards from public videos at 1080p (OCR: 18).
- Your hero. The hero icon on your own row was read on fewer of our scoreboards (6 fewer at 1440p, 4 fewer on 5v5; none read wrong). The tracker also reads the hero panel, and that full read was not measured again.
- Your row. A scoreboard is not stored when all of these are true: your row has never been highlighted, your hero icon is dead or covered, and the tracker has not learned your name yet (#273). With OCR on, the name read can find your row on such a scoreboard. In the test run, OCR off lost none of the 150 test scoreboards that OCR on reads.
- Co-op event. A co-op event scoreboard (Junkenstein on Adlersbrunn, stats on one team only) is left out only when its map name is read sure. When it is not, that scoreboard can be saved as a game (#261, #271).
- A draw. On the post-match and rank screens the new reader reads VICTORY and DEFEAT only. A draw is read from the end title (#270).
- Not tested on real pictures, because we had none: the ESPERANÇA line on the end screen (#265), ADLERSBRUNN on the scoreboard and on the end screen (#271, #265), and a Junkenstein scoreboard (#271). The first two were tested on lines drawn with the map pack's own letters. SELECTING MAP was read on 13 pictures at 1080p, and at 1440p only on the one picture its template was cut from (#269).

What the new reader reads without OCR in this alpha. It is used when classic OCR is off, or when New reader (alpha) is on:

- The six stats on the scoreboard (#266).
- Your row: from the highlight, from a few small crops of your own name that the tracker learns, and from the hero on your hero panel when the highlight is not found (#262, #273). The crops stay on this PC, are never sent, and are deleted on uninstall.
- Your hero, from the hero icons on your row and on the hero panel (#249, #256). A 5v5 scoreboard that is wider than the usual cut is cut again, so the icons line up (#249).
- The map and mode, from the map name on the scoreboard (#251, #252) and from the end screen (#265). Adlersbrunn, the Halloween name for Eichenwalde, is in the map list and is saved as Eichenwalde (#271).
- The result: VICTORY or DEFEAT on the post-match and rank screens (#253, #270), and the end title (#263). The end title counts when two checks in a row read the same word.
- The match start: VOTE FOR A MAP, BAN HEROES and SELECT A PREFERRED HERO (#260), and SELECTING MAP, which needs version 2 of the word pack (#269).
- A flat area of one colour can no longer score as a word (#272).

Other changes:

- Classic OCR no longer starts extra threads inside each read (`OMP_THREAD_LIMIT=1`). An update sets it by itself, so you do not need to change anything (#259). It was measured on this version's code with the Tesseract 4.1.1 and the game-font model the release ships. Reads were identical with and without the limit. OCR's CPU time for a whole test run went down by 2.1 to 2.5 times. One 1440p scoreboard read: CPU from about 6.8 s to 1.3 s, and a typical read finishes in about 0.5 s where it took 0.6 s, but the slowest one in twenty takes 6.8 s where it took 3.1 s. One 1080p scoreboard read: CPU from about 18 s to 9 s, but a typical read takes about 8.1 s to finish where it took 4.2 s.
- The tracker now downloads all six reader packs from the site, not only the first hero pack (#248, #250). If the site was busy, offline or had downloads turned off when the tracker started, it tries again by itself, so you no longer need to restart the tracker to get them (#268).
- The tracker no longer runs an OCR pass on the top of the Tab screen looking for a VICTORY or DEFEAT header, because the current game shows no result word there. The result is still read from the end title, the post-match screens and the scoreboard's own text. This changes the default reader too. Not checked: end-of-match Tabs in Push, Flashpoint or Clash, quick play, arcade, custom games, Stadium, and a draw (#257).
- The old CHOOSE YOUR HERO title is no longer looked for at match start, with either reader. The game does not show it any more (#260).
- With the new reader, Practice Range Tabs are recognised and kept local (#251, #252).
- The restart question appears only when the app itself changed. After an in-app update that did not change the app, the button says No restart needed (#255).
- Settings on a wide window: three columns at 1920 and 2560 wide, four at 3440. Before, it stayed at two narrow columns. A portrait monitor keeps one column (#258).
- A problem report now says when the tracker ran with classic OCR off, and the site accepts that (#267, #261).
- Report pictures still have hero portraits filled. The plan from alpha.6 to bring them back in this alpha has not happened yet.

The default is unchanged. With the switch untouched, the tracker reads as in alpha.6, apart from the changes listed above. Off becomes the default only when it is better than OCR on every point, and it is not yet. Behind: games that are not stored (22 against 23, measured with Tesseract 5 only), the hero icon on your own row (6 fewer at 1440p, 4 fewer on 5v5), and the time to check a result screen (about 61 ms against 24 ms with Tesseract 5; not measured with the shipped 4.1.1). Ahead against classic OCR as shipped: the end title (33 of 33 at full brightness against 2, and VICTORY on 6 of 19 fading pictures against 4) and the time to read a scoreboard (about 30 ms against 0.6 to 7.3 s).

These notes were corrected after the release. The first version quoted classic OCR as measured with Tesseract 5, while the release ships Tesseract 4.1.1, which reads end titles less often and takes about twice as long.

Stable installs are not offered this alpha. The desktop app skips it until Settings → Get alpha updates is on (or config.toml has `update_channel = "prerelease"`). bootstrap.sh skips it until `STAT_TRACKER_CHANNEL=prerelease`. Pinning this tag still installs it.

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/stat-tracker-v0.5.0-alpha.7/crates/stat-tracker/dist/bootstrap.sh | STAT_TRACKER_TAG=stat-tracker-v0.5.0-alpha.7 bash
```

Or extract the tarball and run `./install.sh`.

## 0.5.0-alpha.6

This alpha lets you report a game the tracker got wrong, with a picture of the scoreboard in which every player name is blanked before the picture is saved.

### Highlights

- Report this game is on each game card that has a saved scoreboard. Pick what was wrong (stats, hero, map, mode or result), look at the pictures and the list of files that would be sent, then Send it or Save the zip. A game the tracker never recorded can be reported as Missed game from Report a problem, with no pictures. After you fix a game's result, stats or hero, the message offers Send this fix to help training, which opens the report with training ticked; you can untick it before you send.
- An update now restarts the tracker service if it is running, so the new version is the one that runs. A game in progress at that moment is not kept.
- Only one copy of the app runs: opening it again brings up the window you already have (#241). Coming from alpha.5: when the update has finished, quit the app (from its tray icon, if it has one) and open it again, because the alpha.5 app cannot restart itself into the new version.
- On 5v5, your own row is now also found by your name during the match, with or without perk icons, not only by the highlight (#239).

Game reports (#235, #236, #238, #246). While a game is captured, the tracker keeps a report kit for it on this PC: the newest accepted scoreboard of the game, blanked when it is captured, the result word from the competitive rank screen, and the values the tracker read from that scoreboard. The kits of the last 20 games are kept, in folders only your user can open. On the scoreboard only the digits are copied; names, titles, badges, icons, chat and everything around the table are filled with a flat colour. Hero portraits are filled too in this alpha; alpha.7 plans to bring them back, pasted from the game's own portrait art instead of copied from the screen. Only 6v6 boards at 1440p and 1080p are kept; a 5v5 game or another resolution gets no scoreboard and can be reported only as Missed game. A kit that does not match its blanking checks is never put in a report. Training is off unless you tick the box or open the report from Send this fix to help training. Your fixes to the result, stats or hero go into the report as corrections next to the original reads, which stay unchanged. A map fix is not carried yet.

Other changes:

- The debug folders `debug/accepted` and `debug/rejected` are written only while Settings → Save debug images from each capture is on (or `debug_ocr` in config.toml). They hold full scoreboards with other players' names and stay on this PC. Existing folders are left alone; if one is there, the log says once at start that it is no longer written (#244).
- Restart now starts the app the update installed. An app opened while an update is installing never closes the running app in the middle of the install (#241, #245).
- The tracker turns off core dumps when it starts, so a crash never writes a memory image that could hold a scoreboard (#245).
- What's new shows its text without `**` and backtick marks (#241).
- Hero portraits learned for heroes with accents or punctuation in their names (Soldier: 76, Torbjörn, D.Va, Lúcio) are saved under plain names. Files alpha.5 saved under the old names are moved aside, never deleted (#243).
- Two OCR calls that ran on every end-of-match nameplate and whose result was thrown away are gone (#243).
- The release build stops instead of hanging when a package mirror does not answer (#241).

The readers are unchanged: the tracker still uses classic OCR for saved stats unless `reader = "new"` is set. A switch to read without OCR is planned for a later alpha, and its default will be decided by measurement.

Stable installs are not offered this alpha. The desktop app skips it until Settings → Get alpha updates is on (or config.toml has `update_channel = "prerelease"`). bootstrap.sh skips it until `STAT_TRACKER_CHANNEL=prerelease`. Pinning this tag still installs it.

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/stat-tracker-v0.5.0-alpha.6/crates/stat-tracker/dist/bootstrap.sh | STAT_TRACKER_TAG=stat-tracker-v0.5.0-alpha.6 bash
```

Or extract the tarball and run `./install.sh`.

## 0.5.0-alpha.5

This alpha adds a Report a problem button that sends the tracker log to the site, and keeps your scoreboard row when the hero portrait cannot be matched.

### Highlights

- **Report a problem** is in the sidebar and in Settings. Pick Crash, Performance, or Other and add a note. Before anything leaves your computer, you see the exact log and files that would be sent. Send uses the tracker's existing site link. You can also save the zip to your Downloads folder instead.
- If the tracker stopped by itself, the app asks on the next start whether you want to report it.
- Your own row on the scoreboard is found again when the hero portrait does not match, for example while the ult ring covers it. Before, every later Tab read failed with "player row not found" and the game kept its early stats.
- Settings has a **Get alpha updates** toggle, so you no longer need to edit config.toml to get alphas.

The report log covers the last 30 minutes. After a crash the app noticed, it also covers the 30 minutes before the stop and 2 minutes after. Your sync token, player name, account name, computer name, home folder path, and OCR text are taken out of the log before it is shown. Officers see who sent a report. A site allows 5 reports per member per day. Nothing is retried on its own (#230, #232).

Stable installs are not offered this alpha. The desktop app skips it until Settings → Get alpha updates is on (or config.toml has `update_channel = "prerelease"`). bootstrap.sh skips it until `STAT_TRACKER_CHANNEL=prerelease`. Pinning this tag still installs it.

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/stat-tracker-v0.5.0-alpha.5/crates/stat-tracker/dist/bootstrap.sh | STAT_TRACKER_TAG=stat-tracker-v0.5.0-alpha.5 bash
```

Or extract the tarball and run `./install.sh`.

## 0.5.0-alpha.4

This alpha adds a timing line to the tracker log, so a frame-rate drop while the tracker runs can be traced to the screen grab or to the reading.

### Highlights

- Once a minute while the game is open, `daemon.log` gets one `capture timing` line. It shows how long screen grabs, poll checks, and scoreboard reads took.
- Nothing else changes. Captures, reads, and uploads work as in alpha.3.

The line lists the capture backend (`x11`, `wayshot`, or `portal`) and, for each stage, the count, the typical time, the longest time, and the total for that minute (#224). Nothing is logged while nothing is captured, for example with the game closed. If you see a frame-rate drop, send that line with your report.

Stable installs are not offered this alpha. The desktop app skips it until config.toml has `update_channel = "prerelease"`. bootstrap.sh skips it until `STAT_TRACKER_CHANNEL=prerelease`. Pinning this tag still installs it.

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/stat-tracker-v0.5.0-alpha.4/crates/stat-tracker/dist/bootstrap.sh | STAT_TRACKER_TAG=stat-tracker-v0.5.0-alpha.4 bash
```

Or extract the tarball and run `./install.sh`.

## 0.5.0-alpha.3

This alpha keeps a bad scoreboard read from wiping a stat you already had. A faded map name gets one brighter try, and a match that is still going shows on the Games tab with a note that the numbers are not final.

### Highlights

- Heroes land on the right name and role. Wrecking Ball is a Tank, including a one-time fix of games you already saved.
- Settings fits a tall portrait screen, and the form scrolls inside the window.
- Install stops when the checksum file is missing. `stat-tracker-gui --version` prints the tracker version and exits.
- The hero reader pack is chosen by name and swapped in safely. Sign-in and server errors say what happened, and the pack you already have stays put.

The new reader falls back one field at a time to the old reader (#214). A stat never drops because of a single bad read. If eliminations were 11 and one frame reads them as 1, the saved value stays 11.

Dim or faded map names, such as Lijiang Tower, get one brightened retry on scoreboard frames (#218).

On the Games tab, an open match shows In progress with the live stats and a note that they are not final (#217). When the match closes, the card goes back to the usual outcome. Settings uses the available height on a tall portrait display. `bootstrap.sh` refuses the install if the `.sha256` file is missing. The desktop app accepts `--version` and `-V`. The hero pack file is selected by name. The live heroes directory is swapped into place, and the previous pack is left alone if the download fails. A 401 says the sync token is not valid and to sign in again from Settings. A 403 says the site refused the reader pack. Check you're signed in with a member account. The installed pack was left in place. A 503 that says packs are not set up yet says the tracker still works and to try again later. Each game saves two local map-name images under `debug/mapcrops` so later checks can compare them with what was read. Those images stay on this machine. They are never uploaded and they are not included in reports.

Stable installs are not offered this alpha. The desktop app skips it until config.toml has `update_channel = "prerelease"`. bootstrap.sh skips it until `STAT_TRACKER_CHANNEL=prerelease`. Pinning this tag still installs it.

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/stat-tracker-v0.5.0-alpha.3/crates/stat-tracker/dist/bootstrap.sh | STAT_TRACKER_TAG=stat-tracker-v0.5.0-alpha.3 bash
```

Or extract the tarball and run `./install.sh`.

## 0.5.0-alpha.2

This build is the next alpha. Signed-in members get the hero icon pack from the Scuffed Crew server.

### Highlights

- The tracker downloads that pack for signed-in members and checks it before using it, so hero names use the new reader for everyone.
- In the setup guide, Enter and Escape no longer act while you type in a box.
- The sync paused message has a small wording fix.

The New reader (alpha) switch still stays off until you turn it on. With this pack, hero names from that reader no longer need a file you copied into the data folder yourself.

A stable update is not offered this alpha. The desktop app skips it until config.toml has `update_channel = "prerelease"`. bootstrap.sh skips it until `STAT_TRACKER_CHANNEL=prerelease`. Pinning this tag still installs it.

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/stat-tracker-v0.5.0-alpha.2/crates/stat-tracker/dist/bootstrap.sh | STAT_TRACKER_TAG=stat-tracker-v0.5.0-alpha.2 bash
```

Or extract the tarball and run `./install.sh`.

## 0.5.0-alpha.1

This build is an alpha. You can turn on a new scoreboard reader in Settings, and it stays off until you do.

### Highlights

- Settings has a New reader (alpha) switch (`reader` in config.toml). It stays off until you turn it on. When it is on, it reads numbers, the map, Victory or Defeat, and heroes. A field it is not sure about keeps the old reader's value, and the Games tab marks that field unsure.
- Hero names: the new reader needs the hero icon pack. In this alpha the pack isn't downloaded for you yet, so hero names come from the old reader unless the pack is already in your tracker's data folder. A members-only download comes in alpha.2.
- The first launch opens a setup guide: a screen capture check, Overwatch settings, sync sign-in by a code or a pasted token, and the reader pack.
- Settings can remove the tracker's own files and services. If a package manager installed this copy, Settings shows that package's remove command instead. Saved games are removed only if you tick that option.

The tracker reads `reader` when it starts, so restart it after you save. `ocr-v1` is the default when the key is missing. `new` stores the new reader's value for each field it read confidently on your own row, and keeps the old value for the rest. The map and mode already chosen for the game stay, including a Deathmatch game, which stays on this machine. If the new reader names a different map, Games marks the map unsure. If it cannot find the board, cannot tell the team size, finds the columns but reads no numbers, is not sure which row is yours, or does not replace any field, the game stays tagged with the old reader. A field it never tried is not marked unsure. Editing an unsure field clears the mark. Game start, game end, and the checks that hold a bad number do not change. Uploads send the reader name stored on the game, not whatever the switch says now.

Hero icon templates live in the data folder under `templates/heroes/`. Without them the new reader does not name heroes, and those names stay with the old reader.

The Extra number reader (test) switch is still there. It only writes a private log and does not change saved games or uploads on its own.

A stable update is not offered this alpha. The desktop app skips it until config.toml has `update_channel = "prerelease"`. bootstrap.sh skips it until `STAT_TRACKER_CHANNEL=prerelease`. Pinning this tag still installs it.

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/stat-tracker-v0.5.0-alpha.1/crates/stat-tracker/dist/bootstrap.sh | STAT_TRACKER_TAG=stat-tracker-v0.5.0-alpha.1 bash
```

Or extract the tarball and run `./install.sh`.

## 0.4.24

Release notes now show inside the desktop app. The extra number reader,
still off unless you turn it on, reads a lone thin 4 correctly and marks
a right 3 or 8 as unsure much less often. It never changes saved games or
uploads.

### Highlights

- The notes sit in a collapsed update banner, open once after each update, and stay available from About.
- A cell shorter than the rest of its row takes that row's text band before the digit is split.
- Confidence is divided by that digit's usual margin, and every shadow log line includes "recognizer":"cv-v2".

The desktop app compiles this changelog into the binary, so the notes
work with no network. An update check leaves the banner collapsed: one
line with the new version, the first sentence of the newest summary, and
the same update actions as before. A What's new button expands the cards
for the offered version and any versions in between. The collapsed state
is the default whenever that banner is shown.

The notes also open on launch when the running version is not the one
last closed. That covers a tarball install, the AUR package, a .deb, and
an AppImage, because the check uses the version the GUI resolves at
runtime. Closing the dialog, or pressing Escape, stores the version in
the GUI state file so it does not open again until the version changes.
About in the sidebar opens the same dialog for every bundled release.
Each release is its own card: the version, the GitHub date when an
update check has one, and a badge when one applies (New, Installed, or
Update available). Only the latest three cards show until Show older
releases. The rest of a section, after the summary and the short list
above, stays behind Details and starts closed. Install steps stay on
the GitHub page. Links in the notes open in the browser for http and
https only.

The extra reader is still opt-in and log-only. It runs only with
`shadow_recognizer = true` in config.toml, or with
`SCUFFED_SHADOW_RECOGNIZER=1` for a single run. Settings does not save
that environment override into the file. A background thread reads each
accepted scoreboard and appends one line to
`<data dir>/shadow/digits.jsonl`. Stored stats, the capture gate, and
uploads are the same as with the reader off.

A lone thin 4 was measured too short. The stem is about 2 px wide and
the crossbar about 10 px, so the stem rows fall under the 25% ink cut
and are dropped. The glyph was then about 9 or 10 px tall instead of
13, wide enough to be split as touching digits. Live boards came back
as 16 and 311, and one history cell came back as 141. Cells in a row
share one font size and baseline. After each cell measures itself, the
row's lower median height, and the median top of the cells that agree
with it, is the reference. A cell whose own height is 2 px or more off
that reference takes the row's text band before the split and the canvas
scale. A cell that is taller than the row is corrected the same way.
Fewer than 4 segmented cells leaves each cell on its own measurement.
Templates, thresholds, and grammar are unchanged. On the labelled
sets the history Teams board goes from 287 of 288 cells to 288 of 288,
and the pasted thin 4s go from 1120 of 1152 to 1152 of 1152. No new
flags and no new errors. A wrong read is still not left unflagged.

The old confidence was the raw gap between the best template and the
runner-up, and that gap is not the same size for every digit. A correct
3, whose runner-up is always an 8, typically clears by about 0.12 and
can fall to 0.05, while a lone 1 sits near 0.43. One global cut at 0.06
kept flagging those right 3s and 8s. Each glyph's gap is now divided by
the typical gap for that class (digits 0 through 9, and the comma): the
median best-minus-second-best of correct reads, measured with these
templates on the labelled 1440p and 1080p Tab sets, 20 boards each. A
per-match hold-out of those boards moves no flag decision. The cell
score is the lowest glyph. It is also limited by how far the best
reading beats the best different reading, using `2 * gap / 0.2`, so
that limit sits on the same scale. A score of 1.0 means as clear as a
typical correct read of that digit. The suspect line is a calibrated
score below 0.35. Width, grammar, digit count, rival group, and low
score are unchanged.

A right 3 or 8 whose raw gap is 0.049 still clears 0.35 after that
division, on both template sizes. A 1 or a 7 at the same raw gap stays
flagged. The live misread 16, whose raw gap on the 6 was 0.024, stays
flagged too. On the labelled and stressed sets, the worst wrong read
the old cut caught scores 0.29 after calibration, so the 0.35 line
keeps every one of those errors flagged.

Logged scores are clamped to the range 0 to 1. A NaN becomes 0, which
is suspect, so it is not written out as a non-number.

Every line in `shadow/digits.jsonl` now includes
`"recognizer":"cv-v2"`. `cv-v1` is the 0.4.23 matcher (raw gaps, cut at
0.06). A line with no recognizer field is read as `cv-v1`, so a log
from before this release is never pooled with a log from after. Values
and scores from two ids are not compared as if they were one scale.

A snapshot test pins the id, the calibration constants (the 0.35 line,
the 0.2 divisor, and both typical-gap tables), and each fixture cell's
value and suspect flag. Scores are left out of that hash. Eight sample
cells must each stay within 0.02, each of the six fixture boards must
keep its mean within 0.005, and every fixture cell must sit at least
0.05 away from the 0.35 line. The fixtures are synthetic glyphs on a
flat background, resized and noised in a fixed way, at both template
sizes. There are no captured boards. The `cv-v1` history entry is the
0.4.23 matcher run on those same fixtures.

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/stat-tracker-v0.4.24/crates/stat-tracker/dist/bootstrap.sh | STAT_TRACKER_TAG=stat-tracker-v0.4.24 bash
```

Or extract the tarball and run `./install.sh`.

## 0.4.23

You can turn on an extra number reader that only writes a private log on
this computer. It does not change your saved games or what gets uploaded,
and it stays off unless you enable it.

### Highlights

- Turn it on with shadow_recognizer = true in config.toml.
- For one run only, set SCUFFED_SHADOW_RECOGNIZER=1. That is not saved into the config file.
- The log is shadow/digits.jsonl in your data folder, and it rolls over around 4 MB.
- The extra read stays on a side thread and stops if one board takes longer than 300 ms, so a capture is not held up.

Adds an optional shadow digit reader, off by default. When it is on
(`shadow_recognizer = true` in config.toml, or
`SCUFFED_SHADOW_RECOGNIZER=1` for one run), a background thread reads
each accepted scoreboard with a template digit matcher and writes the
values and confidences to a local log at
`<data dir>/shadow/digits.jsonl` (rotated, about 4 MB at most). It
never changes stored stats, the capture gate, or uploads, and nothing
from it leaves the machine. Settings does not save the environment
override into config.toml.

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash
```

Or extract the tarball and run `./install.sh`. Pin with
`STAT_TRACKER_TAG=stat-tracker-v0.4.23`.

## 0.4.22

Map names are less likely to be mixed up, including the two Watchpoint
maps and a couple of event maps. Long games are no longer closed too
early, and uploading a result no longer freezes the tracker.

### Highlights

- An unclear Watchpoint name is dropped. Grímsvötn still wins when that name is readable, even if the accents are missing.
- Adlersbrunn is saved as Eichenwalde when both teams have stats. Château Guillard games stay on this computer and are skipped in totals and history.
- A match with no result can run longer than 20 minutes. It closes after 6 hours without a result, or when the next game starts.
- Choosing Victory, Defeat, or Draw queues an upload in about 3 seconds, and Tab still works while that send is in progress.

A bare or ambiguous Watchpoint is not stored as Gibraltar. A following
word is matched against Grímsvötn and Gibraltar, including the misreads
the English OCR model produces when í and ö are missing. Turkish İ
and dotless ı fold to i, so GRİMSVÖTN is Grímsvötn. If neither
name wins, the read is dropped.

The map vote reader treats one Watchpoint prefix beside Grímsvötn as
that card. A second Watchpoint card is Gibraltar. A lone Watchpoint
is not a candidate. The same Grímsvötn card, read twice, does not add
a phantom Gibraltar.

Adlersbrunn is the Junkenstein event map. It is stored as Eichenwalde
when both teams have stat rows. The both-teams gate excludes the PvE
board, including a one-letter misread of the alias. Literal
Eichenwalde is unchanged.

Château Guillard is Deathmatch. A trusted read (the top bar, an
accolade, or a session that is already Deathmatch) is kept in the
local store and never uploaded. A fuzzy board read does not rename an
open game. The desktop totals and history skip those rows, including
a map corrected to Château Guillard.

The 20-minute timer no longer closes an unfinished game, so a long
match can still take its result. After 6 hours with no result, that
timer closes it. An unfinished game is also closed at the next
new-game boundary, on the next start once the saved session is older
than 20 minutes, and when a suspend gap is longer than 20 minutes.
A clean shutdown keeps the skeleton, so a restart inside 20 minutes
resumes the same session. A finished game still closes and uploads
on shutdown. A held fresh-match board is not written onto that
finished game. It stays with the next session.

The server cannot store an outcome-less game, so the tracker does not
send those rows. On a close it marks that session's unknown rows
synced locally and makes no request. Other unknown rows stay
unsynced. Games > card > Victory, Defeat, or Draw requeues the row
with edited set. The command tick schedules that upload within about
3 seconds, including while the session is still open.

Uploads from startup, resume, the quiet-close timer, and SetOutcome
do not block Tab, polling, or shutdown signals. A held board on a
finished game is carried onto the next session when that game closes
on the quiet timer or a new-game boundary. `game_mode` follows the
stored map, including a map correction and the mode sent on upload.

Training text includes an ASCII Grimsvotn line, plus Adlersbrunn and
Chateau Guillard on their own lines. Those three names are repeated,
and the font fine-tune runs 4000 iterations, so a line crop of each
name still reads back. `LIJIANG TOWER` is on its own line four times,
plus one title-case line, so the IJ pair is not dropped. `LIANG TOWER`
and `LULANG TOWER` still canonicalize to Lijiang Tower.

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash
```

Or extract the tarball and run `./install.sh`. Pin with
`STAT_TRACKER_TAG=stat-tracker-v0.4.22`.

## 0.4.21

A faint 0 on the scoreboard was sometimes missed, which shoved the other
numbers into the wrong columns. Those zeros are read now, and a timer on
the same line is no longer treated as a stat.

### Highlights

- Those zeros count in every stat column, not only one of them.
- A clock like 00:02 on the player line is skipped, so it cannot push assists into the damage figure.
- If the gap between rows cannot decide 5v5 or 6v6, that capture is thrown out instead of moving every player one slot.

A zero on the scoreboard is drawn fainter than the other digits. The
cell reader was dropping those cells, and one empty cell threw away the
whole row. Those Tabs were often saved anyway, through the text
fallback, with the columns shifted. Those zeros now read as 0 in any
of the six stat columns. A row that is on screen but whose cells still
cannot be read is logged separately from a frame where the player row
was not found.

That check is two tests, not one grey level. The stroke has to be
neutral grey, because purple and yellow row fills are strongly
saturated and the soft edge of a glyph picks that colour up. It also
has to be clearly darker than white text. On the Dorado cells the
stroke cores are about 171-186 and white digits reach 250-255. When
the bright mask keeps the stroke but Tesseract returns nothing, the
same check still reads the ring as 0.

The text fallback no longer takes the last six numbers on the player's
line. The name has to match as a whole word. That line can also contain
the hero panel's objective timer, and a trailing `00:02` shifted the
columns (assists and deaths became the damage and healing figures). The
fallback now ignores a clock, keeps a line only when the stats are one
unbroken run of exactly six numbers with no word or percent after that
run, and uses the same elims, assists, and deaths ceilings as the cell
reader. A chat line and a join line are skipped so a later stat line
can match. Numbers from that fallback are low-trust: the first capture
is checked too, and one clean cell read replaces an unconfirmed column
when that read is not a clip below a value the fallback moved off, and
not a wide column with its last digit cut off. A jump past the rate
cap, or a trailing-digit inject, is still held. A confirmed value,
including one a fallback moved away from, still has to agree three
times before it moves down.

A recovered 0 now carries a confidence from how cleanly the ring
matched (hole size and how centred it is), from 55 for a ring that only
just passes up to 95, instead of a flat 60. A clean ring scores 75 or
more. A ring touching the cell edge loses 15 and is still marked
suspect.

The bottom player row is cut short at the edge of the scoreboard crop,
so its cells get a slightly smaller upscale. Tesseract sometimes reads
nothing at that size where it read the digit before, so an empty read
there is tried once more at the old size. Column calibration scores
each candidate layout on bright digits only, so recovered zeros cannot
push it to a layout the old build did not pick.

5v5 or 6v6 no longer trusts one row-pitch measurement that fits
neither layout. On a post-game table the stronger measurement said
5v5 while the rows were 6v6, and every row was read one slot off. A
pitch that fits neither layout is ignored, and when the two
measurements point at different sizes the capture is rejected (saved
to `debug/rejected`) instead of read with shifted rows.

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash
```

Or extract the tarball and run `./install.sh`. Pin with
`STAT_TRACKER_TAG=stat-tracker-v0.4.22`.

## 0.4.20

The last game of a session uploads on its own a few minutes after the
result, instead of waiting until the next game or a shutdown. Watchpoint:
Grímsvötn is stored as its own map, not as Watchpoint: Gibraltar.

### Highlights

- The quiet wait is about 3 minutes from the last activity, and never shorter than 75 seconds after the result.
- A Tab during those 75 seconds still counts toward the game that just ended.
- Grímsvötn is recognized with or without accents, and with or without the Watchpoint prefix.
- A game with no result that sits idle for 20 minutes is closed as Unknown and not uploaded (0.4.22 removed this timeout).

The last game of the night now uploads by itself about 3 minutes after
the result screen. Before this, that game stayed open until the next
Tab or a clean shutdown, so it could sit unsynced for hours. A Tab
still belongs to the finished game for 75 seconds after the result.
After that, if nothing new is recorded for about 3 minutes, the daemon
closes the game and uploads it. Those 3 minutes start from the last
activity: a stored capture, a recorded outcome, an accolade map, or
the session opening. They are never shorter than the 75-second grace.
A game that never got a result, and then sits idle for 20 minutes, is
closed too, with outcome Unknown. That close uploads nothing, because
an Unknown game is not sent. 0.4.22 stops closing unfinished games on
this timer. Restarting the daemon no longer drops a stale open game
without uploading its rows.

Watchpoint: Grímsvötn is an Escort map. The tracker stores that name
exactly, including í and ö. The name grimsvotn on its own, with or
without accents and with or without the Watchpoint prefix, is that
map. A bare Watchpoint is Gibraltar, and so is the name gibraltar on
its own. 0.4.22 stops trusting a bare or ambiguous Watchpoint. When
the Grímsvötn name appears in the same text as that prefix, Grímsvötn
wins. A stored row's game mode is filled from the map name read in
the scoreboard text. 0.4.22 fills it from the map that was stored.

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash
```

Or extract the tarball and run `./install.sh`. Pin with
`STAT_TRACKER_TAG=stat-tracker-v0.4.20`.

## 0.4.19

The tracker is better at telling one match from the next, so a result
and the stats after it stay on the right game. It no longer uses a short
timer to decide that a new match has started.

### Highlights

- The 75 second grace starts when the result is saved, not when the result word first shows up.
- Changing heroes in the middle of a match does not open a new game by itself.
- A later Tab with a different map name can end the current game, once that game already has a map.
- The first board of a new game has to be at least 45 seconds after the old one, and it stays off the old game until a second board agrees.

Boundaries are one board-order state machine. A result hint stays sealable
until a second board with progressed stats is accepted after it, or one
progressed board after a hero select has armed a boundary, or until a
reset, a gap, a Tab that names a different map, an end screen whose map
and the session map are both trusted and differ, or an unblocked map vote
or hero ban seals it. The first progressed board keeps the hint.
Progressed means a counter moved forward from the reset baseline: not
the same totals, not a decided result header, and not an implausible
jump. There is no 60-second hint timer. The 75-second grace starts
when the result is recorded, not when the word was first seen.

Wall-clock time is the 75-second grace, the 120-second stat gap, the
45-second wait before the first fresh-match board counts, the 20-minute
bound on an unfinished session, the map-vote debounce, and the rate
ceilings: elims, assists, and deaths `elapsed / 5 + 8`, and damage,
healing, and mitigation `elapsed * 80 + 2500`. The rate clock is the
reset baseline, not the last stored row. The 2x–4x all-increase band
applies within 60s of the baseline.

A map vote that is not blocked, or a hero ban, after a hint that already
has a board splits and seals the hint. A ban with no held board splits
at once. A ban after a held fresh-match board does not. A hero select
after that board only arms a pending boundary, and a select after a held
fresh-match board does not split. The next fresh-match board then splits
and seals. A hero select when no board has been stored yet seals
immediately, except on the session a start screen just opened: a swap
before that session's first Tab stays, including after the debounce.
The session a vote opens keeps that vote's candidates and its first Tab.
That is the trade-off: a vote session with no board and no result word
absorbs a following select-only game until the 20-minute idle bound, and
its old candidates veto that game's top-bar reads until an accolade fills
the map in. A hero select during a live match primes a reset and does not
split. A hero ban, or a map vote past the debounce, closes an unfinished
session without sealing a result. The same-map guard covers votes. The
same-map-plus-hero guard still suppresses a gap split of an unfinished
match.

A fresh-match reset is the same identified row, with clean elims, deaths,
and damage, at or under elims max(2, previous/4), deaths max(1,
previous/4), and damage previous/4, versus a mature board, and the first
is at least 45 seconds later. The first is held off the current session
and written onto the new one, at that capture's own time, when a second
fresh board commits. That carried board is stored on the first Tab that
writes it, and not again on later Tabs. A hero select or ban before that
board is the other signal. A select after the held board does not split
by itself. A ban after that held board does not split either.
An unidentified or implausible row is stored and leaves the held board
and the streak. A plausible continuation, or counted progress, clears
them. A hero
change by itself is not a split. A different row never counts as a reset.
A row with no id never counts. The new session's outcome is Unknown
unless the split is the 120-second gap or a different-map Tab, which
keeps that frame's header. An end screen whose map and the session map
are both trusted and differ gives the new session that screen's result,
whether or not a boundary is armed. A reset or a gap after a hint seals
the hint on the old session. An implausible jump is still stored, and it
does not become the reset baseline. One misread stat cell is still held.
A long post-match screen does not split on the gap.

A hinted session whose next Tab names a different map splits and seals
the hint. The session has to already have a map. With no board of its
own, that map is the accolade read on the hint tick, and the first
different Tab is enough. Without that accolade there is nothing to
differ from, and the limitation is unchanged. A session that already
has a board waits out the 120-second gap, and only when the stored map
came from the top bar or the accolade. A full-board text fallback is
stored and does not split a later Tab. A late Tab of the same map does
not split. A read inside the gap does not split.

An unconfirmed word replaces the hint when its map matches the session,
or when the boundary is not armed and either side has no trusted name.
A different map never replaces the hint. While a hero select has armed
a boundary, a word where either side has no trusted name does not
replace the hint either. The cost of that armed rule: a real result
read once with no map is dropped, and the earlier false hint is sealed
by the next vote. The unarmed exception is the other cost of still
taking a rank screen or an end title that prints no map: a mapless
misread can replace the hint, and a second mapless read then seals it
onto this session.

The second agreeing read opens a new session when both the session map
and the word's map are trusted (top bar or accolade) and they differ,
whether or not a boundary is armed. The old hint stays on this session.
The new session takes the new word and that map. When this tick has no
map of its own, it uses the map from the previous read of the same
outcome. That map is stored again on every read, so reads under 60
seconds apart can pass it along, and a read exactly 60 seconds later
still carries it. A carried map older than that window is dropped. The
late read still counts as a new unconfirmed word. This is harmless for
the confirm itself, because the second read already agrees; the carried
name is what the split uses when this tick has none. If either side has
no trusted name, the confirming read seals onto the open session. A
banner has no map, so a banner-only confirmation still seals onto the
open session.

Two mapless reads confirm each other and seal onto the open session.
The same happens when a Tab capture is in flight: the cheap outcome
poll skips the accolade crop, so those ticks have no map and cannot
open the next session. The cost is the next game's result landing on
this one. It happens when the accolade screen is not read, when a
carried map is older than the confirm window, or when the only
confirming ticks fall during that Tab.

A trusted top bar and a trusted accolade that disagree inside one
match open a new session and seal this session's hint. The cost is
this match's real result leaving with that split when the two reads
simply disagree, before the player has queued again. That close is
logged as an end-screen map, counted apart from a stat regression.
The log also records whether a boundary was armed, the sealed hint, and
the accolade map. Those fields separate an armed split, or a split that
sealed a hint, from the other end-screen closes. An unarmed close that
sealed nothing logs the same shape for a disagreement and for a requeue.
A gap and a hinted Tab stay a stat regression.

A full-board text fallback is not a map for a different-map split. An
accolade replaces that name only while no boundary signal has been seen
yet: no arm, no start screen, no primed or held reset, the outcome not
yet recorded, and no hint of a different result. After any of those
signals, the accolade must not rewrite the map or its snapshots. The
tracker cannot tell that the accolade is this session's own end screen
beyond those signals. A hint that matches the next result, or a session
with no hint, can still take the next game's accolade. Replacing a
hint of a different result sets a lock that closes the window, so the
confirming read cannot relabel the map. A misread end title that sets
that lock, and an arm, keep the text name. The tick that reads this
session's own accolade records the result then, so the hint is not
cleared and the text name stays. The text name changes only when
progressed boards clear the hint before that end screen. Those boards
also clear the lock. A restart that cannot restore the hint's timestamp
drops the hint and keeps the lock. A carry older than the confirm
window is dropped, so it cannot relabel the session. A later top bar
that names the same map still upgrades the source. A skeleton written
before 0.4.19 has no source; a map on that file is untrusted text.

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash
```

Or extract the tarball and run `./install.sh`. Pin with
`STAT_TRACKER_TAG=stat-tracker-v0.4.19`.

## 0.4.18

Season 5 ([patch notes](https://overwatch.blizzard.com/en-us/news/patch-notes/)):
new captures recognize the Support hero Doctrine, and read Sombra as
Support. Games already stored keep the role they were captured with.
Roadhog's rework does not change his role.

Doctrine ships with stand-in wiki art (Blizzard Entertainment artwork,
sourced via the Overwatch wiki). The tracker replaces that file
automatically with a real in-game crop the first time you play Doctrine.

`--collect-portraits` only fills missing portraits and the Doctrine
stand-in; it never overwrites an existing reference.

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash
```

Or extract the tarball and run `./install.sh`. Pin with
`STAT_TRACKER_TAG=stat-tracker-v0.4.18`.

## 0.4.17

The user systemd unit now refuses new privileges and mounts the
filesystem read-only (`ProtectSystem=strict`) except the default data
dir, the config dir, and the session runtime dir. `/dev/input` stays
available for hotkeys. A custom `data_dir` outside those three paths
gets a drop-in (`scuffed-stat-tracker.service.d/data-dir.conf`) at
install time. If that directory is still not writable, the daemon
stops and prints the drop-in to add. Reinstall after changing
`data_dir`.

Match data, the command queue, and config are owner-only (directories
0700, files 0600). The daemon only treats a pid as its own when the
process image is `scuffed-stat-tracker`. A rejected sync token (HTTP
401 or 403) pauses sync until the URL or token changes. The Overview
title-row dot follows capture state.

Hotkeys need the `input` group. Log out of the desktop and back in
after `usermod`; a new terminal is not enough.

### Install

```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash
```

Or extract the tarball and run `./install.sh`. Pin with
`STAT_TRACKER_TAG=stat-tracker-v0.4.17`.

## 0.4.16

Game times in the desktop app now show in your local time zone
(#138). Before, the header "Last game", game cards, the Games list and
the companion overlay showed UTC, so a game that ended at 00:15 in
Oslo read as 22:15. Stored data is unchanged.

### Install

```sh
curl -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash
```

Or extract the tarball and run `./install.sh`. Pin with
`STAT_TRACKER_TAG=stat-tracker-v0.4.16`.

## 0.4.15

Overview header (#122): filter chips vs companion switch vs plain
status (L25).

Updater and Settings install command are pinned to the release tag
(#125). Optional minisign verification. A failed install leaves the
daemon stopped. Binary replace is atomic. Tar path and symlink
hardening (M19).

Sync token is refused over non-loopback HTTP (#126). Sync backs off.
429 and 503 honor Retry-After (M20).

### Install

```sh
curl -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash
```

Or extract the tarball and run `./install.sh`. Pin with
`STAT_TRACKER_TAG=stat-tracker-v0.4.15`.

## 0.4.14

The systemd user unit now gets a display session (#109). Install
refreshes Wayland or X11 variables into
`~/.config/scuffed-stat-tracker/session.env` on each start, so Sway
and Hyprland autostart can capture. Reinstall so the unit points at
the installed binary.

Startup with no keyboard (#111) listens for stop while it retries.
`systemctl --user stop` finishes cleanly. If no keyboard shows up,
the daemon exits with an error so systemd can try again after you
join the `input` group or log in again.

GUI stop (#113) waits until the daemon has actually exited before
another one starts, and it does not delete a newer daemon's pid
file. A second process cannot open the local stats store at the
same time.

Sync (#114) does not mark a match uploaded if a newer local write
landed while the upload was in flight. Shutdown waits for that
upload to finish before the next one, so a late mark cannot
overwrite a newer result. Older local rows still load.

0.4.13 shipped mode buckets for Neon Junction, Paraiso, and
Esperanca (#91). Still on prior polish / packaging from
0.4.1–0.4.13.

Maps buckets, in-app Update now (0.4.8), Settings Maps-level polish
(0.4.7), Maps-grammar Seasons grid (0.4.6), Settings/Maps/Games
polish (0.4.5), companion overlay hotkey (0.4.4), and packaging
hotfixes 0.4.1–0.4.3 are unchanged.

### Install

```sh
curl -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash
```

Or extract the tarball and run `./install.sh`. Pin with
`STAT_TRACKER_TAG=stat-tracker-v0.4.14`.

## 0.4.13

Bucket Neon Junction, Paraiso, and Esperanca by game mode so Maps
leave OTHER (#91). Neon Junction classifies as Hybrid. Paraiso and
Esperanca accept both plain and accented live names (Paraíso /
Esperança) and classify as Hybrid / Push.

0.4.12 shipped cheap outcome-only poll during end_reel_wake (#87).
Still on prior polish / packaging from 0.4.1-0.4.12.

Daemon OCR / capture / sync / store schema are unchanged. In-app
Update now (0.4.8), Settings Maps-level polish (0.4.7), Maps-grammar
Seasons grid (0.4.6), Settings/Maps/Games polish (0.4.5), companion
overlay hotkey (0.4.4), and packaging hotfixes 0.4.1-0.4.3 are
unchanged.

### Install

```sh
curl -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash
```

Or extract the tarball and run `./install.sh`. Pin with
`STAT_TRACKER_TAG=stat-tracker-v0.4.13`.

## 0.4.12

Cheap outcome-only poll during `end_reel_wake` even when Tab
scoreboard OCR is in flight (#87). Mid-match Tab-busy poll skip is
unchanged. Confirm and streak rules are unchanged. Ban Heroes still
does not wake end-reel. Tab-reject Victory adopt is out of scope
(follow-up).

0.4.11 shipped end-reel / POTG false-wake tighten (#85). Still on
prior polish / packaging from 0.4.1-0.4.11.

Daemon OCR / capture / sync / store schema are unchanged. In-app
Update now (0.4.8), Settings Maps-level polish (0.4.7), Maps-grammar
Seasons grid (0.4.6), Settings/Maps/Games polish (0.4.5), companion
overlay hotkey (0.4.4), and packaging hotfixes 0.4.1-0.4.3 are
unchanged.

### Install

```sh
curl -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash
```

Or extract the tarball and run `./install.sh`. Pin with
`STAT_TRACKER_TAG=stat-tracker-v0.4.12`.

## 0.4.11

Tighten end-reel / POTG wake false positives (#85): reject
`ENTERING GAME` loading letterbox and Tab scoreboard nameplate
false wakes. Ban Heroes is a distinct `detect_ban_screen` signal
(not an end-reel wake; future: register bans). Real nameplate POTG
and cinematic reel still wake.

0.4.10 shipped nameplate POTG wake (#83). Confirm rules are
unchanged.

Daemon OCR / capture / sync / store schema are unchanged. In-app
Update now (0.4.8), Settings Maps-level polish (0.4.7), Maps-grammar
Seasons grid (0.4.6), Settings/Maps/Games polish (0.4.5), companion
overlay hotkey (0.4.4), and packaging hotfixes 0.4.1-0.4.3 are
unchanged.

### Install

```sh
curl -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash
```

Or extract the tarball and run `./install.sh`. Pin with
`STAT_TRACKER_TAG=stat-tracker-v0.4.11`.

## 0.4.10

POTG nameplate title-card wake (#83): a Play of the Game **nameplate**
title card (gold battletag + white title, color gate) holds full ~4s
poll cadence for 45s. Letterbox / highlight end-reel path is unchanged.
Phrase OCR is optional and log-only, the cheap color gate wakes.
Calibrated on a real 2560×1440 card.

0.4.9 already shipped on-hit poll debug PNGs (#80) and POTG / end-reel
letterbox wake (#81). Confirm rules are unchanged.

Daemon OCR / capture / sync / store schema are unchanged. In-app
Update now (0.4.8), Settings Maps-level polish (0.4.7), Maps-grammar
Seasons grid (0.4.6), Settings/Maps/Games polish (0.4.5), companion
overlay hotkey (0.4.4), and packaging hotfixes 0.4.1-0.4.3 are
unchanged.

### Install

```sh
curl -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash
```

Or extract the tarball and run `./install.sh`. Pin with
`STAT_TRACKER_TAG=stat-tracker-v0.4.10`.

## 0.4.9

On-hit poll debug PNGs (#80): when debug OCR is on (Settings / config
or `STAT_TRACKER_DEBUG_OCR=1`), the normal poll path saves
Victory/Defeat/Draw frames under `debug/poll/` on confirm and on the
first word-OCR streak. Mid-match ticks stay silent.

POTG / end-reel slow-mode wake (#81): a Play of the Game or highlight
end-reel sighting holds full ~4s poll cadence for 45s so the short
Victory/Defeat window is sampled. Confirm rules are unchanged.

Daemon OCR / capture / sync / store schema are unchanged. In-app
Update now (0.4.8), Settings Maps-level polish (0.4.7), Maps-grammar
Seasons grid (0.4.6), Settings/Maps/Games polish (0.4.5), companion
overlay hotkey (0.4.4), and packaging hotfixes 0.4.1-0.4.3 are
unchanged.

### Install

```sh
curl -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash
```

Or extract the tarball and run `./install.sh`. Pin with
`STAT_TRACKER_TAG=stat-tracker-v0.4.9`.

## 0.4.8

In-app Update now (#78): preflight then bootstrap with pinned
`STAT_TRACKER_TAG`; clear blocked reasons.

Copy command for the install curl (#78): Wayland prefers `wl-copy`;
toast if wl-clipboard is missing.

Daemon OCR / capture / sync / store schema are unchanged. Settings
Maps-level polish (0.4.7), Maps-grammar Seasons grid (0.4.6),
Settings/Maps/Games polish (0.4.5), companion overlay hotkey (0.4.4),
and packaging hotfixes 0.4.1-0.4.3 are unchanged.

### Install

```sh
curl -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash
```

Or extract the tarball and run `./install.sh`. Pin with
`STAT_TRACKER_TAG=stat-tracker-v0.4.8`.

## 0.4.7

Settings Maps-level polish (#76): two-column masonry, Stored data spanning
pane, full-width Save footer, denser surface cards. Companion hotkey
setting is unchanged.

Daemon OCR / capture / sync / store schema are unchanged. Packaging
hotfixes 0.4.1-0.4.3, companion overlay hotkey (0.4.4), Settings/Maps/Games
polish (0.4.5), and Maps-grammar Seasons grid (0.4.6) are unchanged.

### Install

```sh
curl -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash
```

Or extract the tarball and run `./install.sh`. Pin with
`STAT_TRACKER_TAG=stat-tracker-v0.4.7`.

## 0.4.6

Seasons Maps-grammar grid (#74): season cards use the same 2-4 column
layout as Maps, with a big WR, win/loss stripe, and FillPortion bar.

Settings denser cards (#74): surface cards with a 1-2 column field grid.
Companion hotkey setting is unchanged.

Daemon OCR / capture / sync / store schema are unchanged. Packaging
hotfixes 0.4.1-0.4.3, companion overlay hotkey (0.4.4), and prior
Settings/Maps/Games polish (0.4.5) are unchanged.

### Install

```sh
curl -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash
```

Or extract the tarball and run `./install.sh`. Pin with
`STAT_TRACKER_TAG=stat-tracker-v0.4.6`.

## 0.4.5

Compact Settings layout (#70): section cards, capped field widths, and a
two-column row for short numbers. Companion hotkey setting is unchanged.

Split-game dedupe (#71): reuse an unfinished same-map/hero session within
~20 min instead of opening a second empty Games card. Tab debounce and the
1800s session grouping window are unchanged.

Maps visual polish (#72): compact 2-4 column map cards with a WR bar and
win/loss stripe.

Daemon OCR / capture / sync / store schema are unchanged. Packaging hotfixes
0.4.1-0.4.3 and the companion overlay hotkey (0.4.4) are unchanged.

### Install

```sh
curl -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash
```

Or extract the tarball and run `./install.sh`. Pin with
`STAT_TRACKER_TAG=stat-tracker-v0.4.5`.

## 0.4.4

Companion overlay show/hide hotkey (#68). **Settings → Companion**: enable
(default on) and a bind field, default **Super+Shift+C**. The overlay stays
click-through (`KeyboardInteractivity::None`); Esc does not apply.

The **main GUI process** reads `/dev/input` with **evdev** (same path as
daemon Tab capture, not X11 `XGrabKey`). Needs the `input` group or seat
`uaccess`, same as Tab. OverlayHold is the same as the tray / header
**Hide / show overlay**: hide sticks until the game ends; the shortcut
shows the overlay again mid-session if you press it while hidden.

Daemon OCR / capture / sync / store schema are unchanged. Desktop-launcher
absolute Exec (0.4.3), optional-tray (0.4.2), and OpenSSL packaging (0.4.1)
are unchanged.

### Install

```sh
curl -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash
```

Or extract the tarball and run `./install.sh`. Pin with
`STAT_TRACKER_TAG=stat-tracker-v0.4.4`.

## 0.4.3

Packaging hotfix for laptop installs after v0.4.2: `stat-tracker-gui` ran
from a terminal but **not from the app launcher**. The installed `.desktop`
had a bare `Exec=stat-tracker-gui`. Graphical sessions (Cosmic / GNOME /
**AerynOS**) often omit `~/.local/bin` from launcher PATH even when a
login shell has it.

- Installer writes absolute `Exec=` and `TryExec=` to
  `$PREFIX/bin/stat-tracker-gui` (default `~/.local/bin/stat-tracker-gui`).
- `Icon=applications-games` is a Freedesktop **theme name**, not a file
  path. A missing theme icon only drops the pictogram; it does not block
  launch. `gtk-update-icon-cache` is not required.
- After install, `update-desktop-database ~/.local/share/applications`
  (already run when `desktop-file-utils` is present; printed as a hint
  when it is not).

Daemon OCR / capture / sync / store schema are unchanged. OpenSSL
packaging (0.4.1) and optional-tray (0.4.2) are unchanged. Reinstall to
refresh the `.desktop` file.

### Install

```sh
curl -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash
```

Or extract the tarball and run `./install.sh`. Pin with
`STAT_TRACKER_TAG=stat-tracker-v0.4.3`.

## 0.4.2

Hotfix for laptop installs after v0.4.1: `stat-tracker-gui` panicked on start
when `libayatana-appindicator3` / `libappindicator3` was missing:

```
Failed to load ayatana-appindicator3 or appindicator3 dynamic library
```

`tray-icon` → `libappindicator-sys` `dlopen`s those sonames and used to
`panic!` if neither loaded. The Iced window now starts without a tray
(warning + toast). Hide-to-tray needs the system lib; closing the window
quits when there is no tray.

- Optional Ayatana AppIndicator package on distros that ship it
  (Debian/Ubuntu: `libayatana-appindicator3-1`, Fedora:
  `libayatana-appindicator-gtk3`, Arch: `libayatana-appindicator`).
- AerynOS may not ship it, the main window still works.

Daemon OCR / capture / sync / store schema are unchanged. OpenSSL packaging
from 0.4.1 is unchanged.

### Install

```sh
curl -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash
```

Or extract the tarball and run `./install.sh`. Pin with
`STAT_TRACKER_TAG=stat-tracker-v0.4.2`.

## 0.4.1

Hotfix for laptop installs of v0.4.0: `stat-tracker-gui` failed on hosts
with a newer system OpenSSL (`OPENSSL_3.2.0 not found`, required by
`libcryptsetup`) because the release bundled Ubuntu 22.04 `libcrypto.so.3`
into `~/.local/lib` and both binaries' RUNPATH (`$ORIGIN/../lib`) searched
that copy first.

- Do **not** bundle `libcrypto` / `libssl` (host OpenSSL wins).
- Isolate OCR `.so`s under `$PREFIX/lib/scuffed-stat-tracker/ocr` (daemon
  RUNPATH) and libxdo under `…/gui` so they are not on the GUI RUNPATH.
- Reinstall removes leftover v0.4.0 sonames from `$PREFIX/lib`.

Daemon OCR / capture / sync / store schema are unchanged.

### Install

```sh
curl -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash
```

Or extract the tarball and run `./install.sh`. Pin with
`STAT_TRACKER_TAG=stat-tracker-v0.4.1`. If you already installed v0.4.0,
run the 0.4.1 installer (it deletes the leftover `libcrypto.so.3` /
`libssl.so.3` from `~/.local/lib`).

## 0.4.0

First Iced-only desktop release. Latest published before this cut was
`stat-tracker-v0.3.4`. Daemon OCR / capture / sync / store schema are unchanged.

### Highlights

- **Iced 0.14 redesign** (`scuffed-stat-tracker-ui`): Overview, Games, Heroes,
  Maps, Seasons, and Settings. Same snapshot + `StoreCommand` contract as before.
- **Companion overlay**: layer-shell panel (`stat-tracker-gui --companion`)
  that sits above fullscreen Overwatch while the game process is running.
- **Dioxus GUI removed** (P5 / #61). The daemon crate is daemon-only; Iced is
  the sole desktop UI.
- **Reinstall keeps the `stat-tracker-gui` binary name.** Desktop entry, PATH,
  and tarball layout are unchanged. Run `./install.sh` (or the bootstrap
  one-liner) to replace a Dioxus binary in place.

### Requirements

- **Daemon:** glibc ≥ 2.35; OCR libraries are bundled.
- **GUI:** GTK 3 + a Vulkan-capable GPU/compositor (or Iced software fallback)
  + glibc ≥ 2.35.
- **Host:** Linux + Wayland (or experimental X11) and membership in the
  `input` group. `eng` + `koverwatch` tessdata are bundled.

### Install

```sh
curl -fsSL https://raw.githubusercontent.com/FrozenTear/scuffed-crew/main/crates/stat-tracker/dist/bootstrap.sh | bash
```

Or extract `scuffed-stat-tracker-linux-x86_64.tar.gz` and run `./install.sh`.
Pin a tag with `STAT_TRACKER_TAG=stat-tracker-v0.4.0`.
