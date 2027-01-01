# Recognizer asset packs

A pack is one tar file of small images and JSON that the stat tracker needs
to read the game screen: hero portraits, ban icons, map-name glyphs, result
words. The tracker does not ship them. It downloads them from the site with
its sync token and unpacks them under its data folder.

Packs are game art. Do not commit them. Do not attach them to a GitHub
release, a PR, or a comment. Do not put them in fixtures or under
`crates/stat-tracker/test-data/`. They live in two places only: the build
folder on the machine that made them, and `PACKS_DIR` on the server.

The one approved exception is the nine rank emblems in
`crates/app/assets/rank-icons`, which the site's rank chart needs at build
time. They are not a pack; see `crates/app/assets/rank-icons/LICENCE-NOTE.md`.

To change a pack on your own PC, see
[Hand-edit a reader pack](hand-edit-reader-packs.md).

## The packs

| Pack | What it is for | Size on 2026-10-13 |
| --- | --- | --- |
| `heroes-v1.tar` | hero portraits, the first pack | on the server; not built by packgen |
| `heroes-v2.tar` | hero portraits for 1440p-scale boards | 860 KiB |
| `heroes-v2-1080.tar` | hero portraits for boards with a crop at most 881 px high | 590 KiB |
| `bans-v1.tar` | ban icons | 600 KiB |
| `maps-v1.tar` | map-name glyphs | 40 KiB |
| `words-v1.tar` | result words | 90 KiB |
| `names-v1.tar` | optional. Single-letter templates only, no member data. Version `full-20261019`. The name reader uses it for the player's own row and falls back to Tesseract until it has loaded | 1.9 MB |
| `bans-picks-v1.tar` | optional. Hero icons for the bans and picks reader (cv-v1): one 100 by 96 `<hero>.png` for each of the 55 icon-pack heroes (the full name roster; `hudson.png` optional), plus an optional `no-preference.png`. Game art, built from real frames, so it is private like the others | live |
| `rank-v1.tar` | optional. One `templates.json`: the glyph and word templates of the rank screen reader (rank-v1), cut from real rank screens | 1.4 MB |
| `queue-title-v1.tar` | optional. One `templates.json`: the title templates of the queue title reader, cut from real pre-game screens | 80 KiB |

Which folder each one lands in, what may be inside, and which reader uses it
are in [Reference: inside a pack](#reference-inside-a-pack).

The server serves any valid name in its list. A tracker asks for the names
that are built into it and ignores every other entry.

## Names, versions, and which tracker asks for what

**A file name is a format generation.** `<family>-v<generation>[-<variant>].tar`,
lowercase letters, digits and `-`: `words-v1.tar` is the first layout of the
result-words pack. The names are compiled into the tracker
(`PACKS` in `crates/stat-tracker/src/packs/layout.rs`, `packs.rs` before
0.6.0-alpha.1), and a released tracker asks
for its packs by exactly those names.

**The `version` is the content.** New art for the same layout (a game patch
changes the portraits in `heroes-v2.tar`, a phrase mask is added to
`words-v1.tar`) is published under the **same name with a new `version`**.
A tracker downloads a pack again when the listed `version` differs from the
one it recorded, so every tracker that asks for that pack picks the new
content up on its next sync.
This is the normal way to change a pack. See
[Update a pack in place](#update-a-pack-in-place).

**A new name is only for a layout that released trackers cannot read.** If
`words-v1.tar` could not hold what the reader needs, the new layout would be
`words-v2.tar`, published beside `words-v1.tar`, and a tracker release would
name it. Until then it is listed and ignored, which is harmless.

Same name, other bytes and the **same** `version` is always a mistake: the
bytes changed and no tracker that has the pack would ever fetch them. The
publish script refuses that, with every option.

Which names each tracker asks for:

| Tracker | Asks for |
| --- | --- |
| 0.5.0-alpha.1 | no packs |
| 0.5.0-alpha.2 to 0.5.0-alpha.6 | `heroes-v1.tar` only |
| 0.5.0-alpha.7 to 0.5.0-alpha.12 | six: `heroes-v1.tar` first, then `heroes-v2.tar`, `heroes-v2-1080.tar`, `bans-v1.tar`, `maps-v1.tar`, `words-v1.tar` |
| 0.5.0-rc.1 to 0.5.0-rc.9, 0.5.0, and 0.6.0-alpha.1 to 0.6.0-alpha.1.4 | seven: the six, then `names-v1.tar` (optional) |
| 0.6.0-alpha.2 to 0.6.0-alpha.3 | eight: the seven, then `bans-picks-v1.tar` (optional) |
| 0.6.0-alpha.3.1 and later, and main | ten: the eight, then `rank-v1.tar` (optional) and `queue-title-v1.tar` (optional) |

No tracker pins a pack `version`: each one takes the `version` the list
gives. `heroes-v1.tar` is the only pack every release needs (it is the one
marked `required` in `PACKS`): without it every released tracker reports
"The reader pack did not match the site" for the hero pack. All ten names
are asked for by a released tracker, so all ten must stay. Older trackers
ignore the names they do not know. A name may
leave the list only when no tracker release that members still run asks for
it. The publish script warns when the list has no `heroes-v1.tar`.

## Build

Packs are built on the operator's machine with packgen
(`crates/stat-tracker/scripts/packgen.py`; on the `claude/packgen` branch
until it is merged). It reads game-art extracts and labelled captures from
paths given on the command line, refuses to write into a git work tree, and
writes one folder: `<out>/packs/` with one `<name>.tar` per pack and a
`manifest.json` that lists each tar's `name`, `version`, `sha256` and `size`.
That `packs/` folder is the `<outdir>` for the publish script. The inputs and
the output stay on the build machine. The subcommands and their inputs are in
the docstring at the top of the script.

`heroes-v1.tar` is older than packgen. It was copied to the server by hand
and is not in the packgen output. Publishing leaves it alone.

An `<outdir>` does not have to hold every pack. To change one pack, a folder
with that one tar and a `manifest.json` that lists it is enough.

### Rank and queue title

`scuffed-pack-cutter` cuts `rank-v1.tar` and `queue-title-v1.tar`
(`RANK_PACK_NAME` and `QUEUE_TITLE_PACK_NAME` in
`crates/stat-tracker/src/packs/layout.rs`). Release builds ship only
`--bin scuffed-stat-tracker`, so run the cutter from a checkout:

```text
cargo run --release -p scuffed-stat-tracker --bin scuffed-pack-cutter -- cut --kind rank|queue-title --labels FILE [--frames DIR] [--role-labels FILE] [--base DIR] [--replace CLASS ...] [--replace-all] [--allow-near] [--force] --out DIR
cargo run --release -p scuffed-stat-tracker --bin scuffed-pack-cutter -- pack --kind rank|queue-title --dir DIR --name NAME.tar --version VER --out DIR
cargo run --release -p scuffed-stat-tracker --bin scuffed-pack-cutter -- eval --kind rank|queue-title --labels FILE [--frames DIR] --baseline DIR --candidate DIR --set-name NAME [--role-labels FILE] [--allow-drop CLASS ...] [--allow-unverified CLASS ...]
```

The tracker loads both packs. `PACKS` gives them
`PackLayout::TemplatesJson` (exactly one `templates.json`). A published tar
unpacks to `templates/rank-v1` (`RANK_PACK_DIR`) or
`templates/queue-title-v1` (`QUEUE_TITLE_PACK_DIR`). Each reader matches
the templates in that folder. The load is optional and stays off unless
**Read my rank after Comp games** (`rank_reader`) is on.
`STAT_TRACKER_RANK_RECOGNIZER` and `STAT_TRACKER_QUEUE_TITLE_RECOGNIZER`,
when set and not blank, override that switch, each for its own reader. A
reader that is on loads its pack at daemon start. From 0.7.0-alpha.2 it
loads it again between games after the daemon installs a newer one. The
`Learner` is the one the
ignored benches use to build those templates. It is not what a reader runs
at match time.

`cut` writes `templates.json`. `--frames` is required for rank. For
queue-title it is required only when a label path is relative. `--base`,
`--baseline` and `--candidate` are folders that hold `templates.json`, not
tars. Extract the published tar, or point at the tracker's
`templates/rank-v1` or `templates/queue-title-v1` folder. On a conflict the
default mix is weighted by sample count (`n`), and the summary prints
`n <base> -> <new>` on every class line. That mix is for new frames. Cutting
`--base` from the same labelled frames that built the pack mixes each class
in a second time, so `n` doubles and the vector stays about the same (both
mixes round in f32, so the last bits can move). Recut those frames
with `--replace-all`, or `--replace` for the classes that should be
replaced. `--replace CLASS` (repeatable) or `--replace-all` keeps the new
cut instead. A numeric class the labels did not actually show is not a
recut: it stays the base template and prints `kept from base (pooled)`. A
base template marked `pooled` is replaced by an observed cut of that class,
not averaged into the pool. Pooling fills a class only when neither side has
it, and that line prints `new (pooled)`, with or without `--base`.

The published `rank-v1` was cut before the `pooled` mark existed, so a
`--base` recut against it cannot tell its pooled fills from real cuts: it
prints `base pack has unmarked pooled fills (cut before pooled marks
existed, or recut from such a pack): an observed fill is mixed unless
replaced, the written pack keeps the rest unmarked, so do not use it as a
later --base`. Such a recut can mark the classes
it brings into the pool, while every inherited fill stays unmarked, so one
`pooled` mark does not make a pack safe. The cutter also warns when any
numeric template of a class its family does not offer (`sr/%`,
`change/%`) lacks the mark: the Learner never cuts one, so it is an
inherited fill. Do not use the base that triggers this warning, or the pack
such a cut writes, as a later `--base` until a full cut without unmarked
fills exists. The first such
pack comes from a cut of the full label set without `--base`, held to the
published pack by `eval`.

`cut` refuses `--out` equal to `--base`, refuses an `--out` that already
holds `templates.json` unless `--force`, and writes the file by rename. It
also refuses an existing `--out` that group or other can read, and it does
not chmod that directory. `pack` refuses an `<out>/packs` that group or
other can read. `pack` checks `--name` against the
kind (`rank-v1.tar` or `queue-title-v1.tar`), loads the folder with that
kind's reader, and prints the sha256 of `templates.json`. `eval` diffs the
two packs first. Every changed class needs a labelled frame that shows that
class, unless `--allow-unverified CLASS` names it. Rank coverage is per
class (an `sr/7` needs a labelled SR that contains a 7; a `role/Tank` needs
a Tank label; a `division/3` needs a division 3 label; an `emblem/3` needs a
division 2 or 4 label, whose emblems show the 3), the same way a queue class
needs a frame of that title. A class the reader never offers in its family
(`pct/sr_icon`, `sr/%`) cannot change a read and needs no frame. A pooled
numeric template is verified by a frame that shows that class in any
numeric field. Then
it scores the candidate pack against the baseline pack on every row,
including a title the baseline pack does not have. It fails on a new wrong,
on a frame that was correct and is now unread or wrong, on a dropped
baseline class, or on a changed class with no labelled frame.
`--allow-drop CLASS` (repeat it for each class) is the escape for a drop.
Leave-one-out stays in the report as generalisation and does not gate. The
report prints `labelled: N`, `regressed frames:`, `allowed drops:`,
`changed class`, and `candidate templates.json sha256:`. Compare that sha
with the sha `pack` prints for the same file. `result:` is the last line.
`regressed frames:` uses the label path, so a queue set with absolute paths
prints home-folder paths. The `ignored keys in <labels path>:` and
`skipped N row(s) with visible: false in <labels path>` lines print the
labels path as typed, so they can hold a home-folder path too. Trim those
before pasting a report into a PR or the fleet channel.

`cut` also refuses a title or a rank word (`role_rank`, `next_mode_hint`,
each `change_tags` entry) with a leading, trailing, or doubled space, and a
role file that lists the same game twice. A label row may carry the extra
keys the label tools write, and nothing else:

- rank: `index`, `screen`, `hero`, `notes`, `labeler`, `placement_progress`
- role file: `index`, `file`, `evidence`, `labeler`
- queue title: `width`, `height`, `title_box`, `note`, `set`

They are not read, and one `ignored keys in <labels path>:` line per file
lists their names. Any other key is refused as `unknown key`, so a typo such
as `hero_sr_chnage` stops the cut instead of blinding the gate to that
field. A duplicate key in one row, or a value of the wrong type (a non-string
queue `frame` included), is an error. Queue errors name the file line.
Rank label errors name the file line too: a spaced word, a bad game or
file name, an image header read, and a full decode. `pack` writes
`<out>/packs/manifest.json` as mode 0600, the same as each tar.

A queue row with `visible: false` marks a title the frame does not show. It
is skipped: not learned and not scored, and `cut` and `eval` print
`skipped N row(s) with visible: false in <labels path>`. If every row is
hidden, that line still prints, then the `no classes` or `empty label set`
error. `visible: true` or no `visible` key is a normal row; any other value
is an error. A hidden row still needs `path`, `screen` (one of the known screens)
and `title_text` as strings, `frame` must be a string if present, and
`title_text` is checked for spaces, before it is skipped. Its frame file is
not opened. The `eval` header prints
`frames: N scored: N hidden: N layout-skipped: N`, so hidden rows are not
counted as layout-skipped. The ignored `bench_labelled_queue_titles` bench does not read
`visible`: it still learns and scores hidden rows, so its numbers can
differ from the cutter's on a set that has them.

Two classes the reader compares, when one of them is new or re-learned, are
refused when they correlate above the reader's margin. Rank compares raw
template dots and does not use the reader's aspect term, so it can refuse a
pair the reader would separate by width. Queue compares the reader's
whole-title NCC. Two kept base classes do not block a recut. `--allow-near`
writes the pack anyway, and the summary still lists every near pair as
`allowed near pair:`.

Exit status: 0 when eval passes or help is shown, 1 when the eval gate
fails, 2 on any other error. `-h` and `--help` are help only as the command
or in flag-name position. A repeated flag is an error, except the repeatable
`--replace`, `--allow-drop` and `--allow-unverified`.

Inputs and output stay on the build machine. `cut` and `pack` refuse an
`--out` inside a git work tree. Any `..` in `--out` is refused, whether or
not the path would land in a repo. Eval must pass against the published
pack before a publish. This tool does not publish. Publishing still needs
FrozenTear's go, then `scripts/publish-packs.sh`.

## Publish

The examples are bash. Run them from a checkout of this repo, in `bash`.

```bash
# 1. Check the build folder. Reads no server.
scripts/publish-packs.sh --check ~/.local/share/scuffed-stat-tracker-packbuild/packs

# 2. See what would happen. Reads the server, changes nothing.
scripts/publish-packs.sh --dry-run --host root@your-vps ~/.local/share/scuffed-stat-tracker-packbuild/packs

# 3. Do it.
scripts/publish-packs.sh --host root@your-vps ~/.local/share/scuffed-stat-tracker-packbuild/packs
```

The server does not need a restart. It reads `manifest.json` on every
request, and the container sees the volume's files as soon as they land.

`--host` is the ssh login that owns the podman volumes (root on the VPS).
The script finds the one volume named `packs-data` or `<project>_packs-data`
(on the VPS: `scuffed-crew_packs-data`) and writes into its mountpoint, the
same way `scripts/backup.sh` reads the other volumes. Nothing is installed on
the server: the destination half of the script (`scripts/lib/packs-dest.sh`)
is sent over the ssh connection, one connection to read and one to publish.

The server needs bash 4.4 or newer, GNU coreutils 8.24 or newer, `flock`
(part of util-linux) and podman. The destination half checks the first three
itself and stops with a clear message, also on a dry run. It flushes the
files it wrote with `sync <file>`. It never calls a bare `sync`, which would
stall a busy host. One publish runs at a time: the destination half holds a
lock on the folder, and a second publish is refused while it is held.

Other destinations:

| Want | Run |
| --- | --- |
| the podman volume on this machine | `scripts/publish-packs.sh --local-volume <outdir>` |
| a plain folder on this machine | `PACKS_DEST=/some/dir scripts/publish-packs.sh <outdir>` |
| a plain folder on the server | `PACKS_DEST=/some/dir scripts/publish-packs.sh --host root@your-vps <outdir>` |
| a volume with another name | `PACKS_VOLUME=<full name>` with `--host` or `--local-volume` |

`PACKS_VOLUME` is the full volume name. A prefix is refused.

### What it refuses

Before it touches the destination, the script refuses:

- an `<outdir>` inside a git work tree;
- a manifest entry whose tar is missing, and a tar the manifest does not list;
- a tar whose sha256 or size differs from its manifest entry;
- a pack name that is not `[a-z0-9-]+.tar`, so no path separators;
- a file that is not a plain tar (a gzip file named `.tar`, for example);
- a tar that holds an absolute path, `..`, a symlink, a hard link, or a
  device node. Tars are listed with `tar -t`. They are never unpacked;
- a pack whose inner `manifest.json` has another `name` or `version` than its
  list entry (the tracker would refuse that pack);
- a pack over 32 MiB, and a merged list over 32 entries or 64 KiB (the
  tracker's and the server's limits).

After it has read the destination, it also refuses:

- a published name with other bytes and the same `version`, always;
- a published name with a new `version`, unless `--update` is given;
- a destination without `manifest.json`, unless `--first-publish` is given,
  and with it a folder that holds anything but packs of this publish. Six
  packs are live, so on the VPS a run that reports `0 pack(s) published` is
  looking at the wrong folder;
- a published list whose own files are missing or damaged. Publish that pack
  again, or roll back, first;
- a backups folder inside the destination, also through a symlink, or
  inside a git work tree;
- a second publish while one is running.

### What it does

1. **Merge.** Packs that are published and not in `<outdir>` stay listed, in
   their old order. New packs go last. A pack with the same name, version and
   sha256 is skipped.
2. **Upload.** Each tar goes to a temp name in the destination folder
   (`.<name>.publish-<stamp>.tmp`). Its sha256 and size are checked there.
3. **Check.** The new manifest is written beside the old one and flushed.
   Every pack it lists must be at the destination with that sha256 and size.
   If not, the run stops here.
4. **Save.** The old manifest is copied to the backups folder. For an update
   the old tar is copied there too, and the copy's sha256 is checked.
5. **Switch.** New names are renamed into place. Then, back to back: the tar
   of each updated pack, and last the new manifest over `manifest.json`.
6. **Verify.** The manifest is read back, and every listed pack is hashed
   again at the destination.

A failure or a lost connection before the last rename of step 5 leaves the
old manifest and every tar it lists as they were. A new tar may already be in
the folder. Nothing lists it, so the server does not serve it. Temp files
from a killed run are removed by the next run; only the script's own temp
names are, never another file.

A file that is already in the folder under the name of a pack being
published as `new` or `repaired` (an unlisted tar of an earlier run, or a
damaged one) is not simply overwritten: a copy goes to
`packs-set-aside-<stamp>/` in the backups folder first, and the run prints
`Set aside: ...`. A failed run can leave its copies in the backups folder.

It prints one line per pack:

```text
PACK                   VERSION          SIZE  SHA256        STATUS
heroes-v1.tar          1              123456  0123456789ab  kept
maps-v1.tar            1               40960  0123456789ab  skipped
words-v1.tar           2               93184  0123456789ab  updated (1 -> 2)
words-v2.tar           1               93184  0123456789ab  new
```

`kept` is published and not in `<outdir>`. `skipped` is in both, identical.
`new` was uploaded under a name that was not listed. `updated (1 -> 2)` got
new bytes and a new version under its old name. `repaired` means the pack was
listed but its file at the destination was missing or damaged, and was
uploaded again. A run that only repairs does not change the list: it prints
`Backup: not needed` and no rollback line.

The script cannot tell a newer `version` from an older one; it only sees
that they differ. Read every `updated` row before a real run.

### When a run does not end cleanly

The script never says what is live from memory. If the publish half fails,
the connection drops, or a signal arrives, it waits for a publish half that
is still running, reads the destination again, and prints one of:

- **the OLD list is still live, every pack in place.** Nothing was published.
- **the NEW list is live, every pack in place.** The publish did happen. The
  `Backup:` and `Rollback:` lines are printed.
- **the OLD list is live, but `<pack>` does not match it.** A publish was
  killed between the two renames of an update. Run the same command again:
  it puts the old file back first, then publishes. The by-hand line that is
  printed does the same repair alone.
- **what is live is NOT known.** The destination could not be read again.
  Run the same command with `--dry-run` to look.

It exits non-zero in all four. A SIGTERM, SIGINT or SIGHUP sent to the
script alone while the publish half runs does not stop that half: the script
waits for it, prints the `Backup:` and `Rollback:` lines, and exits with the
signal's status. Ctrl-C in a terminal is different: it also reaches the
publish half (a local destination) or ends the ssh connection (`--host`).
The publish half then stops before the switch or finishes it, and the
script reads back and reports which, as above.

If a half-switched pack cannot be repaired, the script says why and changes
nothing: the saved copy of the old tar is gone (remove
`<destination>/.publish-journal` by hand, then publish that pack again), or
the list names bytes that are neither the old file nor the one in the
folder (compare by hand, then remove that file).

### Update a pack in place

```bash
scripts/publish-packs.sh --dry-run --update --host root@your-vps <outdir>
scripts/publish-packs.sh --update --host root@your-vps <outdir>
```

`--update` allows a published name to get new bytes under a new `version`.
Without it that is refused, so an update never happens by accident. Bump the
version when you build the pack (the tar's inner `manifest.json` and the
list entry must agree). The table shows `updated (1 -> 2)`, and the old tar
is saved in the backups folder (`packs-tars-pre-<stamp>/`).

An update is two renames, the tar and then `manifest.json`, a few
milliseconds apart, and for that moment the old list is live over the new
bytes. The server answers 404 `pack_not_found` for that pack when its size
changed, a tracker refuses bytes whose sha256 is not the listed one and keeps
its folder, and a tracker that already has the old version asks for nothing:
no tracker installs a wrong pack, and its next sync gets the new one.

SIGTERM, SIGINT and SIGHUP are ignored for those two renames: one that
arrives then is dropped and the update goes through. `kill -9` or a power
cut between them leaves the old list over the new tar. The destination half
wrote down what it was doing before the first rename
(`.publish-journal`), and the next run reads that note against the live
`manifest.json`: a pack whose old bytes the live list still names gets them
back from the saved copy before anything else is done, and a pack whose file
already matches the live list is never touched.

A member's tracker notices the update on its next sync: a restart, or the
setup guide's "Download reader pack".

### Taking a pack off the list

The script never removes a pack from the list. There is no `--keep` and no
`--replace`. The list holds one entry per format generation and has room for
32, and a missing name breaks every tracker release that asks for it (see the
table in [Names, versions, and which tracker asks for what](#names-versions-and-which-tracker-asks-for-what)).
If a name really has to go, that is a deliberate edit of `manifest.json` on
the server, by hand, after checking that table and with no publish running:
write the new file beside the old one and rename it over.

## Verify

The script verifies the destination itself (step 6) and prints
`Verified: ...`. That proves the files. It does not prove that the site
serves them.

To check through the site, give the script a tracker token in the
environment:

```bash
read -rs PACKS_TRACKER_TOKEN && export PACKS_TRACKER_TOKEN
PACKS_SITE_URL=https://your-site scripts/publish-packs.sh --host root@your-vps <outdir>
unset PACKS_TRACKER_TOKEN
```

Make a token for this check: sign in to the site, open `/stats/tokens`
("Tracker tokens"), press "New token", label it (`packs-check`), and copy it
when it is shown. Paste it at the `read` prompt, which does not echo.
Revoke it on the same page afterwards. Do not take the token out of a
tracker's settings.

The script then calls `GET /api/tracker/packs`, compares the list with the
manifest at the destination, downloads every pack, and compares status,
`ETag`, `Content-Length` and the sha256 of the body. The token is read from
`PACKS_TRACKER_TOKEN` only. There is no command-line option for it. It is
never printed, it is in no command line (curl reads it from a mode-600 file
in the script's temp folder, removed when the script ends), no child process
gets it in its environment (it is taken out on the script's first line),
and a `bash -x` trace does not show it. The site URL and the token's shape
are checked before anything is published.

With nothing to publish the same command only runs the check, so it can be
repeated. Without a token the script says `Authenticated check: SKIPPED`.

The pack routes allow 16 requests in a burst per client IP, then one every
10 seconds, and answer 429 with the seconds to wait. One check is one
request for the list plus one per listed pack, so eleven requests for ten
packs. A second check within a minute is not a failure: the
script waits as long as each 429 asks (up to six times per request) and goes
on, so it is slower, about ten seconds per pack.

## Roll back

Every publish that replaces a manifest copies the old one to the backups
folder on the destination machine first, and prints the path and one command:

```text
Backup: /root/scuffed-crew-backups/packs-manifest-pre-20261013T120000Z.json
Rollback: ssh root@your-vps "flock -w 60 <volume> sh -c 'cp -p /root/scuffed-crew-backups/packs-manifest-pre-20261013T120000Z.json <volume>/.manifest.json.rollback-20261013T120000Z.tmp && mv -f <volume>/.manifest.json.rollback-20261013T120000Z.tmp <volume>/manifest.json'"
```

Run that line as printed. It puts the old list back with one rename. The
tars of the rolled-back publish stay in the folder unlisted, so the server
does not serve them. The line is one `sh -c` command: it can be pasted into
bash or nushell, and it does not depend on root's login shell on the server.
It runs under the publish lock (`flock`), waiting up to a minute for a
publish that is running, so the two never work on the folder at once.

After an update the line is longer. It first puts each saved tar back, then
the manifest:

```text
Old tar: /root/scuffed-crew-backups/packs-tars-pre-20261013T120000Z/words-v1.tar
Backup: /root/scuffed-crew-backups/packs-manifest-pre-20261013T120000Z.json
Rollback: ssh root@your-vps "flock -w 60 <volume> sh -c 'cp -p <old tar> <volume>/.words-v1.tar.rollback-<stamp>.tmp && mv -f <volume>/.words-v1.tar.rollback-<stamp>.tmp <volume>/words-v1.tar && cp -p <backup> <volume>/.manifest.json.rollback-<stamp>.tmp && mv -f <volume>/.manifest.json.rollback-<stamp>.tmp <volume>/manifest.json'"
```

Every file is copied to a temp name in the volume and renamed into place. It
never writes over a live tar, so a download that is running keeps the bytes
it started with, and it does not touch the folder's mode. The line is built
from files the script hashed after the publish: a saved file that is not the
old one is not offered. A rolled-back update has the same short window as
the update itself. Trackers that already fetched the new version see the old
`version` again and fetch the old pack on their next sync. For a tracker
from 0.7.0-alpha.2 whose daemon is running, that is its next hourly check
([The hourly check for newer packs](#the-hourly-check-for-newer-packs)).

The backups folder is `~/scuffed-crew-backups` of the login that ran the
destination half (`/root/scuffed-crew-backups` on the VPS).
`PACKS_BACKUP_DIR` changes it. It must be outside the destination and
outside any git work tree (old packs are saved there). A folder the script
creates is mode 0700; an existing one is left as it is. The first
publish into an empty folder has nothing to back up. Its rollback line
removes `manifest.json`, which turns the pack routes off again.

`scripts/backup.sh` does not snapshot the packs volume. The copy of record
is the build folder on the operator's machine.

## Example: a content update, start to end

`words-v1.tar` goes from version 1 to version 2. `<outdir>` holds the new
build. Run this in `bash`, from a checkout of this repo. `<vps>` is the
server and `<site>` the public host name.

```bash
unset PACKS_DEST PACKS_VOLUME PACKS_BACKUP_DIR

# 1. Local check. Reads no server.
scripts/publish-packs.sh --check <outdir>

# 2. A read-only look at the server: versions, the lock tool, the one packs
#    volume, and the six tars plus manifest.json in it.
ssh root@<vps> 'bash --version | head -n1; sync --version | head -n1; command -v flock; podman volume ls --format "{{.Name}}" | grep packs-data; ls -la "$(podman volume inspect scuffed-crew_packs-data --format "{{.Mountpoint}}")"'

# 3. Dry run. Changes nothing. Want: "Destination: .../scuffed-crew_packs-data/_data
#    (6 pack(s) published)", one row "words-v1.tar 2 ... updated (1 -> 2)",
#    every other row kept or skipped.
scripts/publish-packs.sh --dry-run --update --host root@<vps> <outdir>

# 4. The update. Copy the "Old tar:", "Backup:" and "Rollback:" lines before
#    you close the terminal. Want: "Verified: ... 6 pack(s) match".
scripts/publish-packs.sh --update --host root@<vps> <outdir>

# 5. Verify through the site. Nothing is published again; only the check runs.
read -rs PACKS_TRACKER_TOKEN && export PACKS_TRACKER_TOKEN
PACKS_SITE_URL=https://<site> scripts/publish-packs.sh --host root@<vps> <outdir>
unset PACKS_TRACKER_TOKEN

# 6. Roll back, if needed: run the "Rollback:" line from step 4 as printed.
```

Stop, and change nothing, if step 3 prints `0 pack(s) published`, another
path than the packs volume, `under the same version` for any pack, or
`updated` for a pack you did not mean to change. If step 4 does not end with
`Verified`, read what it printed about which list is live
([When a run does not end cleanly](#when-a-run-does-not-end-cleanly)).

## What a member's tracker does on its next start

Nothing is pushed. A tracker reads the list when its daemon starts and when
the setup guide runs its reader pack step. From 0.7.0-alpha.2 its daemon
also reads it about once an hour while it runs
([The hourly check for newer packs](#the-hourly-check-for-newer-packs)).
Which packs it then asks for depends on the tracker release.

**Released trackers, 0.5.0-alpha.2 to alpha.6**, know one pack name:

- They read the list and look for `heroes-v1.tar`. Every other entry is
  ignored. The newer packs do nothing for these members until they
  install a tracker that names them.
- `heroes-v1.tar` is downloaded when its folder is missing, or when the
  listed `version` differs from the one recorded in
  `<data_dir>/templates/pack-versions.json`.
- A list with entries but without `heroes-v1.tar` is reported as "The reader
  pack did not match the site". The hero folder they have is kept.

**The tracker on main** knows all ten
(see the table above for which names each release asks for):

- **Daemon start** syncs `heroes-v1.tar` only (the list and one file) and
  then starts capture. The other packs are synced in the background
  with the same list, so capture never waits on them.
- **While the daemon runs**, that background job keeps trying until every
  pack is in place or not on the list. See
  [The daemon's background job](#the-daemons-background-job). From
  0.7.0-alpha.2 it then checks for newer packs about once an hour.
- **Setup guide** ("Download reader pack") syncs all of them, once per click.
- **`--vacuum`** does the start sync (the list and `heroes-v1.tar`), then
  compacts and exits. It never starts the background job, so nothing is
  tried again, and a pack sync that failed in that run is not logged.
- A pack is downloaded when its folder is missing (for `rank-v1.tar` and
  `queue-title-v1.tar`, or `templates.json` missing), or when the listed
  `version` differs from the one recorded in
  `<data_dir>/templates/pack-versions.json`. Otherwise it is left alone.
- A name the tracker does not know is ignored. A name it knows that the
  list does not have is reported as not listed, and its folder is kept.
- The new reader notices a new hero or map folder on a later board, without
  another restart.

In every release, each download is checked against the list's size and
sha256 before anything is unpacked, then unpacked into a staging folder and
swapped in. A failed download or a refused pack leaves the old folder in
place.

So after a publish: a member who restarts the tracker gets what their
release asks for. On a tracker from 0.7.0-alpha.2, a member who does not
restart gets the new version at the next hourly check, and the daemon
starts using it without a restart (a rank, queue title, hero or bans and
picks pack between games). On an older tracker the background job ends
once every pack is current and does not look for new versions after that,
so a member who does not restart keeps running on what they have.

More detail on a sync, for the tracker on main:

- **One sync at a time.** A sync holds an exclusive lock on
  `<data_dir>/templates/.pack-sync.lock` before its first request. A second
  sync (the daemon and the app at once) sends nothing and reports "A reader
  pack sync is already running. Try again in a moment." That is not a failure.
- A 401, 403, 429, or `packs_disabled` answer on one download stops the packs
  after it for that run. Their folders are kept, and a pack that is already
  current is still reported as current. The setup guide tries again on the
  next click. The daemon's background job tries again by itself.
- A first install of all ten is eleven requests (the list and ten files),
  inside the burst of 16 (`PACK_IP_BURST` in `crates/types`).
- An install that is not linked to a site account has no sync token and runs
  no pack sync at all, so `bans-picks-v1.tar` never arrives. The bans and
  picks reader then reads nothing, the game is still recorded, and the app
  shows a warning that says to link a site account in Settings.
- Staging (`.<pack>-next-*`) and backup (`.<pack>-prev-*`) folders left under
  `templates/` by a killed sync are removed by the next sync once they are
  an hour old. A `rank-v1` or `queue-title-v1` staging folder that holds
  files and is not exactly the recorded official `templates.json` (an old
  tree a keep could not move out) is moved to `templates-kept/` instead. A
  download that was unpacked and never went live is no such tree and is
  removed.

### The daemon's background job

One job per daemon owns "make every pack current". Every daemon that has
sync set up starts it, whatever the start sync came to. A second start on
the same data folder exits at the pid check before it sends anything.

- Its first try carries on from the start sync with the same list. If the
  start sync was refused (429, 401, 403, `packs_disabled`), found the lock
  busy or got no answer, the job sends nothing and waits first.
- It keeps the list it has. The list is read again only when it is 30
  minutes old, or when a download showed it is out of date (a listed pack
  was a 404, or its bytes did not match the listed size and sha256). So the
  request after a 429 is the refused download, not the list.
- How long it waits before the next try:

  | The try ended on | Wait |
  | --- | --- |
  | Another sync holds the lock | 5 s, 15 s, then 60 s each time |
  | 429 | what the answer asks, kept to 1 to 120 s, and from the second 429 since a pack last arrived at least 10, 20, 40, 80, then 120 s; plus up to 4.75 s that differ per machine |
  | Downloads still to do after a 429 | 10 s |
  | `packs_disabled`, no answer, 401, 403, a refused pack | 1 min, 5 min, 15 min, then 30 min each time |

  No wait is under 5 s.
- **After the first 429 the job sends one request per try, 10 s apart**, for
  as long as it runs. The limiter gives one request back every 10 s, so the
  job takes no more than comes back and other trackers behind the same
  address get theirs. Five missing packs then take under a minute.
- **A pack the tracker refuses for a fixed reason** (size, sha256, layout,
  too large, does not load, or a changed folder `templates-kept/` cannot
  take) is downloaded once. The job logs one warning with the pack's
  name and does not fetch it again until the list shows another `version`,
  `sha256` or `size` for it, or the tracker is restarted. It reads the list
  every 30 minutes to notice. From 0.7.0-alpha.2 a pack whose bytes did not
  match the list is also downloaded again at the next hourly check.
- Before 0.7.0-alpha.2 the job ends when every pack is in place or not on
  the list, and a list with only `heroes-v1.tar`, or a server without the
  pack routes, is not polled. From 0.7.0-alpha.2 the job does not end: it
  reads the list again about once an hour, whatever the list or the server
  had
  ([The hourly check for newer packs](#the-hourly-check-for-newer-packs)).
- While sync is paused on a rejected token the job sends nothing.

Requests from one tracker in the worst case, per hour:

| What is wrong | Requests |
| --- | --- |
| Another sync holds the lock | 0 |
| Every request is a 429 | 34 in the first hour, then at most 32; a refused request does not take from the bucket |
| `packs_disabled`, 401 or 403 (on the list or on a download), or no answer at all | at most 7 in the first hour (the start and tries after 1, 6, 21 and 51 minutes), then at most 4 |
| The list answers and every download fails on the network | ten downloads per try: at most 52 in the first hour, then 22 |
| One pack is refused for a fixed reason | that download once, then the list: 2 |

The log has one line when the reason or the set of missing packs changes,
not one per try, and one closing line with what arrived. No line carries
the server address, a header or the token.

The setup guide shows the hero pack's line, plus "Extra reader packs ready:
N of M." when the server lists any of the other packs, plus the rate-limit
sentence when one of them was rate limited.

### The hourly check for newer packs

From 0.7.0-alpha.2 the daemon's background job does not end once every pack
is settled (`Recheck::hourly` in `crates/stat-tracker/src/packs/keeper_run.rs`):

- It waits an hour plus up to 5 minutes, a random extra so trackers that
  started together do not all ask at once. Then it reads the list again,
  even when the list it has is younger than 30 minutes, and downloads only
  a pack whose listed `version` differs from the one installed. That
  download goes through the same checks as any other: size, sha256, layout
  and whether the pack loads in its own reader (`bans-v1.tar` has none).
- A check does not start while a game is in progress. The daemon counts a
  game as in progress while one is open and can still take a read, a rank
  screen or a pre-game is on screen, or a reader holds frames that a game
  starting now would take. The check asks again every minute until the game
  is over, and logs "reader packs: a game is in progress; the check for
  newer packs waits until it ends" once. From
  0.8.0-alpha.1 a retry after a failed check waits for the game's end too;
  before that it went on by its own wait, during a game too. A download
  that starts just before a game still installs during it.
- A retry's wait is cut short to meet a check that falls due, but never
  below 5 s, and a 429's wait is the site's and is not cut. From
  0.8.0-alpha.1 no wait is cut once the job has had its first 429. Once every pack
  is settled again, each wait step starts over.
- A try that had to wait and then settled logs "reader pack sync finished;
  every listed pack is current; the next check is in about an hour". A tracker
  without the check logs "reader pack sync finished; the tracker stopped
  retrying" instead.

A pack the check installs is on disk at once. The running daemon takes it
as follows (`crates/stat-tracker/src/daemon/pack_reload.rs`):

- **Rank, queue title, the three hero packs and bans and picks** are
  reloaded between games only: no game open that can still take a read, no
  rank screen held, no pre-game on screen, and no bans and picks or queue
  title frames held that a game could still take. A game with no result
  holds the reload and the check while Overwatch runs and the game had
  activity in the last 20 minutes. Before 0.8.0-alpha.1 it holds them until
  the next game starts, Overwatch closes, or the tracker closes it after
  6 hours with no activity. The pack is loaded on its own thread and swapped in at the
  next command tick that is still between games. A game that starts while
  it loads keeps the old templates until it ends.
- A pack that does not load in its own reader is refused before the swap:
  the old folder and the old templates stay in use, and the tracker logs a
  warning. Up to 0.8.0-alpha.2 only the rank and queue title packs are
  loaded in their own reader before the swap. The hero and bans and picks
  packs are only checked for pictures that open, so a bans and picks pack
  its reader refuses can be installed there. It then shows its notice in
  the app's Tracker health until the next game's read.
- `names-v1.tar` is reloaded right after its install. The new reader picks
  up a new hero, map or result word folder on a later board by itself.
- A pack the app's setup guide downloads while the daemon runs is installed
  by the app, not by the daemon's job. The daemon's next check finds it
  current, so rank, queue title, the matcher's hero packs and bans and
  picks keep their old templates until the tracker restarts.

## What "packs_disabled" means

The server could not load a pack list, so pack downloads are off. Both
routes answer HTTP 503 with:

```json
{"error":"packs_disabled"}
```

The rest of the site is not affected, and the server did start. The causes:

- `PACKS_DIR` is unset or blank;
- the folder is missing or the container user cannot read it;
- there is no `manifest.json` in it (nothing was published yet, or a first
  publish was rolled back);
- `manifest.json` breaks a rule in the next section;
- the path overlaps uploads, reports, or `dist`. That one is decided at
  startup: change `PACKS_DIR` and restart.

For every cause but the last, fix the folder and the next request works. No
restart. The server logs `recognizer packs unavailable` with the reason.

A tracker that gets this answer keeps the packs it has. While it runs it
tries again after 1, 5 and 15 minutes, then every 30 minutes. Its setup guide shows "Reader packs aren't set up on the
server yet. The tracker still works. Try again later or ask an admin."

## Where the files live

`PACKS_DIR` is a folder outside SurrealDB and outside the web root, the same
idea as `REPORTS_DIR`. Compose sets `PACKS_DIR=/app/data/packs` and mounts
the named volume `packs-data` there **read-only**:

```yaml
- packs-data:/app/data/packs:ro
```

Podman Compose prefixes the project name, so on the VPS the volume is
`scuffed-crew_packs-data`. The server cannot write to it. The publish script
writes through the volume's mountpoint on the host.

The folder and its files must be readable by the container user `scuffed`.
The script writes files as mode `0644`. A named volume's folder is
`root:root` mode `0755`, which `scuffed` can read.

## Reference: manifest.json

`PACKS_DIR/manifest.json` is a JSON array. Each object has `name`, `version`,
`sha256`, and `size`:

```json
[
  {
    "name": "heroes-v1.tar",
    "version": "1",
    "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
    "size": 1234
  }
]
```

`name` is one file in that directory, not a path. Letters, digits, `.`, `_`,
and `-` only. It cannot be `..`, it cannot contain `..`, and it cannot be
`manifest.json`. `version` is a short label (up to 32 of those same
characters). `sha256` is 64 lowercase hex characters, the SHA-256 of the file.
`size` is the byte length. At most 32 entries. The manifest itself must be
64 KiB or smaller.

A name that is not in this file is not served, including a path that tries to
leave the directory. The server canonicalizes the file and requires it to stay
inside `PACKS_DIR`.

`scripts/publish-packs.sh` writes this file with one entry per line.

## Reference: inside a pack

| Pack | Folder | What may be inside (besides `manifest.json`) | Read by |
| --- | --- | --- | --- |
| `heroes-v1.tar` | `templates/heroes/` | `<hero>.png`, `special/<name>.png` | shadow hero log; new reader's fallback; portrait matcher |
| `heroes-v2.tar` | `templates/heroes-v2/` | `<hero>.png`, `special/<name>.png` | new reader, 1440p-scale boards (when complete); portrait matcher |
| `heroes-v2-1080.tar` | `templates/heroes-v2-1080/` | `<hero>.png`, `special/<name>.png` | new reader, boards with a crop at most 881 px high (when complete); portrait matcher fills stems the main pack lacks |
| `bans-v1.tar` | `templates/bans-v1/` | `<hero>.png` | nothing yet |
| `bans-picks-v1.tar` | `templates/bans-picks-v1/` | `<hero>.png` for the 55 icon-pack heroes (the full name roster; `hudson.png` optional), each 100 by 96, and an optional `no-preference.png` | bans and picks reader (cv-v1). Optional. Loaded at the first read, when a game gets its first record, and then kept; from 0.7.0-alpha.2 a newer pack the daemon installs is taken between games. A missing icon-pack hero file other than the optional `hudson.png` refuses the whole folder, so a new icon needs the pack republished. An older pack without `hudson.png` still loads, just without Hudson recognition. Until the pack is republished, the game is recorded without bans and picks and the app shows a warning |
| `maps-v1.tar` | `templates/maps-v1/` | `atlas.json`, `g<4 hex digits>.png` | new reader, map and mode from the Tab banner |
| `words-v1.tar` | `templates/words-v1/` | `<word_id>.png`, `<name>.json` | new reader, match result from result frames, the result word on the accolade and rank screens, and the end title on poll ticks and Tab frames when the pack has end-title templates (hand-installed `templates/result/` is the fallback) |
| `names-v1.tar` | `templates/names-v1/` | `glyphs.png`, `glyphs.txt`, `marks.png`, `marks.txt`, `compose.txt`, `whiten.f32`. The inner `manifest.json` is kept in the folder too | name reader. Optional. Single-letter templates only, no member data. Loaded at startup, and reloaded after each install by the daemon's pack sync. Until a load finishes, names fall back to Tesseract |
| `rank-v1.tar` | `templates/rank-v1/` | `templates.json` only | rank screen reader (rank-v1). Optional, and off unless **Read my rank after Comp games** (`rank_reader`) is on; `STAT_TRACKER_RANK_RECOGNIZER` set to any non-blank value overrides it: `on`, `1`, `true`, `yes` or `rank-v1` turns the reader on, and any other value, a typo too, turns it off. Loaded at daemon start, and from 0.7.0-alpha.2 again between games after the daemon installs it. A pack put there by hand or by the app's setup guide is used from the next start. Banner classes are named as the screen writes them (`COMPETITIVE: 6V6 OPEN QUEUE`, `COMPETITIVE: ROLE QUEUE`) |
| `queue-title-v1.tar` | `templates/queue-title-v1/` | `templates.json` only | queue title reader. Optional, and off unless **Read my rank after Comp games** (`rank_reader`) is on; `STAT_TRACKER_QUEUE_TITLE_RECOGNIZER` set to any non-blank value overrides it: `on`, `1`, `true`, `yes` or `rank-v1` turns the reader on, and any other value, a typo too, turns it off. Loaded like `rank-v1.tar`. The reader matches every class the pack lists and returns that class string as written; it does not filter to `OPEN QUEUE` and `ROLE QUEUE`. The published pack currently ships those two Competitive titles only. Live reads of Quick Play, Unranked, Stadium, Competitive Stadium, Quick Play Stadium, Arcade and Custom titles need Vision to add templates cut from real pre-game crops. Until that pack lands, those titles come back unread: a Stadium map with no title still uploads as `stadium`, a Quick Play game on a Control map still omits `rank.queue`, and an unread Arcade or Custom title on a Stadium map still looks like Stadium. Do not invent those templates from synthetic frames. |

`<hero>` is a file stem from `HERO_NAMES` in `crates/types/src/heroes.rs`
(`ana`, `wrecking-ball`). The name roster has 55 heroes. Published icon
packs and the bans-picks loader use `hero_pack_icon_stems`: 55 stems,
`hudson` included. `hudson.png` is optional in the bans-picks pack: an older
pack without it still loads, just without Hudson recognition. Published
heroes portrait packs (20261209.1) ship `hudson.png` and have 55 portraits. For the v2 hero packs and `bans-v1.tar` a stem is
1 to 64 of `a-z`, `0-9`, `_`, `-`. For `words-v1.tar` it is 1 to 64 of `a-z`,
`0-9`, `_` (`accolade_victory.png`, `words.json`). Glyph names are a `g` and
four lowercase hex digits (`g003a.png`). `heroes-v1.tar` keeps its older rule:
any one top-level file, or one file in `special/`.

Each pack is checked on its own. A file outside its pack's layout, a bad
sha256, or a failed download refuses that pack only. The other packs still
install, and the refused pack's folder is left as it was. A pack its own
reader does not load is refused the same way, before the swap. A v2 hero
pack is also refused when it misses a hero or special class the installed
`heroes-v1` has. `bans-v1.tar` has no reader yet and is not load-checked.

A short member guide to editing a pack on your own PC, including how
these two packs are kept, is in
[Hand-edit a reader pack](hand-edit-reader-packs.md).

After each `rank-v1.tar` or `queue-title-v1.tar` install the tracker
records the sha256 of the installed `templates.json` in
`templates/pack-file-hashes.json` (`pack-versions.json` keeps its format).
When a new version is about to replace one of those folders, the folder is
kept unless it is exactly one regular file named `templates.json` whose
sha256 is the recorded one. A missing record never matches, so a folder
placed by hand, one installed before this record, one whose
`templates.json` was edited, and one with an added file are all kept once.
Kept means moved whole, every file in it, to
`templates-kept/<pack folder>-<UTC YYYYMMDDTHHMMSSZ>-<pid>/` under the data
folder (for example `templates-kept/rank-v1-20261114T065156Z-4242/`),
beside `templates/`, so the stale folder sweep never removes it. When that
name is taken, `-2`, `-3` and so on are added. The path is logged as soon as
the folder is moved. Where the kernel allows an atomic exchange, the new
pack goes in first and the old tree is moved out after, so the live folder
is never missing. Should that move fail, the old tree goes beside the live
folder under `templates/` with the same name (no leading dot, so the stale
sweep skips it). Should that fail too, the two folders are exchanged back:
the old folder is live again, the pack is refused as not kept and no
version is recorded. If that exchange back fails as well, the old tree goes
beside the live folder under a kept name no folder has yet; only if that
fails too does it stay at its `.<pack folder>-next-*` staging path, with a
warning that names it. The new pack is live then, and the hash of its
`templates.json` is recorded, so its next download keeps no copy of it. The
stale sweep never removes an old tree left at a staging path: once it is an
hour old, a later sync moves it to `templates-kept/` (or beside the live
folder) and logs where. Without the exchange, the old folder is moved first
and put back if the swap fails. An unchanged official folder is replaced and
nothing is kept. If `templates-kept/` cannot be made, the pack is refused
for a fixed reason and the folder stays as it was. Only these two packs
keep; every other pack replaces its folder as before.

Nothing removes `templates-kept/`: not the tracker, not the app, and not
`uninstall.sh --purge` (it deletes only the names the tracker writes, and
neither `templates` nor `templates-kept` is one). Delete it by hand when you
no longer need what is in it. At each daemon start, when it holds folders
or a folder was kept beside a live pack folder under `templates/`, the
tracker logs its path once per start, with both counts.

If the list is empty, the tracker does nothing. If the list has entries but
none is `heroes-v1.tar`, every tracker reports "The reader pack did not match
the site" for the hero pack and keeps its hero folder. The tracker on main
still installs the other packs it finds. A pack the list does not name is reported as not
listed, and its installed folder is kept.

The new reader (`reader = "new"`) uses a v2 hero pack only when it has every
hero and special class `heroes-v1.tar` has. The daemon installs the v2 packs
after the reader has started; the reader notices the new folder on a later
board and re-loads its hero set in the background.

The new reader reads the map from the Tab board's top banner with
`maps-v1.tar`. A map pack copied in by hand to `templates/maps/` is used only
when `templates/maps-v1/` is missing or does not load. Like the v2 hero
packs, maps-v1 is picked up on a later Tab once it is swapped in, without a
restart; a folder that changes while it loads is not used. A sure banner read
is the top-bar map: the session map, a vote-candidate veto, and the rule that
keeps Deathmatch and other untracked maps local apply to it as they do to the
top-bar OCR. A flagged read, no banner, a name the tracker's map table does
not hold, or a panic in the banner reader falls back to the top-bar OCR. A
sure banner read also replaces a session map that came only from the
full-board text, while that game has shown no result or boundary signal; a
session map from the top bar or an accolade is never replaced. With
`reader = "ocr-v1"` the banner is not read.

The pack holds letters, not map names: the names the banner read can return
are a table in the tracker (`shadow::banner::MAPS`), and each is composed
from the pack's glyphs. A new name needs a tracker release, and a new pack
only when it uses a letter the pack lacks. `ADLERSBRUNN`, the Halloween
event's label for Eichenwalde, is one of those names: a sure read of it is
stored as Eichenwalde, the way the top-bar OCR stores it, and it marks the
board for the Junkenstein check (a board with stats on one team only is not
stored).

The name reader reads the player's own row from `names-v1.tar` when that
pack is loaded. The pack is optional and holds single-letter templates
only, never a member's name. It is loaded on a background thread: at
startup when the folder is already there, and again each time the
daemon's pack sync installs a names-v1 pack (a first start, or a newer
pack). That reload checks the folder's `manifest.json` is the one sync
verified the files against, checks every file against it and the version
against the list, and only then swaps the pack in. A pack that fails the
check leaves the current one in use. Daemon startup does not wait for a
load. A name read before the load finishes reuses the Tesseract rows
already in hand (ocr-v1's cell rows, or the new reader's one name window
read) and tags them `ocr-v1`. It does not start a second Tesseract name
read. When the desktop app's setup guide installs names-v1 while the
daemon runs, the daemon's next name read sees the change: it looks at the
live folder's `manifest.json` and the two record files only, never at a
`.names-v1-next-*` staging or `-prev-` backup folder. It starts the same
checked reload once the install is complete: the live manifest's version
is the one in `pack-versions.json` and, when sync recorded one in
`templates/pack-manifests.json` (pack name to manifest sha256, written
right after `pack-versions.json`), the live manifest hashes to it. Between
the swap and those writes nothing reloads. A record with the version only
(written by a tracker before 0.5.0-rc.2) is checked with every file
against the folder's manifest and the version. A pack that fails a check
keeps the current one. A folder changed by hand with no matching record
is left until the next tracker start. With the switch off, the name
read is those same Tesseract rows.

Unlike the other packs, names-v1 keeps its inner `manifest.json` in
`templates/names-v1/`: the name reader reads the canvas, the glyph and
mark counts, the params and every file's sha256 from it. 0.5.0-rc.1
installed the six files without it, so the reader refused the pack
(`names-v1 pack refused: missing manifest.json`). A tracker with this fix
treats such a folder as not installed and downloads the pack again.

The new reader reads the end title (VICTORY!, DEFEAT or DRAW over the world
at the end of a match) from the end-title templates of `words-v1.tar`:
`end_title_<word>.png`, and variants named `end_title_<name>_<word>.png`. It
needs a VICTORY and a DEFEAT one (a variant counts). Without that pair, or
with no words pack at all, the new reader reads the end title and the
end-of-match title card with OCR, as `reader = "ocr-v1"` does, and logs one
warning. With the pair loaded no OCR reads them. On a poll tick the first
sure read only wakes the poller; the same sure word on the next poll tick
counts as one result-word read, and a result still needs a second agreeing
word read. A Tab frame's sure read is that frame's result. With
`reader = "ocr-v1"` the templates are not read.

The new reader also reads the result word on the post-match accolade screen
and on the competitive rank screen from `words-v1.tar`: `accolade_<word>.png`
and `rank_screen_<word>.png`, and variants named `<screen>_<name>_<word>.png`.
Each screen needs a VICTORY and a DEFEAT template. Without that pair for a
screen, or with no words pack at all, that screen's word is read with OCR,
as `reader = "ocr-v1"` does, with one warning per screen. With the pair
loaded no OCR reads it. The read is made on the poll ticks the OCR was made
on: the screen's top-left crop must be lit and must have held still since
the previous tick. A sure read counts as one result-word read, and a result
still needs a second agreeing word read; a Tab frame's sure read is that
frame's result. The pack has no DRAW template for these two screens, so a
draw is not read from them. With `reader = "ocr-v1"` the templates are not
read.

Every glyph file that `atlas.json` names must be a `g<4 lowercase hex>.png`
file in the pack folder, the same names pack sync allows. Any other path
refuses the whole pack, and the reader falls back to the next folder.

Each file is a plain ustar archive. At the top level it holds:

- `manifest.json`, exactly once.
- The files from the table above. Only the hero packs may carry a
  `special/` folder, and nothing goes deeper than `special/`.

Only regular files and, for the hero packs, the `special/` directory entry.
A symlink, hard link, pax or GNU long-name header, or a `./` directory entry
makes the tracker reject the pack. Build it with GNU tar and list the
members, not `.`:

```bash
cd /path/to/private-packs/heroes
tar --format=ustar -cf ../heroes-v1.tar manifest.json *.png special
```

The inner `manifest.json` names the pack and lists every other file in the
archive:

```json
{
  "name": "heroes-v1.tar",
  "version": "1",
  "files": [
    {
      "path": "ana.png",
      "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
      "size": 1234
    },
    {
      "path": "special/skull_01.png",
      "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
      "size": 567
    }
  ]
}
```

`name` must be the pack's own name (`heroes-v1.tar` above). `version` must
equal the `version` of that entry in `PACKS_DIR/manifest.json`. `files` lists
every regular file in the archive except `manifest.json` itself, once each,
with its lowercase SHA-256 and byte length. Other keys (such as `source`) are
ignored. Do not list the `special/` directory entry: the tracker skips
directory entries, so listing one fails the pack. A file in the archive that
is not listed, or a listed file that is missing, fails the pack.

The tracker checks each downloaded file's size and sha256 against
`PACKS_DIR/manifest.json` before it unpacks anything. Each is capped at
32 MiB.

The publish script checks the member paths and types, and that the inner
`name` and `version` match the list. The rest of this section is checked by
the tracker when it installs the pack.

## Reference: how the tracker calls it

Both routes use the same daemon token as `POST /api/stats/upload`. The tracker
has a token, not a browser session.

```text
Authorization: Bearer <daemon token>
```

A missing, unknown, revoked, or expired token gets the same body:

```json
{"error":"Unauthorized"}
```

`GET /api/tracker/packs` returns the manifest list (`name`, `version`,
`sha256`, `size`).

`GET /api/tracker/packs/{name}` streams that file when `name` matches one
entry exactly. Anything else is 404:

```json
{"error":"pack_not_found"}
```

The download response sends:

- `Cache-Control: private, no-store`
- `Content-Disposition: attachment` (with the pack file name)
- `ETag` set to the manifest sha256, quoted (`"<sha256>"`)
- `Content-Type: application/octet-stream`

`X-Content-Type-Options: nosniff` is set by `scuffed-server` on every
response. Do not add that header in Caddy. A second line is sent beside the
one from the app. See `docs/deploy.md`.

These routes do not write to the database and do not log the token. They are
rate limited per client IP (burst 16, then one request every 10 seconds), in
their own bucket. A limited call returns 429:

```json
{"error":"rate_limited","retry_after":1}
```

`retry_after` is a whole number of seconds, at least 1. `Retry-After` carries
the same count.
