//! The companion's Map vote page (companion-spec.md section 6).
//!
//! One card per candidate map, in the order the status file lists the
//! names, never re-sorted here. Today the reader lists them in its own
//! catalog order, not left to right on screen; the page follows whatever
//! order it publishes. Each card: the map name with the map record pill,
//! the mode as muted text, then the player's best heroes on that map as
//! pills. The maths is [`crate::per_map`]; this file turns it into words
//! and draws them.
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
    /// "Your record on Havana: 5-6-1, 42%". Not drawn: iced 0.14 has no
    /// accessibility API, so this is kept for a later accessibility layer.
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
    /// The full name, and the rate or the small-sample phrase. Not drawn:
    /// iced 0.14 has no accessibility API, so this is kept for a later
    /// accessibility layer, and the full names behind the short names are
    /// not shown anywhere today.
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

/// The vote names for the Map vote page. A current live map vote wins.
/// After that stage goes stale or moves on, the names remembered for
/// this Overwatch game are used. Reads only. Auto-advance does not
/// call this.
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
    let live = crate::daemon::read_pid(data_dir).and_then(|pid| {
        let stage = read_companion_stage(data_dir, pid)?;
        (stage.kind == StageKind::MapVote && stage_is_current(stage.seen, now, poll))
            .then_some(stage.maps)
    });
    if live.as_ref().is_some_and(|maps| vote_maps_read(maps)) {
        return live;
    }
    // Manual paging later in the same game: the live vote stage may be
    // stale or gone. Auto-advance still uses only the live stage.
    stat_tracker::companion_game::vote_maps(data_dir, now).or(live)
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

pub(crate) const PILL_H: u32 = 26;
pub(crate) const PILL_GAP: u32 = 6;
/// Room for pills in a card: 360 less the panel and card padding (12 px
/// each side) and their 1 px borders. iced draws a border inside the box,
/// so the 2 px for borders only makes the estimate wrap a little sooner.
const PILL_ROW_W: f32 = (360 - 2 * 12 - 2 * 12 - 2) as f32;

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

pub(crate) fn hero_pill_view(h: &HeroPill) -> Element<'_, OverlayViewMessage> {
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

/// Urbanist units per em (the bundled Urbanist-Medium and Urbanist-Bold).
const UNITS_PER_EM: f32 = 2000.0;

/// Horizontal advance of `c` in Urbanist, in font units: (Medium, Bold).
/// Read from the hmtx tables of the bundled fonts at
/// crates/stat-tracker-ui/fonts, except the down mark (see its row). The
/// list covers every character in a hero display name (after the
/// short-name map) and in a pill value.
fn urbanist_units(c: char) -> (u32, u32) {
    match c {
        ' ' => (480, 480),
        '.' => (396, 456),
        '0' => (1198, 1210),
        '1' => (582, 667),
        '2' => (1111, 1146),
        '3' => (998, 1025),
        '4' => (1118, 1162),
        '5' => (1123, 1151),
        '6' => (1085, 1100),
        '7' => (1081, 1101),
        '8' => (1067, 1092),
        '9' => (1071, 1099),
        '%' => (1372, 1520),
        // The up mark's advances. The down mark is 1179 and 1227 in the
        // fonts, so sharing the row makes it 1 unit wide, never narrow.
        '\u{2191}' | '\u{2193}' => (1180, 1228),
        'A' => (1394, 1463),
        'B' => (1139, 1177),
        'C' => (1398, 1398),
        'D' => (1343, 1344),
        'E' => (1082, 1099),
        'F' => (962, 968),
        'G' => (1497, 1497),
        'H' => (1276, 1310),
        'I' => (481, 550),
        'J' => (837, 893),
        'K' => (1108, 1178),
        'L' => (1021, 1049),
        'M' => (1809, 1875),
        'O' => (1500, 1500),
        'P' => (1071, 1111),
        'Q' => (1561, 1574),
        'R' => (1154, 1219),
        'S' => (1104, 1122),
        'T' => (1259, 1260),
        'V' => (1363, 1502),
        'W' => (1758, 1874),
        'Z' => (1292, 1292),
        'a' => (1216, 1240),
        'b' => (1217, 1242),
        'c' => (1019, 1020),
        'd' => (1217, 1242),
        'e' => (1117, 1119),
        'f' => (692, 732),
        'g' => (1196, 1229),
        'h' => (1089, 1118),
        'i' => (421, 490),
        'j' => (460, 490),
        'k' => (1017, 1075),
        'l' => (441, 510),
        'm' => (1777, 1777),
        'n' => (1089, 1118),
        'o' | '\u{f6}' => (1120, 1120),
        'p' => (1216, 1240),
        'r' => (737, 773),
        's' => (863, 869),
        't' => (700, 717),
        'u' | '\u{fa}' => (1049, 1078),
        'v' => (1082, 1170),
        'w' => (1657, 1709),
        'y' => (1077, 1151),
        'z' => (1014, 1014),
        // Anything else: the widest glyph in the font plus the largest
        // positive kerning pair, so an unknown hero name is never narrow.
        // That bound is Urbanist's own. A character Urbanist lacks is drawn
        // by a system fallback font, whose advance it does not cover; no
        // hero name today has such a character.
        _ => (2130 + 191, 2175 + 219),
    }
}

/// Width of `s` in Urbanist Medium (`bold` false) or Bold (`bold` true) at
/// `SIZE_META`, from the advance table.
pub(crate) fn text_width(s: &str, bold: bool) -> f32 {
    let units: u32 = s
        .chars()
        .map(|c| {
            let (medium, bold_units) = urbanist_units(c);
            if bold { bold_units } else { medium }
        })
        .sum();
    units as f32 * SIZE_META / UNITS_PER_EM
}

/// Space around the two texts in a hero pill: the 5 px gap between name
/// and value, and 10 px padding on each side. The 1 px border is drawn
/// inside the pill, so it takes no layout width.
const PILL_CHROME: f32 = 5.0 + 2.0 * 10.0;

/// Width of a hero pill as laid out: the name in Medium, the value in
/// Bold, both at 13 px, plus [`PILL_CHROME`]. Uses the font's own
/// advances and leaves out kerning. Urbanist has positive kerning pairs
/// (up to +191 units in Medium, +219 in Bold), so this is never narrower
/// than the drawn pill only for the shipped names and values (checked by
/// the test, which allows f32 rounding of a few millionths of a pixel).
/// For a character not in the table, the fallback allows for the largest
/// positive pair.
fn pill_width(h: &HeroPill) -> f32 {
    text_width(&h.name, false) + text_width(&h.value, true) + PILL_CHROME
}

/// Pill rows a card needs at 360 px.
pub fn pill_rows(heroes: &[HeroPill]) -> u32 {
    let mut rows = 0;
    let mut used = 0.0;
    let gap = PILL_GAP as f32;
    for h in heroes {
        let w = pill_width(h).min(PILL_ROW_W);
        // iced wraps a row when the next child ends past the width, the
        // same strict comparison.
        if rows == 0 || used + gap + w > PILL_ROW_W {
            rows += 1;
            used = w;
        } else {
            used += gap + w;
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
                    // The card column's 2 px spacing before the pill block,
                    // the block's 6 px top padding, then the pill rows.
                    h += 2 + 6 + rows * PILL_H + (rows - 1) * PILL_GAP;
                }
            }
        }
    }
    h
}

#[cfg(test)]
#[path = "overlay_map_vote_tests.rs"]
mod tests;
