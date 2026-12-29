//! Shared mouse-stability range bar, progress steps, and verdict colour.
//! Overview and Games both draw these. Better is always on the right.

use iced::widget::{container, responsive, row, space, stack, text};
use iced::{Background, Border, Color, Element, Fill, Length, Theme};
use stat_tracker::mouse::Verdict;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};

use crate::app::Message;
use crate::theme::{self, ACCENT, BORDER, FONT_MEDIUM, SIZE_META, TEXT, TEXT_2};

static OVERVIEW_NUMBERS: AtomicBool = AtomicBool::new(false);
static GAMES_NUMBERS: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

pub fn overview_numbers_open() -> bool {
    OVERVIEW_NUMBERS.load(Ordering::Relaxed)
}

pub fn toggle_overview_numbers() {
    let open = OVERVIEW_NUMBERS.load(Ordering::Relaxed);
    OVERVIEW_NUMBERS.store(!open, Ordering::Relaxed);
}

pub fn games_numbers_open(session_id: &str) -> bool {
    GAMES_NUMBERS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .contains(session_id)
}

pub fn toggle_games_numbers_for(session_id: &str) {
    let mut open = GAMES_NUMBERS.lock().unwrap_or_else(|p| p.into_inner());
    if !open.remove(session_id) {
        open.insert(session_id.to_string());
    }
}

const TRACK_H: f32 = 6.0;
const BAND_H: f32 = 12.0;
const DOT: f32 = 14.0;
const BAR_H: f32 = 22.0;
const STEP_H: f32 = 8.0;

pub fn verdict_color(verdict: Verdict) -> Color {
    match verdict {
        Verdict::Better => theme::OK,
        Verdict::Usual => TEXT,
        Verdict::Worse => theme::WARN,
    }
}

fn block(width: f32, height: f32, color: Color, radius: f32) -> Element<'static, Message> {
    container(space())
        .width(width.max(0.0))
        .height(height)
        .style(move |_: &Theme| container::Style {
            background: Some(Background::Color(color)),
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

/// Usual-range band and a dot for tonight or this game.
pub fn range_bar(point: f32, band_lo: f32, band_hi: f32, dot: Color) -> Element<'static, Message> {
    responsive(move |size| {
        let width = size.width.max(1.0);
        let track = container(block(width, TRACK_H, BORDER, TRACK_H / 2.0))
            .height(BAR_H)
            .center_y(BAR_H);
        let band_x = (band_lo.clamp(0.0, 1.0) * width).min(width);
        let band_w = ((band_hi - band_lo).clamp(0.0, 1.0) * width).max(4.0);
        let band = container(row![
            space().width(band_x),
            block(band_w.min(width - band_x), BAND_H, ACCENT, 4.0),
        ])
        .height(BAR_H)
        .center_y(BAR_H);
        let dot_x = (point.clamp(0.0, 1.0) * width - DOT / 2.0).clamp(0.0, (width - DOT).max(0.0));
        let marker = container(row![
            space().width(dot_x),
            container(space())
                .width(DOT)
                .height(DOT)
                .style(move |_: &Theme| container::Style {
                    background: Some(Background::Color(dot)),
                    border: Border {
                        color: theme::SURFACE,
                        width: 2.0,
                        radius: (DOT / 2.0).into(),
                    },
                    ..container::Style::default()
                }),
        ])
        .height(BAR_H)
        .center_y(BAR_H);
        stack![track, band, marker].width(Fill).height(BAR_H).into()
    })
    .width(Fill)
    .height(Length::Fixed(BAR_H))
    .into()
}

pub fn bar_ends(left: &'static str, right: &'static str) -> Element<'static, Message> {
    row![
        text(left).size(SIZE_META).font(FONT_MEDIUM).color(TEXT_2),
        space().width(Fill),
        text(right).size(SIZE_META).font(FONT_MEDIUM).color(TEXT_2),
    ]
    .width(Fill)
    .into()
}

/// `done` filled steps out of `total`.
pub fn progress_steps(done: usize, total: usize) -> Element<'static, Message> {
    let total = total.max(1);
    let done = done.min(total);
    let mut steps = row![].spacing(6).width(Fill);
    for i in 0..total {
        let color = if i < done { ACCENT } else { BORDER };
        steps = steps.push(container(space()).width(Fill).height(STEP_H).style(
            move |_: &Theme| container::Style {
                background: Some(Background::Color(color)),
                border: Border {
                    radius: 4.0.into(),
                    ..Border::default()
                },
                ..container::Style::default()
            },
        ));
    }
    steps.into()
}

pub fn legend(point_label: &'static str) -> Element<'static, Message> {
    row![
        row![
            block(22.0, 8.0, ACCENT, 4.0),
            text("Usual range")
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_2),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
        row![
            container(space())
                .width(10)
                .height(10)
                .style(|_: &Theme| container::Style {
                    background: Some(Background::Color(TEXT)),
                    border: Border {
                        radius: 5.0.into(),
                        ..Border::default()
                    },
                    ..container::Style::default()
                }),
            text(point_label)
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_2),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
    ]
    .spacing(16)
    .into()
}

pub fn local_only() -> Element<'static, Message> {
    container(
        text("LOCAL ONLY")
            .size(SIZE_META)
            .font(crate::theme::FONT_BOLD)
            .color(TEXT_2),
    )
    .padding([2, 8])
    .style(|_: &Theme| container::Style {
        border: Border {
            color: Color { a: 0.7, ..ACCENT },
            width: 1.0,
            radius: theme::RADIUS_CHIP.into(),
        },
        ..container::Style::default()
    })
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use stat_tracker::mouse::{Verdict, bar_place, provisional};

    #[test]
    fn shared_bar_keeps_better_on_the_right() {
        let place = bar_place(-1.30, -1.42, provisional::SPARC_USUAL, true);
        assert!(place.point > place.band_hi);
        assert_eq!(verdict_color(Verdict::Better), theme::OK);
        assert_eq!(verdict_color(Verdict::Worse), theme::WARN);
        assert_eq!(verdict_color(Verdict::Usual), TEXT);
    }
}
