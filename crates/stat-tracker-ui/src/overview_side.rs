//! The Overview's right panel (spec p1): the season card ("49%" over its
//! games, a bar with the rate marked, "Last 20 55% ▲ +6 vs all time" and its
//! sparkline, then how the rate is counted), "Needs a look · all seasons"
//! with Review games, and the Companion card with its switch.
//!
//! Small-sample rule ([`crate::small_sample`]): a win rate shows only
//! from 10 decided games; fewer show the record and "Too few games".
//! Rank now and Peak wait for the rank reader.

use iced::widget::text::Wrapping;
use iced::widget::{Column, Row, button, column, container, row, text, toggler};
use iced::{Alignment, Background, Border, Element, Fill, Padding, Theme};

use crate::aggregate::Record;
use crate::app::{Message, TrackerApp};
use crate::model::{Game, Outcome, SeasonSel};
use crate::session_bits::sparkline;
use crate::theme::{
    self, BORDER, FONT_BOLD, FONT_EXTRABOLD, FONT_MEDIUM, FONT_SEMIBOLD, SIZE_BODY, SIZE_LABEL,
    SIZE_META, TEXT, TEXT_2, TEXT_3,
};
use crate::widgets;

use crate::small_sample::{decided, rate};
/// The "Last 20" window.
pub const LAST_N: usize = 20;

/// Chip cap so a long season name stays inside the 300 px side panel:
/// 18 px of padding on each side, then the Last line and the rate.
const VERSUS_CHIP_MAX: f32 = crate::overview_page::SIDE_W - 36.0 - 120.0;

/// The panel for `settled`: the filtered games less one still being played
/// ([`crate::overview_page::settled`]).
pub fn view<'a>(app: &'a TrackerApp, settled: &[&Game]) -> Element<'a, Message> {
    let mut col = column![].spacing(crate::overview_page::GAP).width(Fill);
    // An unreadable list is not "No games" and not "nothing to check".
    if !app.games_list_unreadable() {
        col = col.push(season_card(app, settled));
        if let Some(card) = crate::overview_mouse::view(app, settled) {
            col = col.push(card);
        }
        col = col.push(needs_look_card(app));
    }
    col.push(companion_card(app)).into()
}

fn panel<'a>(content: Element<'a, Message>, warn: bool) -> Element<'a, Message> {
    container(content)
        .padding(Padding::from([16, 18]))
        .width(Fill)
        .style(move |t: &Theme| {
            let mut style = theme::surface_panel(t);
            if warn {
                style.border.color = iced::Color {
                    a: 0.6,
                    ..theme::WARN
                };
            }
            style
        })
        .into()
}

/// Wins, losses, draws and games of `games`.
pub fn record_of<'a>(games: impl IntoIterator<Item = &'a Game>) -> Record {
    let mut r = Record {
        games: 0,
        wins: 0,
        losses: 0,
        draws: 0,
    };
    for g in games {
        r.games += 1;
        match g.outcome {
            Outcome::Win => r.wins += 1,
            Outcome::Loss => r.losses += 1,
            Outcome::Draw => r.draws += 1,
            Outcome::Unknown => {}
        }
    }
    r
}

/// The rate, or the record when the sample is small.
pub fn headline(r: &Record) -> String {
    rate(r).map_or_else(|| r.wl_label(), |p| format!("{p}%"))
}

/// The season card's big line and its colour (small-sample rule): "No
/// games" at 0, the rate from 10 decided games, else the record, muted
/// under 3 games.
pub fn season_headline(r: &Record) -> (String, iced::Color) {
    match r.games {
        0 => ("No games".to_string(), TEXT_3),
        n if rate(r).is_none() && n < crate::overview_heroes::CARD_MIN => (headline(r), TEXT_3),
        _ => (headline(r), TEXT),
    }
}

/// The line beside it: "110 games", "Too few games · 7 games" without a
/// rate, nothing at 0 games (the headline says it).
pub fn season_games_line(r: &Record) -> String {
    match (r.games, rate(r)) {
        (0, _) => String::new(),
        (_, Some(_)) => r.games_label(),
        (_, None) => crate::overview_heroes::too_few_line(r),
    }
}

/// The newest [`LAST_N`] decided games, newest first.
pub fn last_n<'a>(shown: &[&'a Game]) -> Vec<&'a Game> {
    shown
        .iter()
        .copied()
        .filter(|g| g.outcome != Outcome::Unknown)
        .take(LAST_N)
        .collect()
}

/// "▲ +6 vs all time" (or "▼ -3 vs Season 5") when both rates show.
/// `against` is already the scope word ([`scope_word`]).
pub fn versus(last: &Record, season: &Record, against: &str) -> Option<String> {
    let (a, b) = (rate(last)?, rate(season)?);
    let d = a - b;
    Some(match d.signum() {
        1 => format!("▲ +{d} vs {against}"),
        -1 => format!("▼ {d} vs {against}"),
        _ => format!("same as {against}"),
    })
}

/// "all time" for [`SeasonSel::AllTime`], or the season name as written.
fn scope_word(sel: &SeasonSel, label: &str) -> String {
    match sel {
        SeasonSel::AllTime => "all time".to_string(),
        SeasonSel::Season(_) => label.to_string(),
    }
}

/// The card label and the chip's scope word, from one [`crate::overview_heroes::scope`] call.
fn card_scope(app: &TrackerApp) -> (String, String) {
    let label = crate::overview_heroes::scope(app);
    let against = scope_word(&app.season, &label);
    (label, against)
}

/// Settled games the empty Needs a look line counts. The live game is still
/// in `app.games`, and it is not something to check yet.
fn needs_look_checked(app: &TrackerApp) -> usize {
    crate::overview_page::settled_of(
        crate::account_filter::visible_games(app),
        app.live_game_session.as_deref(),
    )
    .len()
}

/// "▲ +6 vs all time" with the arrow in the icon font
/// ([`crate::overview_page::glyph`]).
fn versus_text(vs: &str) -> Element<'static, Message> {
    let mut chars = vs.chars();
    let first = chars.next().unwrap_or(' ');
    let rest: String = chars.collect();
    let color = match first {
        '▲' => theme::OK,
        '▼' => theme::DANGER,
        _ => TEXT_2,
    };
    if matches!(first, '▲' | '▼') {
        row![
            crate::overview_page::glyph(first)
                .size(SIZE_LABEL)
                .color(color),
            text(rest)
                .size(SIZE_LABEL)
                .font(FONT_SEMIBOLD)
                .color(TEXT_2)
                .wrapping(Wrapping::WordOrGlyph),
        ]
        .align_y(Alignment::Center)
        .into()
    } else {
        text(vs.to_string())
            .size(SIZE_LABEL)
            .font(FONT_SEMIBOLD)
            .color(TEXT_2)
            .wrapping(Wrapping::WordOrGlyph)
            .into()
    }
}

/// Whether [`counted_line`] shows: not at 0 games, where the headline
/// already says "No games".
pub fn shows_counted(season: &Record) -> bool {
    season.games > 0
}

/// How the numbers are counted, under the card.
pub fn counted_line(season: &Record, last: &Record) -> String {
    let mut line = format!("Win rate counts decided games: {}", season.wl_label());
    match season.undecided() {
        0 => line.push('.'),
        n => line.push_str(&format!(", plus {n} undecided, makes {}.", season.games)),
    }
    if last.games > 0 {
        line.push_str(&format!(
            " Last {} is {}, oldest left.",
            last.games,
            last.wl_label()
        ));
    }
    line
}

fn season_card<'a>(app: &'a TrackerApp, settled: &[&Game]) -> Element<'a, Message> {
    let season = record_of(settled.iter().copied());
    // The Last line only while it is a part of the season, not all of it.
    let mut recent = last_n(settled);
    if recent.len() >= decided(&season) {
        recent.clear();
    }
    let last = record_of(recent.iter().copied());
    let (scope, against) = card_scope(app);
    let mut col = Column::new().spacing(8).push(widgets::label_text(&scope));
    let (big, big_color) = season_headline(&season);
    col = col.push(
        row![
            text(big).size(32).font(FONT_EXTRABOLD).color(big_color),
            text(season_games_line(&season))
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_3),
        ]
        .spacing(10)
        .align_y(Alignment::End),
    );
    if let Some(p) = rate(&season) {
        col = col.push(crate::winrate_bar::bar(p as f32));
    }
    if last.games > 0 {
        let mut line = Row::new()
            .spacing(8)
            .align_y(Alignment::Center)
            .push(
                text(format!("Last {}", last.games))
                    .size(SIZE_BODY)
                    .font(FONT_BOLD)
                    .color(TEXT),
            )
            .push(
                text(headline(&last))
                    .size(SIZE_BODY)
                    .font(FONT_BOLD)
                    .color(TEXT),
            );
        if let Some(vs) = versus(&last, &season, &against) {
            line = line.push(
                container(versus_text(&vs))
                    .max_width(VERSUS_CHIP_MAX)
                    .padding(Padding::from([2, 8]))
                    .style(|_: &Theme| container::Style {
                        background: Some(Background::Color(BORDER)),
                        border: Border {
                            radius: theme::RADIUS_CHIP.into(),
                            ..Border::default()
                        },
                        ..container::Style::default()
                    }),
            );
        }
        col = col.push(line).push(sparkline(recent.iter().rev().copied()));
    }
    if shows_counted(&season) {
        col = col.push(
            text(counted_line(&season, &last))
                .size(SIZE_LABEL)
                .font(FONT_MEDIUM)
                .color(TEXT_3),
        );
    }
    panel(col.into(), false)
}

/// What the count is made of: "150 without an outcome (3 of them in
/// Season 5), 9 more with an unknown hero, 12 missing only a map".
/// "more" is added only when a no-outcome part comes first. Each game is
/// one reason ([`crate::nav::look_reason`]), the same split Seasons uses,
/// so the parts add up to the card's count.
pub fn needs_look_parts(app: &TrackerApp) -> String {
    use crate::nav::{LookReason, look_reason};
    let live = app.live_game_session.as_deref();
    let window = app.season_window();
    let mut no_outcome = 0;
    let mut no_outcome_here = 0;
    let mut no_hero = 0;
    let mut no_map = 0;
    for g in crate::account_filter::visible_games(app) {
        match look_reason(g, live) {
            Some(LookReason::NoOutcome) => {
                no_outcome += 1;
                if window.is_some_and(|w| w.contains(g.played_at)) {
                    no_outcome_here += 1;
                }
            }
            Some(LookReason::UnknownHero) => no_hero += 1,
            Some(LookReason::NoMap) => no_map += 1,
            None => {}
        }
    }
    let mut parts = Vec::new();
    if no_outcome > 0 {
        let mut p = format!("{no_outcome} {}", LookReason::NoOutcome.overview_phrase());
        if window.is_some() {
            p.push_str(&format!(
                " ({no_outcome_here} of them in {})",
                crate::overview_heroes::scope(app)
            ));
        }
        parts.push(p);
    }
    if no_hero > 0 {
        // "more" only follows a no-outcome part. Alone, it reads as extra
        // games on top of the card's total.
        let line = if no_outcome > 0 {
            format!(
                "{no_hero} more {}",
                LookReason::UnknownHero.overview_phrase()
            )
        } else {
            format!("{no_hero} {}", LookReason::UnknownHero.overview_phrase())
        };
        parts.push(line);
    }
    if no_map > 0 {
        parts.push(format!("{no_map} {}", LookReason::NoMap.overview_phrase()));
    }
    parts.join(", ")
}

/// Empty "Needs a look" line. No games yet is not "every game is complete".
pub fn needs_look_clear_line(games: usize) -> &'static str {
    if games == 0 {
        "Nothing to check yet."
    } else {
        "Nothing needs a look. Every game has a result, a map and a hero."
    }
}

fn needs_look_card(app: &TrackerApp) -> Element<'_, Message> {
    let count = crate::nav::needs_look_for_account(app);
    let mut col = Column::new()
        .spacing(8)
        .push(widgets::label_text("Needs a look · all seasons"));
    if count == 0 {
        col = col.push(
            text(needs_look_clear_line(needs_look_checked(app)))
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_2),
        );
        return panel(col.into(), false);
    }
    col = col
        .push(
            row![
                text(count.to_string())
                    .size(32)
                    .font(FONT_EXTRABOLD)
                    .color(theme::WARN),
                text(if count == 1 { "game" } else { "games" })
                    .size(SIZE_META)
                    .font(FONT_MEDIUM)
                    .color(TEXT_3),
            ]
            .spacing(10)
            .align_y(Alignment::End),
        )
        .push(
            text(needs_look_parts(app))
                .size(SIZE_LABEL)
                .font(FONT_MEDIUM)
                .color(TEXT_2),
        )
        .push(
            button(
                container(
                    text("Review games")
                        .size(SIZE_META)
                        .font(FONT_BOLD)
                        .color(theme::ON_ACCENT),
                )
                .center_x(Fill),
            )
            .padding(Padding::from([9, 14]))
            .width(Fill)
            .style(theme::chip(true))
            .on_press(crate::nav::chip_message()),
        );
    panel(col.into(), true)
}

/// The Companion's state in words, and the shortcut while it is on.
pub fn companion_line(app: &TrackerApp) -> String {
    let chip = app.companion_chip();
    if !chip.enabled {
        return "Off in Settings".to_string();
    }
    let bind = app
        .overlay_hotkey
        .enabled
        .then(|| app.overlay_hotkey.bind.clone());
    let state = if chip.showing {
        "Showing"
    } else if chip.game_running {
        "Hidden for this game"
    } else {
        "Waiting for a game"
    };
    match bind {
        Some(b) if chip.showing || !chip.game_running => format!("{state} · {b} hides it"),
        Some(b) => format!("{state} · {b} shows it"),
        None => state.to_string(),
    }
}

fn companion_card(app: &TrackerApp) -> Element<'_, Message> {
    let chip = app.companion_chip();
    panel(
        Row::new()
            .spacing(12)
            .align_y(Alignment::Center)
            .push(
                column![
                    text("Companion")
                        .size(SIZE_BODY)
                        .font(FONT_BOLD)
                        .color(TEXT),
                    text(companion_line(app))
                        .size(SIZE_LABEL)
                        .font(FONT_MEDIUM)
                        .color(TEXT_3),
                ]
                .spacing(2)
                .width(Fill),
            )
            .push(
                toggler(chip.showing)
                    .on_toggle_maybe(chip.enabled.then_some(|_| Message::ToggleOverlay))
                    .size(20)
                    .style(theme::companion_toggle),
            )
            .into(),
        false,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(w: usize, l: usize, d: usize, games: usize) -> Record {
        Record {
            games,
            wins: w,
            losses: l,
            draws: d,
        }
    }

    #[test]
    fn the_season_card_follows_the_small_sample_rule() {
        assert_eq!(
            season_headline(&rec(0, 0, 0, 0)),
            ("No games".to_string(), TEXT_3)
        );
        assert_eq!(season_games_line(&rec(0, 0, 0, 0)), "");
        assert_eq!(
            season_headline(&rec(1, 1, 0, 2)),
            ("1-1".to_string(), TEXT_3)
        );
        assert_eq!(season_headline(&rec(4, 3, 0, 7)), ("4-3".to_string(), TEXT));
        assert_eq!(
            season_games_line(&rec(4, 3, 0, 7)),
            "Too few games · 7 games"
        );
        assert_eq!(
            season_headline(&rec(52, 55, 0, 110)),
            ("49%".to_string(), TEXT)
        );
        assert_eq!(season_games_line(&rec(52, 55, 0, 110)), "110 games");
    }

    #[test]
    fn a_rate_needs_ten_decided_games() {
        assert_eq!(headline(&rec(2, 5, 0, 7)), "2-5");
        assert_eq!(rate(&rec(5, 4, 0, 9)), None, "9 games");
        assert_eq!(rate(&rec(5, 4, 0, 12)), None, "12 games, 9 decided");
        assert_eq!(rate(&rec(5, 4, 1, 12)), Some(50), "10 decided with a draw");
        assert_eq!(rate(&rec(0, 0, 0, 12)), None, "none decided");
        assert_eq!(headline(&rec(52, 55, 0, 110)), "49%");
    }

    #[test]
    fn last_vs_season_needs_both_rates() {
        assert_eq!(
            versus(&rec(11, 9, 0, 20), &rec(52, 55, 0, 110), "all time").as_deref(),
            Some("▲ +6 vs all time")
        );
        assert_eq!(
            versus(&rec(52, 55, 0, 110), &rec(11, 9, 0, 20), "Season 5").as_deref(),
            Some("▼ -6 vs Season 5")
        );
        assert_eq!(
            versus(&rec(11, 9, 0, 20), &rec(11, 9, 0, 20), "all time").as_deref(),
            Some("same as all time")
        );
        assert_eq!(
            versus(&rec(3, 2, 0, 5), &rec(52, 55, 0, 110), "Season 5"),
            None
        );
    }

    #[test]
    fn the_season_card_uses_the_picked_season() {
        use chrono::TimeZone;
        let (_dir, mut app) = crate::fixtures::test_app();
        app.seasons.seasons = vec![scuffed_types::Season {
            id: "s5".into(),
            name: "Season 5".into(),
            starts_at: chrono::Utc.with_ymd_and_hms(2026, 10, 6, 0, 0, 0).unwrap(),
            ends_at: chrono::Utc.with_ymd_and_hms(2026, 12, 8, 0, 0, 0).unwrap(),
            is_current: true,
        }];
        app.season = crate::model::SeasonSel::Season("s5".into());
        let (label, against) = card_scope(&app);
        assert_eq!(label, "Season 5");
        assert_eq!(against, "Season 5");
        let _ = season_card(&app, &[]);
        app.seasons.seasons[0].name = "All time".into();
        assert_eq!(card_scope(&app).1, "All time");
        app.season = crate::model::SeasonSel::AllTime;
        let (label, against) = card_scope(&app);
        assert_eq!(label, "All time");
        assert_eq!(against, "all time");
    }

    #[test]
    fn one_live_game_is_nothing_to_check_yet() {
        let (_dir, mut app) = crate::fixtures::test_app();
        let mut live = crate::snapshot::games_from_snapshot(&crate::fixtures::snapshot(
            crate::cli::FixtureKind::Sample,
        ))
        .remove(0);
        live.session_id = "live".into();
        live.outcome = Outcome::Unknown;
        live.map_name = "King's Row".into();
        live.hero = "Ana".into();
        app.games = vec![live];
        app.live_game_session = Some("live".into());
        assert_eq!(app.games.len(), 1);
        assert_eq!(needs_look_checked(&app), 0);
        assert_eq!(
            crate::nav::needs_look_count(&app.games, app.live_game_session.as_deref()),
            0
        );
        assert_eq!(
            needs_look_clear_line(needs_look_checked(&app)),
            "Nothing to check yet."
        );
        let _ = needs_look_card(&app);
        app.live_game_session = None;
        app.games[0].outcome = Outcome::Win;
        assert_eq!(needs_look_checked(&app), 1);
        assert_eq!(
            needs_look_clear_line(needs_look_checked(&app)),
            "Nothing needs a look. Every game has a result, a map and a hero."
        );
    }

    #[test]
    fn nothing_to_check_when_there_are_no_games() {
        assert_eq!(needs_look_clear_line(0), "Nothing to check yet.");
        assert_eq!(
            needs_look_clear_line(3),
            "Nothing needs a look. Every game has a result, a map and a hero."
        );
    }

    #[test]
    fn the_counted_line_reads_like_the_spec() {
        assert_eq!(
            counted_line(&rec(52, 55, 0, 110), &rec(11, 9, 0, 20)),
            "Win rate counts decided games: 52-55, plus 3 undecided, makes 110. Last 20 is 11-9, oldest left."
        );
    }

    #[test]
    fn last_n_skips_undecided_games() {
        let mut games = crate::snapshot::games_from_snapshot(&crate::fixtures::snapshot(
            crate::cli::FixtureKind::Sample,
        ));
        games[0].outcome = Outcome::Unknown;
        let refs: Vec<&Game> = games.iter().collect();
        let last = last_n(&refs);
        assert_eq!(last.len(), games.len() - 1);
        assert!(last.iter().all(|g| g.outcome != Outcome::Unknown));
    }

    #[test]
    fn the_cards_draw_on_an_empty_demo() {
        let (_dir, app) = crate::fixtures::test_app();
        assert!(companion_line(&app).len() > 3);
        let _ = view(&app, &[]);
        assert_eq!(needs_look_parts(&app), "");
    }

    #[test]
    fn the_counted_line_waits_for_the_first_game() {
        assert!(!shows_counted(&rec(0, 0, 0, 0)));
        assert!(shows_counted(&rec(0, 0, 0, 1)));
    }

    #[test]
    fn the_counted_line_leaves_out_an_empty_last() {
        assert_eq!(
            counted_line(&rec(2, 1, 0, 3), &rec(0, 0, 0, 0)),
            "Win rate counts decided games: 2-1."
        );
    }
}
