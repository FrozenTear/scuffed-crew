//! Session drift and the player's own mouse baseline.
//!
//! Baseline uses the last 20 games with a good sample. Partial and
//! low-sample games are left out. A baseline needs the shared 10-game
//! floor. Compared with the player's own games only.

use super::types::MatchMouseSummary;

/// Same floor as the shared small-sample rule (10 games). The UI pins
/// this to that rule so the two cannot drift.
pub const BASELINE_MIN: usize = 10;

/// Active aim bursts a match needs before its metrics are treated as stable.
pub const LOW_BURSTS: u32 = 50;

/// Newest good-sample games that form the baseline window.
pub const BASELINE_WINDOW: usize = 20;

/// Games on each side of tonight's session drift (latest 3 vs first 3).
pub const DRIFT_SIDE: usize = 3;

/// Good-sample games tonight needs before session drift is shown.
pub const DRIFT_MIN: usize = DRIFT_SIDE * 2;

/// True when this match has enough focused aim and is not partial.
pub fn good_sample(summary: &MatchMouseSummary) -> bool {
    if summary.quality.partial {
        return false;
    }
    summary.flick.count + summary.tracking.segments >= LOW_BURSTS
}

/// Median of the player's own last [`BASELINE_WINDOW`] good-sample games.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MouseBaseline {
    pub games: usize,
    pub sparc: Option<f64>,
    pub tremor: Option<f64>,
}

/// Tonight's latest 3 good-sample games against the first 3.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SessionDrift {
    pub tremor_pct: Option<i32>,
    pub settle_ms: Option<i32>,
}

/// One game's summary, newest first when building a baseline.
#[derive(Debug, Clone)]
pub struct TimedSummary {
    pub session_id: String,
    pub played_at: i64,
    pub summary: MatchMouseSummary,
}

/// Last [`BASELINE_WINDOW`] good-sample games, optionally skipping one
/// session (the game being compared). `None` under [`BASELINE_MIN`] games.
pub fn baseline_from(
    games_newest_first: &[TimedSummary],
    skip_session: Option<&str>,
) -> Option<MouseBaseline> {
    let mut picked: Vec<&MatchMouseSummary> = Vec::new();
    for game in games_newest_first {
        if skip_session.is_some_and(|id| id == game.session_id) {
            continue;
        }
        if !good_sample(&game.summary) {
            continue;
        }
        picked.push(&game.summary);
        if picked.len() == BASELINE_WINDOW {
            break;
        }
    }
    if picked.len() < BASELINE_MIN {
        return None;
    }
    Some(MouseBaseline {
        games: picked.len(),
        sparc: median_opt(picked.iter().filter_map(|s| s.flick.median_primary_sparc)),
        tremor: median_opt(
            picked
                .iter()
                .filter_map(|s| s.tracking.lateral_tremor_ratio),
        ),
    })
}

/// How many good-sample games sit in the baseline window, capped at
/// [`BASELINE_WINDOW`]. Used for the not-enough-games line.
pub fn baseline_count(games_newest_first: &[TimedSummary], skip_session: Option<&str>) -> usize {
    games_newest_first
        .iter()
        .filter(|g| skip_session.is_none_or(|id| id != g.session_id))
        .filter(|g| good_sample(&g.summary))
        .take(BASELINE_WINDOW)
        .count()
}

/// Latest 3 vs first 3 good-sample games of one sitting, oldest first.
pub fn session_drift(session_oldest_first: &[MatchMouseSummary]) -> Option<SessionDrift> {
    let good: Vec<&MatchMouseSummary> = session_oldest_first
        .iter()
        .filter(|s| good_sample(s))
        .collect();
    if good.len() < DRIFT_MIN {
        return None;
    }
    let first = &good[..DRIFT_SIDE];
    let latest = &good[good.len() - DRIFT_SIDE..];
    Some(SessionDrift {
        tremor_pct: percent_change(
            mean_opt(first.iter().filter_map(|s| s.tracking.lateral_tremor_ratio)),
            mean_opt(
                latest
                    .iter()
                    .filter_map(|s| s.tracking.lateral_tremor_ratio),
            ),
        ),
        settle_ms: delta_ms(
            mean_opt(first.iter().filter_map(|s| s.flick.median_settle_ms)),
            mean_opt(latest.iter().filter_map(|s| s.flick.median_settle_ms)),
        ),
    })
}

/// Good-sample games in a sitting, for the not-enough-games line.
pub fn session_good_count(session: &[MatchMouseSummary]) -> usize {
    session.iter().filter(|s| good_sample(s)).count()
}

/// Median SPARC of good-sample games in a sitting.
pub fn session_sparc(session: &[MatchMouseSummary]) -> Option<f64> {
    median_opt(
        session
            .iter()
            .filter(|s| good_sample(s))
            .filter_map(|s| s.flick.median_primary_sparc),
    )
}

fn median_opt(values: impl Iterator<Item = f64>) -> Option<f64> {
    let mut v: Vec<f64> = values.filter(|x| x.is_finite()).collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    Some(if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    })
}

fn mean_opt(values: impl Iterator<Item = f64>) -> Option<f64> {
    let v: Vec<f64> = values.filter(|x| x.is_finite()).collect();
    if v.is_empty() {
        return None;
    }
    Some(v.iter().sum::<f64>() / v.len() as f64)
}

fn percent_change(first: Option<f64>, latest: Option<f64>) -> Option<i32> {
    let (a, b) = (first?, latest?);
    if a.abs() < 1e-12 {
        return None;
    }
    Some(((b - a) / a * 100.0).round() as i32)
}

fn delta_ms(first: Option<f64>, latest: Option<f64>) -> Option<i32> {
    Some((latest? - first?).round() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mouse::types::{
        FlickStats, MATCH_MOUSE_SUMMARY_SCHEMA, MouseQuality, TrackingStats,
    };

    fn summary(
        id: &str,
        bursts: u32,
        sparc: Option<f64>,
        tremor: Option<f64>,
        settle: Option<f64>,
        partial: bool,
    ) -> MatchMouseSummary {
        MatchMouseSummary {
            schema_version: MATCH_MOUSE_SUMMARY_SCHEMA,
            session_id: id.into(),
            bin_ms: 4,
            captured_ms: 60_000,
            quality: MouseQuality {
                partial,
                ..MouseQuality::default()
            },
            flick: FlickStats {
                count: bursts,
                median_primary_sparc: sparc,
                median_settle_ms: settle,
                ..FlickStats::default()
            },
            tracking: TrackingStats {
                segments: 0,
                lateral_tremor_ratio: tremor,
                ..TrackingStats::default()
            },
        }
    }

    fn timed(id: &str, at: i64, s: MatchMouseSummary) -> TimedSummary {
        TimedSummary {
            session_id: id.into(),
            played_at: at,
            summary: s,
        }
    }

    #[test]
    fn partial_and_low_sample_are_not_a_good_sample() {
        assert!(!good_sample(&summary(
            "a",
            80,
            Some(-1.4),
            Some(0.04),
            Some(140.0),
            true
        )));
        assert!(!good_sample(&summary(
            "b",
            38,
            Some(-1.4),
            Some(0.04),
            Some(140.0),
            false
        )));
        assert!(good_sample(&summary(
            "c",
            50,
            Some(-1.4),
            Some(0.04),
            Some(140.0),
            false
        )));
    }

    #[test]
    fn baseline_needs_ten_good_sample_games() {
        let mut games = Vec::new();
        for i in 0..9 {
            games.push(timed(
                &format!("g{i}"),
                i,
                summary(
                    &format!("g{i}"),
                    80,
                    Some(-1.40),
                    Some(0.05),
                    Some(140.0),
                    false,
                ),
            ));
        }
        games.reverse();
        assert_eq!(baseline_count(&games, None), 9);
        assert!(baseline_from(&games, None).is_none());
        games.insert(
            0,
            timed(
                "g9",
                9,
                summary("g9", 80, Some(-1.40), Some(0.05), Some(140.0), false),
            ),
        );
        let base = baseline_from(&games, None).expect("10 games");
        assert_eq!(base.games, 10);
        assert_eq!(base.sparc, Some(-1.40));
        assert_eq!(base.tremor, Some(0.05));
    }

    #[test]
    fn baseline_skips_partial_low_sample_and_the_current_game() {
        let mut games = Vec::new();
        for i in 0..10 {
            games.push(timed(
                &format!("ok{i}"),
                i,
                summary(
                    &format!("ok{i}"),
                    80,
                    Some(-1.41),
                    Some(0.04),
                    Some(142.0),
                    false,
                ),
            ));
        }
        games.push(timed(
            "partial",
            20,
            summary("partial", 80, Some(-9.0), Some(0.9), Some(900.0), true),
        ));
        games.push(timed(
            "low",
            21,
            summary("low", 10, Some(-9.0), Some(0.9), Some(900.0), false),
        ));
        games.push(timed(
            "now",
            22,
            summary("now", 80, Some(-2.0), Some(0.20), Some(200.0), false),
        ));
        games.sort_by_key(|g| std::cmp::Reverse(g.played_at));
        let base = baseline_from(&games, Some("now")).expect("baseline");
        assert_eq!(base.games, 10);
        assert_eq!(base.sparc, Some(-1.41));
        assert_eq!(base.tremor, Some(0.04));
    }

    #[test]
    fn baseline_keeps_only_the_last_twenty_good_games() {
        let mut games = Vec::new();
        for i in 0..25 {
            let sparc = if i < 5 { -9.0 } else { -1.40 };
            games.push(timed(
                &format!("g{i}"),
                i,
                summary(
                    &format!("g{i}"),
                    80,
                    Some(sparc),
                    Some(0.05),
                    Some(140.0),
                    false,
                ),
            ));
        }
        games.sort_by_key(|g| std::cmp::Reverse(g.played_at));
        let base = baseline_from(&games, None).expect("baseline");
        assert_eq!(base.games, 20);
        assert_eq!(base.sparc, Some(-1.40));
    }

    #[test]
    fn session_drift_compares_latest_three_with_first_three() {
        let mut session = Vec::new();
        for i in 0..3 {
            session.push(summary(
                &format!("f{i}"),
                80,
                Some(-1.40),
                Some(0.04),
                Some(110.0),
                false,
            ));
        }
        for i in 0..3 {
            session.push(summary(
                &format!("l{i}"),
                80,
                Some(-1.41),
                Some(0.0472),
                Some(142.0),
                false,
            ));
        }
        let drift = session_drift(&session).expect("drift");
        assert_eq!(drift.tremor_pct, Some(18));
        assert_eq!(drift.settle_ms, Some(32));
    }

    #[test]
    fn session_drift_needs_six_good_sample_games() {
        let session: Vec<_> = (0..5)
            .map(|i| {
                summary(
                    &format!("g{i}"),
                    80,
                    Some(-1.4),
                    Some(0.04),
                    Some(140.0),
                    false,
                )
            })
            .collect();
        assert_eq!(session_good_count(&session), 5);
        assert!(session_drift(&session).is_none());
    }

    #[test]
    fn session_drift_ignores_partial_and_low_sample_games() {
        let mut session = Vec::new();
        session.push(summary(
            "low",
            10,
            Some(-9.0),
            Some(0.9),
            Some(900.0),
            false,
        ));
        for i in 0..3 {
            session.push(summary(
                &format!("f{i}"),
                80,
                Some(-1.40),
                Some(0.04),
                Some(110.0),
                false,
            ));
        }
        session.push(summary(
            "partial",
            80,
            Some(-9.0),
            Some(0.9),
            Some(900.0),
            true,
        ));
        for i in 0..3 {
            session.push(summary(
                &format!("l{i}"),
                80,
                Some(-1.41),
                Some(0.0472),
                Some(142.0),
                false,
            ));
        }
        let drift = session_drift(&session).expect("drift");
        assert_eq!(drift.tremor_pct, Some(18));
        assert_eq!(drift.settle_ms, Some(32));
    }
}
