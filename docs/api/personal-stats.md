# Personal stats

The `/api/stats/me` routes return the signed-in member's own tracker stats:
totals, games, and per-hero, per-role, per-map, and queue/role aggregates.
Handlers are in `crates/site-server/src/routes/stats.rs`, queries in
`crates/db/src/queries/personal_stats.rs`, and the response types in
`crates/db/src/types.rs` and `crates/types/src/api/stats.rs`.

The eight `GET` routes are read only. The `PATCH` and `POST` account routes
change the caller's own accounts (see [Owner accounts](#owner-accounts)).
Games get there through `POST /api/stats/upload` from the stat tracker. The
tracker's own routes are in [Daemon token routes](daemon-token.md).

## Endpoints

| Route | Query | Answers |
|-------|-------|---------|
| `GET /api/stats/me` | `season`, `queue`, `account` | `PersonalStats` |
| `GET /api/stats/me/matches` | `season`, `cursor`, `limit`, `queue`, `role`, `account` | `{"data": [PersonalMatch, ...], "next_cursor": "..."}` |
| `GET /api/stats/me/matches/{id}` | none | `PersonalMatch` |
| `GET /api/stats/me/heroes` | `season`, `queue`, `account` | `[HeroStats, ...]` |
| `GET /api/stats/me/roles` | `season`, `queue`, `account` | `[RoleStats, ...]` |
| `GET /api/stats/me/breakdown` | `season`, `group_by`, `queue`, `account` | `[BreakdownStats, ...]` |
| `GET /api/stats/me/maps` | `season`, `queue`, `account` | `[MapStats, ...]` |
| `GET /api/stats/me/accounts` | none | `{"accounts": [owner account, ...]}` |
| `PATCH /api/stats/me/accounts/{id}` | none | owner account |
| `POST /api/stats/me/accounts/{id}/merge` | none | surviving owner account |

## Who can call them

Any active signed-in member (`OrgMember`). A session is read from an
`Authorization: Bearer <session token>` header first, else from the session
cookie. A tracker's daemon token is not a session and is refused.

The member always sees their own stats. `stats_visibility` is not checked on
these routes (see [Stats privacy](stats-privacy.md)).

## Season filter

`season` is a season id. Omitted or blank (after trimming) means all time.
A season matches games with `starts_at <= played_at < ends_at`. An id that
does not exist is 404 `{"error":"Season not found"}`. The same rule is used
by the leaderboards (`resolve_season_window`).

## Queue filter

`queue` is optional on every stats read except the two match-by-id routes
(`GET /api/stats/me/matches/{id}` and
`GET /api/stats/member/{id}/matches/{match_id}`) and the two account lists
(`GET /api/stats/me/accounts` and `GET /api/stats/member/{id}/accounts`).
Those four take no `queue` parameter. A bad value is 400. Surrounding spaces
are ignored. The match is case sensitive.

Omitted `queue` keeps the route default:

- Overview, heroes, roles and maps use main averages and leave Stadium out
  (`stadium`, `stadium_comp`, `stadium_qp`). Quick Play, unknown, and
  missing-queue games stay in.
- Match lists and breakdown keep every stored queue, Stadium included.

`queue=competitive` is a group filter, not a stored `rank.queue` value and
not a breakdown bucket. It keeps games whose `rank.queue.value` is one of
`role_5v5`, `open_5v5`, `role_6v6`, or `open_6v6`. It does not match Quick
Play (`quick_play` and `quick_play_*`), Stadium (`stadium`, `stadium_comp`,
`stadium_qp`), `unknown`, or a missing / `NONE` queue.

Any other allowed value is one stored bucket: `role_5v5`, `open_5v5`,
`role_6v6`, `open_6v6`, `quick_play_role_5v5`, `quick_play_open_5v5`,
`quick_play_role_6v6`, `quick_play_open_6v6`, `quick_play`, `stadium_comp`,
`stadium_qp`, `stadium`, `unknown`, or `none`. 5v5 and 6v6 stay separate.
The queue string is `rank.queue.value`, because `rank.queue` is stored as
`{value, confidence}`. `unknown` means that string is present and is not
one of the known queues (the stored value `unknown` is this bucket).
`none` means there is no `rank`, no `rank.queue`, or no string in
`rank.queue.value`.

The same `queue` values work on `GET /api/stats/member/{id}` and its
`/heroes`, `/roles` and `/maps` routes, and on the officer match list.

## Paging

`/api/stats/me/matches` is the only paged route. `limit` is 1 to 100,
default 25; a value out of range is clamped. `cursor` is the `next_cursor`
of the previous page. A cursor that does not decode starts from the first
page. `next_cursor` is left out on the last page. `queue` and `role` are
applied before paging, so the cursor walks the filtered list. Omitting both
is the same list as before those params existed.

## Errors

Every error body is `{"error":"..."}`.

| Status | `error` | When |
|--------|---------|------|
| 401 | `Authentication required` | No session header or cookie, or a header without `Bearer ` |
| 401 | `Session expired or invalid` | The session is unknown or expired |
| 403 | `Not an org member` | The account has no member record |
| 403 | `Membership inactive` | The member is not active |
| 403 | `Account suspended` | The member is suspended |
| 400 | `group_by must be queue,role, queue, or role` | `/me/breakdown` only, `group_by` is not one of those three |
| 400 | `queue must be competitive, role_5v5, open_5v5, role_6v6, open_6v6, quick_play_role_5v5, quick_play_open_5v5, quick_play_role_6v6, quick_play_open_6v6, quick_play, stadium_comp, stadium_qp, stadium, unknown, or none` | Any stats read that takes `queue` |
| 400 | `role must be Tank, Damage, or Support` | `/me/matches` only |
| 400 | `invalid account update` | `PATCH /me/accounts/{id}` with `{}`, a body that is not an object, an unknown key or a value that is not a boolean |
| 400 | `is_main can only be set to true; make another account main instead` | `PATCH /me/accounts/{id}` with `is_main` false |
| 400 | `into is required` | `POST /me/accounts/{id}/merge` with `into` missing, not a string or equal to `{id}` |
| 404 | `Season not found` | `season` names no season |
| 404 | `Account not found` | `account` names no account the caller may see, or an account route is called with an id that is unknown, not the caller's or already merged away |
| 404 | `Match not found` | `/me/matches/{id}` only, see below |
| 500 | `Internal error` | A database or lookup failure |

## Outcomes

The upload stores only games whose `outcome` is `victory`, `defeat` or
`draw`, and skips the rest. `wins`, `losses` and
`draws` count those values. `total_matches` and `matches` count every stored
game that the season, queue and account filters keep (see
[Queue filter](#queue-filter) and [Account filter](#account-filter) for what
is left out when they are omitted).

## GET /api/stats/me

Totals for the window.

```json
{
  "member_id": "abc123",
  "total_matches": 42,
  "wins": 22,
  "losses": 18,
  "draws": 2
}
```

## GET /api/stats/me/matches

The member's games, newest first (`played_at` descending).

`role` is filled when the list is read: a known stored role is kept, an empty
or unknown one takes the hero's role, and a hero that is not on the hero list
keeps `""`. The stored game is not changed.

`queue` and `role` are optional filters. A bad value is 400. Leaving both
off does not change the list.

`queue` uses the values in [Queue filter](#queue-filter), including the
`competitive` group. The tracker sends Quick Play and Stadium values on
`rank.queue` (`quick_play`, `quick_play_role_5v5`, `quick_play_open_5v5`,
`quick_play_role_6v6`, `quick_play_open_6v6`, `stadium`, `stadium_comp`,
`stadium_qp`) (#901).

`role` is `Tank`, `Damage`, or `Support`. Those are the labels `/me/roles`
returns, and the same words as `RankRole` for those three roles. `Open` is
not a filled role and is rejected, and so is the lowercase form `tank`.
The filter uses the filled role: the stored role when it is Tank, Damage, or
Support in any case (surrounding spaces ignored), otherwise the current role
of the hero. Hero matching uses the same folded aliases as the role fill, so
an empty-role game stored as `Soldier 76` or `wrecking_ball` matches
`?role=Damage` or `?role=Tank`. A hero that is not on the hero list does not
match a role filter unless its stored role is already one of those three.

`PersonalMatch` fields. Every field except `account` is always in the JSON.

| Field | Type | Meaning |
|-------|------|---------|
| `id` | string | The game's id, used by `/me/matches/{id}` |
| `member_id` | string | The owner |
| `session_id` | string | The tracker's game session id. `""` on old rows |
| `hero`, `map_name`, `game_mode`, `role`, `outcome` | string | As uploaded, with `role` filled as above |
| `elims`, `deaths`, `assists`, `damage`, `healing`, `mitigation` | number | The six stats |
| `played_at`, `uploaded_at` | string | RFC 3339 UTC |
| `edited` | bool | True when the member corrected a value in the tracker |
| `recognizer` | string | The reader that produced the stats. `ocr-v1` on rows from before the field |
| `name_recognizer` | string or null | The reader that found the member's own row. Null when not known |
| `suspect_fields` | array of strings | Stats the tracker marked as unsure. `[]` when none |
| `bans_picks` | object or null | Bans and picks read for the game (`BansPicks` in `crates/types/src/api/stats.rs`) |
| `rank` | object or null | The rank screen read for the game (`MatchRank` in `crates/types/src/api/stats.rs`) |
| `account` | object, omitted when untagged | `{"id":"...","name":"RiverMain"}`. The name never includes a `#1234` discriminator. Owner rows include hidden accounts. |

## GET /api/stats/me/matches/{id}

One of the member's own games, with the same fields and the same `role` fill
as a list row. An id that does not exist, an id that is not valid, and another
member's game all answer the same 404 `{"error":"Match not found"}`, so the
route does not tell whether someone else's game exists.

## GET /api/stats/me/heroes

One row per hero, ordered by `matches` descending, then `hero` ascending.
Heroes are grouped without regard to case, so `sombra` and `Sombra` are one
row.

```json
[
  {
    "hero": "Kiriko",
    "matches": 12,
    "wins": 7,
    "losses": 5,
    "draws": 0,
    "avg_elims": 11.5,
    "avg_deaths": 4.25,
    "avg_damage": 3200.0,
    "avg_healing": 9100.0
  }
]
```

The averages leave out elims above 99 (`PLAUSIBLE_ELIMS_MAX`), deaths above
50 (`PLAUSIBLE_DEATHS_MAX`), and any stat named in the game's
`suspect_fields`. The counts still include those games. A row with no game
left for a stat averages 0 for it.

## GET /api/stats/me/roles

The same fields as `/me/heroes` with `role` in place of `hero`. Games are
grouped by role, filled the same way as on `/me/matches`, so only games whose
hero is not on the hero list stay in the `""` row. Ordered by `matches`
descending, then `role` ascending. The averages follow the same rules as
`/me/heroes`.

## GET /api/stats/me/breakdown

One row per group for the season window. `group_by` is `queue,role` when it
is omitted, or `queue`, or `role`. `queue, role` (with a space) and
`role,queue` are 400.

`queue` is left out of each object when `group_by` is `role`. `role` is left
out when `group_by` is `queue`. When `role` is present it is the filled role
from `/me/roles`, and `""` is the unknown-hero row. When `queue` is present
it is one of the stored queue buckets from `/me/matches`. `competitive` is
not a breakdown bucket.

Counts include every game in the group. The averages follow `/me/roles`.
When `group_by` is `queue` or `role`, sums and counts are added across the
dropped dimension and then divided, so each average is the mean of the games.
Order is `matches` descending, then `queue` ascending, then `role` ascending.

Rows carry no per-stat included counts. Do not rebuild a rolled-up mean as
`avg_* * matches`: that product counts games the server left out of the
average. Use `group_by=queue` or `group_by=role` for rolled-up averages.

```json
[
  {
    "queue": "role_6v6",
    "role": "Damage",
    "matches": 4,
    "wins": 2,
    "losses": 2,
    "draws": 0,
    "avg_elims": 12.5,
    "avg_deaths": 4.0,
    "avg_damage": 8000.0,
    "avg_healing": 500.0
  }
]
```

## GET /api/stats/me/maps

One row per map: `map_name`, `matches`, `wins`, `losses`, `draws`. Ordered
by `matches` descending. Maps have no averages, and every game counts,
including one with an unsure stat.

```json
[
  {
    "map_name": "King's Row",
    "matches": 6,
    "wins": 4,
    "losses": 2,
    "draws": 0
  }
]
```

## Account filter

`account` is optional on the `/me` totals, list, heroes, roles, maps and
breakdown routes, and on the matching `/api/stats/member/{id}` routes. It is
not accepted on the single-match routes.

Season and queue are parsed first and keep their current errors. Then:

| Value | Meaning |
|-------|---------|
| omitted or blank | the member's main account, plus untagged games. A member with no accounts still sees every game. |
| `all` (any case) | every account the caller may see, plus untagged games |
| account id | that account. A main account also includes untagged games. A merged-away id resolves to the surviving account. |

Owner routes include hidden accounts. Crew routes exclude them. An unknown
id, another member's id, or any other value is 404 `{"error":"Account not found"}`.
On a crew route, a hidden account id uses that same 404. A member with no
accounts never answers 404 here: any `account` value is ignored and every
game counts.

On crew routes untagged games follow the main account. When the main account
is hidden, an omitted `account` answers with no games, and `all` leaves
untagged games out.

## Owner accounts

`GET /api/stats/me/accounts` lists the caller's live accounts, main first,
then by `last_played_at` descending. Each owner object has `id`, `name`,
`aliases`, `is_main`, `hidden`, `matches`, and `last_played_at`.
`untagged_matches` is present only on the main account. No accounts yet is
`{"accounts":[]}`.

`PATCH /api/stats/me/accounts/{id}` accepts `is_main: true` and/or `hidden`.
`is_main: false` is 400
`{"error":"is_main can only be set to true; make another account main instead"}`.
An empty body or an unknown key is 400. Unknown, unowned, or merged-away ids
are 404 `{"error":"Account not found"}`. Changing main, hide, unhide, or
merge drops the leaderboard cache. An ordinary upload does not. A re-upload
that moves an already counted game out of crew view, for example retagging
an untagged game onto a hidden account, drops the cache. Other upload
freshness waits for the cache TTL.

Account creates from upload take a per-member lock. Concurrent first
uploads leave one main, and every later account created by an upload starts
hidden. The lock also keeps the 20-account cap and the single main when an
upload races a PATCH or merge. An upload never re-hides an account the
owner unhid.

`POST /api/stats/me/accounts/{id}/merge` with `{"into":"<id>"}` moves the
source games onto the target, copies the source name and aliases onto the
target, and leaves the source row merged away. If the source was main, the
target becomes main. The target keeps its own `hidden` value. `into` missing
or equal to `{id}` is 400. Either id unknown, unowned, or already merged is
404.

## Crew accounts

`GET /api/stats/member/{id}/accounts` uses the same visibility gate as
`GET /api/stats/member/{id}`. It returns only visible accounts, main first:

```json
{ "accounts": [ { "id": "a1b2c3", "name": "RiverMain", "is_main": true } ] }
```

Hidden accounts, aliases, hide flags and hidden-account counts are omitted.
No accounts yet is `{"accounts":[]}`.

## Other members

To read another member's stats, use `GET /api/stats/member/{id}` and its
`/heroes`, `/roles`, `/maps` and `/accounts` routes (any active member, subject to that
member's `stats_visibility`), or the officer match routes. Both are described
in [Stats privacy](stats-privacy.md). Hidden accounts stay hidden from
officers too.
