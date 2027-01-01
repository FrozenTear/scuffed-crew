//! Teammate hero pairings on the Heroes page (UX Spec
//! `docs/design/teammate-pairings.md`). Heroes only, never player names,
//! BattleTags, member ids or a list of shared games.
//!
//! A pairing row is one own hero plus one teammate hero. Draws stay out of
//! pairing records and pairing win rates. A pairing percent needs
//! [`RATE_MIN`] pairing decided games. Heroes under their own 10-game
//! floor and folded Other heroes never show a pairing percent or a
//! coloured pill.

use std::collections::HashMap;

use iced::{Subscription, Task};

use crate::aggregate::{HeroAgg, filter_games, hero_key};
use crate::app::{Message, TrackerApp};
use crate::model::{Game, Outcome, Screen, display_hero_name};
use crate::small_sample::{RATE_MIN, Sample, sample};

/// Empty card and panel line when this hero has no teammate slots read.
pub const NO_DATA: &str = "No teammate data yet";
/// Footer label on Cards.
pub const TOP_TEAMMATES: &str = "Top teammates";
/// Panel subtitle for Your games.
pub const YOUR_GAMES_SUB: &str = "From the scoreboards of your games on this computer";
/// Panel subtitle for crew aggregates.
pub const CREW_SUB: &str = "Crew aggregates, heroes only.";
/// Why Crew on the site is off with no site session.
pub const CREW_SIGNED_OUT: &str = "Sign in to the site from the tracker first.";
/// Why Crew on the site is off while the pairing endpoint is not built.
pub const CREW_UNAVAILABLE: &str = "Crew pairing stats are not available yet.";
/// Panel footer note.
pub const PANEL_NOTE: &str = "5v5 and 6v6 games are mixed under All. Draws are not counted in records or win rates. Rows under 10 decided games show the record and \"Too few games\".";
/// Scrollable id of the open panel table.
pub const TABLE_ID: &str = "heroes-teammates-table";
/// Approximate table row height, for scrolling a clicked pill into view.
pub const ROW_H: f32 = 36.0;
/// How many teammate pills a rated or under-floor card previews.
pub const PREVIEW: usize = 3;

/// Your games on this computer, or crew aggregates from the site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Source {
    #[default]
    YourGames,
    Crew,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::YourGames => "Your games",
            Source::Crew => "Crew on the site",
        }
    }
}

/// Panel queue size. The Heroes page itself still mixes queues.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QueueSize {
    #[default]
    All,
    Five,
    Six,
}

impl QueueSize {
    pub fn label(self) -> &'static str {
        match self {
            QueueSize::All => "All",
            QueueSize::Five => "5v5",
            QueueSize::Six => "6v6",
        }
    }

    fn keeps(self, team_size: Option<u8>) -> bool {
        match self {
            QueueSize::All => true,
            QueueSize::Five => team_size == Some(5),
            QueueSize::Six => team_size == Some(6),
        }
    }
}

/// Colour band of a pairing pill. Colour never appears under the floor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PillBand {
    High,
    Low,
    Neutral,
    Muted,
}

/// One teammate hero next to an own hero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingRow {
    pub hero: String,
    pub games: usize,
    pub wins: usize,
    pub losses: usize,
}

impl PairingRow {
    pub fn decided(&self) -> usize {
        self.wins + self.losses
    }

    pub fn record_label(&self) -> String {
        format!("{}-{}", self.wins, self.losses)
    }

    /// Wins over pairing decided games, whole percent, halves rounded up.
    pub fn rate(&self) -> Option<u32> {
        pairing_rate(self.wins, self.decided())
    }
}

/// How many of this hero's games had teammate slots read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Coverage {
    pub games: usize,
    pub read: usize,
    pub unread_slots: usize,
}

impl Coverage {
    pub fn line(&self, hero: &str) -> String {
        format!(
            "Teammate heroes read in {} of {} games with {}. {} teammate slots not read.",
            self.read,
            self.games,
            display_hero_name(hero),
            self.unread_slots
        )
    }
}

/// One inline pill on a hero card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pill {
    pub hero: String,
    pub label: String,
    pub band: PillBand,
    pub tip: String,
}

/// Footer of a hero card: empty line or up to three pills, plus All (N).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardPreview {
    pub n: usize,
    pub empty: bool,
    pub pills: Vec<Pill>,
}

/// The open extended panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelState {
    pub hero: String,
    pub source: Source,
    pub queue: QueueSize,
    /// Seeded from the page Map on open, then independent.
    pub map: Option<String>,
    pub highlight: Option<String>,
    pub show_others: bool,
}

/// Heroes page teammate panel state. One panel at a time.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TeammatesUi {
    pub panel: Option<PanelState>,
}

/// Messages from teammate pills, toggles and the panel.
#[derive(Debug, Clone)]
pub enum Msg {
    Toggle(String),
    OpenPill { hero: String, teammate: String },
    Close,
    Source(Source),
    Queue(QueueSize),
    Map(Option<String>),
    ToggleOthers,
}

/// Wins over decided pairing games as a whole percent, halves rounded up.
/// Integer arithmetic so an exact half such as 23/40 = 57.5 becomes 58.
pub fn pairing_rate(wins: usize, decided: usize) -> Option<u32> {
    (decided >= RATE_MIN).then(|| {
        let decided = decided as u64;
        ((2 * wins as u64 * 100 + decided) / (2 * decided)) as u32
    })
}

/// Colour band for a rated pairing percent.
pub fn pill_band(percent: u32) -> PillBand {
    if percent >= 55 {
        PillBand::High
    } else if percent <= 45 {
        PillBand::Low
    } else {
        PillBand::Neutral
    }
}

/// A stored slot as a known hero display name. Unknown labels, blanks and
/// anything that is not a catalog hero are unread: never a player name.
pub fn slot_hero(raw: &str) -> Option<String> {
    scuffed_types::hero_key_to_name(raw).map(str::to_string)
}

/// Pairing rows for `own` in `games`, ordered for the preview and table.
pub fn pairings(games: &[&Game], own: &str) -> Vec<PairingRow> {
    let own_key = hero_key(own);
    let mut by: HashMap<String, PairingRow> = HashMap::new();
    for g in games {
        if hero_key(&g.hero) != own_key {
            continue;
        }
        let Some(slots) = g.teammate_heroes.as_ref() else {
            continue;
        };
        let mut seen = std::collections::HashSet::new();
        for slot in slots.slot_heroes() {
            let Some(name) = slot.and_then(slot_hero) else {
                continue;
            };
            if !seen.insert(hero_key(&name)) {
                continue;
            }
            let row = by.entry(name.clone()).or_insert(PairingRow {
                hero: name,
                games: 0,
                wins: 0,
                losses: 0,
            });
            row.games += 1;
            match g.outcome {
                Outcome::Win => row.wins += 1,
                Outcome::Loss => row.losses += 1,
                Outcome::Draw | Outcome::Unknown => {}
            }
        }
    }
    let mut rows: Vec<PairingRow> = by.into_values().collect();
    sort_pairings(&mut rows);
    rows
}

/// Rated pairings first (most games together), then under-floor (most
/// games together). Ties go by hero name. Page Sort does not apply.
pub fn sort_pairings(rows: &mut [PairingRow]) {
    rows.sort_by(|a, b| {
        let a_rated = a.decided() >= RATE_MIN;
        let b_rated = b.decided() >= RATE_MIN;
        b_rated
            .cmp(&a_rated)
            .then_with(|| b.games.cmp(&a.games))
            .then_with(|| a.hero.cmp(&b.hero))
    });
}

/// Coverage of teammate slots for `own` in `games`.
pub fn coverage(games: &[&Game], own: &str) -> Coverage {
    let own_key = hero_key(own);
    let mut c = Coverage::default();
    for g in games {
        if hero_key(&g.hero) != own_key {
            continue;
        }
        c.games += 1;
        match g.teammate_heroes.as_ref() {
            None => {}
            Some(slots) => {
                c.read += 1;
                for slot in slots.slot_heroes() {
                    if slot.and_then(slot_hero).is_none() {
                        c.unread_slots += 1;
                    }
                }
            }
        }
    }
    c
}

/// Games the pairing counts for `own` use on this card.
pub fn card_games<'a>(app: &'a TrackerApp, own: &str) -> Vec<&'a Game> {
    let panel_open = app
        .heroes_page
        .teammates
        .panel
        .as_ref()
        .is_some_and(|p| hero_key(&p.hero) == hero_key(own));
    let mut filter = crate::heroes_page::stats_filter(app);
    let queue = if panel_open {
        let panel = app.heroes_page.teammates.panel.as_ref().unwrap();
        filter.map = panel.map.clone();
        panel.queue
    } else {
        QueueSize::All
    };
    let filtered = crate::account_filter::filter_games(app, filter_games(&app.games, &filter));
    let settled = crate::overview_page::settled(app, &filtered);
    settled
        .into_iter()
        .filter(|g| queue.keeps(g.team_size))
        .collect()
}

/// Games the open panel table uses (page season and role, panel map and
/// queue).
pub fn panel_games(app: &TrackerApp) -> Vec<&Game> {
    let Some(panel) = app.heroes_page.teammates.panel.as_ref() else {
        return Vec::new();
    };
    card_games(app, &panel.hero)
}

/// The games the page shows, by own hero. Split once for a grid of cards,
/// so no card goes through every game again.
pub struct ByHero<'a>(HashMap<String, Vec<&'a Game>>);

impl<'a> ByHero<'a> {
    pub fn new(shown: &[&'a Game]) -> Self {
        let mut by: HashMap<String, Vec<&'a Game>> = HashMap::new();
        for g in shown {
            by.entry(hero_key(&g.hero)).or_default().push(g);
        }
        Self(by)
    }

    fn games(&self, own: &str) -> &[&'a Game] {
        self.0.get(&hero_key(own)).map_or(&[], Vec::as_slice)
    }
}

/// Card footer preview for `h`, a hero of the page's own stats. The card
/// with its panel open follows the panel's map and queue, the others the
/// page. Pairing pills are rated only when the hero's own card is (10 or
/// more decided games under the page filters), not on the pairing floor
/// alone.
pub fn card_preview(app: &TrackerApp, h: &HeroAgg, page: &ByHero) -> CardPreview {
    let own = h.hero.as_str();
    let panel = app.heroes_page.teammates.panel.as_ref();
    let rows = if panel.is_some_and(|p| hero_key(&p.hero) == hero_key(own)) {
        pairings(&panel_games(app), own)
    } else {
        pairings(page.games(own), own)
    };
    let n = rows.len();
    if n == 0 {
        return CardPreview {
            n: 0,
            empty: true,
            pills: Vec::new(),
        };
    }
    let allow_rated = matches!(sample(&h.record), Sample::Rated(_));
    let pills = rows
        .iter()
        .take(PREVIEW)
        .map(|row| pill_for(row, own, allow_rated))
        .collect();
    CardPreview {
        n,
        empty: false,
        pills,
    }
}

fn pill_for(row: &PairingRow, own: &str, allow_rated: bool) -> Pill {
    let name = display_hero_name(&row.hero);
    let own_name = display_hero_name(own);
    match (allow_rated, row.rate()) {
        (true, Some(pct)) => Pill {
            hero: row.hero.clone(),
            label: format!("{name} {pct}%"),
            band: pill_band(pct),
            tip: format!(
                "{name}, {pct} percent, {} games with {own_name}. Open teammates with {own_name}.",
                row.games
            ),
        },
        _ => Pill {
            hero: row.hero.clone(),
            label: format!("{name} {}", row.record_label()),
            band: PillBand::Muted,
            tip: format!(
                "{name}, record {}, {} games with {own_name}, too few games. Open teammates with {own_name}.",
                row.record_label(),
                row.games
            ),
        },
    }
}

/// Rated rows stay in the main table. Under-floor rows fold when any
/// rated row exists; otherwise they stay in the main table.
pub fn split_table(rows: &[PairingRow]) -> (Vec<PairingRow>, Vec<PairingRow>) {
    let rated: Vec<PairingRow> = rows
        .iter()
        .filter(|r| r.decided() >= RATE_MIN)
        .cloned()
        .collect();
    let rest: Vec<PairingRow> = rows
        .iter()
        .filter(|r| r.decided() < RATE_MIN)
        .cloned()
        .collect();
    if rated.is_empty() {
        (rest, Vec::new())
    } else {
        (rated, rest)
    }
}

/// Crew pairing aggregates cannot be fetched yet. Signed-out trackers
/// get the sign-in reason; signed-in ones get the unavailable reason.
pub fn crew_disabled_reason(app: &TrackerApp) -> &'static str {
    if crate::settings_open::sync_key(app).is_none() {
        CREW_SIGNED_OUT
    } else {
        CREW_UNAVAILABLE
    }
}

/// Accessible name of the Cards `All (N)` / `Hide` toggle and the List
/// `Teammates` button.
pub fn toggle_name(hero: &str) -> String {
    format!("Teammates with {}", display_hero_name(hero))
}

/// Cards toggle label.
pub fn cards_toggle_label(open: bool, n: usize) -> String {
    if open {
        "Hide".into()
    } else {
        format!("All ({n})")
    }
}

/// List toggle label.
pub fn list_toggle_label(open: bool) -> &'static str {
    if open { "Hide" } else { "Teammates" }
}

/// Escape closes the panel only with no dialog and when the status pill
/// does not own the keys.
pub fn escape_closes(dialog_open: bool, pill_owns: bool, panel_open: bool) -> bool {
    !dialog_open && !pill_owns && panel_open
}

/// Map dropdown choices: All maps, then the page's maps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapChoice(pub Option<String>);

impl std::fmt::Display for MapChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            None => write!(f, "All maps"),
            Some(m) => write!(f, "{m}"),
        }
    }
}

pub fn map_choices(app: &TrackerApp) -> Vec<MapChoice> {
    let pool =
        crate::account_filter::filter_games(app, filter_games(&app.games, &app.header_filter()));
    let mut out = vec![MapChoice(None)];
    out.extend(
        crate::aggregate::distinct_maps(&pool)
            .into_iter()
            .map(|m| MapChoice(Some(m))),
    );
    out
}

fn seed_panel(app: &TrackerApp, hero: String, highlight: Option<String>) -> PanelState {
    PanelState {
        hero,
        source: Source::YourGames,
        queue: QueueSize::All,
        map: app.filter_map.clone(),
        highlight,
        show_others: false,
    }
}

fn scroll_to_highlight(app: &TrackerApp) -> Task<Message> {
    let Some(panel) = app.heroes_page.teammates.panel.as_ref() else {
        return Task::none();
    };
    let Some(want) = panel.highlight.as_ref() else {
        return Task::none();
    };
    let games = panel_games(app);
    let rows = pairings(&games, &panel.hero);
    let (main, fold) = split_table(&rows);
    let idx = main
        .iter()
        .position(|r| hero_key(&r.hero) == hero_key(want))
        .or_else(|| {
            fold.iter()
                .position(|r| hero_key(&r.hero) == hero_key(want))
                .map(|i| main.len() + i)
        });
    let Some(i) = idx else {
        return Task::none();
    };
    use iced::advanced::widget::operation::scrollable::{AbsoluteOffset, scroll_to};
    iced::advanced::widget::operate(scroll_to(
        iced::widget::Id::new(TABLE_ID),
        AbsoluteOffset {
            x: None,
            y: Some(ROW_H * i as f32),
        },
    ))
}

fn open_fold_if_needed(app: &mut TrackerApp) {
    let Some(panel) = app.heroes_page.teammates.panel.as_ref() else {
        return;
    };
    let Some(want) = panel.highlight.clone() else {
        return;
    };
    let games = panel_games(app);
    let rows = pairings(&games, &panel.hero);
    let (_, fold) = split_table(&rows);
    if fold.iter().any(|r| hero_key(&r.hero) == hero_key(&want))
        && let Some(panel) = app.heroes_page.teammates.panel.as_mut()
    {
        panel.show_others = true;
    }
}

/// Close the open panel when Played is left, when Season or Role hide the
/// open hero, or when those filters leave no Played games. Page Map stays
/// independent and does not close the panel.
pub fn reconcile_panel(app: &mut TrackerApp) {
    let Some(hero) = app
        .heroes_page
        .teammates
        .panel
        .as_ref()
        .map(|p| p.hero.clone())
    else {
        return;
    };
    if app.heroes_page.mode != crate::heroes_banned::Mode::Played {
        app.heroes_page.teammates.panel = None;
        return;
    }
    if !crate::overview_page::shows_filters(app) {
        app.heroes_page.teammates.panel = None;
        return;
    }
    let mut filter = crate::heroes_page::stats_filter(app);
    filter.map = None;
    let filtered = crate::account_filter::filter_games(app, filter_games(&app.games, &filter));
    let shown = crate::overview_page::settled(app, &filtered);
    if shown.is_empty() {
        app.heroes_page.teammates.panel = None;
        return;
    }
    let stats = crate::aggregate::aggregate_games(&shown);
    let last = crate::heroes_page::last_played(&shown);
    let tiers = crate::heroes_page::tiers(&stats.heroes, app.heroes_page.sort, &last);
    let key = hero_key(&hero);
    let in_main = tiers
        .rated
        .iter()
        .chain(tiers.record.iter())
        .any(|h| hero_key(&h.hero) == key);
    let in_others =
        app.heroes_page.show_others && tiers.others.iter().any(|h| hero_key(&h.hero) == key);
    if !in_main && !in_others {
        app.heroes_page.teammates.panel = None;
    }
}

pub fn update(app: &mut TrackerApp, msg: Msg) -> Task<Message> {
    match msg {
        Msg::Toggle(hero) => {
            let open = app
                .heroes_page
                .teammates
                .panel
                .as_ref()
                .is_some_and(|p| hero_key(&p.hero) == hero_key(&hero));
            if open {
                app.heroes_page.teammates.panel = None;
            } else {
                app.heroes_page.teammates.panel = Some(seed_panel(app, hero, None));
            }
            Task::none()
        }
        Msg::OpenPill { hero, teammate } => {
            let same = app
                .heroes_page
                .teammates
                .panel
                .as_ref()
                .is_some_and(|p| hero_key(&p.hero) == hero_key(&hero));
            if same {
                if let Some(panel) = app.heroes_page.teammates.panel.as_mut() {
                    panel.highlight = Some(teammate);
                }
            } else {
                app.heroes_page.teammates.panel = Some(seed_panel(app, hero, Some(teammate)));
            }
            open_fold_if_needed(app);
            scroll_to_highlight(app)
        }
        Msg::Close => {
            app.heroes_page.teammates.panel = None;
            Task::none()
        }
        Msg::Source(source) => {
            if source == Source::Crew {
                return Task::none();
            }
            if let Some(panel) = app.heroes_page.teammates.panel.as_mut() {
                panel.source = Source::YourGames;
            }
            Task::none()
        }
        Msg::Queue(queue) => {
            if let Some(panel) = app.heroes_page.teammates.panel.as_mut() {
                panel.queue = queue;
            }
            Task::none()
        }
        Msg::Map(map) => {
            if let Some(panel) = app.heroes_page.teammates.panel.as_mut() {
                panel.map = map;
            }
            Task::none()
        }
        Msg::ToggleOthers => {
            if let Some(panel) = app.heroes_page.teammates.panel.as_mut() {
                panel.show_others = !panel.show_others;
            }
            Task::none()
        }
    }
}

/// Page keys while no dialog is open: the status pill, an open chip
/// draft, then Escape for the Teammates panel. Escape closes the panel
/// only when the pill does not own the keys.
pub fn listen_page_keys(app: &TrackerApp, subs: &mut Vec<Subscription<Message>>) {
    let pill_owns = crate::status_pill::listen(app, subs);
    if pill_owns {
        return;
    }
    if app.page_state.chip_draft().is_some() {
        subs.push(iced::event::listen_with(
            crate::settings_update::chip_escape,
        ));
    }
    listen_escape(app, subs);
}

/// Escape closes the open panel. Call only when no dialog is open and
/// the status pill does not own the keys.
pub fn listen_escape(app: &TrackerApp, subs: &mut Vec<Subscription<Message>>) {
    let panel_open = app.heroes_page.teammates.panel.is_some();
    if app.screen != Screen::Heroes || !escape_closes(false, false, panel_open) {
        return;
    }
    subs.push(iced::event::listen_with(escape_key));
}

fn escape_key(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    let iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, .. }) = event else {
        return None;
    };
    use iced::keyboard::{Key, key::Named};
    matches!(key, Key::Named(Named::Escape)).then_some(Message::HeroesPage(
        crate::heroes_page::Msg::Teammates(Msg::Close),
    ))
}

#[cfg(test)]
#[path = "heroes_teammates_tests.rs"]
mod tests;
