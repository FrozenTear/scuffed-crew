# The Scuffed Crew

Gaming org community site. Rust monorepo: Dioxus 0.7 app + Axum backends + SurrealDB. (Legacy Leptos frontends removed 2026-06.)

## Architecture

```
crates/
  app/           # Dioxus 0.7 WASM app (site, admin, strategy editor, chat) → dx build → dist/
  server/        # Unified Axum binary: site-server routes + strategy WebSocket + chat (scuffed-server)
  site-server/   # Core REST API library + main (sessions, members, tournaments, uploads, SPA fallback)
  types/         # Shared types between app and server
  api-client/    # HTTP client (web + native)
  db/            # SurrealDB client, migrations, queries
  auth/          # OAuth, sessions, crypto (shared crate)
  chat/          # Nostr chat backend (relay client, NIP-44/59 crypto)
  stat-tracker/    # Overwatch stat tracker (OCR capture daemon)
  stat-tracker-core/ # Tracker bottom layer: config, parsing, shared model types
  stat-tracker-ui/ # Iced 0.14 desktop GUI (binary: stat-tracker-gui)
  map-pipeline/  # Map asset processing tooling
  map-renderer/  # Map rendering tooling
  relay-policy/  # Nostr relay policy plugin (NIP-42/29, rate limits); image in relay/, compose profile `relay`
```

Production = `scuffed-server` serving `dist/` (built by `dx build` from crates/app). See `scripts/build.sh` and `Containerfile`.

## SurrealDB Gotchas

- **`$token` is a reserved variable.** Never use `$token` as a bind parameter name. Use `$tok` or similar.
- **chrono DateTime<Utc> does NOT serialize correctly for SCHEMAFULL tables.** SurrealDB rejects chrono's string-serialized datetime (`"2026-02-27T..."`) because it expects a native datetime type. Use `surrealdb::types::Datetime` (aliased as `SurrealDatetime`) in all `Db*` structs. Convert to/from chrono in the conversion layer:
  - Rust → DB: `SurrealDatetime::from(Utc::now())`
  - DB → Rust: `db.field.into()` (implements `From<SurrealDatetime> for DateTime<Utc>`)
  - Optional: `db.field.map(|d| d.into())`
- **Raw SurrealQL datetimes work fine:** `time::now()`, `time::now() + 365d`, etc.
- **We use SurrealDB v3 only (never v2).** `type::thing()` does NOT work. Use `RecordId` bindings instead: `.bind(("rid", RecordId::new("table", id)))` with `use surrealdb_types::RecordId;`, and `$rid` in the query. For `RELATE`: `RELATE $member_rid -> edge -> $team_rid`.
- **Connect via `Database::connect_from_env()`** in production binaries. Prefer `SURREALDB_AUTH_MODE=scoped`. `PRODUCTION=1` refuses default `root`/`root` and requires `ENCRYPTION_KEY`.
- **Never interpolate user input into SurrealQL.** Bind params only. Dynamic WHERE clauses may add fixed fragments + `$bind` placeholders (see `get_public_strategies`, `list_scrims`).
- **Application status updates** use atomic `UPDATE … WHERE status = $expected` (CAS), not read-modify-write.
- **Member list projections** omit `nostr_secret_key_encrypted` (`MEMBER_SAFE_COLS`). Load full rows only when server-side signing needs the secret.

## Dev Mode

- `SURREALDB_URL` unset or blank, and `PRODUCTION` not set → in-memory database with auto-seeded dev data (user=devadmin, role=admin). `/api/dev/login` is registered only in this mode.
- `PRODUCTION` set (truthy) with `SURREALDB_URL` unset or blank → the server exits 1. It does not boot an in-memory database, seed a dev admin, or serve `/api/dev/login`.
- Run app: `cd crates/app && dx serve` (or `./scripts/build.sh`, which runs `dx build --release` and copies `target/dx/scuffed-app/release/web/public` to `dist/`, then serve `dist/` via the server). Restart the server after a build; `index.html` is served from memory.
- Run server: `PORT=3030 cargo run -p scuffed-server`

## Production / VPS

- Prefer `./scripts/install.sh` (generates `data/secrets.env`, free `HOST_PORT`, Podman Compose)
- First visit: create admin account in the browser (no Discord required)
- Full runbook: `docs/deploy.md`
- Optional later: systemd Quadlet (not required for first install)

## Conventions

- DB internal structs (`Db*`) are private to `crates/db/src/queries/` — public types live in `crates/db/src/types.rs`
- Auth extractors: `OrgMember` (any member) → `OfficerUser` (officer+) → `AdminUser` (admin only)
- Refresh pattern in admin: list resources depend on a refresh counter signal; increment it after mutations (e.g. `members.refresh += 1`)
- Toast feedback for all user-facing mutations: `use_toast().show(Toast::success(...))`
- Audit log: fire-and-forget after successful mutations, log error but don't fail the request

### Membership policy

- Pure rules in `crates/site-server/src/membership_policy.rs`
- **Actionable admin** = active admin not suspended/banned (use for last-admin + setup)
- Policy denials: **403** authz, **400** invalid state, **409** CAS / last-admin race / dup apply / active ban at trial or accept, **429** apply cooldown and the rolling cap on withdrawn applications
- After demote/deactivate/suspend/ban of an actionable admin: `assert_has_actionable_admin` + compensate
- Application transitions (`apply_application_transition`): the CAS status write is the atomic gate. **Destructive** side effects (deactivate recruit + revoke sessions on reject/withdraw) run **only after** the CAS commits, so a lost race returns 409 having touched no membership state (DR1-ACCT-001 lockout fix — do NOT move them before the CAS). Member **provisioning** for trial/accepted runs before the CAS and is idempotent (a lost race leaves the member active, correct for whichever accept won). Compensate/audit after the effect.
- Submit: if `count_open_applications > 1` after insert, delete the new row and 409
- Applicants self-withdraw via `POST /api/applications/mine/withdraw` (pending/trial only)
- Ban deactivates; lift does **not** re-activate (see `docs/notes/moderation.md`)

## Fleet Protocol (multi-agent sessions)

When working alongside other agents (grok, or any peer) on this repo, the
binding protocol is **`docs/agent-protocol.md`** (front door: `AGENTS.md`) —
read it at session start. Host Memtrace ops: `docs/notes/memtrace-ops.md`.
Headlines: IRON LAW (worktree-only), Evidence Law (no claim without artifact),
dual-agree before every merge (author never merges own branch, except as below),
dual-channel fleet log, git/gh outranks ydoc after restarts. Old fleet backlog (July 2026, mostly done):
`docs/notes/night-shift-backlog.md`. `docs/fleet-protocol.md` is superseded.

Standing go (7 Dec 2026, `AGENTS.md` Conventions): for PRs into `wip/*` only, it narrows
the human merge call. The Chief of Staff may merge a PR into `wip/*`, including one it
wrote or co-wrote, once QA and a seat that is not the author have both approved at the
exact head (plus the other conditions in `AGENTS.md`). Marking the draft ready is part of
that merge step. Other agents still never merge their own branch or any branch. Merges
into `main`, including a PR from a `wip/*` branch into `main`, always need the owner's own
go for that PR.

## Research Strategy: Wave-Based Multi-Agent

For complex research tasks, use a wave-based approach:

**Wave 1 — Broad landscape.** Launch 3-5 agents in parallel covering different angles of the same question (e.g., platform survey, competitor analysis, gap analysis, community patterns). Synthesize all results into a unified briefing with deduplicated, prioritized findings before proceeding.

**Wave 2+ — Deep dives.** Based on Wave 1 findings, launch targeted agents that go deep on specific implementation questions identified as high-priority. Each subsequent wave narrows focus based on what the previous wave surfaced.

**Principles:**
- Act as team leader: dispatch, wait, synthesize, redirect
- Agents run in parallel (background) — never duplicate their work in the main thread
- Between waves, present a consolidated summary to the user and let them steer
- Save key decisions/constraints to memory as they emerge
- Each agent gets a focused brief with clear scope and "RESEARCH ONLY" instruction

## Brand

- Product-default accent: `#8f73ff` / light `#6d4aff` (`BrandConfig::product_default`)
- Historical / marketing purple: `#7c3aed` (same family; docs often still say this)
- Success / “ok” token: `#46d8a4` (mint) — not the brand accent; do not confuse with Settings brand
- Live orgs may override accent via **Settings → Brand**; no forced pack apply without USER
- Age requirement: 16+
- Tone: direct, no-drama, no politics
