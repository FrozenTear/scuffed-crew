//! Overview Aim stability card. Shown only when local mouse telemetry is
//! on. Session drift is latest games vs first games of the sitting.
//! Smoothness is compared with the player's own baseline.

use iced::widget::{column, container, row, text};
use iced::{Element, Fill, Padding, Theme};
use stat_tracker::mouse::{
    BASELINE_MIN, DRIFT_MIN, MatchMouseSummary, SessionDrift, TimedSummary, baseline_count,
    baseline_from, session_drift, session_good_count, session_sparc,
};
use stat_tracker::storage::load_mouse_summary;

use crate::app::{Message, TrackerApp};
use crate::model::Game;
use crate::small_sample::not_enough;
use crate::theme::{
    self, FONT_BOLD, FONT_MEDIUM, SIZE_BODY, SIZE_LABEL, SIZE_META, TEXT, TEXT_2, TEXT_3,
};
use crate::widgets;

/// Load stored summaries for `games`, newest first.
pub(crate) fn timed_summaries(data_dir: &std::path::Path, games: &[Game]) -> Vec<TimedSummary> {
    let mut out = Vec::new();
    for game in games {
        if let Some(summary) = load_mouse_summary::<MatchMouseSummary>(data_dir, &game.session_id) {
            out.push(TimedSummary {
                session_id: game.session_id.clone(),
                played_at: game.played_at.timestamp(),
                summary,
            });
        }
    }
    out.sort_by_key(|g| std::cmp::Reverse(g.played_at));
    out
}

/// Copy for the Aim stability card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AimCopy {
    pub drift_kicker: String,
    pub drift_line: String,
    pub drift_note: String,
    pub smoothness_line: String,
}

pub(crate) fn aim_copy(
    sitting_oldest_first: &[MatchMouseSummary],
    all_newest_first: &[TimedSummary],
    tonight: bool,
) -> AimCopy {
    let drift_kicker = if tonight {
        "Session drift, tonight".into()
    } else {
        "Session drift, this session".into()
    };
    let good = session_good_count(sitting_oldest_first);
    let drift_line = match session_drift(sitting_oldest_first) {
        Some(drift) => drift_headline(&drift),
        None => not_enough(good, DRIFT_MIN),
    };
    let drift_note = if tonight {
        "Latest 3 vs first 3 tonight. Compared with your own games, not other players.".into()
    } else {
        "Latest 3 vs first 3 this session. Compared with your own games, not other players.".into()
    };
    let n = baseline_count(all_newest_first, None);
    let smoothness_line = match (
        session_sparc(sitting_oldest_first),
        baseline_from(all_newest_first, None),
    ) {
        (Some(sparc), Some(base)) => match base.sparc {
            Some(b) => format!("Smoothness (SPARC) {sparc:.2} vs {b:.2} baseline"),
            None => format!("Smoothness (SPARC) {sparc:.2}"),
        },
        (Some(sparc), None) => format!(
            "Smoothness (SPARC) {sparc:.2}. {}",
            not_enough(n, BASELINE_MIN)
        ),
        (None, Some(base)) => match base.sparc {
            Some(b) => format!("Smoothness (SPARC) missing vs {b:.2} baseline"),
            None => "Smoothness (SPARC) missing".into(),
        },
        (None, None) => format!(
            "Smoothness (SPARC) missing. {}",
            not_enough(n, BASELINE_MIN)
        ),
    };
    AimCopy {
        drift_kicker,
        drift_line,
        drift_note,
        smoothness_line,
    }
}

fn drift_headline(drift: &SessionDrift) -> String {
    let tremor = match drift.tremor_pct {
        Some(p) if p > 0 => format!("Tremor +{p}%"),
        Some(p) => format!("Tremor {p}%"),
        None => "Tremor missing".into(),
    };
    let settle = match drift.settle_ms {
        Some(ms) if ms > 0 => format!("Settle +{ms} ms"),
        Some(ms) => format!("Settle {ms} ms"),
        None => "Settle missing".into(),
    };
    format!("{tremor} · {settle}")
}

/// Sitting summaries, oldest first, good or not. Drift itself skips the
/// partial and low-sample games.
pub(crate) fn sitting_summaries(
    data_dir: &std::path::Path,
    sitting_newest_first: &[&Game],
) -> Vec<MatchMouseSummary> {
    let mut games: Vec<&Game> = sitting_newest_first.to_vec();
    games.sort_by_key(|g| g.played_at);
    games
        .into_iter()
        .filter_map(|g| load_mouse_summary::<MatchMouseSummary>(data_dir, &g.session_id))
        .collect()
}

pub(crate) fn view<'a>(app: &'a TrackerApp, settled: &[&Game]) -> Option<Element<'a, Message>> {
    if !app.saved_config.mouse_telemetry {
        return None;
    }
    let sitting = crate::overview_page::latest_session(app, settled);
    let sitting_games: Vec<&Game> = sitting
        .as_ref()
        .map(|s| {
            let ids: std::collections::HashSet<&str> =
                s.games.iter().map(|g| g.session_id.as_str()).collect();
            settled
                .iter()
                .copied()
                .filter(|g| ids.contains(g.session_id.as_str()))
                .collect()
        })
        .unwrap_or_default();
    let tonight = sitting
        .as_ref()
        .is_some_and(|s| crate::overview_main::is_tonight(s, app.clock));
    let copy = aim_copy(
        &sitting_summaries(&app.data_dir, &sitting_games),
        &timed_summaries(&app.data_dir, &app.games),
        tonight,
    );
    Some(card(copy))
}

fn card(copy: AimCopy) -> Element<'static, Message> {
    let body = column![
        row![
            widgets::label_text("Aim stability"),
            text("LOCAL")
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_2),
        ]
        .spacing(8),
        text(copy.drift_kicker)
            .size(SIZE_LABEL)
            .font(FONT_MEDIUM)
            .color(TEXT_3),
        text(copy.drift_line)
            .size(SIZE_BODY)
            .font(FONT_BOLD)
            .color(TEXT),
        text(copy.drift_note)
            .size(SIZE_LABEL)
            .font(FONT_MEDIUM)
            .color(TEXT_2),
        text(copy.smoothness_line)
            .size(SIZE_LABEL)
            .font(FONT_MEDIUM)
            .color(TEXT_2),
    ]
    .spacing(6);
    container(body)
        .padding(Padding::from([16, 18]))
        .width(Fill)
        .style(|t: &Theme| theme::surface_panel(t))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::small_sample::RATE_MIN;
    use stat_tracker::mouse::{
        FlickStats, MATCH_MOUSE_SUMMARY_SCHEMA, MouseQuality, TrackingStats, good_sample,
    };

    fn summary(
        id: &str,
        bursts: u32,
        sparc: f64,
        tremor: f64,
        settle: f64,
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
                median_primary_sparc: Some(sparc),
                median_settle_ms: Some(settle),
                ..FlickStats::default()
            },
            tracking: TrackingStats {
                lateral_tremor_ratio: Some(tremor),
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
    fn baseline_floor_matches_the_shared_small_sample_rule() {
        assert_eq!(BASELINE_MIN, RATE_MIN);
    }

    #[test]
    fn too_few_games_is_a_plain_not_enough_state() {
        let sitting = vec![summary("a", 80, -1.41, 0.04, 140.0, false)];
        let all = vec![timed("a", 1, sitting[0].clone())];
        let copy = aim_copy(&sitting, &all, true);
        assert_eq!(copy.drift_line, "Not enough games (1 of 6)");
        assert!(copy.smoothness_line.contains("Not enough games (1 of 10)"));
        assert!(!copy.drift_line.to_lowercase().contains("fatigue"));
        assert!(!copy.smoothness_line.to_lowercase().contains("accuracy"));
    }

    #[test]
    fn drift_and_smoothness_read_like_the_overview_mockup() {
        let mut sitting = Vec::new();
        for i in 0..3 {
            sitting.push(summary(&format!("f{i}"), 80, -1.41, 0.04, 110.0, false));
        }
        for i in 0..3 {
            sitting.push(summary(&format!("l{i}"), 80, -1.41, 0.0472, 142.0, false));
        }
        let mut all = Vec::new();
        for i in 0..10 {
            all.push(timed(
                &format!("b{i}"),
                i,
                summary(&format!("b{i}"), 80, -1.40, 0.05, 140.0, false),
            ));
        }
        all.sort_by_key(|g| std::cmp::Reverse(g.played_at));
        let copy = aim_copy(&sitting, &all, true);
        assert_eq!(copy.drift_kicker, "Session drift, tonight");
        assert_eq!(copy.drift_line, "Tremor +18% · Settle +32 ms");
        assert_eq!(
            copy.drift_note,
            "Latest 3 vs first 3 tonight. Compared with your own games, not other players."
        );
        assert_eq!(
            copy.smoothness_line,
            "Smoothness (SPARC) -1.41 vs -1.40 baseline"
        );
    }

    #[test]
    fn card_stays_hidden_when_telemetry_is_off() {
        let (_dir, app) = crate::fixtures::test_app();
        assert!(!app.saved_config.mouse_telemetry);
        assert!(view(&app, &[]).is_none());
    }

    #[test]
    fn good_sample_ignores_partial_games() {
        assert!(!good_sample(&summary("p", 80, -1.4, 0.04, 140.0, true)));
    }
}
