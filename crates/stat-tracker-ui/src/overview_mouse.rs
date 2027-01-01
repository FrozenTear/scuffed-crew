//! Overview Mouse stability card. Shown only when local mouse telemetry is
//! on. Tonight compares session Smoothness and Steadiness with the last 20
//! usable games. Through tonight compares the latest 3 games with the first 3.

use iced::widget::{button, column, container, row, rule, space, text};
use iced::{Alignment, Element, Fill, Padding, Theme};
use stat_tracker::mouse::{
    BASELINE_MIN, BASELINE_WINDOW, DRIFT_MIN, MatchMouseSummary, TimedSummary, Verdict, bar_place,
    baseline_before, baseline_count, baseline_count_before, baseline_from, compare,
    drift_settle_verdict, drift_settle_words, drift_steadiness_words, drift_tremor_verdict,
    good_sample, provisional, session_drift, session_good_count, session_sparc, session_tremor,
    smoothness_words, steadiness_words,
};
use stat_tracker::storage::{
    list_mouse_summary_ids, load_mouse_summary, mouse_summaries_dir_mtime,
};

use crate::app::{Message, TrackerApp};
use crate::games_mouse::TREMOR_DIGITS;
use crate::model::Game;
use crate::mouse_range::{self, local_only, progress_steps, range_bar, verdict_color};
use crate::theme::{
    self, FONT_BOLD, FONT_MEDIUM, FONT_SEMIBOLD, SIZE_BODY, SIZE_LABEL, SIZE_META, TEXT, TEXT_2,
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
    filled_at: Instant,
}

/// Recheck the directory even when its mtime did not move, so a same-tick
/// overwrite is noticed without stating every summary file.
const RECHECK: Duration = Duration::from_secs(1);

/// Summaries loaded for one Overview or Games view.
pub(crate) struct ViewSummaries {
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
        by_id: cache.by_id.clone(),
    }
}

/// Load the selected game and the last 20 good-sample games before it.
pub(crate) fn view_summaries_before(
    data_dir: &Path,
    games: &[Game],
    session_id: &str,
) -> ViewSummaries {
    let Some(selected) = games.iter().find(|g| g.session_id == session_id) else {
        return view_summaries(data_dir, games, &[session_id]);
    };
    view_summaries_before_time(
        data_dir,
        games,
        &[session_id],
        selected.played_at.timestamp(),
    )
}

/// Load `extra_ids` and the last 20 good-sample games before `before`.
pub(crate) fn view_summaries_before_time(
    data_dir: &Path,
    games: &[Game],
    extra_ids: &[&str],
    before: i64,
) -> ViewSummaries {
    let mut loaded = view_summaries(data_dir, games, extra_ids);
    let mut older: Vec<&Game> = games
        .iter()
        .filter(|g| g.played_at.timestamp() < before)
        .collect();
    older.sort_by_key(|g| std::cmp::Reverse(g.played_at));
    let mut guard = lock_cache();
    let cache = guard
        .as_mut()
        .expect("mouse summary cache is filled before use");
    let mut good = 0usize;
    for game in older {
        if good >= BASELINE_WINDOW {
            break;
        }
        ensure_loaded(cache, data_dir, &game.session_id);
        if let Some(summary) = cache.by_id.get(&game.session_id)
            && good_sample(summary)
        {
            good += 1;
        }
    }
    loaded.by_id = cache.by_id.clone();
    loaded
}

pub(crate) fn timed_from_loaded(loaded: &ViewSummaries, games: &[Game]) -> Vec<TimedSummary> {
    let mut timed: Vec<TimedSummary> = games
        .iter()
        .filter_map(|g| {
            loaded.get(&g.session_id).map(|summary| TimedSummary {
                session_id: g.session_id.clone(),
                played_at: g.played_at.timestamp(),
                summary,
            })
        })
        .collect();
    timed.sort_by_key(|g| std::cmp::Reverse(g.played_at));
    timed
}

/// One Tonight metric after the baseline floor is met.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MetricCopy {
    pub verdict: String,
    pub tone: Verdict,
    pub bar: Option<(f32, f32, f32)>,
}

/// Copy and floors for the Overview Mouse stability card.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct OverviewCopy {
    pub baseline_games: usize,
    pub learning_games: usize,
    pub session_games: usize,
    pub tonight_ready: bool,
    pub through_ready: bool,
    pub smoothness: MetricCopy,
    pub steadiness: MetricCopy,
    pub through_steadiness: String,
    pub through_steadiness_tone: Verdict,
    pub through_settle: String,
    pub through_settle_tone: Verdict,
    pub numbers: Vec<(String, String, String)>,
    pub session_label: &'static str,
    pub through_label: &'static str,
    pub legend: &'static str,
    pub compared_games: usize,
}

pub(crate) fn overview_copy(
    sitting_oldest_first: &[MatchMouseSummary],
    all_newest_first: &[TimedSummary],
    before: Option<i64>,
    tonight: bool,
) -> OverviewCopy {
    let baseline_games = match before {
        Some(at) => baseline_count_before(all_newest_first, at),
        None => baseline_count(all_newest_first, None),
    };
    let session_games = session_good_count(sitting_oldest_first);
    let learning_games = if before.is_some() {
        baseline_games + session_games
    } else {
        baseline_games
    };
    let tonight_ready = baseline_games >= BASELINE_MIN;
    let through_ready = session_games >= DRIFT_MIN;
    let base = match before {
        Some(at) => baseline_before(all_newest_first, at),
        None => baseline_from(all_newest_first, None),
    };
    let session_word = if tonight { "tonight" } else { "last session" };
    let session_label = if tonight { "Tonight" } else { "Last session" };
    let through_label = if tonight {
        "Through tonight"
    } else {
        "Through last session"
    };
    let sparc = session_sparc(sitting_oldest_first);
    let tremor = session_tremor(sitting_oldest_first);
    let smoothness = metric_copy(
        sparc,
        base.and_then(|b| b.sparc),
        provisional::SPARC_USUAL,
        true,
        "Not enough flicks",
        smoothness_words,
    );
    let steadiness = metric_copy(
        tremor,
        base.and_then(|b| b.tremor),
        provisional::TREMOR_USUAL,
        false,
        "Not enough tracking",
        steadiness_words,
    );
    let drift = session_drift(sitting_oldest_first);
    let (through_steadiness, through_steadiness_tone) = match drift.and_then(|d| d.tremor_pct) {
        Some(pct) => {
            let tone = drift_tremor_verdict(pct);
            (drift_steadiness_words(tone).to_string(), tone)
        }
        None => ("Not enough tracking".into(), Verdict::Usual),
    };
    let (through_settle, through_settle_tone) = match drift.and_then(|d| d.settle_ms) {
        Some(ms) => {
            let tone = drift_settle_verdict(ms);
            (drift_settle_words(tone).to_string(), tone)
        }
        None => ("Not enough flicks".into(), Verdict::Usual),
    };
    let mut numbers = Vec::new();
    if tonight_ready {
        numbers.push((
            format!("Smoothness {session_word} (SPARC)"),
            sparc
                .map(|v| format!("{v:.2}"))
                .unwrap_or_else(|| "missing".into()),
            base.and_then(|b| b.sparc)
                .map(|v| format!("usual {v:.2}"))
                .unwrap_or_else(|| "usual missing".into()),
        ));
        numbers.push((
            format!("Steadiness {session_word} (6 to 12 Hz tremor)"),
            tremor
                .map(|v| format!("{v:.TREMOR_DIGITS$}"))
                .unwrap_or_else(|| "missing".into()),
            base.and_then(|b| b.tremor)
                .map(|v| format!("usual {v:.TREMOR_DIGITS$}"))
                .unwrap_or_else(|| "usual missing".into()),
        ));
    }
    if through_ready {
        numbers.push((
            format!("Steadiness through {session_word}"),
            drift_tremor_number(drift.and_then(|d| d.tremor_pct)),
            format!("vs first 3 {session_word}"),
        ));
        numbers.push((
            format!("Settle time through {session_word}"),
            drift_settle_number(drift.and_then(|d| d.settle_ms)),
            format!("vs first 3 {session_word}"),
        ));
    }
    OverviewCopy {
        baseline_games,
        learning_games,
        session_games,
        tonight_ready,
        through_ready,
        smoothness,
        steadiness,
        through_steadiness,
        through_steadiness_tone,
        through_settle,
        through_settle_tone,
        numbers,
        session_label,
        through_label,
        legend: session_label,
        compared_games: base.map(|b| b.games).unwrap_or(baseline_games),
    }
}

fn compared_line(copy: &OverviewCopy) -> String {
    format!(
        "{} vs your usual from {} earlier games",
        copy.session_label, copy.compared_games
    )
}

fn learning_note(copy: &OverviewCopy) -> Option<&'static str> {
    if !copy.tonight_ready && copy.learning_games >= BASELINE_MIN {
        Some("Comparisons start next session.")
    } else if !copy.tonight_ready && !copy.through_ready {
        Some("Your usual needs 10 games before a session.")
    } else {
        None
    }
}

fn metric_copy(
    value: Option<f64>,
    usual: Option<f64>,
    delta: f64,
    higher_is_better: bool,
    missing: &'static str,
    words: fn(Verdict) -> &'static str,
) -> MetricCopy {
    match (value, usual) {
        (Some(v), Some(u)) => {
            let tone = compare(v, u, delta, higher_is_better);
            let place = bar_place(v, u, delta, higher_is_better);
            MetricCopy {
                verdict: words(tone).into(),
                tone,
                bar: Some((place.point, place.band_lo, place.band_hi)),
            }
        }
        _ => MetricCopy {
            verdict: missing.into(),
            tone: Verdict::Usual,
            bar: None,
        },
    }
}

fn drift_tremor_number(pct: Option<i32>) -> String {
    match pct {
        Some(p) if p > 0 => format!("{p}% more tremor"),
        Some(p) if p < 0 => format!("{}% less tremor", p.abs()),
        Some(_) => "same tremor".into(),
        None => "missing".into(),
    }
}

fn drift_settle_number(ms: Option<i32>) -> String {
    match ms {
        Some(v) if v > 0 => format!("{v} ms slower"),
        Some(v) if v < 0 => format!("{} ms faster", v.abs()),
        Some(_) => "same settle time".into(),
        None => "missing".into(),
    }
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
    let before = sitting_games.iter().map(|g| g.played_at.timestamp()).min();
    let loaded = match before {
        Some(at) => view_summaries_before_time(&app.data_dir, &app.games, &extra, at),
        None => view_summaries(&app.data_dir, &app.games, &extra),
    };
    let timed = timed_from_loaded(&loaded, &app.games);
    let copy = overview_copy(
        &sitting_summaries(&loaded, &sitting_games),
        &timed,
        before,
        tonight,
    );
    Some(card(copy, app.overview_page.mouse_numbers_open))
}

fn card(copy: OverviewCopy, numbers_open: bool) -> Element<'static, Message> {
    let mut body = column![
        row![widgets::label_text("Mouse stability"), local_only()]
            .spacing(8)
            .align_y(Alignment::Center)
    ]
    .spacing(8);

    if copy.tonight_ready {
        body = body.push(tonight_section(&copy));
    } else {
        body = body.push(learn_block(
            format!(
                "Learning your usual: {} of {} games",
                copy.learning_games.min(BASELINE_MIN),
                BASELINE_MIN
            ),
            copy.learning_games,
            BASELINE_MIN,
        ));
    }

    if copy.tonight_ready || copy.through_ready {
        body = body.push(rule::horizontal(1));
    }

    if copy.through_ready {
        body = body.push(through_section(&copy));
    } else {
        body = body.push(learn_block(
            format!(
                "{}: {} of {} games",
                copy.through_label,
                copy.session_games.min(DRIFT_MIN),
                DRIFT_MIN
            ),
            copy.session_games,
            DRIFT_MIN,
        ));
    }

    if let Some(note) = learning_note(&copy) {
        body = body.push(text(note).size(SIZE_LABEL).font(FONT_MEDIUM).color(TEXT_2));
    }

    if copy.tonight_ready || copy.through_ready {
        let label = if numbers_open {
            "Hide numbers"
        } else {
            "Show numbers"
        };
        body = body.push(
            button(text(label).size(SIZE_META).font(FONT_SEMIBOLD).color(TEXT))
                .padding(Padding::from([6, 12]))
                .style(theme::ghost_btn())
                .on_press(Message::OverviewPage(
                    crate::overview_page::Msg::ToggleMouseNumbers,
                )),
        );
        if numbers_open {
            body = body.push(numbers_table(&copy.numbers));
        }
    }

    container(body)
        .padding(Padding::from([16, 18]))
        .width(Fill)
        .style(|t: &Theme| theme::surface_panel(t))
        .into()
}

fn learn_block(title: String, done: usize, total: usize) -> Element<'static, Message> {
    column![
        text(title).size(SIZE_BODY).font(FONT_BOLD).color(TEXT),
        progress_steps(done, total),
    ]
    .spacing(8)
    .into()
}

fn tonight_section(copy: &OverviewCopy) -> Element<'static, Message> {
    column![
        text(copy.session_label)
            .size(SIZE_BODY)
            .font(FONT_BOLD)
            .color(TEXT),
        text(compared_line(copy))
            .size(SIZE_LABEL)
            .font(FONT_MEDIUM)
            .color(TEXT_2),
        metric_block("Smoothness", &copy.smoothness, "Less smooth", "Smoother"),
        metric_block("Steadiness", &copy.steadiness, "Less steady", "Steadier"),
        mouse_range::legend(copy.legend),
    ]
    .spacing(8)
    .into()
}

fn metric_block(
    name: &'static str,
    metric: &MetricCopy,
    left: &'static str,
    right: &'static str,
) -> Element<'static, Message> {
    let mut col = column![
        row![
            text(name)
                .size(SIZE_LABEL)
                .font(FONT_SEMIBOLD)
                .color(TEXT_2),
            space().width(Fill),
            text(metric.verdict.clone())
                .size(SIZE_BODY)
                .font(FONT_BOLD)
                .color(verdict_color(metric.tone)),
        ]
        .align_y(Alignment::Center)
    ]
    .spacing(4);
    if let Some((point, lo, hi)) = metric.bar {
        col = col.push(range_bar(point, lo, hi, verdict_color(metric.tone)));
        col = col.push(mouse_range::bar_ends(left, right));
    }
    col.into()
}

fn through_section(copy: &OverviewCopy) -> Element<'static, Message> {
    column![
        text(copy.through_label)
            .size(SIZE_BODY)
            .font(FONT_BOLD)
            .color(TEXT),
        text("Latest 3 games vs first 3")
            .size(SIZE_LABEL)
            .font(FONT_MEDIUM)
            .color(TEXT_2),
        through_row(
            "Steadiness",
            &copy.through_steadiness,
            copy.through_steadiness_tone
        ),
        through_row(
            "Settle time",
            &copy.through_settle,
            copy.through_settle_tone
        ),
    ]
    .spacing(6)
    .into()
}

fn through_row(name: &'static str, verdict: &str, tone: Verdict) -> Element<'static, Message> {
    row![
        text(name).size(SIZE_BODY).font(FONT_SEMIBOLD).color(TEXT),
        space().width(Fill),
        text(verdict.to_string())
            .size(SIZE_BODY)
            .font(FONT_BOLD)
            .color(verdict_color(tone)),
    ]
    .into()
}

fn numbers_table(rows: &[(String, String, String)]) -> Element<'static, Message> {
    let mut col = column![].spacing(8);
    for (label, value, usual) in rows {
        col = col.push(
            row![
                text(label.clone())
                    .size(SIZE_META)
                    .font(FONT_SEMIBOLD)
                    .color(TEXT),
                space().width(Fill),
                column![
                    text(value.clone())
                        .size(SIZE_BODY)
                        .font(FONT_BOLD)
                        .color(TEXT),
                    text(usual.clone())
                        .size(SIZE_META)
                        .font(FONT_MEDIUM)
                        .color(TEXT_2),
                ]
                .align_x(Alignment::End),
            ]
            .align_y(Alignment::Center),
        );
    }
    col.into()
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
    fn too_few_games_shows_both_progress_floors() {
        let sitting = vec![summary("a", 80, -1.41, 0.04, 140.0, false)];
        let all = vec![timed("a", 1, sitting[0].clone())];
        let copy = overview_copy(&sitting, &all, Some(1), true);
        assert!(!copy.tonight_ready);
        assert!(!copy.through_ready);
        assert_eq!(copy.baseline_games, 0);
        assert_eq!(copy.learning_games, 1);
        assert_eq!(copy.session_games, 1);
        assert!(copy.numbers.is_empty());
        assert_eq!(
            learning_note(&copy),
            Some("Your usual needs 10 games before a session.")
        );
    }

    #[test]
    fn overview_floors_switch_on_their_own() {
        let mut sitting = Vec::new();
        for i in 0..6 {
            sitting.push(summary(&format!("s{i}"), 80, -1.41, 0.05, 140.0, false));
        }
        let few: Vec<_> = sitting
            .iter()
            .enumerate()
            .map(|(i, s)| timed(&s.session_id, i as i64, s.clone()))
            .collect();
        let through_only = overview_copy(&sitting, &few, Some(0), true);
        assert!(!through_only.tonight_ready);
        assert!(through_only.through_ready);

        let mut all = Vec::new();
        for i in 0..10 {
            all.push(timed(
                &format!("b{i}"),
                i,
                summary(&format!("b{i}"), 80, -1.40, 0.05, 140.0, false),
            ));
        }
        all.sort_by_key(|g| std::cmp::Reverse(g.played_at));
        let tonight_only = overview_copy(&sitting[..4], &all, Some(10), true);
        assert!(tonight_only.tonight_ready);
        assert!(!tonight_only.through_ready);
    }

    #[test]
    fn tonight_and_through_tonight_read_like_the_overview_mockup() {
        let mut sitting = Vec::new();
        for i in 0..3 {
            sitting.push(summary(&format!("f{i}"), 80, -1.41, 0.055, 110.0, false));
        }
        for i in 0..3 {
            sitting.push(summary(&format!("l{i}"), 80, -1.41, 0.0649, 142.0, false));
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
        let copy = overview_copy(&sitting, &all, Some(10), true);
        assert!(copy.tonight_ready);
        assert!(copy.through_ready);
        assert_eq!(copy.session_label, "Tonight");
        assert_eq!(copy.through_label, "Through tonight");
        assert_eq!(copy.legend, "Tonight");
        assert_eq!(copy.compared_games, 10);
        assert_eq!(
            compared_line(&copy),
            "Tonight vs your usual from 10 earlier games"
        );
        assert_eq!(copy.smoothness.verdict, "About usual");
        assert_eq!(copy.steadiness.verdict, "Less steady than usual");
        assert_eq!(copy.through_steadiness, "Less steady");
        assert_eq!(copy.through_settle, "Slower");
        assert_eq!(session_tremor(&sitting), Some(0.05995));
        assert_eq!(copy.numbers[0].0, "Smoothness tonight (SPARC)");
        assert_eq!(copy.numbers[0].1, "-1.41");
        assert_eq!(copy.numbers[0].2, "usual -1.40");
        assert_eq!(copy.numbers[2].0, "Steadiness through tonight");
        assert_eq!(copy.numbers[2].1, "18% more tremor");
        assert_eq!(copy.numbers[2].2, "vs first 3 tonight");
        assert_eq!(copy.numbers[3].1, "32 ms slower");
        for line in [
            copy.smoothness.verdict.as_str(),
            copy.steadiness.verdict.as_str(),
            copy.through_steadiness.as_str(),
            copy.through_settle.as_str(),
        ] {
            let lower = line.to_ascii_lowercase();
            assert!(!lower.contains("fatigue"));
            assert!(!lower.contains("accuracy"));
            assert!(!lower.contains("overshoot"));
        }
    }

    #[test]
    fn the_numbers_show_the_tremor_difference_behind_the_verdict() {
        let sitting = [summary("now", 80, -1.40, 0.0549, 140.0, false)];
        let all: Vec<_> = (0..10)
            .rev()
            .map(|i| {
                let id = format!("b{i}");
                timed(&id, i, summary(&id, 80, -1.40, 0.0451, 140.0, false))
            })
            .collect();
        let copy = overview_copy(&sitting, &all, Some(10), true);
        assert_eq!(copy.steadiness.verdict, "Less steady than usual");
        assert_eq!(copy.numbers[1].1, "0.055");
        assert_eq!(copy.numbers[1].2, "usual 0.045");
    }

    #[test]
    fn learning_counts_the_current_session_and_waits_for_the_next() {
        let mut sitting = Vec::new();
        let mut all = Vec::new();
        for i in 0..4 {
            let s = summary(&format!("b{i}"), 80, -1.40, 0.05, 140.0, false);
            all.push(timed(&format!("b{i}"), i, s));
        }
        for i in 0..6 {
            let s = summary(&format!("t{i}"), 80, -1.41, 0.05, 140.0, false);
            sitting.push(s.clone());
            all.push(timed(&format!("t{i}"), 20 + i, s));
        }
        all.sort_by_key(|g| std::cmp::Reverse(g.played_at));
        let copy = overview_copy(&sitting, &all, Some(20), true);
        assert!(!copy.tonight_ready);
        assert_eq!(copy.baseline_games, 4);
        assert_eq!(copy.learning_games, 10);
        assert_eq!(copy.session_games, 6);
        assert_eq!(
            learning_note(&copy),
            Some("Comparisons start next session.")
        );

        let first: Vec<_> = sitting.clone();
        let first_only: Vec<_> = first
            .iter()
            .enumerate()
            .map(|(i, s)| timed(&s.session_id, 20 + i as i64, s.clone()))
            .collect();
        let first_copy = overview_copy(&first, &first_only, Some(20), true);
        assert_eq!(first_copy.baseline_games, 0);
        assert_eq!(first_copy.learning_games, 6);
    }

    #[test]
    fn last_session_copy_uses_last_session_labels() {
        let mut sitting = Vec::new();
        for i in 0..6 {
            sitting.push(summary(&format!("s{i}"), 80, -1.41, 0.05, 140.0, false));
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
        let copy = overview_copy(&sitting, &all, Some(10), false);
        assert_eq!(copy.session_label, "Last session");
        assert_eq!(copy.through_label, "Through last session");
        assert_eq!(copy.legend, "Last session");
        assert_eq!(
            compared_line(&copy),
            "Last session vs your usual from 10 earlier games"
        );
        assert_eq!(copy.numbers[0].0, "Smoothness last session (SPARC)");
        assert_eq!(
            copy.numbers[1].0,
            "Steadiness last session (6 to 12 Hz tremor)"
        );
        assert_eq!(copy.numbers[2].0, "Steadiness through last session");
        assert_eq!(copy.numbers[2].2, "vs first 3 last session");
        assert_eq!(copy.numbers[3].0, "Settle time through last session");
        assert!(!copy.session_label.contains("Tonight"));
        assert!(!copy.through_label.contains("tonight"));
    }

    #[test]
    fn compared_line_uses_the_games_in_the_baseline() {
        let sitting = vec![summary("now", 80, -1.41, 0.05, 140.0, false)];
        let mut all = Vec::new();
        for i in 0..25 {
            all.push(timed(
                &format!("b{i}"),
                i,
                summary(&format!("b{i}"), 80, -1.40, 0.05, 140.0, false),
            ));
        }
        all.push(timed("now", 25, sitting[0].clone()));
        all.sort_by_key(|g| std::cmp::Reverse(g.played_at));
        let copy = overview_copy(&sitting, &all, Some(25), true);
        assert!(copy.tonight_ready);
        assert_eq!(copy.compared_games, 20);
        assert_eq!(
            compared_line(&copy),
            "Tonight vs your usual from 20 earlier games"
        );
        assert!(!compared_line(&copy).contains('\u{2014}'));
        assert_eq!(learning_note(&copy), None);
    }

    #[test]
    fn overview_baseline_leaves_the_latest_session_out() {
        let mut sitting = Vec::new();
        let mut all = Vec::new();
        for i in 0..10 {
            let s = summary(&format!("b{i}"), 80, -1.40, 0.05, 140.0, false);
            all.push(timed(&format!("b{i}"), i, s));
        }
        for i in 0..12 {
            let s = summary(&format!("t{i}"), 80, -9.0, 0.90, 900.0, false);
            sitting.push(s.clone());
            all.push(timed(&format!("t{i}"), 20 + i, s));
        }
        all.sort_by_key(|g| std::cmp::Reverse(g.played_at));
        let copy = overview_copy(&sitting, &all, Some(20), true);
        assert!(copy.tonight_ready);
        assert_eq!(copy.baseline_games, 10);
        assert_eq!(copy.compared_games, 10);
        assert_eq!(
            compared_line(&copy),
            "Tonight vs your usual from 10 earlier games"
        );
        assert_eq!(copy.numbers[0].2, "usual -1.40");
        assert_eq!(copy.smoothness.verdict, "Less smooth than usual");
        let latest = overview_copy(&sitting, &all, None, true);
        assert_ne!(latest.numbers[0].2, "usual -1.40");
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
        let timed = timed_from_loaded(&loaded, &games);
        assert_eq!(timed.len(), LOAD_GOOD);
        assert_eq!(timed[0].session_id, "g24");
        assert!(loaded.get("missing").is_none());
        let again = view_summaries(dir.path(), &games, &["missing"]);
        assert_eq!(timed_from_loaded(&again, &games).len(), timed.len());
        assert!(again.get("missing").is_none());
        let s = summary("g24", 80, -1.11, 0.05, 140.0, false);
        stat_tracker::storage::save_mouse_summary(dir.path(), "g24", &s).unwrap();
        std::thread::sleep(RECHECK + Duration::from_millis(20));
        let refreshed = view_summaries(dir.path(), &games, &[]);
        assert_eq!(
            timed_from_loaded(&refreshed, &games)[0]
                .summary
                .flick
                .median_primary_sparc,
            Some(-1.11)
        );
    }

    #[test]
    fn newly_saved_summary_is_visible_on_the_next_load() {
        let dir = tempfile::tempdir().expect("tempdir");
        let games = vec![game_row("live", 3_000)];
        let first = view_summaries(dir.path(), &games, &["live"]);
        assert!(first.get("live").is_none());
        let before = view_summaries_before(dir.path(), &games, "live");
        assert!(before.get("live").is_none());
        let s = summary("live", 80, -1.22, 0.05, 140.0, false);
        stat_tracker::storage::save_mouse_summary(dir.path(), "live", &s).unwrap();
        let overview = view_summaries(dir.path(), &games, &["live"]);
        assert_eq!(
            overview
                .get("live")
                .expect("Overview must pick up a summary saved after the last load")
                .flick
                .median_primary_sparc,
            Some(-1.22)
        );
        let games_view = view_summaries_before(dir.path(), &games, "live");
        assert_eq!(
            games_view
                .get("live")
                .expect("Games must pick up a summary saved after the last load")
                .flick
                .median_primary_sparc,
            Some(-1.22)
        );
    }

    #[test]
    fn overview_loads_usable_games_before_the_latest_session() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut games = Vec::new();
        for i in 0..10 {
            let id = format!("old{i}");
            games.push(game_row(&id, 1_000 + i));
            let s = summary(&id, 80, -1.40, 0.05, 140.0, false);
            stat_tracker::storage::save_mouse_summary(dir.path(), &id, &s).unwrap();
        }
        let mut extra = Vec::new();
        for i in 0..22 {
            let id = format!("tonight{i}");
            games.push(game_row(&id, 2_000 + i));
            extra.push(id.clone());
            let s = summary(&id, 80, -9.0, 0.90, 900.0, false);
            stat_tracker::storage::save_mouse_summary(dir.path(), &id, &s).unwrap();
        }
        let extra_ids: Vec<&str> = extra.iter().map(String::as_str).collect();
        let loaded = view_summaries_before_time(dir.path(), &games, &extra_ids, 2_000);
        assert!(loaded.get("old0").is_some());
        assert!(loaded.get("old9").is_some());
        let timed = timed_from_loaded(&loaded, &games);
        let base = baseline_before(&timed, 2_000).expect("baseline before tonight");
        assert_eq!(base.sparc, Some(-1.40));
        assert_eq!(baseline_count_before(&timed, 2_000), 10);
    }
}
