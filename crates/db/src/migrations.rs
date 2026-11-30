use surrealdb::engine::any::Any;
use surrealdb::Surreal;

use std::future::Future;
use std::time::Duration;

use crate::{DbError, DbResult};

/// Tries per fatal startup step. Two servers booting against one database at
/// once can hit "Transaction conflict: Resource busy ... can be retried" on
/// the same rows; each step is idempotent, so it is safe to run it again.
const MIGRATION_ATTEMPTS: u32 = 4;

/// First backoff after a conflict; doubles each try (250, 500, 1000 ms plus
/// up to 100 ms jitter so two servers do not retry in lockstep).
const MIGRATION_BACKOFF_MS: u64 = if cfg!(test) { 1 } else { 250 };

pub(crate) const STEP_SCHEMA: &str = "schema script";
pub(crate) const STEP_DISPLAY_NAME: &str = "display_name key backfill/unique index";
pub(crate) const STEP_PERSONAL_MATCH: &str = "personal_match session dedupe/unique index";
pub(crate) const STEP_DB7: &str = "DB7 roster dedupe/unique index";
pub(crate) const STEP_CROP_KIND: &str = "hero_icon kind backfill";

/// True for SurrealDB's optimistic transaction conflict, which it reports as
/// retryable. Unique-index rejections and other errors are not retried.
fn text_is_transaction_conflict(text: &str) -> bool {
    let msg = text.to_ascii_lowercase();
    msg.contains("transaction conflict")
        || msg.contains("resource busy")
        || msg.contains("can be retried")
}

fn is_transaction_conflict(err: &DbError) -> bool {
    match err {
        DbError::Surreal(e) => text_is_transaction_conflict(&e.to_string()),
        _ => false,
    }
}

/// Run one fatal startup migration step. A transaction conflict is retried
/// with a short backoff, up to [`MIGRATION_ATTEMPTS`] tries in total. Any
/// final error is wrapped in [`DbError::Migration`] naming `step`.
pub(crate) async fn run_migration_step<T, F, Fut>(step: &'static str, mut f: F) -> DbResult<T>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = DbResult<T>>,
{
    let mut attempt = 1;
    loop {
        match f().await {
            Ok(value) => return Ok(value),
            Err(e) if attempt < MIGRATION_ATTEMPTS && is_transaction_conflict(&e) => {
                let jitter = if cfg!(test) {
                    0
                } else {
                    rand::random::<u64>() % 100
                };
                let wait_ms = (MIGRATION_BACKOFF_MS << (attempt - 1)) + jitter;
                tracing::warn!(
                    step,
                    attempt,
                    wait_ms,
                    "startup migration hit a transaction conflict; retrying: {e}"
                );
                tokio::time::sleep(Duration::from_millis(wait_ms)).await;
                attempt += 1;
            }
            Err(e) => {
                return Err(DbError::Migration {
                    step,
                    attempts: attempt,
                    source: Box::new(e),
                })
            }
        }
    }
}

/// Write `officers_can_edit_teams = false` on site_settings rows that omit it.
///
/// Idempotent: a stored true or false is kept (`??` replaces only NONE).
pub(crate) async fn backfill_officers_can_edit_teams(client: &Surreal<Any>) -> DbResult<()> {
    client
        .query(
            "UPDATE site_settings SET officers_can_edit_teams = officers_can_edit_teams ?? false",
        )
        .await?
        .check()?;
    Ok(())
}

/// Write `kind = 'hero_icon'` on hero_icon rows stored before the field
/// existed. Rows that have a kind are not touched, so this is a no-op after
/// the first boot.
pub(crate) async fn backfill_training_crop_kind(client: &Surreal<Any>) -> DbResult<()> {
    client
        .query("UPDATE hero_icon SET kind = 'hero_icon' WHERE kind = NONE")
        .await?
        .check()?;
    Ok(())
}

/// Run all schema migrations. Idempotent — safe to call on every startup.
pub async fn run_migrations(client: &Surreal<Any>) -> DbResult<()> {
    tracing::info!("Running database migrations...");

    run_migration_step(STEP_SCHEMA, || async move {
        client
            .query(
                r#"
        -- ================================================
        -- Users (OAuth accounts, shared with auth crate)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS user SCHEMAFULL;
        DEFINE FIELD OVERWRITE provider ON user TYPE string
            ASSERT $value IN ['discord', 'google', 'matrix', 'local', 'nostr'];
        DEFINE FIELD OVERWRITE username ON user TYPE string;
        DEFINE FIELD OVERWRITE avatar_url ON user TYPE option<string>;
        DEFINE FIELD OVERWRITE provider_id ON user TYPE option<string>;
        DEFINE FIELD OVERWRITE provider_id_hash ON user TYPE option<string>;
        DEFINE FIELD OVERWRITE provider_id_encrypted ON user TYPE option<object> FLEXIBLE;
        DEFINE FIELD OVERWRITE password_hash ON user TYPE option<string>;
        DEFINE FIELD OVERWRITE created_at ON user TYPE datetime DEFAULT time::now();

        DEFINE INDEX IF NOT EXISTS user_provider_idx ON user
            COLUMNS provider, provider_id UNIQUE;
        DEFINE INDEX IF NOT EXISTS user_provider_hash_idx ON user
            COLUMNS provider, provider_id_hash UNIQUE;
        -- Local usernames are unique via create_local_user check (do not UNIQUE
        -- username for all providers — OAuth usernames can collide).

        -- ================================================
        -- Sessions (persistent, replaces DashMap)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS session SCHEMAFULL;
        DEFINE FIELD OVERWRITE user_id ON session TYPE string;
        DEFINE FIELD OVERWRITE token ON session TYPE string;
        DEFINE FIELD OVERWRITE expires_at ON session TYPE datetime;
        DEFINE FIELD OVERWRITE created_at ON session TYPE datetime DEFAULT time::now();

        DEFINE INDEX IF NOT EXISTS session_token_idx ON session COLUMNS token UNIQUE;
        DEFINE INDEX IF NOT EXISTS session_user_idx ON session COLUMNS user_id;
        DEFINE INDEX IF NOT EXISTS session_expires_idx ON session COLUMNS expires_at;

        -- ================================================
        -- Members (org membership, extends user)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS member SCHEMAFULL;
        DEFINE FIELD OVERWRITE user_id ON member TYPE string;
        DEFINE FIELD OVERWRITE org_role ON member TYPE string
            ASSERT $value IN ['admin', 'officer', 'member', 'recruit'];
        DEFINE FIELD OVERWRITE display_name ON member TYPE string;
        -- Comparison key for display_name. Optional so a row can be inserted
        -- before backfill fills it. The UNIQUE index is installed by
        -- backfill_display_name_keys only after a clash check, so it is not
        -- defined in this script (a missing key is NONE, and many NONE values
        -- are allowed, which would hide duplicates).
        DEFINE FIELD OVERWRITE display_name_key ON member TYPE option<string>;
        DEFINE FIELD OVERWRITE bio ON member TYPE option<string>;
        DEFINE FIELD OVERWRITE joined_at ON member TYPE datetime DEFAULT time::now();
        DEFINE FIELD OVERWRITE avatar_url ON member TYPE option<string>;
        DEFINE FIELD OVERWRITE timezone ON member TYPE option<string>;
        DEFINE FIELD OVERWRITE pronouns ON member TYPE option<string>;
        DEFINE FIELD OVERWRITE availability_status ON member TYPE option<string>;
        DEFINE FIELD OVERWRITE nostr_pubkey ON member TYPE option<string>;
        DEFINE FIELD OVERWRITE nostr_key_mode ON member TYPE option<string>
            ASSERT $value IN [NONE, 'server_managed', 'external'];
        DEFINE FIELD OVERWRITE nostr_secret_key_encrypted ON member TYPE option<object> FLEXIBLE;
        DEFINE FIELD OVERWRITE is_active ON member TYPE bool DEFAULT true;

        DEFINE INDEX IF NOT EXISTS member_user_idx ON member COLUMNS user_id UNIQUE;
        DEFINE INDEX IF NOT EXISTS member_nostr_pubkey_idx ON member COLUMNS nostr_pubkey UNIQUE;
        DEFINE INDEX IF NOT EXISTS member_active_name_idx ON member COLUMNS is_active, display_name;
        DEFINE INDEX IF NOT EXISTS member_active_role_idx ON member COLUMNS is_active, org_role;

        -- ================================================
        -- Games (titles that teams can play)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS game SCHEMAFULL;
        DEFINE FIELD OVERWRITE name ON game TYPE string;
        DEFINE FIELD OVERWRITE abbreviation ON game TYPE option<string>;
        DEFINE FIELD OVERWRITE is_active ON game TYPE bool DEFAULT true;
        DEFINE FIELD OVERWRITE created_at ON game TYPE datetime DEFAULT time::now();

        DEFINE INDEX IF NOT EXISTS game_name_idx ON game COLUMNS name UNIQUE;

        -- ================================================
        -- Teams (game squads)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS team SCHEMAFULL;
        DEFINE FIELD OVERWRITE name ON team TYPE string;
        DEFINE FIELD OVERWRITE game_id ON team TYPE string;
        DEFINE FIELD OVERWRITE color ON team TYPE option<string>;
        DEFINE FIELD OVERWRITE division ON team TYPE option<string>;
        DEFINE FIELD OVERWRITE lore_quote ON team TYPE option<string>;
        DEFINE FIELD OVERWRITE logo_url ON team TYPE option<string>;
        DEFINE FIELD OVERWRITE is_active ON team TYPE bool DEFAULT true;
        DEFINE FIELD OVERWRITE created_at ON team TYPE datetime DEFAULT time::now();

        DEFINE INDEX IF NOT EXISTS team_name_idx ON team COLUMNS name UNIQUE;

        -- ================================================
        -- Roster (graph relation: member -> plays_on -> team)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS plays_on TYPE RELATION IN member OUT team SCHEMAFULL;
        DEFINE FIELD OVERWRITE team_role ON plays_on TYPE string
            ASSERT $value IN ['captain', 'player', 'sub', 'coach'];
        DEFINE FIELD OVERWRITE joined_at ON plays_on TYPE datetime DEFAULT time::now();
        DEFINE FIELD OVERWRITE is_active ON plays_on TYPE bool DEFAULT true;
        -- Both traversal directions are hot and were unindexed: `in` backs
        -- get_member_teams (public member profile), `out` backs get_team_roster
        -- (public team page + chat provisioning). Without these, every roster
        -- lookup on a traffic-bearing public endpoint is an edge-table scan.
        DEFINE INDEX IF NOT EXISTS plays_on_in_idx ON plays_on COLUMNS in;
        DEFINE INDEX IF NOT EXISTS plays_on_out_idx ON plays_on COLUMNS out;
        -- One edge per (member, team) is enforced by plays_on_member_team_idx
        -- (UNIQUE in, out). It is defined by migrate_plays_on_pair_index after
        -- older duplicate edges are collapsed, so it is not in this script.

        -- ================================================
        -- Events (schedule)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS event SCHEMAFULL;
        DEFINE FIELD OVERWRITE title ON event TYPE string;
        DEFINE FIELD OVERWRITE day_of_week ON event TYPE int
            ASSERT $value >= 0 AND $value <= 6;
        DEFINE FIELD OVERWRITE time ON event TYPE string;
        DEFINE FIELD OVERWRITE timezone ON event TYPE string DEFAULT 'Europe/Berlin';
        DEFINE FIELD OVERWRITE duration_minutes ON event TYPE int DEFAULT 120;
        DEFINE FIELD OVERWRITE is_recurring ON event TYPE bool DEFAULT true;
        DEFINE FIELD OVERWRITE team_id ON event TYPE option<string>;
        DEFINE FIELD OVERWRITE created_by ON event TYPE string;
        DEFINE FIELD OVERWRITE is_active ON event TYPE bool DEFAULT true;

        -- ================================================
        -- Applications (recruitment pipeline)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS application SCHEMAFULL;
        DEFINE FIELD OVERWRITE user_id ON application TYPE string;
        DEFINE FIELD OVERWRITE status ON application TYPE string DEFAULT 'pending'
            ASSERT $value IN ['pending', 'trial', 'accepted', 'rejected', 'withdrawn'];
        DEFINE FIELD OVERWRITE preferred_games ON application TYPE array DEFAULT [];
        DEFINE FIELD OVERWRITE preferred_games.* ON application TYPE string;
        DEFINE FIELD OVERWRITE preferred_roles ON application TYPE array DEFAULT [];
        DEFINE FIELD OVERWRITE preferred_roles.* ON application TYPE string;
        DEFINE FIELD OVERWRITE message ON application TYPE option<string>;
        DEFINE FIELD OVERWRITE reviewed_by ON application TYPE option<string>;
        DEFINE FIELD OVERWRITE review_notes ON application TYPE option<string>;
        DEFINE FIELD OVERWRITE trial_started_at ON application TYPE option<datetime>;
        DEFINE FIELD OVERWRITE trial_ends_at ON application TYPE option<datetime>;
        DEFINE FIELD OVERWRITE mentor_id ON application TYPE option<string>;
        DEFINE FIELD OVERWRITE created_at ON application TYPE datetime DEFAULT time::now();
        DEFINE FIELD OVERWRITE updated_at ON application TYPE datetime DEFAULT time::now();
        DEFINE INDEX IF NOT EXISTS application_user_idx ON application COLUMNS user_id, status;
        DEFINE INDEX IF NOT EXISTS application_status_idx ON application COLUMNS status, created_at;
        DEFINE INDEX IF NOT EXISTS application_trial_ends_idx ON application COLUMNS status, trial_ends_at;

        -- ================================================
        -- Match results
        -- ================================================
        DEFINE TABLE IF NOT EXISTS match_result SCHEMAFULL;
        DEFINE FIELD OVERWRITE team_id ON match_result TYPE string;
        DEFINE FIELD OVERWRITE opponent ON match_result TYPE string;
        -- Scores optional: None = scheduled / not yet played (PR2 match lifecycle).
        DEFINE FIELD OVERWRITE score_us ON match_result TYPE option<int> DEFAULT NONE;
        DEFINE FIELD OVERWRITE score_them ON match_result TYPE option<int> DEFAULT NONE;
        DEFINE FIELD OVERWRITE map_name ON match_result TYPE option<string>;
        DEFINE FIELD OVERWRITE game_mode ON match_result TYPE option<string>;
        DEFINE FIELD OVERWRITE played_at ON match_result TYPE option<datetime> DEFAULT NONE;
        DEFINE FIELD OVERWRITE scheduled_at ON match_result TYPE option<datetime> DEFAULT NONE;
        DEFINE FIELD OVERWRITE match_type ON match_result TYPE string DEFAULT 'scrim'
            ASSERT $value IN ['scrim', 'official', 'tournament'];
        DEFINE FIELD OVERWRITE recorded_by ON match_result TYPE option<string> DEFAULT NONE;
        DEFINE FIELD OVERWRITE notes ON match_result TYPE option<string>;
        DEFINE FIELD OVERWRITE vod_url ON match_result TYPE option<string> DEFAULT NONE;
        DEFINE FIELD OVERWRITE replay_code ON match_result TYPE option<string> DEFAULT NONE;

        -- ================================================
        -- Announcements (news posts)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS announcement SCHEMAFULL;
        DEFINE FIELD OVERWRITE title ON announcement TYPE string;
        DEFINE FIELD OVERWRITE content ON announcement TYPE string;
        DEFINE FIELD OVERWRITE author_id ON announcement TYPE string;
        DEFINE FIELD OVERWRITE pinned ON announcement TYPE bool DEFAULT false;
        DEFINE FIELD OVERWRITE is_active ON announcement TYPE bool DEFAULT true;
        DEFINE FIELD OVERWRITE created_at ON announcement TYPE datetime DEFAULT time::now();
        DEFINE FIELD OVERWRITE updated_at ON announcement TYPE datetime DEFAULT time::now();

        -- ================================================
        -- Polls
        -- ================================================
        DEFINE TABLE IF NOT EXISTS poll SCHEMAFULL;
        DEFINE FIELD OVERWRITE title ON poll TYPE string;
        DEFINE FIELD OVERWRITE description ON poll TYPE option<string>;
        DEFINE FIELD OVERWRITE options ON poll TYPE array;
        DEFINE FIELD OVERWRITE options.* ON poll TYPE string;
        DEFINE FIELD OVERWRITE close_at ON poll TYPE option<datetime>;
        DEFINE FIELD OVERWRITE allow_multiple ON poll TYPE bool DEFAULT false;
        DEFINE FIELD OVERWRITE created_by ON poll TYPE string;
        DEFINE FIELD OVERWRITE is_active ON poll TYPE bool DEFAULT true;
        DEFINE FIELD OVERWRITE created_at ON poll TYPE datetime DEFAULT time::now();
        DEFINE FIELD OVERWRITE updated_at ON poll TYPE datetime DEFAULT time::now();

        DEFINE INDEX IF NOT EXISTS poll_active_idx ON poll COLUMNS is_active, created_at;

        -- ================================================
        -- Poll Votes
        -- ================================================
        DEFINE TABLE IF NOT EXISTS poll_vote SCHEMAFULL;
        DEFINE FIELD OVERWRITE poll_id ON poll_vote TYPE string;
        DEFINE FIELD OVERWRITE member_id ON poll_vote TYPE string;
        DEFINE FIELD OVERWRITE option_index ON poll_vote TYPE int
            ASSERT $value >= 0;
        DEFINE FIELD OVERWRITE voted_at ON poll_vote TYPE datetime DEFAULT time::now();

        DEFINE INDEX IF NOT EXISTS poll_vote_unique_idx ON poll_vote
            COLUMNS poll_id, member_id, option_index UNIQUE;
        DEFINE INDEX IF NOT EXISTS poll_vote_poll_idx ON poll_vote COLUMNS poll_id;

        -- ================================================
        -- Audit Log (immutable admin action history)
        -- ================================================
        -- DR1-DB-007: enforce append-only at the SCHEMA level so a compromised
        -- app credential cannot rewrite/erase history to cover its tracks.
        -- Two complementary layers, because they bind different auth classes:
        --   1. Table PERMISSIONS (select/create FULL, update/delete NONE) —
        --      governs RECORD/access users. NOTE: SurrealDB *system* users
        --      (root / the database-scoped EDITOR the app actually connects as)
        --      BYPASS table permissions, so this layer alone does NOT stop the
        --      app user; it documents intent and covers any future record user.
        --   2. DEFINE EVENT ... THROW on UPDATE/DELETE — events run inside the
        --      write transaction for EVERY writer regardless of role, so THROW
        --      rolls the mutation back even for the EDITOR app user and root.
        --      This is the layer that actually enforces immutability in prod.
        -- CREATE + SELECT stay open: insert_audit_log / list_audit_log / count.
        -- OVERWRITE (not IF NOT EXISTS) so existing deployments whose audit_log
        -- predates this migration pick up the new permissions + event. OVERWRITE
        -- redefines the table/event only; existing rows are preserved.
        DEFINE TABLE OVERWRITE audit_log SCHEMAFULL
            PERMISSIONS
                FOR select, create FULL
                FOR update, delete NONE;
        DEFINE FIELD OVERWRITE actor_id ON audit_log TYPE string;
        DEFINE FIELD OVERWRITE action ON audit_log TYPE string;
        DEFINE FIELD OVERWRITE target_type ON audit_log TYPE string;
        DEFINE FIELD OVERWRITE target_id ON audit_log TYPE string;
        DEFINE FIELD OVERWRITE details ON audit_log TYPE option<string>;
        DEFINE FIELD OVERWRITE created_at ON audit_log TYPE datetime DEFAULT time::now();

        DEFINE EVENT OVERWRITE audit_log_append_only ON TABLE audit_log
            WHEN $event = "UPDATE" OR $event = "DELETE"
            THEN { THROW "audit_log is append-only (DR1-DB-007)"; };

        DEFINE INDEX IF NOT EXISTS audit_log_created_idx ON audit_log COLUMNS created_at;
        DEFINE INDEX IF NOT EXISTS audit_log_actor_idx ON audit_log COLUMNS actor_id;
        DEFINE INDEX IF NOT EXISTS audit_log_target_idx ON audit_log COLUMNS target_type, target_id;

        -- ================================================
        -- Moderation Actions (warnings, suspensions, bans)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS moderation_action SCHEMAFULL;
        DEFINE FIELD OVERWRITE member_id ON moderation_action TYPE string;
        DEFINE FIELD OVERWRITE action_type ON moderation_action TYPE string
            ASSERT $value IN ['note', 'warning', 'suspension', 'ban'];
        DEFINE FIELD OVERWRITE reason ON moderation_action TYPE string;
        DEFINE FIELD OVERWRITE issued_by ON moderation_action TYPE string;
        DEFINE FIELD OVERWRITE expires_at ON moderation_action TYPE option<datetime>;
        DEFINE FIELD OVERWRITE is_active ON moderation_action TYPE bool DEFAULT true;
        DEFINE FIELD OVERWRITE created_at ON moderation_action TYPE datetime DEFAULT time::now();

        DEFINE INDEX IF NOT EXISTS mod_member_idx ON moderation_action COLUMNS member_id;
        DEFINE INDEX IF NOT EXISTS mod_active_idx ON moderation_action COLUMNS member_id, action_type, is_active;

        -- ================================================
        -- Site Settings (single-document, admin-configurable)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS site_settings SCHEMAFULL;
        DEFINE FIELD OVERWRITE org_name ON site_settings TYPE string DEFAULT 'My Clan';
        DEFINE FIELD OVERWRITE site_description ON site_settings TYPE string DEFAULT 'Gaming clan';
        DEFINE FIELD OVERWRITE recruitment_open ON site_settings TYPE bool DEFAULT true;
        DEFINE FIELD OVERWRITE strategies_enabled ON site_settings TYPE bool DEFAULT true;
        DEFINE FIELD OVERWRITE officers_can_edit_teams ON site_settings TYPE bool DEFAULT false;
        DEFINE FIELD OVERWRITE recruitment_message ON site_settings TYPE string DEFAULT 'Recruitment is closed right now. Check back later.';
        DEFINE FIELD OVERWRITE min_age ON site_settings TYPE int DEFAULT 16;
        DEFINE FIELD OVERWRITE forum_backend ON site_settings TYPE string DEFAULT 'local'
            ASSERT $value IN ['local', 'nostr'];
        DEFINE FIELD OVERWRITE extra_relay_urls ON site_settings TYPE string DEFAULT '';
        DEFINE FIELD OVERWRITE home_shell ON site_settings TYPE string DEFAULT 'ops_hub'
            ASSERT $value IN ['ops_hub', 'recruit_landing', 'minimal', 'manifesto', ''];
        DEFINE FIELD OVERWRITE home_skin ON site_settings TYPE string DEFAULT 'clean'
            ASSERT $value IN ['clean', 'esports', ''];
        DEFINE FIELD OVERWRITE public_layout ON site_settings TYPE string DEFAULT 'hub'
            ASSERT $value IN ['hub', 'landing'];
        DEFINE FIELD OVERWRITE homepage_json ON site_settings TYPE string DEFAULT '';
        DEFINE FIELD OVERWRITE nav_json ON site_settings TYPE string DEFAULT '';
        DEFINE FIELD OVERWRITE page_bg_color ON site_settings TYPE string DEFAULT '';
        DEFINE FIELD OVERWRITE page_bg_image_url ON site_settings TYPE string DEFAULT '';
        DEFINE FIELD OVERWRITE brand_accent_dark ON site_settings TYPE string DEFAULT '';
        DEFINE FIELD OVERWRITE brand_accent_light ON site_settings TYPE string DEFAULT '';
        -- DEFAULT ALWAYS, not a plain DEFAULT: a plain DEFAULT is applied on create only,
        -- while TYPE string is checked on every write. A row from before this field has
        -- no value, so a partial UPDATE of it (the officers_can_edit_teams backfill at
        -- boot) and a full write by a build that does not know the field (rollback) would
        -- both be refused. ALWAYS fills '' when the written row has no value and never
        -- replaces a value that the write carries. Values, upgrade and rollback (with the
        -- optional cleanup query): docs/api/site-settings.md.
        DEFINE FIELD OVERWRITE brand_font_display ON site_settings TYPE string DEFAULT ALWAYS '';
        DEFINE FIELD OVERWRITE updated_at ON site_settings TYPE datetime DEFAULT time::now();

        -- ================================================
        -- Game Accounts (linked gaming platform accounts)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS game_account SCHEMAFULL;
        DEFINE FIELD OVERWRITE member_id ON game_account TYPE string;
        DEFINE FIELD OVERWRITE game_id ON game_account TYPE string;
        DEFINE FIELD OVERWRITE account_name ON game_account TYPE string;
        DEFINE FIELD OVERWRITE account_id ON game_account TYPE option<string>;
        DEFINE FIELD OVERWRITE created_at ON game_account TYPE datetime DEFAULT time::now();

        DEFINE INDEX IF NOT EXISTS game_account_unique_idx ON game_account
            COLUMNS member_id, game_id UNIQUE;

        -- ================================================
        -- Event RSVPs
        -- ================================================
        DEFINE TABLE IF NOT EXISTS event_rsvp SCHEMAFULL;
        DEFINE FIELD OVERWRITE member_id ON event_rsvp TYPE string;
        DEFINE FIELD OVERWRITE event_id ON event_rsvp TYPE string;
        DEFINE FIELD OVERWRITE status ON event_rsvp TYPE string
            ASSERT $value IN ['yes', 'maybe', 'no'];
        DEFINE FIELD OVERWRITE responded_at ON event_rsvp TYPE datetime DEFAULT time::now();

        DEFINE INDEX IF NOT EXISTS event_rsvp_unique_idx ON event_rsvp
            COLUMNS event_id, member_id UNIQUE;

        -- ================================================
        -- Event Attendance (officer-marked presence tracking)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS event_attendance SCHEMAFULL;
        DEFINE FIELD OVERWRITE member_id ON event_attendance TYPE string;
        DEFINE FIELD OVERWRITE event_id ON event_attendance TYPE string;
        DEFINE FIELD OVERWRITE occurrence_date ON event_attendance TYPE datetime;
        DEFINE FIELD OVERWRITE status ON event_attendance TYPE string
            ASSERT $value IN ['attended', 'no_show', 'excused'];
        DEFINE FIELD OVERWRITE marked_by ON event_attendance TYPE string;
        DEFINE FIELD OVERWRITE marked_at ON event_attendance TYPE datetime DEFAULT time::now();

        DEFINE INDEX IF NOT EXISTS event_attendance_unique_idx ON event_attendance
            COLUMNS member_id, event_id, occurrence_date UNIQUE;

        -- ================================================
        -- Tournaments
        -- ================================================
        DEFINE TABLE IF NOT EXISTS tournament SCHEMAFULL;
        DEFINE FIELD OVERWRITE name ON tournament TYPE string;
        DEFINE FIELD OVERWRITE game_id ON tournament TYPE option<string>;
        DEFINE FIELD OVERWRITE format ON tournament TYPE string
            ASSERT $value IN ['single_elim', 'double_elim', 'round_robin', 'swiss'];
        DEFINE FIELD OVERWRITE status ON tournament TYPE string DEFAULT 'draft'
            ASSERT $value IN ['draft', 'registration', 'in_progress', 'completed', 'archived'];
        DEFINE FIELD OVERWRITE max_teams ON tournament TYPE option<int>;
        DEFINE FIELD OVERWRITE best_of ON tournament TYPE int DEFAULT 1;
        DEFINE FIELD OVERWRITE swiss_rounds ON tournament TYPE option<int>;
        DEFINE FIELD OVERWRITE is_external ON tournament TYPE bool DEFAULT false;
        DEFINE FIELD OVERWRITE is_open ON tournament TYPE bool DEFAULT false;
        DEFINE FIELD OVERWRITE external_url ON tournament TYPE option<string>;
        DEFINE FIELD OVERWRITE rules ON tournament TYPE option<string>;
        DEFINE FIELD OVERWRITE description ON tournament TYPE option<string>;
        DEFINE FIELD OVERWRITE starts_at ON tournament TYPE option<datetime>;
        DEFINE FIELD OVERWRITE ends_at ON tournament TYPE option<datetime>;
        DEFINE FIELD OVERWRITE created_by ON tournament TYPE string;
        DEFINE FIELD OVERWRITE created_at ON tournament TYPE datetime DEFAULT time::now();
        DEFINE FIELD OVERWRITE updated_at ON tournament TYPE datetime DEFAULT time::now();

        DEFINE INDEX IF NOT EXISTS tournament_status_idx ON tournament COLUMNS status;

        -- ================================================
        -- Tournament Participants
        -- ================================================
        DEFINE TABLE IF NOT EXISTS tournament_participant SCHEMAFULL;
        DEFINE FIELD OVERWRITE tournament_id ON tournament_participant TYPE string;
        DEFINE FIELD OVERWRITE team_id ON tournament_participant TYPE option<string>;
        DEFINE FIELD OVERWRITE external_name ON tournament_participant TYPE option<string>;
        DEFINE FIELD OVERWRITE seed ON tournament_participant TYPE option<int>;
        DEFINE FIELD OVERWRITE group_label ON tournament_participant TYPE option<string>;
        DEFINE FIELD OVERWRITE status ON tournament_participant TYPE string DEFAULT 'registered'
            ASSERT $value IN ['registered', 'checked_in', 'active', 'eliminated', 'withdrawn', 'disqualified'];
        DEFINE FIELD OVERWRITE created_at ON tournament_participant TYPE datetime DEFAULT time::now();

        DEFINE INDEX IF NOT EXISTS tp_tournament_idx ON tournament_participant COLUMNS tournament_id;
        DEFINE INDEX IF NOT EXISTS tp_tournament_team_idx ON tournament_participant
            COLUMNS tournament_id, team_id UNIQUE;

        -- ================================================
        -- Tournament Rounds
        -- ================================================
        DEFINE TABLE IF NOT EXISTS tournament_round SCHEMAFULL;
        DEFINE FIELD OVERWRITE tournament_id ON tournament_round TYPE string;
        DEFINE FIELD OVERWRITE round_number ON tournament_round TYPE int;
        DEFINE FIELD OVERWRITE stage ON tournament_round TYPE string DEFAULT 'main'
            ASSERT $value IN ['main', 'winners', 'losers', 'grand_final', 'group'];
        DEFINE FIELD OVERWRITE status ON tournament_round TYPE string DEFAULT 'pending'
            ASSERT $value IN ['pending', 'in_progress', 'completed'];
        DEFINE FIELD OVERWRITE created_at ON tournament_round TYPE datetime DEFAULT time::now();

        DEFINE INDEX IF NOT EXISTS tr_tournament_idx ON tournament_round COLUMNS tournament_id;

        -- ================================================
        -- Tournament Matches
        -- ================================================
        DEFINE TABLE IF NOT EXISTS tournament_match SCHEMAFULL;
        DEFINE FIELD OVERWRITE tournament_id ON tournament_match TYPE string;
        DEFINE FIELD OVERWRITE round_id ON tournament_match TYPE string;
        DEFINE FIELD OVERWRITE bracket_position ON tournament_match TYPE int DEFAULT 0;
        DEFINE FIELD OVERWRITE participant_a_id ON tournament_match TYPE option<string>;
        DEFINE FIELD OVERWRITE participant_b_id ON tournament_match TYPE option<string>;
        DEFINE FIELD OVERWRITE score_a ON tournament_match TYPE option<int>;
        DEFINE FIELD OVERWRITE score_b ON tournament_match TYPE option<int>;
        DEFINE FIELD OVERWRITE winner_id ON tournament_match TYPE option<string>;
        DEFINE FIELD OVERWRITE status ON tournament_match TYPE string DEFAULT 'pending'
            ASSERT $value IN ['pending', 'scheduled', 'in_progress', 'completed', 'bye'];
        DEFINE FIELD OVERWRITE scheduled_at ON tournament_match TYPE option<datetime>;
        DEFINE FIELD OVERWRITE completed_at ON tournament_match TYPE option<datetime>;
        DEFINE FIELD OVERWRITE match_result_id ON tournament_match TYPE option<string>;
        DEFINE FIELD OVERWRITE next_match_id ON tournament_match TYPE option<string>;
        DEFINE FIELD OVERWRITE next_match_slot ON tournament_match TYPE option<string>;
        DEFINE FIELD OVERWRITE loser_next_match_id ON tournament_match TYPE option<string>;
        DEFINE FIELD OVERWRITE loser_next_match_slot ON tournament_match TYPE option<string>;
        DEFINE FIELD OVERWRITE notes ON tournament_match TYPE option<string>;
        DEFINE FIELD OVERWRITE replay_codes ON tournament_match TYPE array DEFAULT [];
        DEFINE FIELD OVERWRITE replay_codes.* ON tournament_match TYPE string;

        DEFINE INDEX IF NOT EXISTS tm_tournament_idx ON tournament_match COLUMNS tournament_id;
        DEFINE INDEX IF NOT EXISTS tm_round_idx ON tournament_match COLUMNS round_id;

        -- ================================================
        -- Strategies (strategy planner documents)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS strategy SCHEMAFULL;
        DEFINE FIELD OVERWRITE name ON strategy TYPE string;
        DEFINE FIELD OVERWRITE description ON strategy TYPE option<string>;
        DEFINE FIELD OVERWRITE map_id ON strategy TYPE string;
        DEFINE FIELD OVERWRITE sub_map_id ON strategy TYPE option<string>;
        DEFINE FIELD OVERWRITE game_mode ON strategy TYPE string;
        DEFINE FIELD OVERWRITE owner_id ON strategy TYPE string;
        DEFINE FIELD OVERWRITE team_id ON strategy TYPE option<string>;
        DEFINE FIELD OVERWRITE visibility ON strategy TYPE string DEFAULT 'private'
            ASSERT $value IN ['private', 'unlisted', 'public'];
        DEFINE FIELD OVERWRITE elements ON strategy TYPE array DEFAULT [];
        DEFINE FIELD OVERWRITE elements.* ON strategy TYPE object FLEXIBLE;
        DEFINE FIELD OVERWRITE phases ON strategy TYPE array DEFAULT [];
        DEFINE FIELD OVERWRITE phases.* ON strategy TYPE object FLEXIBLE;
        DEFINE FIELD OVERWRITE coordinate_version ON strategy TYPE string DEFAULT 'v2';
        DEFINE FIELD OVERWRITE created_at ON strategy TYPE datetime DEFAULT time::now();
        DEFINE FIELD OVERWRITE updated_at ON strategy TYPE datetime DEFAULT time::now();

        DEFINE INDEX IF NOT EXISTS strategy_owner_idx ON strategy COLUMNS owner_id;
        DEFINE INDEX IF NOT EXISTS strategy_visibility_idx ON strategy COLUMNS visibility;
        DEFINE INDEX IF NOT EXISTS strategy_map_idx ON strategy COLUMNS map_id;

        -- ================================================
        -- Team Channels (NIP-29 group mapping per team)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS team_channel SCHEMAFULL;
        DEFINE FIELD OVERWRITE team_id ON team_channel TYPE string;
        DEFINE FIELD OVERWRITE group_id ON team_channel TYPE string;
        DEFINE FIELD OVERWRITE group_type ON team_channel TYPE string DEFAULT 'public'
            ASSERT $value IN ['public', 'officer'];
        DEFINE FIELD OVERWRITE relay_url ON team_channel TYPE string;
        DEFINE FIELD OVERWRITE is_active ON team_channel TYPE bool DEFAULT true;
        DEFINE FIELD OVERWRITE created_at ON team_channel TYPE datetime DEFAULT time::now();
        DEFINE FIELD OVERWRITE synced_at ON team_channel TYPE option<datetime>;

        DEFINE INDEX IF NOT EXISTS team_channel_team_idx ON team_channel COLUMNS team_id;
        DEFINE INDEX IF NOT EXISTS team_channel_group_idx ON team_channel COLUMNS group_id UNIQUE;
        DEFINE INDEX IF NOT EXISTS team_channel_team_type_idx ON team_channel
            COLUMNS team_id, group_type UNIQUE;

        -- ================================================
        -- Group Last Seen (per-member read cursor for unread badges)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS group_last_seen SCHEMAFULL;
        DEFINE FIELD OVERWRITE member_id ON group_last_seen TYPE string;
        DEFINE FIELD OVERWRITE group_id ON group_last_seen TYPE string;
        DEFINE FIELD OVERWRITE last_seen_at ON group_last_seen TYPE datetime;
        DEFINE FIELD OVERWRITE updated_at ON group_last_seen TYPE datetime DEFAULT time::now();

        DEFINE INDEX IF NOT EXISTS gls_member_group_idx ON group_last_seen
            COLUMNS member_id, group_id UNIQUE;
        DEFINE INDEX IF NOT EXISTS gls_member_idx ON group_last_seen COLUMNS member_id;

        -- ================================================
        -- Scrims (scrim board / practice match requests)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS scrim SCHEMAFULL;
        DEFINE FIELD OVERWRITE team_id ON scrim TYPE string;
        DEFINE FIELD OVERWRITE game_id ON scrim TYPE string;
        DEFINE FIELD OVERWRITE requested_by ON scrim TYPE string;
        DEFINE FIELD OVERWRITE opponent_name ON scrim TYPE option<string>;
        DEFINE FIELD OVERWRITE scheduled_at ON scrim TYPE datetime;
        DEFINE FIELD OVERWRITE duration_minutes ON scrim TYPE int DEFAULT 90;
        DEFINE FIELD OVERWRITE status ON scrim TYPE string DEFAULT 'open'
            ASSERT $value IN ['open', 'confirmed', 'completed', 'cancelled'];
        DEFINE FIELD OVERWRITE notes ON scrim TYPE option<string>;
        DEFINE FIELD OVERWRITE created_at ON scrim TYPE datetime DEFAULT time::now();
        DEFINE FIELD OVERWRITE updated_at ON scrim TYPE datetime DEFAULT time::now();
        DEFINE INDEX IF NOT EXISTS scrim_team_status_idx ON scrim COLUMNS team_id, status;
        DEFINE INDEX IF NOT EXISTS scrim_scheduled_idx ON scrim COLUMNS scheduled_at;

        -- ================================================
        -- Articles (blog posts)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS article SCHEMAFULL;
        DEFINE FIELD OVERWRITE slug ON article TYPE string;
        DEFINE FIELD OVERWRITE title ON article TYPE string;
        DEFINE FIELD OVERWRITE content_markdown ON article TYPE string;
        DEFINE FIELD OVERWRITE summary ON article TYPE option<string>;
        DEFINE FIELD OVERWRITE cover_image_url ON article TYPE option<string>;
        DEFINE FIELD OVERWRITE author_member_id ON article TYPE string;
        DEFINE FIELD OVERWRITE published ON article TYPE bool DEFAULT false;
        DEFINE FIELD OVERWRITE nostr_event_id ON article TYPE option<string>;
        DEFINE FIELD OVERWRITE published_at ON article TYPE option<datetime>;
        DEFINE FIELD OVERWRITE created_at ON article TYPE datetime DEFAULT time::now();
        DEFINE FIELD OVERWRITE updated_at ON article TYPE datetime DEFAULT time::now();
        DEFINE INDEX IF NOT EXISTS article_slug_idx ON article COLUMNS slug UNIQUE;
        DEFINE INDEX IF NOT EXISTS article_published_idx ON article COLUMNS published, published_at;

        -- ================================================
        -- Wiki Pages (knowledge base)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS wiki_page SCHEMAFULL;
        DEFINE FIELD OVERWRITE topic ON wiki_page TYPE string;
        DEFINE FIELD OVERWRITE title ON wiki_page TYPE string;
        DEFINE FIELD OVERWRITE content_markdown ON wiki_page TYPE string;
        DEFINE FIELD OVERWRITE author_member_id ON wiki_page TYPE string;
        DEFINE FIELD OVERWRITE created_at ON wiki_page TYPE datetime DEFAULT time::now();
        DEFINE FIELD OVERWRITE updated_at ON wiki_page TYPE datetime DEFAULT time::now();
        DEFINE FIELD OVERWRITE is_active ON wiki_page TYPE bool DEFAULT true;
        DEFINE INDEX IF NOT EXISTS wiki_page_topic_idx ON wiki_page COLUMNS topic UNIQUE;
        DEFINE INDEX IF NOT EXISTS wiki_page_updated_idx ON wiki_page COLUMNS updated_at;

        -- ================================================
        -- Wiki Revisions (edit history)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS wiki_revision SCHEMAFULL;
        DEFINE FIELD OVERWRITE page_id ON wiki_revision TYPE string;
        DEFINE FIELD OVERWRITE content_markdown ON wiki_revision TYPE string;
        DEFINE FIELD OVERWRITE edited_by ON wiki_revision TYPE string;
        DEFINE FIELD OVERWRITE edited_at ON wiki_revision TYPE datetime DEFAULT time::now();
        DEFINE FIELD OVERWRITE revision_note ON wiki_revision TYPE option<string>;
        DEFINE INDEX IF NOT EXISTS wiki_revision_page_idx ON wiki_revision COLUMNS page_id, edited_at;

        -- ================================================
        -- Forum hierarchy (category → board → optional sub-board)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS forum_category SCHEMAFULL;
        DEFINE FIELD OVERWRITE name ON forum_category TYPE string;
        DEFINE FIELD OVERWRITE slug ON forum_category TYPE string;
        DEFINE FIELD OVERWRITE description ON forum_category TYPE option<string>;
        DEFINE FIELD OVERWRITE sort_order ON forum_category TYPE int DEFAULT 0;
        DEFINE FIELD OVERWRITE is_active ON forum_category TYPE bool DEFAULT true;
        DEFINE INDEX IF NOT EXISTS forum_category_slug_idx ON forum_category COLUMNS slug UNIQUE;

        DEFINE TABLE IF NOT EXISTS forum_board SCHEMAFULL;
        DEFINE FIELD OVERWRITE category_id ON forum_board TYPE string;
        DEFINE FIELD OVERWRITE parent_board_id ON forum_board TYPE option<string>;
        DEFINE FIELD OVERWRITE name ON forum_board TYPE string;
        DEFINE FIELD OVERWRITE slug ON forum_board TYPE string;
        DEFINE FIELD OVERWRITE description ON forum_board TYPE option<string>;
        DEFINE FIELD OVERWRITE sort_order ON forum_board TYPE int DEFAULT 0;
        DEFINE FIELD OVERWRITE is_locked ON forum_board TYPE bool DEFAULT false;
        DEFINE FIELD OVERWRITE min_role ON forum_board TYPE option<string>;
        DEFINE FIELD OVERWRITE is_active ON forum_board TYPE bool DEFAULT true;
        DEFINE INDEX IF NOT EXISTS forum_board_slug_idx ON forum_board COLUMNS slug UNIQUE;
        DEFINE INDEX IF NOT EXISTS forum_board_cat_idx ON forum_board COLUMNS category_id, sort_order;

        -- ================================================
        -- Forum Threads (discussion board)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS forum_thread SCHEMAFULL;
        DEFINE FIELD OVERWRITE title ON forum_thread TYPE string;
        DEFINE FIELD OVERWRITE category ON forum_thread TYPE string DEFAULT 'general';
        DEFINE FIELD OVERWRITE board_id ON forum_thread TYPE option<string>;
        DEFINE FIELD OVERWRITE author_member_id ON forum_thread TYPE string;
        DEFINE FIELD OVERWRITE content ON forum_thread TYPE string;
        DEFINE FIELD OVERWRITE pinned ON forum_thread TYPE bool DEFAULT false;
        DEFINE FIELD OVERWRITE locked ON forum_thread TYPE bool DEFAULT false;
        DEFINE FIELD OVERWRITE created_at ON forum_thread TYPE datetime DEFAULT time::now();
        DEFINE FIELD OVERWRITE updated_at ON forum_thread TYPE datetime DEFAULT time::now();
        DEFINE FIELD OVERWRITE nostr_event_id ON forum_thread TYPE option<string>;
        DEFINE FIELD OVERWRITE is_active ON forum_thread TYPE bool DEFAULT true;
        DEFINE INDEX IF NOT EXISTS forum_thread_cat_idx ON forum_thread COLUMNS category, created_at;
        DEFINE INDEX IF NOT EXISTS forum_thread_board_idx ON forum_thread COLUMNS board_id, created_at;

        -- ================================================
        -- Forum Replies
        -- ================================================
        DEFINE TABLE IF NOT EXISTS forum_reply SCHEMAFULL;
        DEFINE FIELD OVERWRITE thread_id ON forum_reply TYPE string;
        DEFINE FIELD OVERWRITE author_member_id ON forum_reply TYPE string;
        DEFINE FIELD OVERWRITE content ON forum_reply TYPE string;
        DEFINE FIELD OVERWRITE created_at ON forum_reply TYPE datetime DEFAULT time::now();
        DEFINE FIELD OVERWRITE is_active ON forum_reply TYPE bool DEFAULT true;
        DEFINE INDEX IF NOT EXISTS forum_reply_thread_idx ON forum_reply COLUMNS thread_id, created_at;

        -- ================================================
        -- Personal Matches (individual stat-tracker uploads)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS personal_match SCHEMAFULL;
        DEFINE FIELD OVERWRITE member_id ON personal_match TYPE string;
        DEFINE FIELD OVERWRITE hero ON personal_match TYPE string;
        DEFINE FIELD OVERWRITE map_name ON personal_match TYPE string;
        DEFINE FIELD OVERWRITE game_mode ON personal_match TYPE string;
        DEFINE FIELD OVERWRITE role ON personal_match TYPE string;
        DEFINE FIELD OVERWRITE outcome ON personal_match TYPE string
            ASSERT $value IN ['victory', 'defeat', 'draw'];
        DEFINE FIELD OVERWRITE elims ON personal_match TYPE int DEFAULT 0;
        DEFINE FIELD OVERWRITE deaths ON personal_match TYPE int DEFAULT 0;
        DEFINE FIELD OVERWRITE assists ON personal_match TYPE int DEFAULT 0;
        DEFINE FIELD OVERWRITE damage ON personal_match TYPE int DEFAULT 0;
        DEFINE FIELD OVERWRITE healing ON personal_match TYPE int DEFAULT 0;
        DEFINE FIELD OVERWRITE mitigation ON personal_match TYPE int DEFAULT 0;
        DEFINE FIELD OVERWRITE played_at ON personal_match TYPE datetime;
        DEFINE FIELD OVERWRITE uploaded_at ON personal_match TYPE datetime DEFAULT time::now();
        -- Client-generated game session id. Empty client ids are stored as a
        -- `legacy-*` id, not as ''. Uploads from trackers at 0.6.0-alpha.3 or
        -- newer reuse the member's legacy row at the same played_at; older or
        -- unknown clients, and any upload with no such row, use the
        -- content-derived id (see `legacy_session_id`).
        -- Pre-session rows that still have '' are rewritten to that id by
        -- `migrate_personal_match_session_index` so distinct historical games
        -- do not share one key under the unique index. The record id itself
        -- is a deterministic encoding of (member_id, session_id); uploads
        -- UPSERT that id.
        DEFINE FIELD OVERWRITE session_id ON personal_match TYPE string DEFAULT '';
        -- Set when the uploaded values include a manual correction made in the
        -- tracker. The stored numeric/label fields already hold the effective
        -- (corrected-if-present) values, so aggregates count corrected numbers;
        -- this flag only drives the site's "edited" badge. Legacy rows default
        -- false.
        DEFINE FIELD OVERWRITE edited ON personal_match TYPE bool DEFAULT false;
        -- Digit recognizer that produced the row. `ocr-v1` is Tesseract, which
        -- is what every upload stored before this column existed. The default
        -- fills new writes that omit it. Rows already on disk are not rewritten;
        -- a missing or empty value is read back as `ocr-v1`.
        DEFINE FIELD OVERWRITE recognizer ON personal_match TYPE string DEFAULT 'ocr-v1';
        -- Which reader found this player's own scoreboard row. The check is
        -- format only ([a-z0-9.-], 1 to 32 characters). Capitals and spaces
        -- are rejected, but a short lowercase token such as `player1` passes,
        -- so clients must send only reader ids such as `names-v1` or `ocr-v1`.
        -- Omitted or null is stored as NONE. There is no reader-id default.
        -- Rows already on disk are not rewritten; a missing value is read
        -- back as unknown.
        DEFINE FIELD OVERWRITE name_recognizer ON personal_match TYPE option<string> DEFAULT NONE;
        -- Names the tracker flagged as unsure on this player's own row.
        -- An upload that omits the field, or sends null, is stored as [].
        -- Rows already on disk are not rewritten; a missing value is read
        -- back as [].
        DEFINE FIELD OVERWRITE suspect_fields ON personal_match TYPE array<string> DEFAULT [];
        -- Bans and picks the tracker read for this game: { bans: [{ hero,
        -- team }], lobby_ban, picks: [hero | null], ban_vote: [hero | null],
        -- recognizer }. Hero values are pack keys, and picks and ban_vote
        -- entries may also be the literal "no_preference". Omitted or null is
        -- stored as NONE. FLEXIBLE so the nested keys and null entries are
        -- kept on this SCHEMAFULL table.
        -- Additive: rows already on disk are not rewritten and read back as
        -- none.
        DEFINE FIELD OVERWRITE bans_picks ON personal_match TYPE option<object> FLEXIBLE;
        -- Rank update screen read for this game: { role, role_rank, division,
        -- progress_pct, progress_change, change_tags, higher_than_pct,
        -- hero_sr, hero_sr_change, next_mode_hint, queue_title, queue } each as
        -- { value, confidence }, plus rank_recognizer. The tracker's bbox is
        -- not stored. Omitted or null is stored as NONE. FLEXIBLE for the
        -- nested keys, like bans_picks.
        -- Additive: rows already on disk are not rewritten and read back as
        -- none.
        DEFINE FIELD OVERWRITE rank ON personal_match TYPE option<object> FLEXIBLE;

        DEFINE INDEX IF NOT EXISTS pm_member_idx ON personal_match COLUMNS member_id, played_at;
        -- Non-unique placeholder only. `DEFINE INDEX IF NOT EXISTS` will not
        -- turn an existing non-unique index into a unique one, and this
        -- statement runs before duplicate rows are removed. Uniqueness is
        -- applied afterwards by `migrate_personal_match_session_index`
        -- (REMOVE INDEX, then DEFINE ... UNIQUE).
        DEFINE INDEX IF NOT EXISTS pm_session_idx ON personal_match COLUMNS member_id, session_id;
        -- Dropped: content-based dedup is obsolete under per-session upserts,
        -- and it wedged the sync queue — the "unique" error-string check that
        -- guarded it never matched SurrealDB v3's IndexExists message, so any
        -- retried or corrected row 500'd the whole upload forever.
        REMOVE INDEX IF EXISTS pm_dedup_idx ON personal_match;

        -- ================================================
        -- Direct Messages (NIP-44 + NIP-59 gift wrap, Phase 5)
        -- ================================================
        -- One row per delivered gift wrap; dedup on `gift_wrap_id`.
        -- Content is AES-GCM sealed at rest when ENCRYPTION_KEY is set
        -- (prefix "enc1:" + EncryptedBlob JSON); legacy plaintext still loads.
        -- `conversation_key` is the sorted "lo,hi" pubkey pair for fast peer
        -- queries regardless of who sent which message.
        DEFINE TABLE IF NOT EXISTS dm_message SCHEMAFULL;
        DEFINE FIELD OVERWRITE gift_wrap_id ON dm_message TYPE string;
        DEFINE FIELD OVERWRITE sender_pubkey ON dm_message TYPE string;
        DEFINE FIELD OVERWRITE recipient_pubkey ON dm_message TYPE string;
        DEFINE FIELD OVERWRITE conversation_key ON dm_message TYPE string;
        DEFINE FIELD OVERWRITE content ON dm_message TYPE string;
        DEFINE FIELD OVERWRITE reply_to_event_id ON dm_message TYPE option<string>;
        DEFINE FIELD OVERWRITE created_at ON dm_message TYPE datetime DEFAULT time::now();
        DEFINE FIELD OVERWRITE relay_received_at ON dm_message TYPE datetime DEFAULT time::now();

        DEFINE INDEX IF NOT EXISTS dm_message_gift_wrap_idx ON dm_message COLUMNS gift_wrap_id UNIQUE;
        DEFINE INDEX IF NOT EXISTS dm_message_conv_idx ON dm_message COLUMNS conversation_key, created_at;
        DEFINE INDEX IF NOT EXISTS dm_message_recipient_idx ON dm_message COLUMNS recipient_pubkey, created_at;
        DEFINE INDEX IF NOT EXISTS dm_message_sender_idx ON dm_message COLUMNS sender_pubkey, created_at;

        -- ================================================
        -- DM Read Markers (per-member, per-conversation)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS dm_read_marker SCHEMAFULL;
        DEFINE FIELD OVERWRITE member_id ON dm_read_marker TYPE string;
        DEFINE FIELD OVERWRITE peer_pubkey ON dm_read_marker TYPE string;
        DEFINE FIELD OVERWRITE last_read_at ON dm_read_marker TYPE datetime;
        DEFINE FIELD OVERWRITE updated_at ON dm_read_marker TYPE datetime DEFAULT time::now();

        DEFINE INDEX IF NOT EXISTS dm_read_marker_idx ON dm_read_marker COLUMNS member_id, peer_pubkey UNIQUE;

        -- ================================================
        -- Daemon Tokens (stat-tracker daemon auth)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS daemon_token SCHEMAFULL;
        DEFINE FIELD OVERWRITE member_id ON daemon_token TYPE string;
        DEFINE FIELD OVERWRITE token_hash ON daemon_token TYPE string;
        DEFINE FIELD OVERWRITE label ON daemon_token TYPE string DEFAULT 'default';
        DEFINE FIELD OVERWRITE is_active ON daemon_token TYPE bool DEFAULT true;
        DEFINE FIELD OVERWRITE created_at ON daemon_token TYPE datetime DEFAULT time::now();
        DEFINE FIELD OVERWRITE last_used_at ON daemon_token TYPE option<datetime>;
        -- NONE does not expire. A datetime at or before now is expired:
        -- upload and daemon-config answer 401 token_expired and do not bump
        -- last_used_at. Token-check and pack downloads keep one shared 401.
        -- GET /api/stats/tokens returns expires_at (RFC 3339 or null) and expired.
        DEFINE FIELD OVERWRITE expires_at ON daemon_token TYPE option<datetime>;

        DEFINE INDEX IF NOT EXISTS dt_token_hash_idx ON daemon_token COLUMNS token_hash UNIQUE;
        DEFINE INDEX IF NOT EXISTS dt_member_idx ON daemon_token COLUMNS member_id;

        -- ================================================
        -- Member Settings (per-member daemon / app config)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS member_settings SCHEMAFULL;
        DEFINE FIELD OVERWRITE member_id ON member_settings TYPE string;
        DEFINE FIELD OVERWRITE player_name ON member_settings TYPE option<string>;
        -- Who can see this member's tracker stats.
        -- public: everyone. members: active signed-in crew only.
        -- private: owner and officers on per-member routes, and off every leaderboard.
        -- Legacy rows that predate the field read back as public.
        DEFINE FIELD OVERWRITE stats_visibility ON member_settings TYPE string
            DEFAULT 'public'
            ASSERT $value IN ['public', 'members', 'private'];
        -- Opted in to contributing hero icons. Off by default; legacy rows read false.
        -- DEFAULT ALWAYS: SurrealDB applies a plain DEFAULT only on create, so an
        -- update of a row from before this field that does not set it would fail
        -- TYPE bool. ALWAYS fills an absent value on every write and never
        -- replaces a stored one. No row is rewritten by this definition.
        DEFINE FIELD OVERWRITE hero_icon_opt_in ON member_settings TYPE bool DEFAULT ALWAYS false;

        DEFINE INDEX IF NOT EXISTS ms_member_idx ON member_settings COLUMNS member_id UNIQUE;

        -- ================================================
        -- Public surfaces (PR1 fix/public-surfaces)
        -- Default false: existing rows stay private until published.
        -- ================================================
        DEFINE FIELD OVERWRITE is_public ON event TYPE bool DEFAULT false;
        DEFINE FIELD OVERWRITE is_public ON match_result TYPE bool DEFAULT false;

        -- ================================================
        -- PR2 match lifecycle (fix/match-lifecycle)
        -- Extend match_result: optional scores/dates + media.
        -- Re-DECLARE fields so older DBs that only had the PR1 block upgrade.
        -- ================================================
        DEFINE FIELD OVERWRITE score_us ON match_result TYPE option<int> DEFAULT NONE;
        DEFINE FIELD OVERWRITE score_them ON match_result TYPE option<int> DEFAULT NONE;
        DEFINE FIELD OVERWRITE played_at ON match_result TYPE option<datetime> DEFAULT NONE;
        DEFINE FIELD OVERWRITE scheduled_at ON match_result TYPE option<datetime> DEFAULT NONE;
        DEFINE FIELD OVERWRITE recorded_by ON match_result TYPE option<string> DEFAULT NONE;
        DEFINE FIELD OVERWRITE vod_url ON match_result TYPE option<string> DEFAULT NONE;
        DEFINE FIELD OVERWRITE replay_code ON match_result TYPE option<string> DEFAULT NONE;

        -- ================================================
        -- #10 member profile fields (feat/member-profile-fields)
        -- Socials: store validated handles (not URLs).
        -- GameAccount rank/sr/role: public-but-minimal competitive info.
        -- ================================================
        DEFINE FIELD OVERWRITE main_role ON member TYPE option<string> DEFAULT NONE;
        DEFINE FIELD OVERWRITE twitch ON member TYPE option<string> DEFAULT NONE;
        DEFINE FIELD OVERWRITE twitter ON member TYPE option<string> DEFAULT NONE;
        DEFINE FIELD OVERWRITE rank ON game_account TYPE option<string> DEFAULT NONE;
        DEFINE FIELD OVERWRITE sr ON game_account TYPE option<int> DEFAULT NONE;
        DEFINE FIELD OVERWRITE role ON game_account TYPE option<string> DEFAULT NONE;

        -- ================================================
        -- #6 seasons (feat/leaderboards)
        -- ================================================
        DEFINE TABLE IF NOT EXISTS season SCHEMAFULL;
        DEFINE FIELD OVERWRITE name ON season TYPE string;
        DEFINE FIELD OVERWRITE starts_at ON season TYPE datetime;
        DEFINE FIELD OVERWRITE ends_at ON season TYPE datetime;
        DEFINE FIELD OVERWRITE is_current ON season TYPE bool DEFAULT false;
        DEFINE INDEX IF NOT EXISTS season_current_idx ON season COLUMNS is_current;

        -- ================================================
        -- Patch notes (strategy public catalog + officer writes)
        -- Nested hero_updates / sections stay FLEXIBLE objects so the JSON
        -- Site unwraps from GET /api/strategy/patch-notes does not change.
        -- `date` is a display string (YYYY-MM-DD), not a Surreal datetime.
        -- ================================================
        DEFINE TABLE IF NOT EXISTS patch_note SCHEMAFULL;
        DEFINE FIELD OVERWRITE version ON patch_note TYPE string;
        DEFINE FIELD OVERWRITE date ON patch_note TYPE string;
        DEFINE FIELD OVERWRITE title ON patch_note TYPE option<string>;
        DEFINE FIELD OVERWRITE url ON patch_note TYPE string;
        DEFINE FIELD OVERWRITE hero_updates ON patch_note TYPE array DEFAULT [];
        DEFINE FIELD OVERWRITE hero_updates.* ON patch_note TYPE object FLEXIBLE;
        DEFINE FIELD OVERWRITE sections ON patch_note TYPE array DEFAULT [];
        DEFINE FIELD OVERWRITE sections.* ON patch_note TYPE object FLEXIBLE;
        DEFINE FIELD OVERWRITE created_at ON patch_note TYPE datetime DEFAULT time::now();
        DEFINE FIELD OVERWRITE updated_at ON patch_note TYPE datetime DEFAULT time::now();
        DEFINE INDEX IF NOT EXISTS patch_note_version_idx ON patch_note COLUMNS version UNIQUE;
        DEFINE INDEX IF NOT EXISTS patch_note_date_idx ON patch_note COLUMNS date;

        -- ================================================
        -- First-boot setup lock (F-API-002)
        -- Singleton CAS so concurrent POST /api/auth/setup cannot mint two admins.
        -- ================================================
        DEFINE TABLE IF NOT EXISTS bootstrap_lock SCHEMAFULL;
        DEFINE FIELD OVERWRITE slot ON bootstrap_lock TYPE string;
        DEFINE FIELD OVERWRITE claimed ON bootstrap_lock TYPE bool DEFAULT false;
        DEFINE FIELD OVERWRITE claimed_at ON bootstrap_lock TYPE option<datetime>;
        -- One-shot marker for BOOTSTRAP_ADMIN_RESET. A hash, not the password.
        -- Migrations never write this column; startup does, after a reset runs.
        DEFINE FIELD OVERWRITE env_fingerprint ON bootstrap_lock TYPE option<string>;
        DEFINE INDEX IF NOT EXISTS bootstrap_lock_slot_idx ON bootstrap_lock COLUMNS slot UNIQUE;

        -- ================================================
        -- Device-link codes (stat tracker sign-in)
        -- Raw user_code and device_code are never stored. handover_token is the
        -- daemon secret waiting for a single poll, then wiped.
        -- ================================================
        DEFINE TABLE IF NOT EXISTS device_link SCHEMAFULL;
        DEFINE FIELD OVERWRITE user_code_hash ON device_link TYPE string;
        DEFINE FIELD OVERWRITE device_code_hash ON device_link TYPE string;
        DEFINE FIELD OVERWRITE device_label ON device_link TYPE string;
        DEFINE FIELD OVERWRITE app_version ON device_link TYPE string;
        DEFINE FIELD OVERWRITE status ON device_link TYPE string
            ASSERT $value IN ['pending', 'approved', 'denied', 'consumed'];
        DEFINE FIELD OVERWRITE member_id ON device_link TYPE option<string>;
        DEFINE FIELD OVERWRITE daemon_token_id ON device_link TYPE option<string>;
        DEFINE FIELD OVERWRITE handover_token ON device_link TYPE option<string>;
        DEFINE FIELD OVERWRITE created_at ON device_link TYPE datetime DEFAULT time::now();
        DEFINE FIELD OVERWRITE expires_at ON device_link TYPE datetime;
        DEFINE FIELD OVERWRITE last_poll_at ON device_link TYPE option<datetime>;

        DEFINE INDEX IF NOT EXISTS device_link_user_hash_idx ON device_link COLUMNS user_code_hash UNIQUE;
        DEFINE INDEX IF NOT EXISTS device_link_device_hash_idx ON device_link COLUMNS device_code_hash UNIQUE;
        DEFINE INDEX IF NOT EXISTS device_link_expires_idx ON device_link COLUMNS expires_at;

        -- ================================================
        -- Stat-tracker bug reports (metadata only)
        -- Zip bytes live under REPORTS_DIR, not in this table and not in uploads.
        -- expires_at is NONE while training consent is set. Otherwise it is
        -- created_at plus 30 days.
        -- ================================================
        DEFINE TABLE IF NOT EXISTS stat_report SCHEMAFULL;
        DEFINE FIELD OVERWRITE member_id ON stat_report TYPE string;
        DEFINE FIELD OVERWRITE created_at ON stat_report TYPE datetime;
        DEFINE FIELD OVERWRITE reason_category ON stat_report TYPE string
            ASSERT $value IN ['wrong_stats', 'wrong_hero', 'wrong_map', 'wrong_mode', 'wrong_result', 'missed_game', 'crash', 'performance', 'other'];
        DEFINE FIELD OVERWRITE reason_text ON stat_report TYPE string;
        DEFINE FIELD OVERWRITE app_version ON stat_report TYPE string;
        DEFINE FIELD OVERWRITE recognizer_matcher ON stat_report TYPE string;
        DEFINE FIELD OVERWRITE recognizer_ocr ON stat_report TYPE string;
        DEFINE FIELD OVERWRITE training_consent ON stat_report TYPE bool;
        DEFINE FIELD OVERWRITE own_name_included ON stat_report TYPE bool;
        DEFINE FIELD OVERWRITE glyphs_included ON stat_report TYPE bool;
        DEFINE FIELD OVERWRITE size_bytes ON stat_report TYPE int;
        DEFINE FIELD OVERWRITE zip_sha256 ON stat_report TYPE string;
        DEFINE FIELD OVERWRITE expires_at ON stat_report TYPE option<datetime>;
        DEFINE INDEX IF NOT EXISTS stat_report_member_created_idx ON stat_report COLUMNS member_id, created_at;
        DEFINE INDEX IF NOT EXISTS stat_report_expires_idx ON stat_report COLUMNS expires_at;

        -- One row per finished one-shot data pass (DB4 hero keys first), so
        -- later boots can skip a full table scan.
        DEFINE TABLE IF NOT EXISTS data_migration SCHEMAFULL;
        DEFINE FIELD OVERWRITE completed_at ON data_migration TYPE datetime;
        DEFINE FIELD OVERWRITE scanned ON data_migration TYPE int DEFAULT 0;
        DEFINE FIELD OVERWRITE updated ON data_migration TYPE int DEFAULT 0;

        -- ================================================
        -- Contributed hero icons (metadata only)
        -- PNG bytes live under HERO_ICONS_DIR as file_name, not in this table
        -- and not in uploads. Only the owner and admins can read them.
        -- ================================================
        DEFINE TABLE IF NOT EXISTS hero_icon SCHEMAFULL;
        DEFINE FIELD OVERWRITE member_id ON hero_icon TYPE string;
        DEFINE FIELD OVERWRITE hero ON hero_icon TYPE string;
        DEFINE FIELD OVERWRITE file_name ON hero_icon TYPE string;
        DEFINE FIELD OVERWRITE size_bytes ON hero_icon TYPE int;
        DEFINE FIELD OVERWRITE width ON hero_icon TYPE int;
        DEFINE FIELD OVERWRITE height ON hero_icon TYPE int;
        DEFINE FIELD OVERWRITE created_at ON hero_icon TYPE datetime;
        DEFINE INDEX IF NOT EXISTS hero_icon_member_idx ON hero_icon COLUMNS member_id;

        -- ================================================
        -- Training crops (alpha.3 item 14). hero_icon is the crop store: a
        -- row is one crop of one kind. Rows from before `kind` existed are
        -- hero icons; backfill_training_crop_kind writes 'hero_icon' on them.
        -- Everything else is optional per-crop metadata from the tracker.
        -- full_screen is refused by the server and never stored. `hero`
        -- keeps its type: hero_icon rows keep the display name, other kinds
        -- hold the hero key (pack stem, e.g. 'soldier-76'); reads take
        -- both.
        -- Additive only. Rollback: see docs/api/training-crops.md.
        -- ================================================
        DEFINE FIELD OVERWRITE kind ON hero_icon TYPE string DEFAULT 'hero_icon'
            ASSERT $value IN ['hero_icon', 'stat_digits', 'map_name', 'rank'];
        DEFINE FIELD OVERWRITE screen ON hero_icon TYPE option<string>;
        DEFINE FIELD OVERWRITE slot_type ON hero_icon TYPE option<string>;
        DEFINE FIELD OVERWRITE slot_index ON hero_icon TYPE option<int>;
        -- Random per-game token from the tracker (32 lowercase hex). Never
        -- linked to a match.
        DEFINE FIELD OVERWRITE game_token ON hero_icon TYPE option<string>;
        DEFINE FIELD OVERWRITE score ON hero_icon TYPE option<float>;
        DEFINE FIELD OVERWRITE runner_up ON hero_icon TYPE option<float>;
        DEFINE FIELD OVERWRITE margin ON hero_icon TYPE option<float>;
        DEFINE FIELD OVERWRITE icon_set_version ON hero_icon TYPE option<string>;
        DEFINE FIELD OVERWRITE spot_version ON hero_icon TYPE option<string>;
        DEFINE FIELD OVERWRITE vote_card_filled ON hero_icon TYPE option<bool>;
        DEFINE FIELD OVERWRITE locked_in ON hero_icon TYPE option<bool>;
        DEFINE FIELD OVERWRITE screen_width ON hero_icon TYPE option<int>;
        DEFINE FIELD OVERWRITE screen_height ON hero_icon TYPE option<int>;
        DEFINE FIELD OVERWRITE ui_scale ON hero_icon TYPE option<float>;
        DEFINE FIELD OVERWRITE tracker_version ON hero_icon TYPE option<string>;
        DEFINE FIELD OVERWRITE found_x ON hero_icon TYPE option<int>;
        DEFINE FIELD OVERWRITE found_y ON hero_icon TYPE option<int>;
        DEFINE FIELD OVERWRITE found_w ON hero_icon TYPE option<int>;
        DEFINE FIELD OVERWRITE found_h ON hero_icon TYPE option<int>;
        DEFINE FIELD OVERWRITE found_confidence ON hero_icon TYPE option<float>;
        DEFINE INDEX IF NOT EXISTS hero_icon_member_kind_idx ON hero_icon COLUMNS member_id, kind;

        -- Per-kind training crop consent. hero_icon consent is the existing
        -- hero_icon_opt_in, so today's opt-ins carry over unchanged. The other
        -- kinds are off by default; legacy rows read false. There is no
        -- full_screen consent field: whole screens are not accepted, so their
        -- consent is never stored.
        -- DEFAULT ALWAYS for the same reason as hero_icon_opt_in: rows from
        -- before these fields lack them, and every writer (stats settings,
        -- hero icon opt-in) must still be able to update those rows.
        DEFINE FIELD OVERWRITE stat_digits_opt_in ON member_settings TYPE bool DEFAULT ALWAYS false;
        DEFINE FIELD OVERWRITE map_name_opt_in ON member_settings TYPE bool DEFAULT ALWAYS false;
        -- rank crop consent (role, tier, rank bar, result, SR regions).
        -- Additive: off by default, rows from before it read false, no row
        -- rewrite.
        DEFINE FIELD OVERWRITE rank_opt_in ON member_settings TYPE bool DEFAULT ALWAYS false;

        -- ================================================
        -- Training crop export for Scuffed Vision. Three new tables, nothing
        -- existing is changed. Rollback: REMOVE TABLE training_export_token;
        -- REMOVE TABLE training_crop_export_entry; REMOVE TABLE
        -- training_crop_tombstone; (see docs/api/training-crops.md).
        -- ================================================
        -- Read-only export tokens, minted by an admin session. Only the
        -- blake3 hash is kept (same as daemon_token). pseudonym_salt is 32
        -- random bytes (hex) that key member_key, so keys differ per token.
        DEFINE TABLE IF NOT EXISTS training_export_token SCHEMAFULL;
        DEFINE FIELD OVERWRITE token_hash ON training_export_token TYPE string;
        DEFINE FIELD OVERWRITE label ON training_export_token TYPE string;
        DEFINE FIELD OVERWRITE created_by ON training_export_token TYPE string;
        DEFINE FIELD OVERWRITE created_at ON training_export_token TYPE datetime;
        DEFINE FIELD OVERWRITE expires_at ON training_export_token TYPE datetime;
        DEFINE FIELD OVERWRITE revoked_at ON training_export_token TYPE option<datetime>;
        DEFINE FIELD OVERWRITE pseudonym_salt ON training_export_token TYPE string;
        DEFINE INDEX IF NOT EXISTS tet_token_hash_idx ON training_export_token COLUMNS token_hash UNIQUE;

        -- Crops placed in the export feed (record id = crop id). listed_at is
        -- the feed position; a crop that becomes eligible again gets a new one.
        DEFINE TABLE IF NOT EXISTS training_crop_export_entry SCHEMAFULL;
        DEFINE FIELD OVERWRITE crop_id ON training_crop_export_entry TYPE string;
        DEFINE FIELD OVERWRITE kind ON training_crop_export_entry TYPE string;
        DEFINE FIELD OVERWRITE listed_at ON training_crop_export_entry TYPE datetime;
        DEFINE INDEX IF NOT EXISTS tcee_listed_idx ON training_crop_export_entry COLUMNS listed_at, crop_id;

        -- A crop that left the feed (deleted, consent withdrawn, member
        -- inactive, suspended or banned). Pruned after 60 days.
        DEFINE TABLE IF NOT EXISTS training_crop_tombstone SCHEMAFULL;
        DEFINE FIELD OVERWRITE crop_id ON training_crop_tombstone TYPE string;
        DEFINE FIELD OVERWRITE kind ON training_crop_tombstone TYPE string;
        DEFINE FIELD OVERWRITE reason ON training_crop_tombstone TYPE string
            ASSERT $value IN ['deleted', 'consent_withdrawn', 'member_inactive'];
        DEFINE FIELD OVERWRITE at ON training_crop_tombstone TYPE datetime;
        DEFINE INDEX IF NOT EXISTS tct_at_idx ON training_crop_tombstone COLUMNS at, crop_id;
    "#,
            )
            .await?
            .check()?;
        Ok::<(), DbError>(())
    })
    .await?;

    // Training crops: hero_icon rows from before `kind` existed are hero
    // icons. Fatal so the kind filters never miss a legacy row.
    run_migration_step(STEP_CROP_KIND, || backfill_training_crop_kind(client)).await?;

    // Key every display name and install the UNIQUE index. A clash or an
    // unkeyable stored name fails startup and does not rewrite display_name.
    run_migration_step(STEP_DISPLAY_NAME, || {
        crate::display_name::backfill_display_name_keys(client)
    })
    .await?;

    // Dedupe (member_id, session_id), rewrite blank legacy ids, then replace
    // pm_session_idx with a UNIQUE index. Must run after the schema statement
    // above and must fail startup if uniqueness cannot be enforced.
    // When that UNIQUE index is already installed this is an INFO FOR TABLE
    // check only — it does not read personal_match.
    run_migration_step(STEP_PERSONAL_MATCH, || {
        crate::queries::personal_stats::migrate_personal_match_session_index(client)
    })
    .await?;

    // DB7: collapse duplicate plays_on edges, then UNIQUE (in, out). Fails
    // startup if uniqueness cannot be enforced; a no-op once the index exists.
    // These fatal steps retry a transaction conflict (two servers booting at
    // once) and name themselves in the error; see run_migration_step.
    run_migration_step(STEP_DB7, || {
        crate::queries::roster::migrate_plays_on_pair_index(client)
    })
    .await?;

    // DB4: move pack-key heroes (`ana`, `wrecking-ball`) from 0.5.0-alpha.1
    // and alpha.2 uploads onto the canonical display name and table role.
    // Canonical rows, unknown heroes and every Sombra row stay as stored.
    // Paged and idempotent, so a failure here is retried on the next boot.
    // A finished pass is recorded in data_migration and later boots skip it.
    if let Err(e) = crate::queries::personal_stats::backfill_personal_match_hero_keys(client).await
    {
        tracing::warn!("personal_match hero key backfill: {e}");
    }

    // Seed default category/board tree and migrate legacy thread.category strings.
    if let Err(e) = crate::queries::forum::ensure_forum_hierarchy(client).await {
        tracing::warn!("forum hierarchy seed/migrate: {e}");
    }

    // One-shot catalog seed so prod is not empty after the static-catalog drop.
    // No-op when any patch_note row already exists (officer edits persist).
    if let Err(e) = crate::queries::patch_notes::ensure_patch_note_catalog(client).await {
        tracing::warn!("patch_note catalog seed: {e}");
    }

    // Unclaimed first-boot sentinel. CREATE only when missing so a claimed lock
    // is never reset on restart (do not UPDATE this row from migrations).
    if let Err(e) = crate::queries::members::ensure_bootstrap_lock_sentinel(client).await {
        tracing::warn!("bootstrap_lock sentinel: {e}");
    }

    // L14: rows created before `officers_can_edit_teams` omit the field.
    // `??` writes false only when the stored value is NONE, so an admin toggle survives restart.
    if let Err(e) = backfill_officers_can_edit_teams(client).await {
        tracing::warn!("officers_can_edit_teams backfill: {e}");
    }

    tracing::info!("Database migrations complete");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Database;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A real SurrealDB error carrying `msg` (THROW from the embedded engine).
    async fn surreal_error(db: &Database, msg: &str) -> DbError {
        let err = db
            .client
            .query(format!("THROW '{msg}'"))
            .await
            .expect("query sent")
            .check()
            .expect_err("THROW fails");
        DbError::Surreal(err)
    }

    const CONFLICT: &str = "Transaction conflict: Resource busy. This transaction can be retried";

    #[test]
    fn conflict_text_matches_surreal_messages() {
        assert!(text_is_transaction_conflict(CONFLICT));
        assert!(text_is_transaction_conflict(
            "Transaction conflict: Write conflict. This transaction can be retried"
        ));
        assert!(!text_is_transaction_conflict(
            "Database index `plays_on_member_team_idx` already contains [member:a, team:t]"
        ));
        assert!(!is_transaction_conflict(&DbError::Timeout));
    }

    #[tokio::test]
    async fn step_retries_a_conflict_then_succeeds() {
        let db = Database::connect_memory().await.expect("mem db");
        let calls = AtomicU32::new(0);
        let (db, calls) = (&db, &calls);
        let out = run_migration_step(STEP_DB7, || async move {
            let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
            if n < 3 {
                Err(surreal_error(db, CONFLICT).await)
            } else {
                Ok(n)
            }
        })
        .await
        .expect("third try succeeds");
        assert_eq!(out, 3);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn step_gives_up_after_the_bound_and_names_the_step() {
        let db = Database::connect_memory().await.expect("mem db");
        let calls = AtomicU32::new(0);
        let (db, calls) = (&db, &calls);
        let err = run_migration_step(STEP_DB7, || async move {
            calls.fetch_add(1, Ordering::SeqCst);
            Err::<(), _>(surreal_error(db, CONFLICT).await)
        })
        .await
        .expect_err("always conflicts");
        assert_eq!(calls.load(Ordering::SeqCst), MIGRATION_ATTEMPTS);
        assert!(matches!(
            err,
            DbError::Migration {
                step: STEP_DB7,
                attempts: MIGRATION_ATTEMPTS,
                ..
            }
        ));
        let text = err.to_string();
        assert!(
            text.starts_with("DB7 roster dedupe/unique index failed after 4 attempt(s): "),
            "{text}"
        );
        assert!(text.contains("Resource busy"), "{text}");
    }

    #[tokio::test]
    async fn step_does_not_retry_other_errors() {
        let db = Database::connect_memory().await.expect("mem db");
        let calls = AtomicU32::new(0);
        let (db, calls) = (&db, &calls);
        let err = run_migration_step(STEP_DB7, || async move {
            calls.fetch_add(1, Ordering::SeqCst);
            Err::<(), _>(
                surreal_error(
                    db,
                    "Database index `plays_on_member_team_idx` already contains x",
                )
                .await,
            )
        })
        .await
        .expect_err("fails");
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "a unique rejection is not retried"
        );
        assert!(err
            .to_string()
            .starts_with("DB7 roster dedupe/unique index failed after 1 attempt(s): "));
    }
}
