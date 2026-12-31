# Daemon token routes

The stat tracker signs its requests with a daemon token
(`Authorization: Bearer <token>`), not a session. Handlers are in
`crates/site-server/src/routes/stats.rs`, the token check in
`crates/site-server/src/extractors.rs`.

| Route | Answers |
|-------|---------|
| `GET /api/stats/token-check` | `{"display_name":"..."}`, with `Cache-Control: no-store` |
| `GET /api/stats/daemon-config` | `{"player_name":"...","stats_visibility":"public"}` |
| `POST /api/stats/upload` | Stores games. Limits and token expiry are in [Stats upload limits](../deploy.md#stats-upload-limits) |

Neither `GET` route changes a setting. `player_name` is null when none is set. `daemon-config` reports
`stats_visibility` `public` when the member has no settings row, like
`GET /api/stats/settings`.

## Refused tokens

`token-check` answers missing, bad, revoked and expired tokens with one 401
`{"error":"Unauthorized"}`, so the answer does not say which check failed.

`daemon-config` and `upload` answer an expired token with 401
`{"code":"token_expired"}`, and a missing, bad or revoked one with 401 and an
`error` text.

A good token is still refused with 403 and an `error` text on all three routes
when the member is missing, inactive, suspended or banned.

Training crop uploads take a daemon token too, see
[Training crops](training-crops.md).
