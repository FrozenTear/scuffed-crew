//! What the rank settle keeps for a Tank role. Two reads that agree are
//! kept, including at the lowest confidence an accepted icon read can have.
//! A read that does not agree with the one before it is not kept. The other
//! fields of that screen still are, so the game is recorded and a missing
//! role shows as "Role unknown".

use super::*;

fn text(value: &str, confidence: f32) -> Option<RankText> {
    Some(RankText {
        value: value.to_string(),
        confidence,
    })
}

fn num(value: i64) -> Option<RankNumber> {
    Some(RankNumber {
        value,
        confidence: 0.9,
    })
}

/// One role queue read: Tank at `role_confidence`, plus the fields a rank
/// screen stores beside the role.
fn tank(role_confidence: f32) -> RankUpdate {
    RankUpdate {
        role: text("Tank", role_confidence),
        role_rank: text("Diamond", 0.8),
        division: num(2),
        progress_pct: num(71),
        ..RankUpdate::default()
    }
}

/// Lowest confidence an icon read can have and still be accepted
/// (`confidence(MIN_SCORE, MIN_MARGIN)`, about 0.528).
const LOW: f32 = 0.528;

#[test]
fn two_agreeing_tank_reads_are_stored() {
    let settled = settle(&[Some(tank(LOW)), Some(tank(0.9))]);
    let role = settled.role.expect("role");
    assert_eq!(role.value, "Tank");
    assert_eq!(role.confidence, LOW);
    assert_eq!(settled.division.unwrap().value, 2);
}

#[test]
fn a_tank_read_that_disagrees_with_the_one_before_it_keeps_the_other_fields() {
    let open = RankUpdate {
        role: text("Open", 0.5),
        ..tank(LOW)
    };
    let settled = settle(&[Some(open), Some(tank(LOW))]);
    assert!(settled.role.is_none(), "the two role reads do not agree");
    assert_eq!(
        settled.role_rank.as_ref().map(|r| r.value.as_str()),
        Some("Diamond")
    );
    assert_eq!(settled.division.as_ref().map(|n| n.value), Some(2));
    assert_eq!(settled.progress_pct.as_ref().map(|n| n.value), Some(71));
    assert!(!settled.is_empty(), "the game still has its rank");
}
