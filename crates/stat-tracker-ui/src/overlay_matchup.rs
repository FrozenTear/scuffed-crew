//! The companion's Matchup page (companion-spec.md sections 1 and 4).
//!
//! Shown after the match is going, if the player has left Tonight. The
//! locked map titles the card. Win rate uses the current hero on that
//! map, or the most played hero when the current hero is unknown, with
//! the companion per-map floor of 5 decided games. Ban hints reuse the
//! Bans and picks ranking and small-sample copy, drawn as a compact
//! strip. Against-enemy and teammate-pairing sections stay hidden until
//! that data exists.
//!
//! Live play reads the locked map from a current hero ban or hero select
//! stage, then from the live unfinished `active_game.json`. The daemon
//! binds the lock map to the session that lock belongs to. Carry needs
//! that session_id to match the live unfinished game from the live
//! daemon. A leftover lock from an earlier session, a sealed game, a
//! dead daemon, match end, or a new map vote does not carry. A live game
//! with no lock stage still shows its Tab map and hero. `--fixture sample`
//! pins Circuit Royal and Widowmaker.
//!
//! When the opt-in HUD hero reader has confirmed a hero for this open
//! session, that name is used first. Otherwise the Tab hero is used.

use std::path::Path;
use std::time::Duration;

use chrono::{DateTime, Utc};
use iced::widget::{column, container, row, text};
use iced::{Alignment, Background, Border, Element, Fill, Padding};

use crate::aggregate::hero_key;
use crate::cli::FixtureKind;
use crate::model::{Game, Outcome};
use crate::overlay::OverlayViewMessage;
use crate::overlay_bans::{self, BanHintRow, LockedMap};
use crate::overlay_map_vote::short_hero;
use crate::overlay_pages::{Page, PageState};
use crate::per_map::{self, HERO_MIN};
use crate::small_sample::{RATE_MIN, decided, not_enough, not_enough_after};
use crate::theme::{
    self, ACCENT, ACCENT_SOFT, FONT_BOLD, FONT_EXTRABOLD, FONT_MEDIUM, FONT_SEMIBOLD, SIZE_BODY,
    SIZE_LABEL, SIZE_META, SIZE_TITLE, TEXT, TEXT_2, TEXT_3,
};

/// Per-map play rates need this many decided games (companion-spec section 4).
pub const PLAY_MIN: usize = HERO_MIN;

pub const PLAY_LABEL: &str = "On this map, this hero";
pub const HINTS_LABEL: &str = overlay_bans::HINTS_LABEL;
pub const MAP_NOT_READ: &str = overlay_bans::MAP_NOT_READ;
pub const HERO_NOT_READ: &str = "The hero was not read.";
pub const YOUR_BAN: &str = overlay_bans::YOUR_BAN;
pub const ALL_MAPS: &str = overlay_bans::ALL_MAPS;

/// Sample companion current hero, matching the Matchup frame.
pub const SAMPLE_HERO: &str = "Widowmaker";

/// Win rate with the current or most played hero on the locked map.
#[derive(Debug, Clone, PartialEq)]
pub struct HeroPlay {
    /// Full display name.
    pub hero: String,
    /// Short name drawn in the chip.
    pub chip: String,
    pub record: String,
    /// Whole percent, or `None` under the per-map floor.
    pub rate: Option<i64>,
    /// "Not enough games (n of 5)" when [`Self::rate`] is `None`.
    pub under_floor: Option<String>,
    /// All-maps line when this map is under the floor.
    pub all_maps: Option<String>,
}

/// What the page draws.
#[derive(Debug, Clone, PartialEq)]
pub struct MatchupPage {
    pub locked: Option<LockedMap>,
    pub play: Option<HeroPlay>,
    pub hint_intro: Option<String>,
    pub hints: Vec<BanHintRow>,
    pub empty: Option<String>,
    pub missing_map: Option<String>,
    pub missing_hero: Option<String>,
}

impl Default for MatchupPage {
    fn default() -> Self {
        Self {
            locked: None,
            play: None,
            hint_intro: None,
            hints: Vec::new(),
            empty: None,
            missing_map: Some(MAP_NOT_READ.into()),
            missing_hero: None,
        }
    }
}

fn known_map_name(raw: &str) -> Option<&str> {
    let t = raw.trim();
    stat_tracker::parse::map_is_known(t).then_some(t)
}

fn known_hero_name(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() || stat_tracker::parse::hero_is_unknown_label(t) {
        return None;
    }
    let key = hero_key(t);
    if stat_tracker::parse::hero_is_unknown_label(&key) {
        return None;
    }
    scuffed_types::hero_key_to_name(&key)
        .map(str::to_string)
        .or_else(|| {
            scuffed_types::HERO_NAMES
                .iter()
                .any(|h| h.display == key)
                .then_some(key)
        })
}

/// Stadium never counts in main averages. Other queues stay, matching
/// the companion pages' season window with Stadium left out.
pub fn counts_in_main_averages(game: &Game) -> bool {
    if game.rank_slot.is_some_and(|slot| slot.queue.is_stadium()) {
        return false;
    }
    !matches!(
        stat_tracker::parse::map_mode(game.map_name.trim()),
        Some("Stadium")
    )
}

/// Games Matchup counts: decided, known map, not Stadium.
pub fn matchup_games(games: &[Game]) -> Vec<&Game> {
    overlay_bans::decided_games(games)
        .into_iter()
        .filter(|g| counts_in_main_averages(g))
        .collect()
}

fn hero_record(games: &[&Game], map: Option<&str>, hero: &str) -> crate::aggregate::Record {
    let mut record = crate::aggregate::Record {
        games: 0,
        wins: 0,
        losses: 0,
        draws: 0,
    };
    for g in games {
        if let Some(map) = map
            && known_map_name(&g.map_name) != Some(map)
        {
            continue;
        }
        if hero_key(&g.hero) != hero {
            continue;
        }
        record.games += 1;
        match g.outcome {
            Outcome::Win => record.wins += 1,
            Outcome::Loss => record.losses += 1,
            Outcome::Draw => record.draws += 1,
            Outcome::Unknown => {}
        }
    }
    record
}

fn all_maps_line(record: &crate::aggregate::Record) -> String {
    match per_map::rate_from(record, RATE_MIN) {
        Some(pct) => format!("{ALL_MAPS}: {pct}%"),
        None => not_enough_after(ALL_MAPS, decided(record), RATE_MIN),
    }
}

/// Most played hero on `map`: more decided games, then name.
pub fn most_played_hero(games: &[&Game], map: &str) -> Option<String> {
    let stats = per_map::map_stats(games);
    let map_stats = per_map::stats_for(&stats, map);
    let mut heroes: Vec<_> = map_stats
        .heroes
        .iter()
        .filter(|h| decided(&h.record) > 0)
        .collect();
    heroes.sort_by(|a, b| {
        decided(&b.record)
            .cmp(&decided(&a.record))
            .then_with(|| a.hero.cmp(&b.hero))
    });
    heroes.first().map(|h| h.hero.clone())
}

fn play_for(games: &[&Game], map: &str, hero: &str) -> HeroPlay {
    let on_map = hero_record(games, Some(map), hero);
    let all = hero_record(games, None, hero);
    let n = decided(&on_map);
    match per_map::rate_from(&on_map, PLAY_MIN) {
        Some(pct) => HeroPlay {
            hero: hero.to_string(),
            chip: short_hero(hero).to_string(),
            record: on_map.wl_label(),
            rate: Some(pct),
            under_floor: None,
            all_maps: None,
        },
        None => HeroPlay {
            hero: hero.to_string(),
            chip: short_hero(hero).to_string(),
            record: on_map.wl_label(),
            rate: None,
            under_floor: Some(not_enough(n, PLAY_MIN)),
            all_maps: Some(all_maps_line(&all)),
        },
    }
}

/// The page for `games`, an optional locked map, and an optional current hero.
pub fn build_page(
    games: &[Game],
    locked: Option<&str>,
    current_hero: Option<&str>,
    reader_on: bool,
) -> MatchupPage {
    let Some(name) = locked.and_then(known_map_name) else {
        return MatchupPage {
            missing_map: Some(MAP_NOT_READ.into()),
            ..MatchupPage::default()
        };
    };
    let mode = stat_tracker::parse::map_mode(name).unwrap_or("");
    let counted = matchup_games(games);
    let owned: Vec<Game> = counted.iter().map(|g| (*g).clone()).collect();
    let bans = overlay_bans::build_page(&owned, Some(name), reader_on, false);
    let hero = current_hero
        .and_then(known_hero_name)
        .or_else(|| most_played_hero(&counted, name));
    let Some(hero) = hero else {
        return MatchupPage {
            locked: Some(LockedMap {
                name: name.to_string(),
                mode,
            }),
            play: None,
            hint_intro: bans.hint_intro,
            hints: bans.hints,
            empty: bans.empty,
            missing_map: None,
            missing_hero: Some(HERO_NOT_READ.into()),
        };
    };
    MatchupPage {
        locked: Some(LockedMap {
            name: name.to_string(),
            mode,
        }),
        play: Some(play_for(&counted, name, &hero)),
        hint_intro: bans.hint_intro,
        hints: bans.hints,
        empty: bans.empty,
        missing_map: None,
        missing_hero: None,
    }
}

fn single_known_map(maps: &[String]) -> Option<String> {
    let mut names: Vec<String> = Vec::new();
    for raw in maps {
        let Some(name) = known_map_name(raw) else {
            continue;
        };
        if !names.iter().any(|n| n == name) {
            names.push(name.to_string());
        }
    }
    (names.len() == 1).then(|| names.remove(0))
}

/// Live tracker pid for Matchup. Unlike [`crate::daemon::read_pid`], the
/// process must still be the daemon. The pid file is left in place.
pub(crate) fn live_daemon_pid(data_dir: &Path) -> Option<u32> {
    let rec = crate::daemon::read_pid_record(data_dir)?;
    stat_tracker::proc_id::pid_is_live_tracker_started(rec.pid, rec.start_ticks).then_some(rec.pid)
}

fn live_stage(data_dir: &Path) -> Option<stat_tracker::companion_stage::CompanionStage> {
    let pid = live_daemon_pid(data_dir)?;
    stat_tracker::companion_stage::read_companion_stage(data_dir, pid)
}

fn lock_stage_kind(kind: stat_tracker::companion_stage::StageKind) -> bool {
    use stat_tracker::companion_stage::StageKind;
    matches!(
        kind,
        StageKind::HeroBan | StageKind::HeroSelect | StageKind::InGame
    )
}

/// Session the live daemon bound to the last lock, if the file matches
/// this pid.
fn lock_session_id(data_dir: &Path) -> Option<String> {
    let pid = live_daemon_pid(data_dir)?;
    let bytes = std::fs::read(data_dir.join("companion_lock_session.json")).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    if v.get("pid").and_then(|p| p.as_u64()) != Some(u64::from(pid)) {
        return None;
    }
    v.get("session_id")
        .and_then(|s| s.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// True when a leftover lock may still name the open session.
pub fn lock_carry_open(
    stage: &stat_tracker::companion_stage::CompanionStage,
    lock_session: Option<&str>,
    live_session: Option<&str>,
) -> bool {
    lock_stage_kind(stage.kind) && lock_session.is_some() && lock_session == live_session
}

fn parse_last_activity(v: &serde_json::Value) -> Option<DateTime<Utc>> {
    let raw = v.get("last_activity")?;
    let s = raw.as_str()?;
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

/// Live unfinished game from the current daemon.
struct LiveGame {
    map: Option<String>,
    hero: Option<String>,
    session: Option<String>,
}

/// Live unfinished game from the current daemon: map, accepted hero, and
/// when the session opened. A decided, stale, or missing file is ignored.
/// The daemon pid must be alive and match the status file when a stage
/// is present.
fn live_active_game(data_dir: &Path, window_secs: u64, now: DateTime<Utc>) -> Option<LiveGame> {
    let pid = live_daemon_pid(data_dir)?;
    if let Some(status) = stat_tracker::ocr_status::read_status(data_dir)
        && status.pid != pid
    {
        return None;
    }
    crate::overlay::live_active_game_key(data_dir, window_secs, now)?;
    let bytes = std::fs::read(data_dir.join("active_game.json")).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let _ = parse_last_activity(&v)?;
    let map = v
        .get("map")
        .and_then(|m| m.as_str())
        .and_then(known_map_name)
        .map(str::to_string);
    let hero = v
        .get("hero_auth")
        .and_then(|h| h.get("accepted_hero"))
        .and_then(|h| h.as_str())
        .and_then(known_hero_name);
    let session = v
        .get("session_id")
        .and_then(|s| s.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    Some(LiveGame { map, hero, session })
}

/// Confirmed HUD hero for this open session, from the live daemon.
/// Missing, another pid, or another session is ignored.
fn live_hud_hero(data_dir: &Path, session: &str) -> Option<String> {
    let pid = live_daemon_pid(data_dir)?;
    let bytes = std::fs::read(data_dir.join("companion_hud_hero.json")).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    if v.get("pid").and_then(|p| p.as_u64()) != Some(u64::from(pid)) {
        return None;
    }
    if v.get("session_id").and_then(|s| s.as_str()) != Some(session) {
        return None;
    }
    v.get("hero")
        .and_then(|h| h.as_str())
        .and_then(known_hero_name)
}

/// Locked map and current hero for this companion tick.
///
/// Sample fixture pins Circuit Royal and Widowmaker. Live play uses a
/// current lock from the live daemon, then the unfinished game. A leftover
/// lock carries only when the daemon bound it to that same session. A
/// live game with no lock stage still shows its Tab map and hero.
pub fn live_context(
    data_dir: &Path,
    pages: &PageState,
    fixture: Option<FixtureKind>,
    now: i64,
    poll: Duration,
    window_secs: u64,
) -> (Option<String>, Option<String>) {
    if fixture == Some(FixtureKind::Sample) {
        return (
            Some(crate::fixtures_companion::LOCKED_MAP.into()),
            Some(SAMPLE_HERO.into()),
        );
    }
    if pages.page != Page::Matchup {
        return (None, None);
    }
    if live_daemon_pid(data_dir).is_none() {
        return (None, None);
    }
    // Stage freshness uses whole seconds. The live game window uses the
    // real clock so a last_activity with subseconds is not treated as
    // being in the future.
    let stage = live_stage(data_dir);
    let live = live_active_game(data_dir, window_secs, Utc::now());
    let live_map = live.as_ref().and_then(|g| g.map.clone());
    let live_hero = live.as_ref().and_then(|g| g.hero.clone());
    let session = live.as_ref().and_then(|g| g.session.clone());
    let bound = lock_session_id(data_dir);
    let stage_current = stage.as_ref().is_some_and(|stage| {
        stat_tracker::companion_stage::stage_is_current(stage.seen, now, poll)
    });
    let current_lock = stage.as_ref().and_then(|stage| {
        (lock_stage_kind(stage.kind) && stage_current)
            .then(|| single_known_map(&stage.maps))
            .flatten()
    });
    let newer_game = stage.as_ref().is_some_and(|stage| {
        stage_current
            && (stage.kind == stat_tracker::companion_stage::StageKind::MapVote
                || (lock_stage_kind(stage.kind) && bound.as_deref() != session.as_deref()))
    });
    let same_game = stage
        .as_ref()
        .is_some_and(|stage| lock_carry_open(stage, bound.as_deref(), session.as_deref()));
    let carried = same_game
        .then(|| {
            stage
                .as_ref()
                .and_then(|stage| single_known_map(&stage.maps))
        })
        .flatten();
    // A current lock titles the card. The live game's own Tab map and
    // hero show when no newer game is starting. Before Tab, the carried
    // lock map fills the early-match gap for the bound session.
    let live_map = (!newer_game).then_some(live_map).flatten();
    let map = current_lock.or(live_map).or(carried);
    let tab_hero = (!newer_game).then_some(live_hero).flatten();
    let hud_hero = (!newer_game)
        .then(|| {
            session
                .as_deref()
                .and_then(|id| live_hud_hero(data_dir, id))
        })
        .flatten();
    let hero = hud_hero.or(tab_hero);
    (map, hero)
}

/// Every string the page draws, in order.
#[cfg(test)]
pub fn page_strings(page: &MatchupPage) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(line) = &page.missing_map {
        out.push(line.clone());
        return out;
    }
    if let Some(locked) = &page.locked {
        out.push(locked.name.clone());
        if !locked.mode.is_empty() {
            if let Some(play) = &page.play {
                out.push(format!("{} · playing {}", locked.mode, play.hero));
            } else {
                out.push(locked.mode.to_string());
            }
        }
    }
    if let Some(line) = &page.missing_hero {
        out.push(line.clone());
    }
    if let Some(play) = &page.play {
        out.push(PLAY_LABEL.to_string());
        out.push(play.chip.clone());
        out.push(play.record.clone());
        if let Some(pct) = play.rate {
            out.push(format!("{pct}%"));
        }
        if let Some(line) = &play.under_floor {
            out.push(line.clone());
        }
        if let Some(line) = &play.all_maps {
            out.push(line.clone());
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

fn hero_chip(name: &str) -> Element<'static, OverlayViewMessage> {
    container(
        text(name.to_string())
            .size(SIZE_META)
            .font(FONT_SEMIBOLD)
            .color(TEXT),
    )
    .padding(Padding::from([4, 10]))
    .style(|_t| container::Style {
        background: Some(Background::Color(theme::SURFACE_2)),
        border: Border {
            color: theme::BORDER,
            width: 1.0,
            radius: theme::RADIUS_CHIP.into(),
        },
        ..container::Style::default()
    })
    .into()
}

fn play_view(play: &HeroPlay) -> Element<'_, OverlayViewMessage> {
    let mut col = column![
        text(PLAY_LABEL.to_ascii_uppercase())
            .size(SIZE_LABEL)
            .font(FONT_SEMIBOLD)
            .color(TEXT_3),
        hero_chip(&play.chip),
    ]
    .spacing(6)
    .width(Fill);
    if let Some(pct) = play.rate {
        col = col.push(
            text(format!("{} · {pct}%", play.record))
                .size(SIZE_BODY)
                .font(FONT_BOLD)
                .color(TEXT),
        );
    } else {
        col = col.push(
            text(play.record.as_str())
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_2),
        );
        if let Some(line) = &play.under_floor {
            col = col.push(
                text(line.as_str())
                    .size(SIZE_META)
                    .font(FONT_MEDIUM)
                    .color(TEXT_3),
            );
        }
        if let Some(line) = &play.all_maps {
            col = col.push(
                text(line.as_str())
                    .size(SIZE_META)
                    .font(FONT_MEDIUM)
                    .color(TEXT_3),
            );
        }
    }
    col.into()
}

fn hint_row_view(h: &BanHintRow) -> Element<'_, OverlayViewMessage> {
    let mut left = column![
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

/// The page body between the page indicator and the footer.
pub fn view(page: &MatchupPage) -> Element<'_, OverlayViewMessage> {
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
            let mut mode = row![
                text(locked.mode)
                    .size(SIZE_META)
                    .font(FONT_MEDIUM)
                    .color(TEXT_3),
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            if let Some(play) = &page.play {
                mode = mode.push(
                    text("· playing")
                        .size(SIZE_META)
                        .font(FONT_MEDIUM)
                        .color(TEXT_3),
                );
                mode = mode.push(hero_chip(&play.chip));
            }
            col = col.push(mode);
        }
    }
    if let Some(line) = &page.missing_hero {
        col = col.push(
            text(line.as_str())
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_3)
                .width(Fill),
        );
    }
    if let Some(play) = &page.play {
        col = col.push(play_view(play));
    }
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
    col = col.push(
        container(hints)
            .padding(theme::PAD_INNER)
            .width(Fill)
            .style(theme::surface_panel),
    );
    col.into()
}

const HINTS_TEXT_W: f32 = (360 - 2 * 12 - 2 * 12 - 2) as f32;

fn wrapped_meta_height(text: &str) -> u32 {
    overlay_bans::wrapped_meta_lines(text, HINTS_TEXT_W) * 18
}

/// Height of [`view`], for the layer surface.
pub fn body_height(page: &MatchupPage) -> u32 {
    if page.missing_map.is_some() {
        return 18;
    }
    let mut h = 24 + 2 + 18;
    if page.missing_hero.is_some() {
        h += 12 + 18;
    }
    if let Some(play) = &page.play {
        h += 12 + 16 + 6 + 26 + 6 + 18;
        if play.rate.is_none() {
            h += 16;
            if play.all_maps.is_some() {
                h += 16;
            }
        }
    }
    h += 12 + 24 + 16;
    if let Some(intro) = &page.hint_intro {
        h += wrapped_meta_height(intro);
    }
    if let Some(empty) = &page.empty {
        h += wrapped_meta_height(empty);
    }
    for row in &page.hints {
        h += 8 + 44;
        if row.your_ban > 0 {
            h += 18;
        }
        if row.under_floor.is_some() {
            h += 16;
        }
    }
    h
}

#[cfg(test)]
#[path = "overlay_matchup_tests.rs"]
mod tests;
