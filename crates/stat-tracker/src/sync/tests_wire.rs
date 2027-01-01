//! Tests of the upload wire mapping: `upload_request` and `row_needs_review`.

use super::*;

fn played() -> surrealdb_types::Datetime {
    surrealdb_types::Datetime::from(
        chrono::DateTime::parse_from_rfc3339("2026-07-01T20:00:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc),
    )
}

pub(super) fn row(hero: &str, map: &str, mode: &str) -> PersonalMatch {
    PersonalMatch {
        id: None,
        hero: hero.into(),
        map_name: map.into(),
        game_mode: mode.into(),
        role: "Support".into(),
        outcome: "victory".into(),
        elims: 4,
        deaths: 1,
        assists: 2,
        damage: 1000,
        healing: 4000,
        mitigation: 0,
        played_at: played(),
        synced: false,
        sync_rev: 0,
        upload_reject: None,
        session_id: "sess-hold".into(),
        corrected_hero: None,
        corrected_role: None,
        corrected_map_name: None,
        corrected_outcome: None,
        corrected_elims: None,
        corrected_deaths: None,
        corrected_assists: None,
        corrected_damage: None,
        corrected_healing: None,
        corrected_mitigation: None,
        edited_fields: Vec::new(),
        edited_at: None,
        heroes_played: Vec::new(),
        segment_resolutions: Vec::new(),
        recognizer: String::new(),
        suspect_fields: Vec::new(),
        name_recognizer: None,
        bans_picks: None,
        bans_picks_status: None,
        queue_title: None,
        rank_update: None,
        match_times: None,
        team_size: None,
        outcome_source: None,
        teammate_heroes: None,
        account: None,
        enemy_heroes: None,
    }
}

fn body_of(rows: &[PersonalMatch]) -> String {
    serde_json::to_string(&upload_request(rows, &[])).unwrap()
}

#[test]
fn no_map_read_never_sends_an_empty_map_name() {
    let missed = row("Ana", "", "");
    assert_eq!(
        crate::parse::review_suspect_fields(
            missed.display_map_name(),
            &missed.game_mode,
            missed.display_hero()
        ),
        vec!["map", "mode"]
    );
    assert!(row_needs_review(&missed));
    let unrecognised = row("Ana", "Not a map", "");
    assert!(row_needs_review(&unrecognised));
    let ready = row("Ana", "Busan", "Control");
    let body = body_of(&[missed, unrecognised, ready]);
    assert!(!body.contains("\"map_name\":\"\""));
    assert!(!body.contains("Not a map"));
    let parsed: scuffed_types::api::StatsUploadRequest = serde_json::from_str(&body).unwrap();
    assert_eq!(parsed.matches.len(), 1);
    assert_eq!(parsed.matches[0].map_name, "Busan");
    assert_eq!(parsed.matches[0].game_mode, "Control");
    assert_eq!(parsed.matches[0].hero, "Ana");
}

#[test]
fn empty_game_mode_and_unknown_hero_are_not_sent() {
    let mode_only = row("Ana", "Busan", "");
    let mode_body = body_of(&[mode_only]);
    assert!(!mode_body.contains("\"game_mode\":\"\""));
    let mode_parsed: scuffed_types::api::StatsUploadRequest =
        serde_json::from_str(&mode_body).unwrap();
    assert_eq!(mode_parsed.matches.len(), 1);
    assert_eq!(mode_parsed.matches[0].game_mode, "Control");
    assert_eq!(mode_parsed.matches[0].map_name, "Busan");

    let blank_mode = row("Ana", "", "");
    let unknown_hero = row("Unknown", "Busan", "");
    let lower = row("unknown", "Ilios", "Control");
    let body = body_of(&[blank_mode, unknown_hero, lower]);
    assert!(
        upload_request(&[row("Unknown", "Busan", "")], &[])
            .matches
            .is_empty()
    );
    assert!(!body.contains("\"game_mode\":\"\""));
    assert!(!body.contains("\"map_name\":\"\""));
    assert!(!body.contains("Unknown"));
    assert!(!body.contains("unknown"));
    assert!(!body.contains("Ilios"));
    let parsed: scuffed_types::api::StatsUploadRequest = serde_json::from_str(&body).unwrap();
    assert!(parsed.matches.is_empty());
}

#[test]
fn picked_map_and_hero_clear_the_hold() {
    let mut held = row("Unknown", "", "");
    assert_eq!(
        crate::parse::review_suspect_fields(
            held.display_map_name(),
            &held.game_mode,
            held.display_hero()
        ),
        vec!["map", "mode", "hero"]
    );
    assert!(upload_request(&[held.clone()], &[]).matches.is_empty());

    held.corrected_map_name = Some("King's Row".into());
    held.game_mode = crate::parse::stored_game_mode("King's Row");
    held.corrected_hero = Some("Ana".into());
    held.corrected_role = Some(crate::parse::guess_role_public("Ana"));
    assert!(!row_needs_review(&held));
    let parsed = upload_request(&[held], &[]);
    assert_eq!(parsed.matches.len(), 1);
    assert_eq!(parsed.matches[0].map_name, "King's Row");
    assert_eq!(parsed.matches[0].game_mode, "Hybrid");
    assert_eq!(parsed.matches[0].hero, "Ana");
    assert_eq!(parsed.matches[0].role, "Support");
    let body = serde_json::to_string(&parsed).unwrap();
    assert!(!body.contains("\"map_name\":\"\""));
    assert!(!body.contains("\"game_mode\":\"\""));
    assert!(!body.contains("Unknown"));
}

fn upload_name_recognizer(id: Option<&str>) -> serde_json::Value {
    let mut match_row = row("Ana", "Busan", "Control");
    match_row.name_recognizer = id.map(str::to_string);
    let raw = serde_json::to_string(&upload_request(&[match_row], &[])).unwrap();
    serde_json::from_str(&raw).unwrap()
}

#[test]
fn upload_serializes_names_v1_when_the_pack_named_the_row() {
    let body = upload_name_recognizer(Some("names-v1"));
    assert_eq!(body["matches"][0]["name_recognizer"], "names-v1");
}

#[test]
fn upload_serializes_ocr_v1_when_the_row_fell_back_to_tesseract() {
    let body = upload_name_recognizer(Some("ocr-v1"));
    assert_eq!(body["matches"][0]["name_recognizer"], "ocr-v1");
}

#[test]
fn upload_omits_name_recognizer_when_no_name_was_read() {
    let body = upload_name_recognizer(None);
    assert!(
        body["matches"][0].get("name_recognizer").is_none(),
        "{body}"
    );
    let raw = serde_json::to_string(&body).unwrap();
    assert!(!raw.contains("name_recognizer"), "{raw}");
    assert!(!raw.contains("\"name_recognizer\":null"), "{raw}");
}

#[test]
fn upload_of_an_ocr_v1_row_adds_only_the_recognizer_tag() {
    let mut plain = row("Test", "", "");
    plain.map_name = "Busan".into();
    plain.hero = "Ana".into();
    plain.recognizer = scuffed_types::RECOGNIZER_OCR_V1.to_string();
    let body = crate::sync::upload_request(&[plain], &[]);
    let json = serde_json::to_string(&body).unwrap();
    assert!(json.contains("\"recognizer\":\"ocr-v1\""));
    assert!(
        !json.contains("suspect_fields"),
        "an empty suspect list is omitted: {json}"
    );
    let mut blank = row("Test", "", "");
    blank.hero = "Ana".into();
    blank.map_name = "   ".into();
    blank.game_mode = "Control".into();
    let dropped = crate::sync::upload_request(&[blank], &[]);
    assert!(dropped.matches.is_empty());
}

/// A game's real start and end stay on this computer: an upload of a row
/// that has them sends no `match_times` key and neither time.
#[test]
fn upload_sends_account_when_known_and_omits_it_when_missing() {
    let mut tagged = row("Ana", "Busan", "Control");
    tagged.account = Some("PlayerOne#99".into());
    let json = serde_json::to_value(upload_request(&[tagged], &[])).unwrap();
    assert_eq!(json["matches"][0]["account"], "PlayerOne");
    assert!(json.get("main_account").is_none());

    let plain = row("Ana", "Busan", "Control");
    let json = serde_json::to_value(upload_request(&[plain], &[])).unwrap();
    assert!(json["matches"][0].get("account").is_none());

    let mut tagged = row("Ana", "Busan", "Control");
    tagged.account = Some("PlayerOne".into());
    let json = serde_json::to_value(crate::sync::upload_request_with_main(
        &[tagged],
        &[],
        Some("PlayerTwo"),
    ))
    .unwrap();
    assert_eq!(json["main_account"], "PlayerTwo");
    assert_eq!(json["matches"][0]["account"], "PlayerOne");
}

/// The upload itself drops a BattleTag number and leaves out a name the
/// site would refuse, for the game and for the main account.
#[test]
fn upload_drops_the_battletag_number_and_an_invalid_account() {
    let sent = |name: &str| {
        let mut tagged = row("Ana", "Busan", "Control");
        tagged.account = Some(name.into());
        let body = crate::sync::upload_request_with_main(&[tagged], &[], Some(name));
        let json = serde_json::to_value(body).unwrap();
        let game = json["matches"][0].get("account").cloned();
        assert_eq!(game, json.get("main_account").cloned());
        game
    };
    assert_eq!(sent("  PlayerOne#1234  "), Some("PlayerOne".into()));
    let too_long = "A".repeat(33);
    for bad in ["ab", "ab#1234", too_long.as_str(), "Play\u{0007}er"] {
        assert_eq!(sent(bad), None, "{bad:?}");
    }
}

#[test]
fn upload_never_sends_the_game_start_and_end() {
    let mut timed = row("Ana", "Busan", "Control");
    timed.match_times = Some(crate::model::MatchTimes {
        started_at: Some(played()),
        ended_at: Some(played()),
    });
    let body = body_of(&[timed]);
    let parsed: scuffed_types::api::StatsUploadRequest = serde_json::from_str(&body).unwrap();
    assert_eq!(parsed.matches.len(), 1, "the row itself uploads");
    assert!(!body.contains("match_times"), "{body}");
    assert!(!body.contains("ended_at"), "{body}");
}

/// Enemy heroes stay on this computer: an upload of a row that has them
/// sends the same body as a row without them, and no `enemy_heroes` key.
#[test]
fn upload_never_sends_enemy_heroes() {
    let plain = row("Ana", "Busan", "Control");
    let without = body_of(std::slice::from_ref(&plain));
    let mut with = plain;
    with.enemy_heroes = Some(crate::teammate_heroes::BoardHeroes {
        reader: crate::teammate_heroes::BOARD_V1.into(),
        slots: (0..5)
            .map(|_| crate::teammate_heroes::BoardHeroSlot {
                hero: Some("ana".into()),
                confidence: 0.9,
                reads: 1,
                frames: 1,
            })
            .collect(),
    });
    crate::enemy_heroes::validate_enemy_heroes(with.enemy_heroes.as_ref().unwrap()).unwrap();
    let uploaded = body_of(std::slice::from_ref(&with));
    assert_eq!(uploaded, without, "enemy_heroes must not change the upload");
    assert!(!uploaded.contains("enemy_heroes"), "{uploaded}");
    assert!(!uploaded.contains("teammate_heroes"), "{uploaded}");
}
