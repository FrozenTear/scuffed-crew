//! Overview Aim stability card. Shown only when local mouse telemetry is
//! on. Session drift is latest games vs first games of the sitting.
//! Smoothness is compared with the player's own baseline.

use iced::widget::{column, container, row, text};
use iced::{Element, Fill, Padding, Theme};
use stat_tracker::mouse::{
    BASELINE_MIN, BASELINE_WINDOW, DRIFT_MIN, MatchMouseSummary, SessionDrift, TimedSummary,
    baseline_count, baseline_from, good_sample, session_drift, session_good_count, session_sparc,
};
use stat_tracker::storage::{
    list_mouse_summary_ids, load_mouse_summary, mouse_summaries_dir_mtime,
};

use crate::app::{Message, TrackerApp};
use crate::model::Game;
use crate::small_sample::not_enough;
use crate::theme::{
    self, FONT_BOLD, FONT_MEDIUM, SIZE_BODY, SIZE_LABEL, SIZE_META, TEXT, TEXT_2, TEXT_3,
};
use crate::widgets;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

/// One extra good-sample game so a Games row can skip the current match
/// and still fill the last-20 window.
const LOAD_GOOD: usize = BASELINE_WINDOW + 1;

struct SummaryCache {
    data_dir: PathBuf,
    dir_mtime: Option<SystemTime>,
    games_key: Vec<(String, i64)>,
    present: HashSet<String>,
    missing: HashSet<String>,
    by_id: HashMap<String, MatchMouseSummary>,
    timed_newest_first: Vec<TimedSummary>,
    filled_at: Instant,
}

/// Recheck the directory even when its mtime did not move, so a same-tick
/// overwrite is noticed without stating every summary file.
const RECHECK: Duration = Duration::from_secs(1);

/// Summaries loaded for one Overview or Games view.
pub(crate) struct ViewSummaries {
    pub timed_newest_first: Vec<TimedSummary>,
    by_id: HashMap<String, MatchMouseSummary>,
}

impl ViewSummaries {
    pub(crate) fn get(&self, session_id: &str) -> Option<MatchMouseSummary> {
        self.by_id.get(session_id).cloned()
    }
}

static CACHE: Mutex<Option<SummaryCache>> = Mutex::new(None);

fn lock_cache() -> std::sync::MutexGuard<'static, Option<SummaryCache>> {
    CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn games_key(games: &[Game]) -> Vec<(String, i64)> {
    let mut key: Vec<(String, i64)> = games
        .iter()
        .map(|g| (g.session_id.clone(), g.played_at.timestamp()))
        .collect();
    key.sort();
    key
}

fn cache_fresh(
    cache: &SummaryCache,
    data_dir: &Path,
    games: &[Game],
    dir_mtime: Option<SystemTime>,
) -> bool {
    cache.data_dir == data_dir
        && cache.games_key == games_key(games)
        && cache.dir_mtime == dir_mtime
        && cache.filled_at.elapsed() < RECHECK
}

fn fill_cache(data_dir: &Path, games: &[Game], dir_mtime: Option<SystemTime>) -> SummaryCache {
    let present: HashSet<String> = list_mouse_summary_ids(data_dir).into_iter().collect();
    let mut ordered: Vec<&Game> = games.iter().collect();
    ordered.sort_by_key(|g| std::cmp::Reverse(g.played_at));
    let mut by_id = HashMap::new();
    let mut missing = HashSet::new();
    let mut timed_newest_first = Vec::new();
    let mut good = 0usize;
    for game in ordered {
        if good >= LOAD_GOOD {
            break;
        }
        if !present.contains(&game.session_id) {
            continue;
        }
        match load_mouse_summary::<MatchMouseSummary>(data_dir, &game.session_id) {
            Some(summary) => {
                if good_sample(&summary) {
                    good += 1;
                }
                timed_newest_first.push(TimedSummary {
                    session_id: game.session_id.clone(),
                    played_at: game.played_at.timestamp(),
                    summary: summary.clone(),
                });
                by_id.insert(game.session_id.clone(), summary);
            }
            None => {
                missing.insert(game.session_id.clone());
            }
        }
    }
    SummaryCache {
        data_dir: data_dir.to_path_buf(),
        dir_mtime,
        games_key: games_key(games),
        present,
        missing,
        by_id,
        timed_newest_first,
        filled_at: Instant::now(),
    }
}

fn ensure_loaded(cache: &mut SummaryCache, data_dir: &Path, session_id: &str) {
    if cache.by_id.contains_key(session_id) || cache.missing.contains(session_id) {
        return;
    }
    if !cache.present.contains(session_id) {
        cache.missing.insert(session_id.to_string());
        return;
    }
    match load_mouse_summary::<MatchMouseSummary>(data_dir, session_id) {
        Some(summary) => {
            cache.by_id.insert(session_id.to_string(), summary);
        }
        None => {
            cache.missing.insert(session_id.to_string());
        }
    }
}

/// Take the cache once for this view. Freshness is one directory stat.
pub(crate) fn view_summaries(data_dir: &Path, games: &[Game], extra_ids: &[&str]) -> ViewSummaries {
    let dir_mtime = mouse_summaries_dir_mtime(data_dir);
    let mut guard = lock_cache();
    let stale = guard
        .as_ref()
        .is_none_or(|cache| !cache_fresh(cache, data_dir, games, dir_mtime));
    if stale {
        *guard = Some(fill_cache(data_dir, games, dir_mtime));
    }
    let cache = guard
        .as_mut()
        .expect("mouse summary cache is filled before use");
    for id in extra_ids {
        ensure_loaded(cache, data_dir, id);
    }
    ViewSummaries {
        timed_newest_first: cache.timed_newest_first.clone(),
        by_id: cache.by_id.clone(),
    }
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
    loaded: &ViewSummaries,
    sitting_newest_first: &[&Game],
) -> Vec<MatchMouseSummary> {
    let mut games: Vec<&Game> = sitting_newest_first.to_vec();
    games.sort_by_key(|g| g.played_at);
    games
        .into_iter()
        .filter_map(|g| loaded.get(&g.session_id))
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
    let extra: Vec<&str> = sitting_games
        .iter()
        .map(|g| g.session_id.as_str())
        .collect();
    let loaded = view_summaries(&app.data_dir, &app.games, &extra);
    let copy = aim_copy(
        &sitting_summaries(&loaded, &sitting_games),
        &loaded.timed_newest_first,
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

    fn game_row(id: &str, at: i64) -> Game {
        let mut games = crate::snapshot::games_from_snapshot(&crate::fixtures::snapshot(
            crate::cli::FixtureKind::Sample,
        ));
        let mut g = games.remove(0);
        g.session_id = id.into();
        g.played_at = chrono::DateTime::from_timestamp(at, 0).expect("timestamp");
        g
    }

    #[test]
    fn timed_summaries_reads_the_directory_and_stops_at_the_window() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut games = Vec::new();
        for i in 0..25 {
            let id = format!("g{i}");
            games.push(game_row(&id, 1_000 + i));
            let s = summary(&id, 80, -1.40, 0.05, 140.0, false);
            stat_tracker::storage::save_mouse_summary(dir.path(), &id, &s).unwrap();
        }
        // A history game with no summary file must not be opened.
        games.push(game_row("missing", 2_000));
        let loaded = view_summaries(dir.path(), &games, &[]);
        assert_eq!(loaded.timed_newest_first.len(), LOAD_GOOD);
        assert_eq!(loaded.timed_newest_first[0].session_id, "g24");
        assert!(loaded.get("missing").is_none());
        let again = view_summaries(dir.path(), &games, &["missing"]);
        assert_eq!(
            again.timed_newest_first.len(),
            loaded.timed_newest_first.len()
        );
        assert!(again.get("missing").is_none());
        let s = summary("g24", 80, -1.11, 0.05, 140.0, false);
        stat_tracker::storage::save_mouse_summary(dir.path(), "g24", &s).unwrap();
        std::thread::sleep(RECHECK + Duration::from_millis(20));
        let refreshed = view_summaries(dir.path(), &games, &[]);
        assert_eq!(
            refreshed.timed_newest_first[0]
                .summary
                .flick
                .median_primary_sparc,
            Some(-1.11)
        );
    }
}
