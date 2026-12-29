//! A game's rank slot (queue and role) and the newest rank per slot.

use super::*;
use crate::model::{PersonalMatch, QueueTitle, RankText, RankUpdate};
use crate::sync::upload_request;
use chrono::{DateTime, Duration, Utc};
use scuffed_types::api::{RankQueue, RankRole};
use serde_json::Value;

fn t0() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-12-08T20:00:00Z")
        .unwrap()
        .with_timezone(&Utc)
}

/// A stored Competitive game the upload sends: `title` read at 0.93 (a
/// confident read), `size` players a side, and a rank screen with `role`
/// (at 0.9) and `tier`. `None` leaves each out.
fn row(
    title: Option<&str>,
    size: Option<u8>,
    role: Option<&str>,
    tier: Option<&str>,
) -> PersonalMatch {
    let mut m: PersonalMatch = serde_json::from_value(serde_json::json!({
        "hero": "Ana",
        "map_name": "Busan",
        "game_mode": "Control",
        "role": "Support",
        "outcome": "victory",
        "elims": 1, "deaths": 0, "assists": 0,
        "damage": 1, "healing": 0, "mitigation": 0,
        "played_at": "2026-12-08T20:00:00Z",
        "session_id": "g",
    }))
    .expect("a stored row");
    m.queue_title = title.map(|t| QueueTitle {
        value: Some(t.into()),
        confidence: 0.93,
        ..QueueTitle::default()
    });
    m.team_size = size;
    let text = |v: &str| RankText {
        value: v.into(),
        confidence: 0.9,
    };
    let rank = RankUpdate {
        role: role.map(text),
        role_rank: tier.map(text),
        ..RankUpdate::default()
    };
    m.rank_update = (!rank.is_empty()).then_some(rank);
    m
}

fn game_at(m: &PersonalMatch, minutes: i64) -> Game {
    let mut g = Game::from_match(m);
    g.played_at = t0() + Duration::minutes(minutes);
    g
}

/// What the upload body says for the row: `rank.queue.value`,
/// `rank.queue.confidence` and `rank.role.value`, or `None` with no `rank`.
fn sent(m: &PersonalMatch) -> Option<(Value, Value, Value)> {
    let body = serde_json::to_value(upload_request(std::slice::from_ref(m), &[])).unwrap();
    let rank = body["matches"][0].get("rank")?.clone();
    Some((
        rank["queue"]["value"].clone(),
        rank["queue"]["confidence"].clone(),
        rank["role"]["value"].clone(),
    ))
}

/// Title, team size, role line, and the queue the slot should have.
type Case<'a> = (
    Option<&'a str>,
    Option<u8>,
    Option<&'a str>,
    Option<RankQueue>,
);

/// The local slot says exactly what the upload sends, on 5-a-side and
/// 6-a-side (12-player) boards, for titles in any word order, the R1 and R2
/// rules, and games with no Competitive evidence.
#[test]
fn the_slot_is_the_queue_and_role_the_upload_sends() {
    let cases: [Case; 16] = [
        (
            Some("ROLE QUEUE"),
            Some(5),
            Some("Tank"),
            Some(RankQueue::Role5v5),
        ),
        (
            Some("ROLE QUEUE"),
            Some(6),
            Some("Tank"),
            Some(RankQueue::Role6v6),
        ),
        (
            Some("6V6 ROLE QUEUE"),
            Some(6),
            Some("Support"),
            Some(RankQueue::Role6v6),
        ),
        (
            Some("ROLE QUEUE 6V6"),
            None,
            Some("Damage"),
            Some(RankQueue::Role6v6),
        ),
        (
            Some("COMPETITIVE: ROLE QUEUE"),
            Some(6),
            Some("Tank"),
            Some(RankQueue::Role6v6),
        ),
        (
            Some("OPEN QUEUE"),
            Some(6),
            Some("Open"),
            Some(RankQueue::Open6v6),
        ),
        (
            Some("OPEN QUEUE"),
            Some(5),
            Some("Open"),
            Some(RankQueue::Open5v5),
        ),
        (
            Some("COMPETITIVE: 6V6 OPEN QUEUE"),
            None,
            Some("Open"),
            Some(RankQueue::Open6v6),
        ),
        // No title, 12-player board, role icon: role queue 6v6.
        (None, Some(6), Some("Tank"), Some(RankQueue::Role6v6)),
        // R1: an Open line alone decides nothing.
        (None, Some(6), Some("Open"), Some(RankQueue::Unknown)),
        // No size from board or title: unknown, never joins a known queue.
        (
            Some("ROLE QUEUE"),
            None,
            Some("Tank"),
            Some(RankQueue::Unknown),
        ),
        // Board and title sizes disagree: unknown.
        (
            Some("6V6 ROLE QUEUE"),
            Some(5),
            Some("Tank"),
            Some(RankQueue::Unknown),
        ),
        // A title-only rank object still has a slot (queue, no role).
        (Some("ROLE QUEUE"), Some(6), None, Some(RankQueue::Role6v6)),
        // Quick Play: queue-only slot, never a Competitive value.
        (
            Some("ROLE QUEUE: QUICK PLAY"),
            Some(6),
            Some("Tank"),
            Some(RankQueue::QuickPlayRole6v6),
        ),
        (
            Some("OPEN QUEUE: 6V6 QUICK PLAY"),
            Some(6),
            Some("Open"),
            Some(RankQueue::QuickPlayOpen6v6),
        ),
        // R8: a title naming no queue and no rank screen read.
        (Some("COMPETITIVE"), Some(6), None, None),
    ];
    for (title, size, role, want) in cases {
        let m = row(title, size, role, role.map(|_| "GOLD"));
        let slot = Game::from_match(&m).rank_slot;
        let case = format!("{title:?} size={size:?} role={role:?}");
        assert_eq!(slot.map(|s| s.queue), want, "{case}");
        match (slot, sent(&m)) {
            (None, None) => {}
            (Some(s), Some((queue, confidence, role))) => {
                assert_eq!(serde_json::to_value(s.queue).unwrap(), queue, "{case}");
                let conf = s.queue_confidence.map(|c| serde_json::json!(c));
                assert_eq!(conf.unwrap_or(Value::Null), confidence, "{case}");
                let r = s.role.map(|r| serde_json::to_value(r).unwrap());
                assert_eq!(r.unwrap_or(Value::Null), role, "{case}");
            }
            (slot, body) => panic!("{case}: slot {slot:?} but upload {body:?}"),
        }
    }
}

/// A later Tab that fills in the team size moves the game's slot from
/// unknown to role queue 6v6: the slot is derived, never frozen.
#[test]
fn a_later_team_size_moves_the_slot_off_unknown() {
    let mut m = row(Some("ROLE QUEUE"), None, Some("Tank"), Some("GOLD"));
    let before = Game::from_match(&m).rank_slot.unwrap();
    assert_eq!(before.queue, RankQueue::Unknown);
    assert_eq!(before.queue_confidence, None);
    m.team_size = Some(6);
    let after = Game::from_match(&m).rank_slot.unwrap();
    assert_eq!(after.queue, RankQueue::Role6v6);
    assert_eq!(after.queue_confidence, Some(0.93));
    assert_eq!(after.role, Some(RankRole::Tank));
}

fn tier(g: &Game) -> &str {
    &g.rank_update
        .as_ref()
        .unwrap()
        .role_rank
        .as_ref()
        .unwrap()
        .value
}

/// Ranks are kept per queue and role. The newest rank of a slot replaces
/// only an older rank of that same slot; 6v6 role, 5v5 role, open and
/// unknown queue ranks each stay; a game with no rank screen read or no
/// slot is left out.
#[test]
fn the_newest_rank_is_kept_per_queue_and_role() {
    let games = [
        // 5v5 role Tank, then a newer 5v5 role Tank: the newer one stays.
        game_at(
            &row(Some("ROLE QUEUE"), Some(5), Some("Tank"), Some("SILVER")),
            0,
        ),
        game_at(
            &row(Some("ROLE QUEUE"), Some(5), Some("Tank"), Some("DIAMOND")),
            10,
        ),
        // 6v6 role Tank, newest of all: its own slot.
        game_at(
            &row(Some("ROLE QUEUE"), Some(6), Some("Tank"), Some("GOLD")),
            30,
        ),
        // 6v6 role Support: another slot.
        game_at(
            &row(
                Some("ROLE QUEUE"),
                Some(6),
                Some("Support"),
                Some("PLATINUM"),
            ),
            20,
        ),
        // Open 6v6.
        game_at(
            &row(Some("OPEN QUEUE"), Some(6), Some("Open"), Some("MASTER")),
            5,
        ),
        // Unknown queue, Tank: never joins a known Tank slot.
        game_at(
            &row(Some("ROLE QUEUE"), None, Some("Tank"), Some("BRONZE")),
            40,
        ),
        // Quick Play with a rank read: left out of Competitive slots.
        game_at(
            &row(
                Some("ROLE QUEUE: QUICK PLAY"),
                Some(6),
                Some("Tank"),
                Some("GRANDMASTER"),
            ),
            50,
        ),
        game_at(&row(Some("ROLE QUEUE"), Some(6), None, None), 60),
    ];
    let latest = latest_rank_per_slot(&games);
    let got: Vec<_> = latest
        .iter()
        .map(|g| {
            let s = g.rank_slot.unwrap();
            (s.queue, s.role, tier(g))
        })
        .collect();
    assert_eq!(
        got,
        vec![
            (RankQueue::Unknown, Some(RankRole::Tank), "BRONZE"),
            (RankQueue::Role6v6, Some(RankRole::Tank), "GOLD"),
            (RankQueue::Role6v6, Some(RankRole::Support), "PLATINUM"),
            (RankQueue::Role5v5, Some(RankRole::Tank), "DIAMOND"),
            (RankQueue::Open6v6, Some(RankRole::Open), "MASTER"),
        ]
    );
}

/// Within one slot the order games are listed in does not matter: the
/// newest wins either way, and a tie keeps the one listed first.
#[test]
fn the_newest_of_a_slot_wins_in_any_order() {
    let old = game_at(
        &row(Some("ROLE QUEUE"), Some(6), Some("Tank"), Some("SILVER")),
        0,
    );
    let new = game_at(
        &row(Some("ROLE QUEUE"), Some(6), Some("Tank"), Some("GOLD")),
        10,
    );
    for games in [[old.clone(), new.clone()], [new.clone(), old.clone()]] {
        let latest = latest_rank_per_slot(&games);
        assert_eq!(latest.len(), 1);
        assert_eq!(tier(latest[0]), "GOLD");
    }
    let tie = game_at(
        &row(Some("ROLE QUEUE"), Some(6), Some("Tank"), Some("BRONZE")),
        10,
    );
    assert_eq!(
        tier(latest_rank_per_slot(&[new.clone(), tie.clone()])[0]),
        "GOLD"
    );
    assert_eq!(tier(latest_rank_per_slot(&[tie, new])[0]), "BRONZE");
}

/// Stored rank screen reads the upload drops or keeps, each on a game whose
/// title names a queue (so the upload always sends a `rank` object with the
/// queue). `true`: the upload keeps a rank screen field.
fn rank_screen_cases() -> Vec<(&'static str, PersonalMatch, bool)> {
    use crate::model::{RankNumber, RankTags};
    let t = |v: &str, c: f32| {
        Some(RankText {
            value: v.into(),
            confidence: c,
        })
    };
    let n = |v: i64| {
        Some(RankNumber {
            value: v,
            confidence: 0.9,
        })
    };
    let with = |title: &str, size: u8, rank: RankUpdate| {
        let mut m = row(Some(title), Some(size), None, None);
        m.rank_update = Some(rank);
        m
    };
    let none = RankUpdate::default;
    vec![
        (
            "Open role, no open title",
            with(
                "ROLE QUEUE",
                5,
                RankUpdate {
                    role: t("Open", 0.5),
                    ..none()
                },
            ),
            false,
        ),
        (
            "role spelling RankRole does not take",
            with(
                "ROLE QUEUE",
                6,
                RankUpdate {
                    role: t("TANK", 0.9),
                    ..none()
                },
            ),
            false,
        ),
        (
            "role icon under an open title",
            with(
                "OPEN QUEUE",
                6,
                RankUpdate {
                    role: t("Tank", 0.9),
                    ..none()
                },
            ),
            false,
        ),
        (
            "tier at confidence 0",
            with(
                "ROLE QUEUE",
                6,
                RankUpdate {
                    role_rank: t("GOLD", 0.0),
                    ..none()
                },
            ),
            false,
        ),
        (
            "blank tier",
            with(
                "ROLE QUEUE",
                6,
                RankUpdate {
                    role_rank: t("   ", 0.9),
                    ..none()
                },
            ),
            false,
        ),
        (
            "division 9",
            with(
                "ROLE QUEUE",
                6,
                RankUpdate {
                    division: n(9),
                    ..none()
                },
            ),
            false,
        ),
        (
            "negative hero SR",
            with(
                "ROLE QUEUE",
                6,
                RankUpdate {
                    hero_sr: n(-5),
                    ..none()
                },
            ),
            false,
        ),
        (
            "higher than 101%",
            with(
                "ROLE QUEUE",
                6,
                RankUpdate {
                    higher_than_pct: n(101),
                    ..none()
                },
            ),
            false,
        ),
        (
            "nine change tags",
            with(
                "ROLE QUEUE",
                6,
                RankUpdate {
                    change_tags: Some(RankTags {
                        value: vec!["WIN".into(); 9],
                        confidence: 0.9,
                    }),
                    ..none()
                },
            ),
            false,
        ),
        (
            "Tank under a role title",
            with(
                "ROLE QUEUE",
                6,
                RankUpdate {
                    role: t("Tank", 0.9),
                    ..none()
                },
            ),
            true,
        ),
        (
            "hero SR alone",
            with(
                "ROLE QUEUE",
                6,
                RankUpdate {
                    hero_sr: n(3000),
                    ..none()
                },
            ),
            true,
        ),
        (
            "Open role under an open title",
            with(
                "OPEN QUEUE",
                6,
                RankUpdate {
                    role: t("Open", 0.5),
                    ..none()
                },
            ),
            true,
        ),
        (
            "GOLD tier alone",
            with(
                "ROLE QUEUE",
                6,
                RankUpdate {
                    role_rank: t("GOLD", 0.8),
                    ..none()
                },
            ),
            true,
        ),
        (
            "division 2 on 5 a side",
            with(
                "ROLE QUEUE",
                5,
                RankUpdate {
                    division: n(2),
                    ..none()
                },
            ),
            true,
        ),
    ]
}

/// The rank screen fields in the upload body's `rank` object (all but the
/// title's queue, the title and the reader id).
fn sent_rank_screen_fields(m: &PersonalMatch) -> Vec<String> {
    let body = serde_json::to_value(upload_request(std::slice::from_ref(m), &[])).unwrap();
    let rank = body["matches"][0]["rank"]
        .as_object()
        .expect("a rank object");
    let local = ["queue", "queue_title", "rank_recognizer"];
    rank.keys()
        .filter(|k| !local.contains(&k.as_str()))
        .cloned()
        .collect()
}

/// A game counts in the current rank view exactly when the upload sends a
/// tier for it (`rank.role_rank` or `rank.division`): a stored read the
/// upload drops (an Open role line with no open queue title, a misspelled
/// role, a value the site would null) is no rank here, and neither is a
/// kept read with no tier (a role line or hero SR alone), though the game
/// still has its queue.
#[test]
fn a_game_counts_in_the_rank_view_only_when_the_upload_keeps_a_tier() {
    for (case, m, _) in rank_screen_cases() {
        let sent = sent_rank_screen_fields(&m);
        let tier = sent.iter().any(|k| k == "role_rank" || k == "division");
        let g = game_at(&m, 0);
        let slot = g.rank_slot.expect("the queue still has a slot");
        assert_eq!(slot.tier_read, tier, "{case}: upload sent {sent:?}");
        let latest = latest_rank_per_slot(std::slice::from_ref(&g));
        assert_eq!(
            latest.len(),
            usize::from(tier),
            "{case}: upload sent {sent:?}"
        );
    }
}

/// R13: a newer game whose kept read has no tier (a role line, or hero SR
/// alone) does not hide an older game's real tier in the same slot.
#[test]
fn a_newer_read_with_no_tier_does_not_hide_an_older_tier() {
    let gold = row(Some("ROLE QUEUE"), Some(6), Some("Tank"), Some("GOLD"));
    let role_only = row(Some("ROLE QUEUE"), Some(6), Some("Tank"), None);
    let mut sr_only = row(Some("ROLE QUEUE"), Some(6), Some("Tank"), None);
    sr_only.rank_update.as_mut().unwrap().hero_sr = Some(crate::model::RankNumber {
        value: 3100,
        confidence: 0.9,
    });
    for newer in [role_only, sr_only] {
        let games = [game_at(&gold, 0), game_at(&newer, 30)];
        assert!(
            games[1].rank_slot.unwrap().rank_read,
            "the newer read is sent"
        );
        let latest = latest_rank_per_slot(&games);
        assert_eq!(latest.len(), 1);
        assert_eq!(tier(latest[0]), "GOLD");
    }
}

/// R9: an open queue game whose role line was missed, misspelled or read
/// as a role icon (no role sent) is the same open queue rank as one with
/// the `Open` line: one current rank per open queue, the newest.
#[test]
fn an_open_queue_has_one_current_rank_whatever_its_role_line() {
    for (title, size) in [("OPEN QUEUE", 6), ("OPEN QUEUE", 5)] {
        let open = row(Some(title), Some(size), Some("Open"), Some("MASTER"));
        for role in [None, Some("tank"), Some("Tank")] {
            let other = row(Some(title), Some(size), role, Some("GOLD"));
            assert_eq!(Game::from_match(&other).rank_slot.unwrap().role, None);
            for (older, newer, want) in [(&open, &other, "GOLD"), (&other, &open, "MASTER")] {
                let games = [game_at(older, 0), game_at(newer, 30)];
                let latest = latest_rank_per_slot(&games);
                assert_eq!(latest.len(), 1, "{title} {size} {role:?}");
                assert_eq!(tier(latest[0]), want, "{title} {size} {role:?}");
            }
        }
    }
    // Open 5v5 and open 6v6 stay apart.
    let five = row(Some("OPEN QUEUE"), Some(5), Some("Open"), Some("GOLD"));
    let six = row(Some("OPEN QUEUE"), Some(6), None, Some("GOLD"));
    assert_eq!(
        latest_rank_per_slot(&[game_at(&five, 0), game_at(&six, 1)]).len(),
        2
    );
}

/// [`crate::rank_queue::RankSlot::rank_read`] is the upload's own rank
/// screen test, case by case.
#[test]
fn rank_read_is_the_uploads_rank_screen_test() {
    for (case, m, kept) in rank_screen_cases() {
        let slot = Game::from_match(&m).rank_slot.expect("a slot");
        assert_eq!(slot.rank_read, kept, "{case}");
    }
    let title_only = row(Some("ROLE QUEUE"), Some(6), None, None);
    assert!(!Game::from_match(&title_only).rank_slot.unwrap().rank_read);
}
