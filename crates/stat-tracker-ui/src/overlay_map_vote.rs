//! The companion's Map vote page (companion-spec.md section 6).
//!
//! One card per candidate map, in the order the status file lists the
//! names, never re-sorted here. Today the reader lists them in its own
//! catalog order, not left to right on screen; the page follows whatever
//! order it publishes. Each card: the map name with the map record pill, the mode as muted text, then the
//! player's best heroes on that map as pills. The maths is
//! [`crate::per_map`]; this file turns it into words and draws them.
//!
//! Fail safe: the page draws cards only for a vote of exactly three
//! distinct, known map names that the status file holds for the live
//! daemon, on a current map vote stage. Anything else (no names, fewer,
//! blank, unknown, repeated, stale, another pid) is the whole vote unread:
//! one muted line, no cards. It only reads files the tracker already
//! writes, so recording is never touched.

use std::path::Path;
use std::time::Duration;

use iced::widget::{column, container, row, text};
use iced::{Alignment, Background, Border, Color, Element, Fill, Padding};

use crate::overlay::OverlayViewMessage;
use crate::overlay_pages::{Page, PageState, vote_maps_read};
use crate::per_map::{self, Band, HERO_MIN, HeroOnMap, MapStats, RECORD_MIN};
use crate::small_sample::{not_enough, not_enough_after};
use crate::theme::{
    self, FONT_BOLD, FONT_MEDIUM, FONT_SEMIBOLD, SIZE_BODY, SIZE_LABEL, SIZE_META, TEXT, TEXT_3,
};

pub const INTRO: &str =
    "Your best heroes on the maps in this vote. Past results, not a suggestion.";
/// The whole page when the vote was not read.
pub const NOT_READ: &str = "Map names were not read for this vote.";
/// The label before the record's small-sample phrase.
pub const RECORD_LABEL: &str = "Your record";
/// Hero pills per map: the frames show three, which fit one row at 360 px
/// for most names and never more than two rows.
pub const HERO_PILLS_MAX: usize = 3;

/// The short-name map (spec section 6). Every other name stays in full.
pub fn short_hero(name: &str) -> &str {
    match name {
        "Widowmaker" => "Widow",
        "Reinhardt" => "Rein",
        "Junker Queen" => "Queen",
        "Soldier: 76" => "Soldier",
        "Wrecking Ball" => "Ball",
        other => other,
    }
}

/// The up or down mark for a band; none when neutral.
pub fn arrow(band: Band) -> Option<&'static str> {
    match band {
        Band::High => Some("\u{2191}"),
        Band::Low => Some("\u{2193}"),
        Band::Neutral => None,
    }
}

fn with_arrow(base: String, band: Band) -> String {
    match arrow(band) {
        Some(a) => format!("{base} {a}"),
        None => base,
    }
}

/// The map record pill: "8-4 67% \u{2191}".
#[derive(Debug, Clone, PartialEq)]
pub struct RecordPill {
    pub text: String,
    pub band: Band,
    pub accessible: String,
}

/// The record on the name row, or the muted line under the mode.
#[derive(Debug, Clone, PartialEq)]
pub enum RecordShow {
    Pill(RecordPill),
    UnderFloor(String),
}

/// One hero pill. `band` is `None` under the floor (muted, no colour).
#[derive(Debug, Clone, PartialEq)]
pub struct HeroPill {
    /// The short name as drawn.
    pub name: String,
    /// "63% \u{2191}", "50%", or "3 of 5" under the floor.
    pub value: String,
    pub band: Option<Band>,
    /// The full name, and the rate or the small-sample phrase.
    pub accessible: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MapCard {
    pub map: String,
    pub mode: &'static str,
    pub record: RecordShow,
    pub heroes: Vec<HeroPill>,
}

/// What the page draws.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum MapVotePage {
    /// The vote was not read: [`NOT_READ`] and no cards.
    #[default]
    NotRead,
    /// One card per map, in the read order.
    Cards(Vec<MapCard>),
}

pub fn record_show(stats: &MapStats) -> RecordShow {
    let r = &stats.record;
    match stats.rate() {
        Some(pct) => {
            let band = per_map::band(pct);
            let wl = r.wl_label();
            RecordShow::Pill(RecordPill {
                text: with_arrow(format!("{wl} {pct}%"), band),
                band,
                accessible: format!("Your record on {}: {wl}, {pct}%", stats.map),
            })
        }
        None => RecordShow::UnderFloor(not_enough_after(
            RECORD_LABEL,
            crate::small_sample::decided(r),
            RECORD_MIN,
        )),
    }
}

pub fn hero_pill(h: &HeroOnMap) -> HeroPill {
    let name = short_hero(&h.hero).to_string();
    match h.rate() {
        Some(pct) => {
            let band = per_map::band(pct);
            HeroPill {
                name,
                value: with_arrow(format!("{pct}%"), band),
                band: Some(band),
                accessible: format!("{}: {pct}%", h.hero),
            }
        }
        None => {
            let n = crate::small_sample::decided(&h.record);
            HeroPill {
                name,
                value: format!("{n} of {HERO_MIN}"),
                band: None,
                accessible: format!("{}. {}", h.hero, not_enough(n, HERO_MIN)),
            }
        }
    }
}

pub fn map_card(all: &[MapStats], map: &str, mode: &'static str) -> MapCard {
    let stats = per_map::stats_for(all, map);
    MapCard {
        map: stats.map.clone(),
        mode,
        record: record_show(&stats),
        heroes: per_map::best_heroes(&stats, HERO_PILLS_MAX)
            .into_iter()
            .map(hero_pill)
            .collect(),
    }
}

/// The page for the vote names as read. Three distinct known maps give
/// three cards in that order; anything else is [`MapVotePage::NotRead`].
pub fn build_page(all: &[MapStats], names: Option<&[String]>) -> MapVotePage {
    let Some(names) = names else {
        return MapVotePage::NotRead;
    };
    if !vote_maps_read(names) {
        return MapVotePage::NotRead;
    }
    let mut cards: Vec<MapCard> = Vec::with_capacity(names.len());
    for name in names {
        let name = name.trim();
        let Some(mode) = stat_tracker::parse::map_mode(name) else {
            return MapVotePage::NotRead;
        };
        if cards.iter().any(|c| c.map == name) {
            return MapVotePage::NotRead;
        }
        cards.push(map_card(all, name, mode));
    }
    MapVotePage::Cards(cards)
}

/// The vote names from the status file, in the order written, or `None`
/// unless the page on show is Map vote and the status holds a current
/// map vote stage from the daemon in `daemon.pid`. Reads only.
pub fn vote_names(
    data_dir: &Path,
    pages: &PageState,
    now: i64,
    poll: Duration,
) -> Option<Vec<String>> {
    use stat_tracker::companion_stage::{StageKind, read_companion_stage, stage_is_current};
    if pages.page != Page::MapVote {
        return None;
    }
    let pid = crate::daemon::read_pid(data_dir)?;
    let stage = read_companion_stage(data_dir, pid)?;
    (stage.kind == StageKind::MapVote && stage_is_current(stage.seen, now, poll))
        .then_some(stage.maps)
}

/// Every string the page draws, in order (tests check the copy with it).
#[cfg(test)]
pub fn page_strings(page: &MapVotePage) -> Vec<String> {
    let mut out = vec![INTRO.to_string()];
    match page {
        MapVotePage::NotRead => out.push(NOT_READ.to_string()),
        MapVotePage::Cards(cards) => {
            for c in cards {
                out.push(c.map.clone());
                if let RecordShow::Pill(p) = &c.record {
                    out.push(p.text.clone());
                }
                out.push(c.mode.to_string());
                if let RecordShow::UnderFloor(line) = &c.record {
                    out.push(line.clone());
                }
                for h in &c.heroes {
                    out.push(h.name.clone());
                    out.push(h.value.clone());
                }
            }
        }
    }
    out
}

// ── drawing ──────────────────────────────────────────────────────────────

const PILL_H: u32 = 26;
const PILL_GAP: u32 = 6;
/// Room for pills in a card: 360 less the panel and card insets.
const PILL_ROW_W: u32 = 360 - 2 * 12 - 2 * 12 - 2;

/// 16% of `over` on [`theme::SURFACE`], opaque.
fn tint(over: Color) -> Color {
    let s = theme::SURFACE;
    let k = 0.16;
    Color::from_rgb(
        s.r + (over.r - s.r) * k,
        s.g + (over.g - s.g) * k,
        s.b + (over.b - s.b) * k,
    )
}

/// High and low take the 16% tint. Neutral is the plain inner chip
/// (SURFACE_2, no tint, as in the frames). Under the floor is an outline only.
fn pill_style(band: Option<Band>) -> container::Style {
    let (fill, edge) = match band {
        Some(Band::High) => (Some(tint(theme::OK)), tint(theme::OK)),
        Some(Band::Low) => (Some(tint(theme::DANGER)), tint(theme::DANGER)),
        Some(Band::Neutral) => (Some(theme::SURFACE_2), theme::BORDER),
        None => (None, theme::BORDER),
    };
    container::Style {
        background: fill.map(Background::Color),
        border: Border {
            color: edge,
            width: 1.0,
            radius: theme::RADIUS_CHIP.into(),
        },
        ..container::Style::default()
    }
}

fn pill<'a>(
    content: Element<'a, OverlayViewMessage>,
    band: Option<Band>,
) -> Element<'a, OverlayViewMessage> {
    container(content)
        .padding(Padding::from([4, 10]))
        .center_y(PILL_H as f32)
        .style(move |_| pill_style(band))
        .into()
}

fn hero_pill_view(h: &HeroPill) -> Element<'_, OverlayViewMessage> {
    // Under the floor the whole pill is muted; a rate is TEXT on the tint.
    let ink = if h.band.is_some() { TEXT } else { TEXT_3 };
    let body = row![
        text(h.name.as_str())
            .size(SIZE_META)
            .font(FONT_MEDIUM)
            .color(ink),
        text(h.value.as_str())
            .size(SIZE_META)
            .font(FONT_BOLD)
            .color(ink),
    ]
    .spacing(5)
    .align_y(Alignment::Center);
    pill(body.into(), h.band)
}

fn card_view(c: &MapCard) -> Element<'_, OverlayViewMessage> {
    let mut name_row = row![
        text(c.map.as_str())
            .size(SIZE_BODY)
            .font(FONT_BOLD)
            .color(TEXT)
            .width(Fill),
    ]
    .align_y(Alignment::Center);
    if let RecordShow::Pill(p) = &c.record {
        let ink = text(p.text.as_str())
            .size(SIZE_META)
            .font(FONT_SEMIBOLD)
            .color(TEXT);
        name_row = name_row.push(pill(ink.into(), Some(p.band)));
    }
    let mut col = column![
        name_row,
        text(c.mode)
            .size(SIZE_LABEL)
            .font(FONT_MEDIUM)
            .color(TEXT_3),
    ]
    .spacing(2)
    .width(Fill);
    if let RecordShow::UnderFloor(line) = &c.record {
        col = col.push(
            text(line.as_str())
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_3),
        );
    }
    if !c.heroes.is_empty() {
        let pills = c
            .heroes
            .iter()
            .fold(row![].spacing(PILL_GAP as f32), |r, h| {
                r.push(hero_pill_view(h))
            })
            .wrap()
            .vertical_spacing(PILL_GAP as f32);
        col = col.push(container(pills).padding(Padding::ZERO.top(6.0)));
    }
    container(col)
        .padding(theme::PAD_INNER)
        .width(Fill)
        .style(theme::surface_panel)
        .into()
}

/// The page body between the page indicator and the footer.
pub fn view(page: &MapVotePage) -> Element<'_, OverlayViewMessage> {
    let mut col = column![
        text(INTRO)
            .size(SIZE_META)
            .font(FONT_MEDIUM)
            .color(theme::TEXT_2)
            .width(Fill),
    ]
    .spacing(theme::GRID_GAP)
    .width(Fill);
    match page {
        MapVotePage::NotRead => {
            col = col.push(
                text(NOT_READ)
                    .size(SIZE_META)
                    .font(FONT_MEDIUM)
                    .color(TEXT_3)
                    .width(Fill),
            );
        }
        MapVotePage::Cards(cards) => {
            for c in cards {
                col = col.push(card_view(c));
            }
        }
    }
    col.into()
}

/// A width guess for a hero pill: 7 px a character (Urbanist at 13 px
/// averages about 6 to 6.5), the 5 px gap, and 2 x 10 px padding plus the
/// border. It errs wide, so the height is never short.
fn pill_width(h: &HeroPill) -> u32 {
    let chars = (h.name.chars().count() + h.value.chars().count()) as u32;
    chars * 7 + 5 + 22
}

/// Pill rows a card needs at 360 px.
pub fn pill_rows(heroes: &[HeroPill]) -> u32 {
    let mut rows = 0;
    let mut used = 0;
    for h in heroes {
        let w = pill_width(h).min(PILL_ROW_W);
        if rows == 0 || used + PILL_GAP + w > PILL_ROW_W {
            rows += 1;
            used = w;
        } else {
            used += PILL_GAP + w;
        }
    }
    rows
}

/// Height of [`view`], for the layer surface.
pub fn body_height(page: &MapVotePage) -> u32 {
    // The intro on two lines. The page name is the indicator's, once.
    let mut h = 36;
    match page {
        MapVotePage::NotRead => h += 12 + 18,
        MapVotePage::Cards(cards) => {
            for c in cards {
                // Gap, card padding, name row (pill height), mode line.
                h += 12 + 24 + PILL_H + 2 + 16;
                if matches!(c.record, RecordShow::UnderFloor(_)) {
                    h += 2 + 18;
                }
                let rows = pill_rows(&c.heroes);
                if rows > 0 {
                    h += 6 + rows * PILL_H + (rows - 1) * PILL_GAP;
                }
            }
        }
    }
    h
}

#[cfg(test)]
#[path = "overlay_map_vote_tests.rs"]
mod tests;
