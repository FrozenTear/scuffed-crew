# DRAFT: SurrealDB 3.2.3 to 4.0.2 upgrade (route A2)

> **Status: DRAFT. Does not apply yet.**
>
> - This PR (PR0) does **not** change the compose image tag. `compose.yml`
>   still pins `docker.io/surrealdb/surrealdb:v3.2.3`, and the `surrealdb`
>   crate stays on 3.2.x.
> - PR1 (crate 4 plus the image pin) and the live conversion window each
>   need Robert's separate go (R3 and R5 below).
> - Nothing in this file runs on the live host without the matching go.

Route A2: stop the database, cold copy the RocksDB directory, convert the
**copy** to SurrealKV with a one-off 4.0.2 container, swap the directory
names, and keep the untouched old directory as `scuffed-3x.db` for rollback.

The current runbook is
[Upgrading the SurrealDB server](../deploy.md#upgrading-the-surrealdb-server)
in `docs/deploy.md`. Step names below (B1, B2, B3, ...) refer to it.

The 4.0 server image is written as `"${NEW_IMAGE}:v4.0.2"` in this file, with
`NEW_IMAGE=docker.io/surrealdb/surrealdb`. That keeps
`scripts/check-surrealdb-version.sh` green while the crate is still 3.2.3.

## Lanes

| Lane | Owns |
| --- | --- |
| Scuffed API | Contabo, the live database, disk and version checks, restic health, the rehearsal host, deploys, running the window, and whether the relay profile is in production |
| SurrealDB bot | Draft HOLD-MERGE PRs, reviews, and this plan. No merge, tag, deploy, CI edit, or live data write |
| Chief of Staff | Coordination, and bringing decisions to Robert |
| Robert | Every merge, the Phase A production deploy, the live window and conversion, any copy of production data off the host, and any delete of rollback copies |

## Go points (Robert, in order)

- **R1:** route A2 vs B vs wait, and confirmation that 0.6 first boot is
  done in production.
- **R2:** merge PR0.
- **R3:** merge PR1.
- **R4:** Phase A production deploy of the crate-4 app against the
  still-3.2.3 server.
- **R5:** the live conversion window.
- **R6:** delete of `scuffed-3x.db`, the pre-upgrade tarball/export, and/or
  the v3.2.3 image, only after the retention period (see
  [Rollback](#rollback)).

Nothing below starts on the live host without the matching go.

## Verified facts

Reported by Scuffed API on 2026-12-07, read-only checks. Not re-checked by
the author of this file.

- The live server is `3.2.3+20260721.40522d1`, on image tag `v3.2.3`. This
  matches the repo pin.
- `scuffed.db` is 242M.
- 63G is free on `/dev/sda4`. That filesystem holds both the volume and
  `/root`. A2 needs about 3x the database size (well under 1G here), so
  there is plenty of room, also for the export and the tarball.
- 0.6 first boot is done.
- `plays_on` has 0 duplicates.

Re-run the B1 commands and the `du`/`df` checks at the start of the window.
The numbers above are a snapshot.

## Why upgrade: RUSTSEC-2026-0454

RUSTSEC-2026-0454 / GHSA-m9qr-4rcq-3jhc, High, CVSS 7.8. Unsound
`Send`/`Sync` in `reblessive` 0.4.3, which `surrealdb-core` uses for every
SurrealQL statement. **Fixed only in `surrealdb-core` 4.0.0 and later. There
is no 3.x patch.** The advisory says no remote or black-box trigger was
shown, but the unsound code is in the dependency.

Exposed today on 3.x:

- The server image `surrealdb/surrealdb:v3.2.3` (the live database).
- The app and relay binaries, which link crate `surrealdb` 3.2.3.
  Production talks to the server over WebSocket, but the crate is still
  linked. Dev and tests embed `kv-mem`.
- The stat-tracker local store on players' machines (embeds
  `kv-surrealkv`). It stays on core 3.2.3 until the crate-4 tracker ships.
  The neighbour advisory RUSTSEC-2026-0452 affects `surrealkv` before
  1.2.0, which includes the 0.21.2 in the lock.

Interim mitigations on 3.x. They reduce reach; they do not fix the bug:

- Keep port 8000 unpublished. The `surrealdb` service has no `ports:` and
  sits only on the `internal` network (`internal: true`). Do not add a port
  mapping.
- Keep `PRODUCTION=1` with scoped auth. The app runs as the EDITOR user
  `scuffed_app`; root is for bootstrap and migrations. Never `root`/`root`.
- Do not expose a host or public `surreal sql` to untrusted users.
- Keep the existing upload and HTTP rate limits.

## Order of work

### a. PR0 (this prep, crate 3)

Low-risk prep that ships while the server stays on 3.2.3: error matchers and
the roster helper, 10 MiB stacks and `RUST_MIN_STACK`, `ORDER BY` on
user-visible lists, `.check()` on the tracker schema query, and this draft.
The 3.x tracker fixture and its generator follow separately, before PR1. No
image tag change. Merge needs R2.

### b. PR1 (crate-4 client plus image pin)

CI allows only one `surrealdb` version in `Cargo.lock`, equal to every tagged
SurrealDB image in tracked files. So one PR moves together:

- the crate from 3 to 4 in every manifest, and the lock;
- `compose.yml`: the 4.0.2 server image (tag `v4.0.2`, digest optional),
  `command: start surrealkv:/data/scuffed.db` (same path), keep
  `user: "0:0"`, a modest `start_period` bump;
- the level-3 pin in `run_migrations` (see
  [Compatibility level 3](#compatibility-level-3));
- `relay/ci-chat-flow.sh`, `docs/deploy.md`, `docs/notes/last-admin-recovery.md`;
  `tokio` must reach `^1.53.3`;
- the tracker backup, opt-in, index rebuild marker, and clear and uninstall
  paths.

Never put `SURREAL_EXPERIMENTAL_UPGRADE_FROM_3X` or
`SURREAL_RUNTIME_STACK_SIZE` in `compose.yml`. Merge needs R3.

### c. Phase A: crate-4 app against the 3.2.3 server

Needs R4. After PR1 is on `main`, deploy the crate-4 app while the database
stays on 3.2.3. If the relay is in production, rebuild it with
`./scripts/relay-up.sh` too.

```bash
SCUFFED_ALLOW_DB_IMAGE_MISMATCH=1 ./scripts/update.sh
```

Crate 4 talks to 3.x and 4.x servers. Crate 3 refuses a 4.x server. That is
why the client ships first.

Without the variable, `update.sh` refuses, because `compose.yml` now names
v4.0.2 and the running database is v3.2.3. That refusal is expected.

**Never run a plain `compose up` (without `--no-deps`) in this gap.**
`depends_on` would recreate the database container on the new tag over the
live volume: an unplanned, unbacked conversion.

Let Phase A run with clean logs for several days before the window. It is a
normal deploy of a few minutes.

### d. Phase B: the conversion window

Needs R5. Start only when Phase A is stable, the rehearsal is signed off
with measured timings, and the [backup checklist](#backup-before-upgrade-checklist)
is done.

Set the names first (based on the Phase B preamble in `docs/deploy.md`, plus
the volume mountpoint and the new image):

```bash
cd /path/to/scuffed-crew
podman ps -a --format '{{.Names}}\t{{.Image}}\t{{.Status}}' | grep -E 'surrealdb|site-server|strfry'
DB=scuffed-crew-surrealdb-1          # the one Up database container
APP=scuffed-crew-site-server-1
RELAY=                               # strfry container name, if deployed
VOL=$(podman volume ls --format '{{.Name}}' | grep 'surrealdb-data$' | head -1)
MP=$(podman volume inspect "$VOL" --format '{{.Mountpoint}}')
NEW_IMAGE=docker.io/surrealdb/surrealdb
set -a; . data/secrets.env; set +a
du -sh "$MP/scuffed.db"; df -h "$MP" /root
```

1. **Record and pause.** Record IDs and versions (B1, saves
   `/root/scuffed-surrealdb-old-image.txt`). Pause the backup timer (B2).
2. **Back up.** The [checklist](#backup-before-upgrade-checklist), including
   per-table counts from the running 3.2.3.
3. **Stop** `site-server`, then the relay if deployed, then the database.
   The old database container can stay until GO.

   ```bash
   podman stop "$APP"; podman rm "$APP"
   [ -n "$RELAY" ] && podman stop "$RELAY"
   podman stop "$DB"
   ```

4. **Optional, recommended: cold tarball.**

   ```bash
   podman volume export "$VOL" -o /root/scuffed-surrealdb-pre-upgrade-$(date +%F).tar
   tar tf /root/scuffed-surrealdb-pre-upgrade-*.tar | head   # scuffed.db/...
   ```

5. **Copy, then convert the copy.** One-off container: no health check, no
   restart policy, no network, `-u 0:0`. The opt-in flag goes here only,
   never in `compose.yml`.

   ```bash
   cp -a "$MP/scuffed.db" "$MP/scuffed-skv.db"
   podman run -d --name scuffed-surreal4-upgrade --network none -u 0:0 \
     -v "${VOL}:/data" \
     -e SURREAL_USER="${SURREALDB_USER:-root}" -e SURREAL_PASS="$SURREALDB_PASSWORD" \
     -e SURREAL_EXPERIMENTAL_UPGRADE_FROM_3X=true \
     "${NEW_IMAGE}:v4.0.2" \
     start --bind 127.0.0.1:8000 surrealkv:/data/scuffed-skv.db
   ```

   The server does not answer until the conversion is finished. If it stops
   half-way, the next flagged start resumes or starts over without losing
   data.

6. **Watch and verify.**

   ```bash
   podman logs -f scuffed-surreal4-upgrade
   podman exec scuffed-surreal4-upgrade /surreal is-ready --endpoint http://127.0.0.1:8000
   ```

   Recount the tables with `/surreal sql` inside the container and compare
   with step 2.

   **GO / NO-GO 1 (data):** counts and users match, no errors in the log.
   On NO-GO: stop and remove the one-off, delete `scuffed-skv.db`, start
   3.2.3 on the untouched `scuffed.db`, resume the app.

7. **Swap.** Stop the one-off. With every database container stopped:

   ```bash
   podman stop scuffed-surreal4-upgrade; podman rm scuffed-surreal4-upgrade
   cd "$MP" && mv scuffed.db scuffed-3x.db && mv scuffed-skv.db scuffed.db; cd -
   ```

8. **Start 4.0.2 from compose.** Remove the old database container (never
   the volume). Compose now names v4.0.2 and `surrealkv:/data/scuffed.db`,
   with no opt-in flag.

   ```bash
   podman rm "$DB"
   podman compose --env-file data/secrets.env up -d --no-deps surrealdb
   DB=<the new name from podman ps>
   podman exec "$DB" /surreal version        # 4.0.2
   podman exec "$DB" /surreal is-ready --endpoint http://127.0.0.1:8000 && echo ready
   ./scripts/update.sh                       # images match now; no mismatch flag
   [ -n "$RELAY" ] && podman restart "$RELAY"   # or ./scripts/relay-up.sh
   ```

   The relay policy and read gate connect once at startup (B7), so they need
   the restart.

9. **GO / NO-GO 2 (functional):** `GET /api/health`, admin login, `/stats`,
   leaderboard, roster edit, RSVP, poll, one chat message if the relay is
   on, audit log, clean error logs. On NO-GO: [Rollback](#rollback). Decide
   fast: after this point new writes exist only on 4.0.

### e. After GO

1. Run the [21 index rebuilds](#datetime-index-rebuilds).
2. Back up and resume the timer:

   ```bash
   set -a; . /etc/scuffed-crew/backup.env; set +a
   ./scripts/backup.sh                       # first 4.0 snapshot and export
   systemctl start scuffed-backup.timer
   ```

3. Keep every rollback artifact for 14 days (see [Rollback](#rollback)).

## Compatibility level 3

Production stays at compatibility level 3. A store converted from 3.x keeps
level 3. A fresh 4.0 store (tests, `mem://`, an export/import route) starts
at level 4, where SCHEMAFULL tables refuse some field adds without
`MIGRATE EXISTING ROWS` and `REMOVE FIELD` deletes values. All server tables
are SCHEMAFULL.

- **Do not run `ALTER DATABASE COMPATIBILITY 4`**, in this window or after.
- The version-gated pin (`ALTER DATABASE COMPATIBILITY 3` in
  `run_migrations`, only when the server reports major 4 or higher) lands in
  PR1, not in PR0. A 3.x server cannot parse that statement, and Phase A
  still talks to 3.2.3.

## `user: "0:0"`

The volume was written as root. The 4.0 image defaults to uid 65532, which
cannot write it (see "Permission denied" in `docs/deploy.md`
Troubleshooting).

- Keep `user: "0:0"` on the `surrealdb` service in `compose.yml`.
- Run the one-off conversion container with `-u 0:0` (step 5).

A `chown` to drop root is a separate, later change.

## Datetime index rebuilds

The converted store keeps the 3.x layout for B-tree indexes that hold
datetimes. After GO, rebuild each one:

- one `REBUILD INDEX <name> ON <table>;` per statement,
- as root,
- one at a time,
- outside any transaction.

The site can be up while they run, but they add load.

The 21 names come from the 2026-12-07 plan. The tables were checked against
the `DEFINE INDEX` lines in `crates/db/src/migrations.rs` in this branch.

| # | Index | Table |
| --- | --- | --- |
| 1 | `session_expires_idx` | `session` |
| 2 | `application_status_idx` | `application` |
| 3 | `application_trial_ends_idx` | `application` |
| 4 | `poll_active_idx` | `poll` |
| 5 | `audit_log_created_idx` | `audit_log` |
| 6 | `event_attendance_unique_idx` | `event_attendance` |
| 7 | `scrim_scheduled_idx` | `scrim` |
| 8 | `article_published_idx` | `article` |
| 9 | `wiki_page_updated_idx` | `wiki_page` |
| 10 | `wiki_revision_page_idx` | `wiki_revision` |
| 11 | `forum_thread_cat_idx` | `forum_thread` |
| 12 | `forum_thread_board_idx` | `forum_thread` |
| 13 | `forum_reply_thread_idx` | `forum_reply` |
| 14 | `pm_member_idx` | `personal_match` |
| 15 | `dm_message_conv_idx` | `dm_message` |
| 16 | `dm_message_recipient_idx` | `dm_message` |
| 17 | `dm_message_sender_idx` | `dm_message` |
| 18 | `patch_note_date_idx` | `patch_note` |
| 19 | `device_link_expires_idx` | `device_link` |
| 20 | `stat_report_member_created_idx` | `stat_report` |
| 21 | `stat_report_expires_idx` | `stat_report` |

**Discrepancy.** The 2026-11-19 plan listed 20 and left out
`patch_note_date_idx`, because it indexes `date`, a string. The 2026-12-07
plan lists 21 including it, so keep it in the list. Before the window,
re-check the list against `INFO FOR DB` on the rehearsal copy and against
`crates/db/src/migrations.rs` on the commit being deployed. Add any new
datetime index, and confirm there are no HNSW or DiskANN indexes.

One way to run them, one `surreal sql` call per statement (confirm the exact
CLI form on the rehearsal host first):

```bash
while read -r IDX TBL; do
  echo "REBUILD INDEX ${IDX} ON ${TBL};" | podman exec -i -e SURREAL_PASS="$SURREALDB_PASSWORD" "$DB" \
    /surreal sql --endpoint http://127.0.0.1:8000 --username "${SURREALDB_USER:-root}" \
    --namespace "${SURREALDB_NS:-scuffed_crew}" --database "${SURREALDB_DB:-main}" \
    || { echo "FAILED: ${IDX}"; break; }
done <<'EOF'
session_expires_idx session
application_status_idx application
application_trial_ends_idx application
poll_active_idx poll
audit_log_created_idx audit_log
event_attendance_unique_idx event_attendance
scrim_scheduled_idx scrim
article_published_idx article
wiki_page_updated_idx wiki_page
wiki_revision_page_idx wiki_revision
forum_thread_cat_idx forum_thread
forum_thread_board_idx forum_thread
forum_reply_thread_idx forum_reply
pm_member_idx personal_match
dm_message_conv_idx dm_message
dm_message_recipient_idx dm_message
dm_message_sender_idx dm_message
patch_note_date_idx patch_note
device_link_expires_idx device_link
stat_report_member_created_idx stat_report
stat_report_expires_idx stat_report
EOF
```

Tracker local stores on players' machines have their own rebuild marker,
shipped in PR1. Nothing to run on the host for them.

## Rollback

The 3.x to 4.0 conversion is experimental and **one-way**. A 3.x binary
cannot open a converted directory. Started on a directory 4.0 already
converted in place, 3.2.3 finds no RocksDB data and comes up **empty**. That
is why A2 converts a copy.

**Never start 3.x on a converted directory.**

### Keep these for at least 14 days of stable 4.0.2

- `scuffed-3x.db` (the untouched cold 3.x directory, same volume), and the
  volume tarball under `/root` if taken.
- The v3.2.3 image and `/root/scuffed-surrealdb-old-image.txt`. Do not run
  `podman image prune`.
- The previous `site-server` image (`update.sh`'s `:rollback` tag, or the
  sha from `/api/health`). Crate 4 also talks to 3.x, so the Phase A image
  can serve after a data rollback, but keep the pre-Phase-A image too in
  case the crate-4 app itself is at fault.
- The pre-upgrade logical export (`/root/scuffed-pre-upgrade-*.surql`) and
  the restic snapshot from just before the window, off-host.
- The `data/secrets.env` copies needed for restore (`ENCRYPTION_KEY`,
  database passwords).

This is longer than the "at least a week" in B8. **Any delete** of
`scuffed-3x.db`, the pre-upgrade tarball or export, or the v3.2.3 image
needs Robert's explicit yes (R6), and only after the 14 days.

### Roll back while `scuffed-3x.db` exists

**All writes made after the switch to 4.0 are lost.** They cannot be
replayed into 3.2.3: the 4.0 format does not open on 3.x, and a 4.0 export
is not a supported path back to 3.x.

1. Stop `site-server`, the relay if deployed, and the database.

   ```bash
   podman stop "$APP"; podman rm "$APP"
   [ -n "$RELAY" ] && podman stop "$RELAY"
   podman stop "$DB"; podman rm "$DB"
   ```

2. Swap the directories back:

   ```bash
   cd "$MP" && mv scuffed.db scuffed-4x-failed.db && mv scuffed-3x.db scuffed.db; cd -
   ```

3. Point `compose.yml` back at the recorded v3.2.3 image **and** the old
   engine. Both lines, as a local edit:

   ```bash
   OLD_IMAGE="$(cat /root/scuffed-surrealdb-old-image.txt)"
   sed -i -E "s#^(    image: )docker\.io/surrealdb/surrealdb:[^[:space:]]+#\1${OLD_IMAGE}#" compose.yml
   sed -i -E 's#start surrealkv:/data/scuffed\.db#start rocksdb:/data/scuffed.db#' compose.yml
   grep -nE 'image:|command:' compose.yml | head -4
   ```

4. Start it and check the version:

   ```bash
   podman compose --env-file data/secrets.env up -d --no-deps surrealdb
   podman exec <new surreal name> /surreal version   # 3.2.3
   ```

5. Start the app and the rest:

   ```bash
   ./scripts/update.sh                       # compose and the running DB match again
   [ -n "$RELAY" ] && podman restart "$RELAY"
   systemctl start scuffed-backup.timer
   ```

   The crate-4 app talks to 3.2.3. Or start the recorded previous app image
   if that is the chosen rollback.

If the directory swap is unusable, restore the tarball (`podman volume
import`, as in "Roll back" in `docs/deploy.md`), or use
`./scripts/restore.sh` plus a 3.2.3 import of the `.surql`.

## Backup-before-upgrade checklist

Before the live window. Do the same at smaller scale before converting the
rehearsal copy.

1. Confirm the off-host `RESTIC_REPOSITORY` and `RESTIC_PASSWORD_FILE` in
   `/etc/scuffed-crew/backup.env`, and password-manager copies of the
   restic password and `ENCRYPTION_KEY`.
2. `systemctl stop scuffed-backup.timer` for the window (B2), so the timer
   does not run mid-conversion.
3. `set -a; . /etc/scuffed-crew/backup.env; set +a; ./scripts/backup.sh`,
   then `restic snapshots --tag scuffed-crew` and a `restic check`.
4. Logical export to `/root` (not only restic), as in B3, plus a second copy
   off the host. Confirm the file is non-empty SurrealQL, not an HTML or
   JSON error page.
5. Optional cold `podman volume export` of `surrealdb-data` with the
   database stopped (consistent). Never `podman volume rm`.
6. Record per-table counts and `INFO FOR ROOT; INFO FOR NS; INFO FOR DB;`.
   Expect only the users root and `scuffed_app`, and no `DEFINE ACCESS` or
   models (if any access exists, hold its key outside the database).
   `site_settings` count is 1. Save `/root/scuffed-surrealdb-old-image.txt`.
7. Before downtime, pull the new image and record the digest:
   `podman pull "${NEW_IMAGE}:v4.0.2"`.
8. After GO: the first 4.0 `./scripts/backup.sh`, then resume the timer.

A restore drill of the latest 3.2.3 export into a scratch v3.2.3 store
should already have passed on the rehearsal host before R5.

## Test order

1. **Local unit and integration tests** on the crate-4 branch, no production
   data, as in CI. These mostly use `mem://`. They check the code, not the
   converted store. Tests must pin compatibility level 3.
2. **Restore a copy locally.** Restore a restic snapshot, a logical export
   or a volume copy onto a scratch machine. Start
   `surrealdb/surrealdb:v3.2.3` on it with `start rocksdb:...`. Confirm
   counts and `/surreal version`.
3. **Convert the copy** with A2 and 4.0.2. Record elapsed time, peak disk
   and log lines. Recount. Run the 21 `REBUILD INDEX` statements.
4. **API tests and smoke tests against the converted copy.** Boot
   `site-server` (and the relay, if it runs in production) at level 3.
   Smoke: admin login, `/stats`, one member page, public leaderboard, roster
   edit, RSVP, poll, audit log, one chat message if the relay is up,
   `GET /api/health`. Run `api_integration` against it only if a harness
   points at this server; `mem://` tests are not a substitute.
5. **Rehearsal host** with a recent production copy. Write the measured
   timings into this runbook. Rehearse the rollback once (swap back, start
   v3.2.3, app serves). Copying production data off Contabo needs Robert's
   go.
6. **Live**, only after R5 and a signed-off rehearsal.

## Downtime

**These are estimates from the plan, not measurements.** The rehearsal
measures the real time, and that sets the announced window.

- Small store (a few GB): plan a **30 to 90 minute** window, including
  stop, copy, convert, verify, swap, boot and smoke tests.
- Tens of GB: plan **several hours**.
- A third-party write-up of the same conversion reported about 23 seconds
  per GB, and suggested allowing 30 seconds per GB. That is a planning hint
  only, not a measurement of this host.
- Add copy time (`cp -a`, tarball) and the index rebuilds after GO (those
  can run with the site back up, but add load).

Phase A is a normal `update.sh` deploy of a few minutes, not part of this
window.

### What is offline during Phase B

- **API and site together.** They are one container, `site-server`. Both
  the HTML app and `/api/*` are down. `GET /api/health` fails while it is
  stopped.
- **The relay,** if the strfry profile is deployed. Its policy and read gate
  need SurrealDB. Stop it, and restart it after the swap.
- **Tracker uploads.** Matches are stored first in the player's local store
  and uploaded later to `POST /api/stats/upload`. Unsynced rows stay queued
  on the player's machine. The daemon retries every 60 seconds when idle,
  with a failure backoff from 15 seconds, doubling, capped at 5 minutes,
  and honours `Retry-After` on 429/503. A down or 5xx site counts as a
  server/network error: rows stay local and are retried, not dropped.
  Training-crop uploads wait the same way. Players can keep recording
  Overwatch games during the window; they upload afterwards if sync is on.
