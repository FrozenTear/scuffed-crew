//! A hero ban back after a long cover ([`super::BAN_BACK`]).

use super::*;

const BAN: Seen = Seen::Phase(PregamePhase::HeroBan);
const SELECT: Seen = Seen::Phase(PregamePhase::HeroSelect);

/// The frames saved as `name` after `ticks` (seconds, screen, frame).
fn saved(name: &str, ticks: &[(u64, Seen, u32)]) -> Vec<u32> {
    let t0 = Instant::now();
    let mut tracker = PregameTracker::new(Duration::from_millis(1_500));
    ticks
        .iter()
        .flat_map(|(s, seen, frame)| {
            tracker.observe(t0 + Duration::from_secs(*s), *seen, Some(*frame), || {
                "game1".to_string()
            })
        })
        .filter_map(|op| match op {
            PregameOp::Save(shot) if shot.name == name => Some(shot.frame),
            _ => None,
        })
        .collect()
}

const BAN_LAST: &str = "heroban_last.png";

#[test]
fn a_ban_back_after_a_long_cover_saves_its_final_frame() {
    let ticks = [
        (0, BAN, 1),
        (2, BAN, 2),
        // A menu over the ban for 20 s.
        (4, Seen::Other, 3),
        (20, Seen::Other, 4),
        (22, BAN, 5),
        (24, BAN, 6),
        // The results wait starts over from the real end of the ban.
        (26, Seen::BanResults, 7),
        (28, Seen::BanResults, 8),
        (30, Seen::SelectTitle, 9),
    ];
    assert_eq!(saved(BAN_LAST, &ticks), [2, 6]);
    assert_eq!(saved(BAN_RESULTS_NAME, &ticks), [8]);
}

#[test]
fn a_ban_read_after_the_hero_select_or_too_late_is_not_kept() {
    let after_select = [
        (0, BAN, 1),
        (2, BAN, 2),
        (4, SELECT, 3),
        (6, SELECT, 4),
        (20, BAN, 5),
        (22, Seen::Other, 6),
    ];
    assert_eq!(saved(BAN_LAST, &after_select), [2]);
    let late = 2 + BAN_BACK.as_secs() + 1;
    let too_late = [
        (0, BAN, 1),
        (2, BAN, 2),
        (4, Seen::Other, 3),
        (late, BAN, 4),
        (late + 2, Seen::Other, 5),
    ];
    assert_eq!(saved(BAN_LAST, &too_late), [2]);
}
