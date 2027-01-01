//! Mouse movement readout on the opened Games row.
//!
//! Shown only when a stored summary exists. Compared with the player's
//! own last 20 usable games before this one. Nothing on the Companion overlay.

use iced::widget::{button, column, container, responsive, row, rule, space, text};
use iced::{Alignment, Element, Fill, Length, Padding, Theme};
use stat_tracker::mouse::{
    BASELINE_MIN, LOW_BURSTS, MatchMouseSummary, TimedSummary, Verdict, bar_place, baseline_count,
    baseline_from, compare, correction_share, corrections_words, good_sample, provisional,
    smoothness_words, steadiness_words,
};
use stat_tracker::storage;

use crate::app::{Message, TrackerApp};
use crate::mouse_range::{self, local_only, progress_steps, range_bar, verdict_color};
use crate::overview_mouse::view_summaries_before;
use crate::theme::{
    self, FONT_BOLD, FONT_MEDIUM, FONT_SEMIBOLD, SIZE_BODY, SIZE_LABEL, SIZE_META, SIZE_TITLE,
    TEXT, TEXT_2,
};

/// Below this panel width the three metric cards stack. The window minimum
/// is 720 px, and the open panel is narrower than that, so the cards stack
/// before the bars and labels collide.
const STACK_BELOW: f32 = 760.0;

/// The tremor verdict turns on a difference of 0.005, which two digits hide.
pub(crate) const TREMOR_DIGITS: usize = 3;

pub(crate) fn view(app: &TrackerApp, session_id: &str) -> Option<Element<'static, Message>> {
    let loaded = view_summaries_before(&app.data_dir, &app.games, session_id);
    let summary: MatchMouseSummary = loaded.get(session_id)?;
    let timed = timed_from_games(&loaded, &app.games);
    let baseline = baseline_from(&timed, Some(session_id));
    let n = baseline_count(&timed, Some(session_id));
    Some(panel(
        &summary,
        storage::load_mouse_status(&app.data_dir).as_ref(),
        baseline.as_ref(),
        n,
        app.games_tab.mouse_numbers_open,
    ))
}

fn timed_from_games(
    loaded: &crate::overview_mouse::ViewSummaries,
    games: &[crate::model::Game],
) -> Vec<TimedSummary> {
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

/// Copy for one Games metric card.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CardCopy {
    pub name: &'static str,
    pub verdict: String,
    pub tone: Verdict,
    pub secondary: String,
    pub bar: Option<(f32, f32, f32)>,
    pub left: &'static str,
    pub right: &'static str,
}

pub(crate) fn cards_copy(
    summary: &MatchMouseSummary,
    baseline: Option<&stat_tracker::mouse::MouseBaseline>,
) -> [CardCopy; 3] {
    let sparc = summary.flick.median_primary_sparc;
    let tremor = summary.tracking.lateral_tremor_ratio;
    let corrections = correction_share(summary);
    [
        metric_card(
            CardSpec {
                name: "Smoothness",
                secondary: "How even your flicks are",
                missing: "Not enough flicks",
                left: "Less smooth",
                right: "Smoother",
                words: smoothness_words,
            },
            sparc,
            baseline.and_then(|b| b.sparc),
            provisional::SPARC_USUAL,
            true,
        ),
        metric_card(
            CardSpec {
                name: "Steadiness",
                secondary: "How steady your tracking is",
                missing: "Not enough tracking",
                left: "Less steady",
                right: "Steadier",
                words: steadiness_words,
            },
            tremor,
            baseline.and_then(|b| b.tremor),
            provisional::TREMOR_USUAL,
            false,
        ),
        metric_card(
            CardSpec {
                name: "Corrections",
                secondary: &correction_secondary(corrections),
                missing: "Not enough flicks",
                left: "More",
                right: "Fewer",
                words: corrections_words,
            },
            corrections,
            baseline.and_then(|b| b.corrections),
            provisional::CORRECTION_USUAL,
            false,
        ),
    ]
}

struct CardSpec<'a> {
    name: &'static str,
    secondary: &'a str,
    missing: &'static str,
    left: &'static str,
    right: &'static str,
    words: fn(Verdict) -> &'static str,
}

fn metric_card(
    spec: CardSpec<'_>,
    value: Option<f64>,
    usual: Option<f64>,
    delta: f64,
    higher_is_better: bool,
) -> CardCopy {
    let CardSpec {
        name,
        secondary,
        missing,
        left,
        right,
        words,
    } = spec;
    match (value, usual) {
        (Some(v), Some(u)) => {
            let tone = compare(v, u, delta, higher_is_better);
            let place = bar_place(v, u, delta, higher_is_better);
            CardCopy {
                name,
                verdict: words(tone).into(),
                tone,
                secondary: secondary.into(),
                bar: Some((place.point, place.band_lo, place.band_hi)),
                left,
                right,
            }
        }
        (Some(_), None) => CardCopy {
            name,
            verdict: missing.into(),
            tone: Verdict::Usual,
            secondary: secondary.into(),
            bar: None,
            left,
            right,
        },
        _ => CardCopy {
            name,
            verdict: missing.into(),
            tone: Verdict::Usual,
            secondary: secondary.into(),
            bar: None,
            left,
            right,
        },
    }
}

fn correction_secondary(share: Option<f64>) -> String {
    match share {
        Some(v) => format!("{}% of flicks had a correction", (v * 100.0).round() as u32),
        None => "How often a flick needed a correction".into(),
    }
}

/// Learning progress counts earlier good-sample games, plus this game when
/// it is a good sample. Comparisons still wait for 10 earlier games.
fn learning_games(earlier: usize, current: &MatchMouseSummary) -> usize {
    earlier.saturating_add(usize::from(good_sample(current)))
}

fn learning_title(learned: usize) -> String {
    format!(
        "Learning your usual: {} of {BASELINE_MIN} games",
        learned.min(BASELINE_MIN)
    )
}

fn learning_footer(learned: usize) -> &'static str {
    if learned >= BASELINE_MIN {
        "Your usual is ready. Comparisons start with your next game."
    } else {
        "Once you have 10 games, each new game is compared with your usual."
    }
}

fn compared_line(games: usize) -> String {
    format!("This game vs your usual from {games} earlier games")
}

fn panel(
    summary: &MatchMouseSummary,
    status: Option<&storage::MouseStatus>,
    baseline: Option<&stat_tracker::mouse::MouseBaseline>,
    baseline_games: usize,
    numbers_open: bool,
) -> Element<'static, Message> {
    let bursts = summary.flick.count + summary.tracking.segments;
    let mut body = column![
        row![
            text("Mouse stability")
                .size(SIZE_TITLE)
                .font(FONT_BOLD)
                .color(TEXT),
            local_only(),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(8);

    if let Some(status) = status
        && matches!(
            status.state.as_str(),
            "needs_permission" | "no_mouse" | "error"
        )
        && let Some(message) = &status.message
    {
        body = body.push(
            text(message.clone())
                .size(SIZE_LABEL)
                .font(FONT_MEDIUM)
                .color(TEXT_2),
        );
    }

    if bursts < LOW_BURSTS {
        body = body.push(
            text("Low sample")
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_2),
        );
        body = body.push(
            text(format!(
                "{} focused · {bursts} bursts. Too few active aim bursts for stable metrics.",
                format_play(summary.captured_ms)
            ))
            .size(SIZE_LABEL)
            .font(FONT_MEDIUM)
            .color(TEXT_2),
        );
    } else if baseline_games < BASELINE_MIN {
        let learned = learning_games(baseline_games, summary);
        body = body.push(
            text(learning_title(learned))
                .size(SIZE_BODY)
                .font(FONT_BOLD)
                .color(TEXT),
        );
        body = body.push(progress_steps(learned, BASELINE_MIN));
        body = body.push(
            text(learning_footer(learned))
                .size(SIZE_LABEL)
                .font(FONT_MEDIUM)
                .color(TEXT_2),
        );
    } else {
        let used = baseline.map(|b| b.games).unwrap_or(baseline_games);
        body = body.push(
            text(compared_line(used))
                .size(SIZE_LABEL)
                .font(FONT_MEDIUM)
                .color(TEXT_2),
        );
        body = body.push(mouse_range::legend("This game"));
        let cards = cards_copy(summary, baseline);
        body = body.push(metric_cards(cards));
        let play = format!("Based on {} of play", format_play(summary.captured_ms));
        let label = if numbers_open {
            "Hide numbers"
        } else {
            "Show numbers"
        };
        body = body.push(
            row![
                text(play).size(SIZE_META).font(FONT_MEDIUM).color(TEXT_2),
                space().width(Fill),
                button(text(label).size(SIZE_META).font(FONT_SEMIBOLD).color(TEXT))
                    .padding(Padding::from([6, 12]))
                    .style(theme::ghost_btn())
                    .on_press(Message::Games(crate::games_table::Msg::ToggleMouseNumbers)),
            ]
            .align_y(Alignment::Center),
        );
        if numbers_open {
            body = body.push(numbers_table(summary, baseline));
        }
    }

    if summary.quality.partial {
        body = body.push(
            text("This match is partial.")
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_2),
        );
    }

    body = body.push(rule::horizontal(1));
    body = body.push(
        text("Shown after the match only. Never on the Companion overlay, never uploaded.")
            .size(SIZE_META)
            .font(FONT_MEDIUM)
            .color(TEXT_2),
    );

    container(body).width(Fill).into()
}

fn metric_cards(cards: [CardCopy; 3]) -> Element<'static, Message> {
    responsive(move |size| {
        if size.width < STACK_BELOW {
            let mut col = column![].spacing(10).width(Fill);
            for card in &cards {
                col = col.push(metric_card_view(card));
            }
            col.into()
        } else {
            let mut r = row![].spacing(10).width(Fill);
            for card in &cards {
                r = r.push(container(metric_card_view(card)).width(Fill));
            }
            r.into()
        }
    })
    .width(Fill)
    .height(Length::Shrink)
    .into()
}

fn metric_card_view(card: &CardCopy) -> Element<'static, Message> {
    let mut col = column![
        text(card.name)
            .size(SIZE_LABEL)
            .font(FONT_SEMIBOLD)
            .color(TEXT_2),
        text(card.verdict.clone())
            .size(SIZE_TITLE)
            .font(FONT_BOLD)
            .color(verdict_color(card.tone)),
        text(card.secondary.clone())
            .size(SIZE_META)
            .font(FONT_MEDIUM)
            .color(TEXT_2),
    ]
    .spacing(6);
    if let Some((point, lo, hi)) = card.bar {
        col = col.push(range_bar(point, lo, hi, verdict_color(card.tone)));
        col = col.push(mouse_range::bar_ends(card.left, card.right));
    }
    container(col)
        .padding(Padding::from([12, 12]))
        .width(Fill)
        .style(|t: &Theme| theme::surface_panel(t))
        .into()
}

/// Measure, this game and usual, as the numbers table shows them.
fn numbers_rows(
    summary: &MatchMouseSummary,
    baseline: Option<&stat_tracker::mouse::MouseBaseline>,
) -> [(&'static str, String, String); 3] {
    [
        (
            "Smoothness (SPARC)",
            fmt_opt(summary.flick.median_primary_sparc, 2),
            fmt_opt(baseline.and_then(|b| b.sparc), 2),
        ),
        (
            "Steadiness (6 to 12 Hz tremor)",
            fmt_opt(summary.tracking.lateral_tremor_ratio, TREMOR_DIGITS),
            fmt_opt(baseline.and_then(|b| b.tremor), TREMOR_DIGITS),
        ),
        (
            "Corrections",
            correction_pct(correction_share(summary)),
            correction_pct(baseline.and_then(|b| b.corrections)),
        ),
    ]
}

fn numbers_table(
    summary: &MatchMouseSummary,
    baseline: Option<&stat_tracker::mouse::MouseBaseline>,
) -> Element<'static, Message> {
    let mut col = column![row![
        text("Measure")
            .size(SIZE_META)
            .font(FONT_SEMIBOLD)
            .color(TEXT_2),
        space().width(Fill),
        text("This game")
            .size(SIZE_META)
            .font(FONT_SEMIBOLD)
            .color(TEXT_2),
        space().width(16),
        text("Usual")
            .size(SIZE_META)
            .font(FONT_SEMIBOLD)
            .color(TEXT_2),
    ]]
    .spacing(8);
    for (measure, current, usual) in numbers_rows(summary, baseline) {
        col = col.push(
            row![
                text(measure)
                    .size(SIZE_BODY)
                    .font(FONT_SEMIBOLD)
                    .color(TEXT),
                space().width(Fill),
                text(current).size(SIZE_BODY).font(FONT_BOLD).color(TEXT),
                space().width(16),
                text(usual).size(SIZE_BODY).font(FONT_MEDIUM).color(TEXT_2),
            ]
            .align_y(Alignment::Center),
        );
    }
    col.into()
}

fn fmt_opt(value: Option<f64>, digits: usize) -> String {
    match value {
        Some(v) => format!("{v:.digits$}"),
        None => "missing".into(),
    }
}

fn correction_pct(share: Option<f64>) -> String {
    match share {
        Some(v) => format!("{}%", (v * 100.0).round() as u32),
        None => "missing".into(),
    }
}

fn format_play(ms: u64) -> String {
    let secs = ms / 1000;
    format!("{}m {:02}s", secs / 60, secs % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use stat_tracker::mouse::{
        FlickStats, MATCH_MOUSE_SUMMARY_SCHEMA, MouseBaseline, MouseQuality, TrackingStats,
    };

    fn summary(
        count: u32,
        sparc: Option<f64>,
        tremor: Option<f64>,
        corrections: u32,
    ) -> MatchMouseSummary {
        MatchMouseSummary {
            schema_version: MATCH_MOUSE_SUMMARY_SCHEMA,
            session_id: "s1".into(),
            bin_ms: 4,
            captured_ms: 558_000,
            quality: MouseQuality::default(),
            flick: FlickStats {
                count,
                with_correction: corrections,
                median_primary_sparc: sparc,
                ..FlickStats::default()
            },
            tracking: TrackingStats {
                lateral_tremor_ratio: tremor,
                ..TrackingStats::default()
            },
        }
    }

    fn baseline() -> MouseBaseline {
        MouseBaseline {
            games: 20,
            sparc: Some(-1.42),
            tremor: Some(0.05),
            corrections: Some(0.10),
        }
    }

    #[test]
    fn empty_flick_smoothness_is_missing() {
        assert_eq!(fmt_opt(None, 2), "missing");
        assert_eq!(correction_share(&summary(0, None, None, 0)), None);
        let cards = cards_copy(&summary(0, None, None, 0), Some(&baseline()));
        assert_eq!(cards[0].verdict, "Not enough flicks");
        assert!(cards[0].bar.is_none());
        assert_eq!(cards[1].verdict, "Not enough tracking");
        assert!(cards[1].bar.is_none());
        assert_eq!(cards[2].verdict, "Not enough flicks");
    }

    #[test]
    fn the_numbers_table_shows_the_difference_behind_a_verdict() {
        let game = summary(80, Some(-1.42), Some(0.0549), 8);
        let base = MouseBaseline {
            tremor: Some(0.0451),
            ..baseline()
        };
        assert_eq!(cards_copy(&game, Some(&base))[1].tone, Verdict::Worse);
        let [_, (measure, current, usual), _] = numbers_rows(&game, Some(&base));
        assert_eq!(measure, "Steadiness (6 to 12 Hz tremor)");
        assert_eq!(current, "0.055");
        assert_eq!(usual, "0.045");
    }

    #[test]
    fn low_sample_copy_is_plain() {
        let s = summary(38, None, None, 0);
        assert!(s.flick.count + s.tracking.segments < LOW_BURSTS);
        let line = format!(
            "{} focused · {} bursts. Too few active aim bursts for stable metrics.",
            format_play(s.captured_ms),
            s.flick.count
        );
        assert!(line.contains("Too few active aim bursts"));
        assert!(!line.to_lowercase().contains("fatigue"));
        assert!(!line.to_lowercase().contains("accuracy"));
    }

    #[test]
    fn cards_match_the_games_mockup() {
        let s = summary(80, Some(-1.38), Some(0.06), 9);
        let cards = cards_copy(&s, Some(&baseline()));
        assert_eq!(cards[0].verdict, "Smoother than usual");
        assert_eq!(cards[0].secondary, "How even your flicks are");
        assert_eq!(cards[0].left, "Less smooth");
        assert_eq!(cards[0].right, "Smoother");
        assert!(cards[0].bar.unwrap().0 > 0.5);
        assert_eq!(cards[1].verdict, "Less steady than usual");
        assert_eq!(cards[1].left, "Less steady");
        assert_eq!(cards[1].right, "Steadier");
        assert!(cards[1].bar.unwrap().0 < 0.5);
        assert_eq!(cards[2].verdict, "About usual");
        assert_eq!(cards[2].secondary, "11% of flicks had a correction");
        assert_eq!(cards[2].left, "More");
        assert_eq!(cards[2].right, "Fewer");
        assert_eq!(format_play(s.captured_ms), "9m 18s");
        let footer = "Shown after the match only. Never on the Companion overlay, never uploaded.";
        assert!(!footer.to_lowercase().contains("fatigue"));
        assert!(!footer.contains('\u{2014}'));
        assert!(!footer.contains('\u{2013}'));
        for card in &cards {
            let lower = card.verdict.to_ascii_lowercase();
            assert!(!lower.contains("overshoot"));
            assert!(!lower.contains("accuracy"));
        }
    }

    fn layout_height(width: f32, max_height: f32) -> f32 {
        let s = summary(80, Some(-1.38), Some(0.06), 9);
        let cards = cards_copy(&s, Some(&baseline()));
        let mut view = metric_cards(cards);
        let renderer = crate::chrome::headless();
        let mut tree = iced::advanced::widget::Tree::new(&view);
        let limits = iced::advanced::layout::Limits::new(
            iced::Size::ZERO,
            iced::Size::new(width, max_height),
        );
        view.as_widget_mut()
            .layout(&mut tree, &renderer, &limits)
            .size()
            .height
    }

    #[test]
    fn metric_cards_shrink_to_their_content_instead_of_filling() {
        let wide = layout_height(900.0, 4000.0);
        let narrow = layout_height(700.0, 4000.0);
        assert!(wide > 80.0 && wide < 800.0, "wide cards height {wide}");
        assert!(
            narrow > wide,
            "narrow cards should stack taller: {narrow} vs {wide}"
        );
        assert!(narrow < 1600.0, "stacked cards height {narrow}");
    }

    fn timed(id: &str, at: i64, s: MatchMouseSummary) -> TimedSummary {
        TimedSummary {
            session_id: id.into(),
            played_at: at,
            summary: s,
        }
    }

    fn good_game(id: &str) -> MatchMouseSummary {
        let mut s = summary(80, Some(-1.38), Some(0.06), 9);
        s.session_id = id.into();
        s
    }

    fn earlier_good(n: usize) -> Vec<TimedSummary> {
        let mut games: Vec<TimedSummary> = (0..n)
            .map(|i| {
                let id = format!("g{i}");
                timed(&id, i as i64, good_game(&id))
            })
            .collect();
        games.sort_by_key(|g| std::cmp::Reverse(g.played_at));
        games
    }

    #[test]
    fn first_good_game_counts_as_one_of_ten() {
        let current = good_game("now");
        assert!(good_sample(&current));
        assert_eq!(learning_games(0, &current), 1);
        assert_eq!(
            learning_title(learning_games(0, &current)),
            "Learning your usual: 1 of 10 games"
        );
        assert_eq!(
            learning_footer(learning_games(0, &current)),
            "Once you have 10 games, each new game is compared with your usual."
        );
        assert!(baseline_count(&[], Some("now")) < BASELINE_MIN);
        assert!(baseline_from(&[], Some("now")).is_none());
    }

    #[test]
    fn partial_or_low_sample_current_game_does_not_count() {
        let mut partial = good_game("partial");
        partial.quality.partial = true;
        assert!(!good_sample(&partial));
        assert_eq!(learning_games(0, &partial), 0);
        assert_eq!(learning_games(4, &partial), 4);
        assert_eq!(
            learning_title(learning_games(0, &partial)),
            "Learning your usual: 0 of 10 games"
        );

        let low = summary(38, Some(-1.38), Some(0.06), 4);
        assert!(!good_sample(&low));
        assert_eq!(learning_games(0, &low), 0);
        assert_eq!(learning_games(9, &low), 9);
        assert_eq!(
            learning_footer(learning_games(9, &low)),
            "Once you have 10 games, each new game is compared with your usual."
        );
    }

    #[test]
    fn tenth_good_game_stays_in_learning_until_next_game() {
        let current = good_game("now");
        let mut games = earlier_good(9);
        games.insert(0, timed("now", 9, current.clone()));
        assert_eq!(baseline_count(&games, Some("now")), 9);
        assert!(baseline_from(&games, Some("now")).is_none());
        assert!(baseline_count(&games, Some("now")) < BASELINE_MIN);

        let learned = learning_games(9, &current);
        assert_eq!(learned, 10);
        assert_eq!(
            learning_title(learned),
            "Learning your usual: 10 of 10 games"
        );
        assert_eq!(
            learning_footer(learned),
            "Your usual is ready. Comparisons start with your next game."
        );
        assert!(!learning_title(learned).contains('\u{2014}'));
        assert!(!learning_footer(learned).contains('\u{2014}'));
    }

    #[test]
    fn comparisons_use_only_earlier_games() {
        let mut current = good_game("now");
        current.flick.median_primary_sparc = Some(-2.0);
        current.tracking.lateral_tremor_ratio = Some(0.20);
        let mut games = earlier_good(10);
        games.insert(0, timed("now", 10, current));
        assert_eq!(baseline_count(&games, Some("now")), 10);
        assert!(baseline_count(&games, Some("now")) >= BASELINE_MIN);
        let base = baseline_from(&games, Some("now")).expect("baseline from earlier games");
        assert_eq!(base.games, 10);
        assert_eq!(base.sparc, Some(-1.38));
        assert_eq!(base.tremor, Some(0.06));
        assert_eq!(
            compared_line(base.games),
            "This game vs your usual from 10 earlier games"
        );
    }

    #[test]
    fn compared_line_uses_the_games_in_the_baseline() {
        let mut games = earlier_good(25);
        games.insert(0, timed("now", 25, good_game("now")));
        let base = baseline_from(&games, Some("now")).expect("baseline");
        assert_eq!(base.games, 20);
        assert_eq!(
            compared_line(base.games),
            "This game vs your usual from 20 earlier games"
        );
        assert!(!compared_line(base.games).contains('\u{2014}'));
    }
}
