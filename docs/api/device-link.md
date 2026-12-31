# Device sign-in

The `/api/link` routes give the stat tracker a daemon token without copying it
by hand: the app shows a short code, and the member approves it on the site.
Handlers are in `crates/site-server/src/routes/link.rs`, bodies in
`crates/types/src/api/link.rs`.

The desktop app's setup guide uses `start` and `poll`. The site's link page
uses `lookup`, `approve` and `deny`.

All five are `POST` with a JSON body, and every answer is
`Cache-Control: no-store`.

| Route | Body | Answers |
|-------|------|---------|
| `/api/link/start` | `{"device_label","app_version"}` | `{"user_code","device_code","interval","expires_in"}` |
| `/api/link/poll` | `{"device_code"}` | `{"status","token"}` |
| `/api/link/lookup` | `{"user_code"}` | `{"device_label","app_version","created_at"}` |
| `/api/link/approve` | `{"user_code"}` | `{"ok":true}` |
| `/api/link/deny` | `{"user_code"}` | `{"ok":true}` |

## The device

`start` and `poll` need no sign-in and do not check `Origin`. `user_code` is
shaped `XXXX-XXXX`. `interval` is 5 and `expires_in` is 600, both in seconds.

`status` is `pending`, `slow_down`, `denied`, `expired` or `approved`. `token`
is there only on the one `approved` answer that hands it over.

## The member

`lookup`, `approve` and `deny` need an active signed-in member and an `Origin`
that matches the site. With no `Origin`, `Sec-Fetch-Site: same-origin` is
accepted instead. Otherwise the answer is 403 `{"error":"bad_origin"}`.

Any signed-in member can deny a pending code. After an approve, only the
member who approved it can deny it, until the device has collected the token.
That deny revokes the token.

## Errors

| Status | Body | When |
|--------|------|------|
| 400 | `{"error":"invalid code"}` | `lookup`, `approve` or `deny` with a code that is unknown, expired or no longer open to the caller |
| 400 | `{"error":"codes must be sent in the request body"}` | A code or token in the query string |
| 400 | `{"error":"..."}` | `start` with a bad `device_label` (1 to 64 characters, no control characters) or `app_version` (1 to 32 characters from `A-Z`, `a-z`, `0-9`, `.`, `_`, `+` and `-`, with a letter or digit) |
| 403 | `{"error":"bad_origin"}` | See above |
| 429 | `{"error":"rate_limited","retry_after":N}` | Too many requests from one client IP, or a try after 5 wrong codes in 10 minutes. Also sends `Retry-After` |

An unknown or malformed `device_code` on `poll` is not an error: it answers
`{"status":"expired"}`.
