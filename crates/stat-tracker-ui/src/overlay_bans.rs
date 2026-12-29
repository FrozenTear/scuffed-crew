//! The companion's Bans and picks page (companion-spec.md sections 1 and 4).
//!
//! Shown after the map is locked, through pick and ban. The locked map is
//! the card title. "Picks on this map" uses the same coloured pills as Map
//! vote. The ban hint card lists past results when a hero was banned on
//! this map: all read bans count, own and enemy, and "Your ban" is words
//! plus an accent tint. Rates are historical hints, never a suggestion of
//! who to ban.
//!
//! Live play reads the locked map name from the current hero ban or hero
//! select stage in the status file. A missing, unknown, empty, stale or
//! disagreeing name shows muted copy and no percents. `--fixture sample`
//! pins Circuit Royal so QA can open the filled page.

use std::path::Path;
use std::time::Duration;

use iced::widget::{column, container, row, text};
use iced::{Alignment, Background, Border, Element, Fill, Padding};

use crate::aggregate::Record;
use crate::cli::FixtureKind;
use crate::heroes_banned::{game_bans, hero_role};
use crate::model::{Game, Outcome, Role};
use crate::overlay::OverlayViewMessage;
use crate::overlay_map_vote::{self, HeroPill};
use crate::overlay_pages::{Page, PageState};
use crate::per_map::{self, HERO_MIN};
use crate::small_sample::{RATE_MIN, decided, not_enough, not_enough_after};
use crate::theme::{
    self, ACCENT, ACCENT_SOFT, FONT_BOLD, FONT_EXTRABOLD, FONT_MEDIUM, FONT_SEMIBOLD, SIZE_BODY,
    SIZE_LABEL, SIZE_META, SIZE_TITLE, TEXT, TEXT_2, TEXT_3,
};

/// Per-map ban rates need this many decided games (companion-spec section 4).
pub const BAN_MIN: usize = HERO_MIN;
/// Ban hint rows on the card.
pub const HINT_ROWS_MAX: usize = 3;
/// Hero pills under "Picks on this map".
pub const PICKS_MAX: usize = overlay_map_vote::HERO_PILLS_MAX;
/// Maps in the More maps list.
pub const MORE_MAPS_MAX: usize = 5;

pub const PICKS_LABEL: &str = "Picks on this map";
pub const HINTS_LABEL: &str = "Ban hints on this map";
pub const MAP_LOCKED: &str = "map locked";
pub const MAP_NOT_READ: &str = "The locked map was not read.";
pub const NO_BANS: &str = "No ban reads on this map yet.";
pub const READER_OFF: &str = "The bans and picks reader is off in Settings, Capture and reading.";
pub const YOUR_BAN: &str = "Your ban";
pub const THIS_MAP: &str = "This map";
pub const MORE_MAPS: &str = "More maps";
pub const ALL_MAPS: &str = "All maps";
pub const NO_PICKS: &str = "No picks on this map yet.";

/// The locked map as the page titles it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockedMap {
    pub name: String,
    pub mode: &'static str,
}

/// One ban hint row.
#[derive(Debug, Clone, PartialEq)]
pub struct BanHintRow {
    pub hero: String,
    pub role: Role,
    pub record: String,
    /// Whole percent, or `None` under the per-map floor.
    pub rate: Option<i64>,
    /// "Not enough games (n of 5)" when [`Self::rate`] is `None`.
    pub under_floor: Option<String>,
    /// All-maps line when this map is under the floor.
    pub all_maps: Option<String>,
    /// Own-team bans of this hero on this map. The tag shows when above 0.
    pub your_ban: usize,
}

/// One map in the More maps list.
#[derive(Debug, Clone, PartialEq)]
pub struct MoreMapRow {
    pub map: String,
    pub value: String,
    pub this_map: bool,
}

/// What the page draws.
#[derive(Debug, Clone, PartialEq)]
pub struct BansPicksPage {
    pub locked: Option<LockedMap>,
    pub picks: Vec<HeroPill>,
    pub hint_intro: Option<String>,
    pub hints: Vec<BanHintRow>,
    pub empty: Option<String>,
    pub elsewhere: Option<String>,
    pub more_maps_hero: Option<String>,
    pub more_maps: Vec<MoreMapRow>,
    pub more_maps_open: bool,
    pub missing_map: Option<String>,
}

impl Default for BansPicksPage {
    fn default() -> Self {
        Self {
            locked: None,
            picks: Vec::new(),
            hint_intro: None,
            hints: Vec::new(),
            empty: None,
            elsewhere: None,
            more_maps_hero: None,
            more_maps: Vec::new(),
            more_maps_open: false,
            missing_map: Some(MAP_NOT_READ.into()),
        }
    }
}

/// Past-results cue for the locked map.
pub fn hint_intro(map: &str) -> String {
    format!("Past results when this hero was banned on {map}, not a suggestion of who to ban.")
}

/// Games that can feed a hint: decided, known map.
pub fn decided_games(games: &[Game]) -> Vec<&Game> {
    games
        .iter()
        .filter(|g| g.outcome != Outcome::Unknown)
        .collect()
}

fn bump(r: &mut Record, outcome: Outcome) {
    r.games += 1;
    match outcome {
        Outcome::Win => r.wins += 1,
        Outcome::Loss => r.losses += 1,
        Outcome::Draw => r.draws += 1,
        Outcome::Unknown => {}
    }
}

fn empty_record() -> Record {
    Record {
        games: 0,
        wins: 0,
        losses: 0,
        draws: 0,
    }
}

#[derive(Debug, Clone)]
struct BanAgg {
    hero: &'static str,
    record: Record,
    own: usize,
}

fn known_map_name(raw: &str) -> Option<&str> {
    let t = raw.trim();
    stat_tracker::parse::map_is_known(t).then_some(t)
}

/// Count bans for `hero` on `map` (`None` = all maps).
fn ban_aggs(games: &[&Game], map: Option<&str>) -> Vec<BanAgg> {
    let mut out: Vec<BanAgg> = Vec::new();
    for g in games {
        if let Some(map) = map
            && known_map_name(&g.map_name) != Some(map)
        {
            continue;
        }
        for (hero, sides) in game_bans(g) {
            let at = match out.iter().position(|r| r.hero == hero) {
                Some(i) => i,
                None => {
                    out.push(BanAgg {
                        hero,
                        record: empty_record(),
                        own: 0,
                    });
                    out.len() - 1
                }
            };
            bump(&mut out[at].record, g.outcome);
            if sides.own {
                out[at].own += 1;
            }
        }
    }
    out
}

fn rate_on(record: &Record, floor: usize) -> Option<i64> {
    per_map::rate_from(record, floor)
}

fn all_maps_line(record: &Record) -> String {
    match rate_on(record, RATE_MIN) {
        Some(pct) => format!("{ALL_MAPS}: {pct}%"),
        None => not_enough_after(ALL_MAPS, decided(record), RATE_MIN),
    }
}

fn hint_row(on_map: &BanAgg, all_maps: Option<&BanAgg>) -> BanHintRow {
    let n = decided(&on_map.record);
    match rate_on(&on_map.record, BAN_MIN) {
        Some(pct) => BanHintRow {
            hero: on_map.hero.to_string(),
            role: hero_role(on_map.hero),
            record: on_map.record.wl_label(),
            rate: Some(pct),
            under_floor: None,
            all_maps: None,
            your_ban: on_map.own,
        },
        None => BanHintRow {
            hero: on_map.hero.to_string(),
            role: hero_role(on_map.hero),
            record: on_map.record.wl_label(),
            rate: None,
            under_floor: Some(not_enough(n, BAN_MIN)),
            all_maps: Some(all_maps_line(
                all_maps.map(|a| &a.record).unwrap_or(&on_map.record),
            )),
            your_ban: on_map.own,
        },
    }
}

fn rank_hints(rows: &mut [BanAgg]) {
    rows.sort_by(|a, b| {
        let ar = rate_on(&a.record, BAN_MIN);
        let br = rate_on(&b.record, BAN_MIN);
        br.is_some()
            .cmp(&ar.is_some())
            .then_with(|| br.cmp(&ar))
            .then_with(|| decided(&b.record).cmp(&decided(&a.record)))
            .then_with(|| a.hero.cmp(b.hero))
    });
}

/// Ban hints for the locked map, ranked and capped.
pub fn ban_hints(games: &[&Game], map: &str) -> Vec<BanHintRow> {
    let mut on_map = ban_aggs(games, Some(map));
    on_map.retain(|r| decided(&r.record) > 0);
    rank_hints(&mut on_map);
    let all = ban_aggs(games, None);
    on_map
        .into_iter()
        .take(HINT_ROWS_MAX)
        .map(|row| {
            let all_row = all.iter().find(|a| a.hero == row.hero);
            hint_row(&row, all_row)
        })
        .collect()
}

fn maps_for_hero(games: &[&Game], hero: &str) -> Vec<(String, Record)> {
    let mut out: Vec<(String, Record)> = Vec::new();
    for g in games {
        let Some(map) = known_map_name(&g.map_name) else {
            continue;
        };
        if !game_bans(g).iter().any(|(h, _)| *h == hero) {
            continue;
        }
        let at = match out.iter().position(|(m, _)| m == map) {
            Some(i) => i,
            None => {
                out.push((map.to_string(), empty_record()));
                out.len() - 1
            }
        };
        bump(&mut out[at].1, g.outcome);
    }
    out
}

/// Keep the top [`MORE_MAPS_MAX`] maps, and always keep the locked map so
/// the list can mark it `This map` even when it is under the floor.
fn cap_more_maps(mut maps: Vec<(String, Record)>, locked: &str) -> Vec<(String, Record)> {
    rank_more_maps(&mut maps);
    let locked_row = maps.iter().find(|(m, _)| m == locked).cloned();
    let mut top: Vec<(String, Record)> = maps.into_iter().take(MORE_MAPS_MAX).collect();
    if let Some(row) = locked_row
        && !top.iter().any(|(m, _)| m == locked)
    {
        if top.len() == MORE_MAPS_MAX {
            top.pop();
        }
        top.push(row);
        rank_more_maps(&mut top);
    }
    top
}

fn rank_more_maps(rows: &mut [(String, Record)]) {
    rows.sort_by(|a, b| {
        let ar = rate_on(&a.1, BAN_MIN);
        let br = rate_on(&b.1, BAN_MIN);
        br.is_some()
            .cmp(&ar.is_some())
            .then_with(|| br.cmp(&ar))
            .then_with(|| decided(&b.1).cmp(&decided(&a.1)))
            .then_with(|| a.0.cmp(&b.0))
    });
}

/// Elsewhere cue and More maps list for the first hint hero that has a
/// rated map other than the locked one, else the top row.
pub fn map_context(
    games: &[&Game],
    locked: &str,
    hints: &[BanHintRow],
) -> (Option<String>, Option<String>, Vec<MoreMapRow>) {
    let hero = hints
        .iter()
        .find_map(|row| {
            let maps = maps_for_hero(games, &row.hero);
            maps.iter()
                .any(|(m, r)| m != locked && rate_on(r, BAN_MIN).is_some())
                .then_some(row.hero.as_str())
        })
        .or_else(|| hints.first().map(|r| r.hero.as_str()));
    let Some(hero) = hero else {
        return (None, None, Vec::new());
    };
    let mut maps = maps_for_hero(games, hero);
    rank_more_maps(&mut maps);
    let elsewhere = maps
        .iter()
        .find(|(m, r)| m != locked && rate_on(r, BAN_MIN).is_some())
        .map(|(m, _)| format!("Elsewhere: {hero} is highest on {m}."));
    let more: Vec<MoreMapRow> = cap_more_maps(maps, locked)
        .into_iter()
        .map(|(map, record)| {
            let this_map = map == locked;
            let value = match rate_on(&record, BAN_MIN) {
                Some(pct) => format!("{pct}%"),
                None => not_enough(decided(&record), BAN_MIN),
            };
            MoreMapRow {
                map,
                value,
                this_map,
            }
        })
        .collect();
    (elsewhere, Some(hero.to_string()), more)
}

fn empty_line(reader_on: bool) -> String {
    if reader_on {
        NO_BANS.into()
    } else {
        format!("{NO_BANS} {READER_OFF}")
    }
}

/// The page for `games` and an optional locked map name.
pub fn build_page(
    games: &[Game],
    locked: Option<&str>,
    reader_on: bool,
    more_maps_open: bool,
) -> BansPicksPage {
    let Some(name) = locked.and_then(known_map_name) else {
        return BansPicksPage {
            missing_map: Some(MAP_NOT_READ.into()),
            ..BansPicksPage::default()
        };
    };
    let mode = stat_tracker::parse::map_mode(name).unwrap_or("");
    let decided = decided_games(games);
    let stats = per_map::map_stats(&decided);
    let map_stats = per_map::stats_for(&stats, name);
    let picks: Vec<HeroPill> = per_map::best_heroes(&map_stats, PICKS_MAX)
        .into_iter()
        .map(overlay_map_vote::hero_pill)
        .collect();
    let hints = ban_hints(&decided, name);
    let empty = hints.is_empty().then(|| empty_line(reader_on));
    let (elsewhere, more_maps_hero, more_maps) = if hints.is_empty() {
        (None, None, Vec::new())
    } else {
        map_context(&decided, name, &hints)
    };
    BansPicksPage {
        locked: Some(LockedMap {
            name: name.to_string(),
            mode,
        }),
        picks,
        hint_intro: Some(hint_intro(name)),
        hints,
        empty,
        elsewhere,
        more_maps_hero,
        more_maps,
        more_maps_open,
        missing_map: None,
    }
}

/// Locked map name for this companion tick.
///
/// Sample fixture pins Circuit Royal. Live play reads a single known map
/// from a current hero ban or hero select stage when the status file
/// carries one. After that stage goes stale or the match starts, the map
/// remembered for this Overwatch game is used.
/// [`crate::companion_keys::companion_has_more_maps`] uses this same
/// function, so More maps and the card stay on one source. Anything else
/// (missing file, wrong pid, empty list, unknown name, more than one
/// name, or memory that is not this game) is unread.
pub fn locked_map_name(
    data_dir: &Path,
    pages: &PageState,
    fixture: Option<FixtureKind>,
    now: i64,
    poll: Duration,
) -> Option<String> {
    if fixture == Some(FixtureKind::Sample) {
        return Some(crate::fixtures_companion::LOCKED_MAP.into());
    }
    if pages.page != Page::BansAndPicks {
        return None;
    }
    use stat_tracker::companion_stage::{StageKind, read_companion_stage, stage_is_current};
    let live = crate::daemon::read_pid(data_dir).and_then(|pid| {
        let stage = read_companion_stage(data_dir, pid)?;
        if !matches!(stage.kind, StageKind::HeroBan | StageKind::HeroSelect) {
            return None;
        }
        if !stage_is_current(stage.seen, now, poll) {
            return None;
        }
        let mut names: Vec<String> = Vec::new();
        for raw in &stage.maps {
            let Some(name) = known_map_name(raw) else {
                continue;
            };
            if !names.iter().any(|n| n == name) {
                names.push(name.to_string());
            }
        }
        (names.len() == 1).then(|| names.remove(0))
    });
    if live.is_some() {
        return live;
    }
    // Manual paging later in the same game, including after a restart.
    // Auto-advance still uses only the live stage.
    stat_tracker::companion_game::locked_map(data_dir, now)
}

/// Every string the page draws, in order.
#[cfg(test)]
pub fn page_strings(page: &BansPicksPage) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(line) = &page.missing_map {
        out.push(line.clone());
        return out;
    }
    if let Some(locked) = &page.locked {
        out.push(locked.name.clone());
        if !locked.mode.is_empty() {
            out.push(format!("{} · {MAP_LOCKED}", locked.mode));
        }
    }
    out.push(PICKS_LABEL.to_string());
    if page.picks.is_empty() {
        out.push(NO_PICKS.to_string());
    } else {
        for p in &page.picks {
            out.push(p.name.clone());
            out.push(p.value.clone());
        }
    }
    out.push(HINTS_LABEL.to_string());
    if let Some(intro) = &page.hint_intro {
        out.push(intro.clone());
    }
    if let Some(empty) = &page.empty {
        out.push(empty.clone());
    }
    for h in &page.hints {
        out.push(h.role.label().to_string());
        out.push(h.hero.clone());
        out.push(h.record.clone());
        if let Some(pct) = h.rate {
            out.push(format!("{pct}%"));
        }
        if let Some(line) = &h.under_floor {
            out.push(line.clone());
        }
        if let Some(line) = &h.all_maps {
            out.push(line.clone());
        }
        if h.your_ban > 0 {
            out.push(format!("{YOUR_BAN} {}", h.your_ban));
        }
    }
    if let Some(line) = &page.elsewhere {
        out.push(line.clone());
    }
    if page.more_maps_hero.is_some() {
        out.push(MORE_MAPS.to_string());
    }
    if page.more_maps_open {
        for m in &page.more_maps {
            out.push(m.map.clone());
            out.push(m.value.clone());
            if m.this_map {
                out.push(THIS_MAP.to_string());
            }
        }
    }
    out
}

fn your_ban_tag(n: usize) -> Element<'static, OverlayViewMessage> {
    container(
        text(format!("{YOUR_BAN} {n}"))
            .size(SIZE_LABEL)
            .font(FONT_SEMIBOLD)
            .color(TEXT),
    )
    .padding(Padding::from([2, 8]))
    .style(|_t| container::Style {
        background: Some(Background::Color(ACCENT_SOFT)),
        border: Border {
            color: ACCENT,
            width: 1.0,
            radius: theme::RADIUS_CHIP.into(),
        },
        ..container::Style::default()
    })
    .into()
}

fn hint_row_view(h: &BanHintRow) -> Element<'_, OverlayViewMessage> {
    let mut left = column![
        text(h.role.label().to_ascii_uppercase())
            .size(SIZE_LABEL)
            .font(FONT_SEMIBOLD)
            .color(theme::role_color(h.role)),
        text(h.hero.as_str())
            .size(SIZE_BODY)
            .font(FONT_BOLD)
            .color(TEXT),
        text(h.record.as_str())
            .size(SIZE_META)
            .font(FONT_MEDIUM)
            .color(TEXT_2),
    ]
    .spacing(2)
    .width(Fill);
    if h.your_ban > 0 {
        left = left.push(your_ban_tag(h.your_ban));
    }
    let right: Element<'_, OverlayViewMessage> = if let Some(pct) = h.rate {
        text(format!("{pct}%"))
            .size(SIZE_BODY)
            .font(FONT_BOLD)
            .color(TEXT)
            .into()
    } else {
        let mut col = column![].spacing(2).align_x(Alignment::End);
        if let Some(line) = &h.under_floor {
            col = col.push(
                text(line.as_str())
                    .size(SIZE_META)
                    .font(FONT_MEDIUM)
                    .color(TEXT_3),
            );
        }
        if let Some(line) = &h.all_maps {
            col = col.push(
                text(line.as_str())
                    .size(SIZE_META)
                    .font(FONT_MEDIUM)
                    .color(TEXT_3),
            );
        }
        col.into()
    };
    row![left, right]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Fill)
        .into()
}

fn picks_view(page: &BansPicksPage) -> Element<'_, OverlayViewMessage> {
    let mut col = column![
        text(PICKS_LABEL.to_ascii_uppercase())
            .size(SIZE_LABEL)
            .font(FONT_SEMIBOLD)
            .color(TEXT_3),
    ]
    .spacing(6)
    .width(Fill);
    if page.picks.is_empty() {
        col = col.push(
            text(NO_PICKS)
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_3),
        );
    } else {
        let pills = page
            .picks
            .iter()
            .fold(row![].spacing(overlay_map_vote::PILL_GAP as f32), |r, h| {
                r.push(overlay_map_vote::hero_pill_view(h))
            })
            .wrap()
            .vertical_spacing(overlay_map_vote::PILL_GAP as f32);
        col = col.push(pills);
    }
    col.into()
}

/// The page body between the page indicator and the footer.
pub fn view(page: &BansPicksPage) -> Element<'_, OverlayViewMessage> {
    if let Some(line) = &page.missing_map {
        return column![
            text(line.as_str())
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_3)
                .width(Fill),
        ]
        .width(Fill)
        .into();
    }
    let mut col = column![].spacing(theme::GRID_GAP).width(Fill);
    if let Some(locked) = &page.locked {
        col = col.push(
            text(locked.name.as_str())
                .size(SIZE_TITLE)
                .font(FONT_EXTRABOLD)
                .color(TEXT)
                .width(Fill),
        );
        if !locked.mode.is_empty() {
            col = col.push(
                text(format!("{} · {MAP_LOCKED}", locked.mode))
                    .size(SIZE_META)
                    .font(FONT_MEDIUM)
                    .color(TEXT_3),
            );
        }
    }
    col = col.push(picks_view(page));
    let mut hints = column![
        text(HINTS_LABEL.to_ascii_uppercase())
            .size(SIZE_LABEL)
            .font(FONT_SEMIBOLD)
            .color(TEXT_3),
    ]
    .spacing(8)
    .width(Fill);
    if let Some(intro) = &page.hint_intro {
        hints = hints.push(
            text(intro.as_str())
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_2)
                .width(Fill),
        );
    }
    if let Some(empty) = &page.empty {
        hints = hints.push(
            text(empty.as_str())
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_3)
                .width(Fill),
        );
    }
    for h in &page.hints {
        hints = hints.push(hint_row_view(h));
    }
    if let Some(line) = &page.elsewhere {
        hints = hints.push(
            text(line.as_str())
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_2)
                .width(Fill),
        );
    }
    if page.more_maps_hero.is_some() {
        hints = hints.push(
            text(MORE_MAPS)
                .size(SIZE_META)
                .font(FONT_SEMIBOLD)
                .color(TEXT_2),
        );
    }
    if page.more_maps_open {
        for m in &page.more_maps {
            let mut line = row![
                text(m.map.as_str())
                    .size(SIZE_META)
                    .font(FONT_MEDIUM)
                    .color(TEXT)
                    .width(Fill),
            ]
            .spacing(8)
            .align_y(Alignment::Center);
            if m.this_map {
                line = line.push(
                    container(
                        text(THIS_MAP)
                            .size(SIZE_LABEL)
                            .font(FONT_SEMIBOLD)
                            .color(TEXT),
                    )
                    .padding(Padding::from([2, 8]))
                    .style(|_t| container::Style {
                        background: Some(Background::Color(ACCENT_SOFT)),
                        border: Border {
                            color: ACCENT,
                            width: 1.0,
                            radius: theme::RADIUS_CHIP.into(),
                        },
                        ..container::Style::default()
                    }),
                );
            }
            line = line.push(
                text(m.value.as_str())
                    .size(SIZE_META)
                    .font(FONT_BOLD)
                    .color(if m.value.contains('%') { TEXT } else { TEXT_3 }),
            );
            hints = hints.push(line);
        }
    }
    col = col.push(
        container(hints)
            .padding(theme::PAD_INNER)
            .width(Fill)
            .style(theme::surface_panel),
    );
    col.into()
}

/// Inner width of copy in the hints card: 360 less the overlay pad, the
/// card pad, and the 1 px borders on both sides.
const HINTS_TEXT_W: f32 = (360 - 2 * 12 - 2 * 12 - 2) as f32;
/// One wrapped Urbanist 13 px line, matching the Map vote intro budget.
const META_LINE_H: u32 = 18;

/// Word-wrap line count for Urbanist Medium at [`SIZE_META`]. Unknown
/// glyphs use the wide fallback, so the count is never short.
pub(crate) fn wrapped_meta_lines(text: &str, max_w: f32) -> u32 {
    let mut lines = 1u32;
    let mut used = 0.0;
    let space = overlay_map_vote::text_width(" ", false);
    for word in text.split_whitespace() {
        let w = overlay_map_vote::text_width(word, false);
        if used > 0.0 && used + space + w > max_w {
            lines += 1;
            used = w;
        } else if used > 0.0 {
            used += space + w;
        } else {
            used = w;
        }
    }
    lines.max(1)
}

fn wrapped_meta_height(text: &str) -> u32 {
    wrapped_meta_lines(text, HINTS_TEXT_W) * META_LINE_H
}

/// Height of [`view`], for the layer surface.
pub fn body_height(page: &BansPicksPage) -> u32 {
    if page.missing_map.is_some() {
        return 18;
    }
    let mut h = 24 + 2 + 18;
    h += 16 + 6;
    if page.picks.is_empty() {
        h += 18;
    } else {
        let rows = overlay_map_vote::pill_rows(&page.picks).max(1);
        h += rows * overlay_map_vote::PILL_H + (rows - 1) * overlay_map_vote::PILL_GAP;
    }
    h += 12 + 24 + 16;
    if let Some(intro) = &page.hint_intro {
        h += wrapped_meta_height(intro);
    }
    if let Some(empty) = &page.empty {
        h += wrapped_meta_height(empty);
    }
    for row in &page.hints {
        h += 8 + 52;
        if row.your_ban > 0 {
            h += 18;
        }
        if row.under_floor.is_some() {
            h += 16;
        }
    }
    if let Some(line) = &page.elsewhere {
        h += wrapped_meta_height(line);
    }
    if page.more_maps_hero.is_some() {
        h += 18;
    }
    if page.more_maps_open {
        for row in &page.more_maps {
            h += more_map_row_height(row);
        }
    }
    h
}

/// Height of one More maps row: the map name may wrap beside the value
/// and the optional This map tag.
pub(crate) fn more_map_row_height(row: &MoreMapRow) -> u32 {
    let mut reserved = overlay_map_vote::text_width(&row.value, true) + 8.0;
    if row.this_map {
        reserved += overlay_map_vote::text_width(THIS_MAP, true) + 16.0 + 2.0 + 8.0;
    }
    let name_w = (HINTS_TEXT_W - reserved).max(48.0);
    let lines = wrapped_meta_lines(&row.map, name_w);
    let name_h = lines * META_LINE_H;
    if row.this_map {
        name_h.max(20)
    } else {
        name_h.max(META_LINE_H)
    }
}

#[cfg(test)]
#[path = "overlay_bans_tests.rs"]
mod tests;
