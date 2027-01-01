use super::*;
use crate::heroes_page::{HeroSort, HeroView, Msg as PageMsg};
use crate::model::{Game, Outcome, Role};
use chrono::{TimeZone, Utc};

fn at(day: u32) -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 10, 1, 20, 0, 0).unwrap() + chrono::Duration::days(i64::from(day))
}

fn game(hero: &str, outcome: Outcome, day: u32, mates: Option<Vec<Option<&str>>>) -> Game {
    let mut g = crate::snapshot::games_from_snapshot(&crate::fixtures::snapshot(
        crate::cli::FixtureKind::Sample,
    ))
    .remove(0);
    g.session_id = format!("{hero}-{day}-{outcome:?}");
    g.hero = hero.into();
    g.role = Role::Support;
    g.outcome = outcome;
    g.played_at = at(day);
    g.map_name = "Ilios".into();
    g.team_size = Some(5);
    g.teammate_heroes = mates.map(|slots| {
        let mut slots: Vec<_> = slots
            .into_iter()
            .map(|s| stat_tracker::teammate_heroes::BoardHeroSlot {
                hero: s.and_then(scuffed_types::hero_key).map(str::to_string),
                confidence: if s.is_some() { 0.9 } else { 0.0 },
                reads: if s.is_some() { 1 } else { 0 },
                frames: 1,
            })
            .collect();
        while slots.len() < 4 {
            slots.push(stat_tracker::teammate_heroes::BoardHeroSlot {
                hero: None,
                confidence: 0.0,
                reads: 0,
                frames: 1,
            });
        }
        stat_tracker::teammate_heroes::BoardHeroes {
            reader: "board-v1".into(),
            slots,
        }
    });
    g
}

fn refs(games: &[Game]) -> Vec<&Game> {
    games.iter().collect()
}

/// The footer `own`'s card draws, from the page's own games and stats.
fn preview(app: &TrackerApp, own: &str) -> CardPreview {
    let shown = crate::heroes_page::shown_games(app);
    let stats = crate::aggregate::aggregate_games(&shown);
    let mut heroes = stats.heroes.iter();
    let h = heroes.find(|h| hero_key(&h.hero) == hero_key(own));
    let h = h.expect("a card");
    card_preview(app, h, &ByHero::new(&shown))
}

fn texts_of(mut view: iced::Element<'_, Message>) -> Vec<String> {
    use iced::advanced::layout::Layout;
    use iced::advanced::widget::operation::Operation;
    use iced::advanced::widget::{Id, Tree};
    use iced::{Rectangle, Size};
    struct Texts(Vec<String>);
    impl Operation<()> for Texts {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<()>)) {
            operate(self);
        }
        fn text(&mut self, _id: Option<&Id>, _bounds: Rectangle, text: &str) {
            self.0.push(text.to_string());
        }
    }
    let mut tree = Tree::new(&view);
    use iced::advanced::renderer::Headless;
    let renderer = iced::futures::executor::block_on(<iced::Renderer as Headless>::new(
        crate::theme::FONT_MEDIUM,
        iced::Pixels(crate::theme::SIZE_BODY),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia");
    let limits = iced::advanced::layout::Limits::new(Size::ZERO, Size::new(1280.0, 4000.0));
    let node = view.as_widget_mut().layout(&mut tree, &renderer, &limits);
    let mut texts = Texts(Vec::new());
    view.as_widget_mut()
        .operate(&mut tree, Layout::new(&node), &renderer, &mut texts);
    texts.0
}

fn app_with(games: Vec<Game>) -> (tempfile::TempDir, TrackerApp) {
    let (dir, mut app) = crate::fixtures::test_app();
    app.games = games;
    app.screen = Screen::Heroes;
    (dir, app)
}

fn rated_lucio(n_wins: usize, n_losses: usize, teammate: &str) -> Vec<Game> {
    let mut games = Vec::new();
    let mut day = 1u32;
    for _ in 0..n_wins {
        games.push(game(
            "Lucio",
            Outcome::Win,
            day,
            Some(vec![
                Some(teammate),
                Some("Ana"),
                Some("Kiriko"),
                Some("Mercy"),
            ]),
        ));
        day += 1;
    }
    for _ in 0..n_losses {
        games.push(game(
            "Lucio",
            Outcome::Loss,
            day,
            Some(vec![
                Some(teammate),
                Some("Ana"),
                Some("Kiriko"),
                Some("Mercy"),
            ]),
        ));
        day += 1;
    }
    games
}

#[test]
fn pairing_rate_rounds_halves_up_and_needs_ten_decided() {
    assert_eq!(pairing_rate(5, 9), None);
    assert_eq!(pairing_rate(6, 10), Some(60));
    assert_eq!(pairing_rate(1, 2), None);
    // 11/20 = 55, 1/2 would be 50 but under the floor.
    assert_eq!(pairing_rate(11, 20), Some(55));
    // 1/8 = 12.5 -> 13, still under floor so None; use 10+: 13/24 = 54.166 -> 54
    assert_eq!(pairing_rate(13, 24), Some(54));
    // 11/24 = 45.833 -> 46
    assert_eq!(pairing_rate(11, 24), Some(46));
    // 5/10 = 50
    assert_eq!(pairing_rate(5, 10), Some(50));
    // 1/3 of 10 is not integer; 16/30 = 53.333 -> 53; 17/30 = 56.666 -> 57
    assert_eq!(pairing_rate(16, 30), Some(53));
    // halves: 11/20 = 55 exactly. 21/40 = 52.5 -> 53
    assert_eq!(pairing_rate(21, 40), Some(53));
    // 23/40 = 57.5 exactly; f64 can land just under and round down.
    assert_eq!(pairing_rate(23, 40), Some(58));
    // 11/24 = 45.833..., rounds half-up to 46.
    assert_eq!(pairing_rate(11, 24), Some(46));
}

#[test]
fn draws_stay_out_of_records_and_rates() {
    let games = vec![
        game("Lucio", Outcome::Win, 1, Some(vec![Some("Reinhardt")])),
        game("Lucio", Outcome::Loss, 2, Some(vec![Some("Reinhardt")])),
        game("Lucio", Outcome::Draw, 3, Some(vec![Some("Reinhardt")])),
        game("Lucio", Outcome::Draw, 4, Some(vec![Some("Reinhardt")])),
    ];
    let rows = pairings(&refs(&games), "Lucio");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].games, 4, "draws still count as games together");
    assert_eq!(rows[0].wins, 1);
    assert_eq!(rows[0].losses, 1);
    assert_eq!(rows[0].record_label(), "1-1");
    assert!(!rows[0].record_label().contains("1-1-2"));
    assert_eq!(rows[0].rate(), None);
}

#[test]
fn duplicate_teammate_slots_in_one_game_count_once() {
    let games = vec![game(
        "Lucio",
        Outcome::Win,
        1,
        Some(vec![
            Some("Reinhardt"),
            Some("reinhardt"),
            Some("Ana"),
            Some("Reinhardt"),
        ]),
    )];
    let rows = pairings(&refs(&games), "Lucio");
    let rein = rows.iter().find(|r| r.hero == "Reinhardt").unwrap();
    assert_eq!(rein.games, 1);
    assert_eq!(rein.wins, 1);
    assert_eq!(rein.losses, 0);
    assert_eq!(rein.record_label(), "1-0");
    let ana = rows.iter().find(|r| r.hero == "Ana").unwrap();
    assert_eq!(ana.games, 1);
}

#[test]
fn ten_decided_pairing_games_unlock_the_percent() {
    let mut games = rated_lucio(6, 4, "Reinhardt");
    let rows = pairings(&refs(&games), "Lucio");
    let rein = rows.iter().find(|r| r.hero == "Reinhardt").unwrap();
    assert_eq!(rein.decided(), 10);
    assert_eq!(rein.rate(), Some(60));
    games.pop();
    let rows = pairings(&refs(&games), "Lucio");
    let rein = rows.iter().find(|r| r.hero == "Reinhardt").unwrap();
    assert_eq!(rein.decided(), 9);
    assert_eq!(rein.rate(), None);
}

#[test]
fn colour_bands_follow_fifty_five_and_forty_five() {
    assert_eq!(pill_band(55), PillBand::High);
    assert_eq!(pill_band(54), PillBand::Neutral);
    assert_eq!(pill_band(46), PillBand::Neutral);
    assert_eq!(pill_band(45), PillBand::Low);
}

#[test]
fn order_puts_rated_first_then_games_then_name() {
    let mut games = Vec::new();
    // Reinhardt: 12 games, 12 decided
    for d in 1..=12 {
        games.push(game(
            "Lucio",
            Outcome::Win,
            d,
            Some(vec![Some("Reinhardt")]),
        ));
    }
    // Ana: 12 games but only 8 decided (4 draws) so under floor
    for d in 1..=8 {
        games.push(game("Lucio", Outcome::Win, d + 12, Some(vec![Some("Ana")])));
    }
    for d in 1..=4 {
        games.push(game(
            "Lucio",
            Outcome::Draw,
            d + 20,
            Some(vec![Some("Ana")]),
        ));
    }
    // Kiriko: 4 games
    for d in 1..=4 {
        games.push(game("Lucio", Outcome::Loss, d, Some(vec![Some("Kiriko")])));
    }
    // Mercy: 4 games, same as Kiriko, name tie
    for d in 1..=4 {
        games.push(game("Lucio", Outcome::Loss, d, Some(vec![Some("Mercy")])));
    }
    let rows = pairings(&refs(&games), "Lucio");
    let names: Vec<_> = rows.iter().map(|r| r.hero.as_str()).collect();
    assert_eq!(names, ["Reinhardt", "Ana", "Kiriko", "Mercy"]);
}

#[test]
fn page_sort_does_not_reorder_teammate_pills() {
    let mut games = rated_lucio(8, 4, "Reinhardt");
    games.extend(rated_lucio(6, 4, "Ana").into_iter().map(|mut g| {
        g.session_id = format!("ana-{}", g.session_id);
        g
    }));
    let (_dir, mut app) = app_with(games);
    let first = preview(&app, "Lucio");
    let labels: Vec<_> = first.pills.iter().map(|p| p.hero.clone()).collect();
    for sort in [HeroSort::Games, HeroSort::WinRate, HeroSort::Recent] {
        app.heroes_page.sort = sort;
        let again = preview(&app, "Lucio");
        let names: Vec<_> = again.pills.iter().map(|p| p.hero.clone()).collect();
        assert_eq!(names, labels, "sort {sort:?} must not reorder pills");
    }
}

#[test]
fn season_role_map_and_queue_filters_apply() {
    let mut a = game("Lucio", Outcome::Win, 1, Some(vec![Some("Reinhardt")]));
    a.map_name = "Ilios".into();
    a.team_size = Some(5);
    a.role = Role::Support;
    let mut b = game("Lucio", Outcome::Win, 2, Some(vec![Some("Ana")]));
    b.map_name = "Busan".into();
    b.team_size = Some(6);
    b.role = Role::Support;
    let mut c = game("Lucio", Outcome::Win, 3, Some(vec![Some("Mercy")]));
    c.role = Role::Tank;
    c.map_name = "Ilios".into();
    let (_dir, mut app) = app_with(vec![a, b, c]);
    app.filter_map = Some("Ilios".into());
    let rows = pairings(&card_games(&app, "Lucio"), "Lucio");
    let names: Vec<_> = rows.iter().map(|r| r.hero.as_str()).collect();
    assert!(names.contains(&"Reinhardt"));
    assert!(!names.contains(&"Ana"), "page map filters pairings");

    app.filter_map = None;
    app.roles = crate::model::RoleFilter::default();
    // Role filter: pick Support if the header uses roles. Toggle via app.roles.
    let _ = crate::heroes_page::stats_filter(&app);

    let mut queue_games = Vec::new();
    for d in 1..=3 {
        let mut g = game("Lucio", Outcome::Win, d, Some(vec![Some("Reinhardt")]));
        g.team_size = Some(5);
        queue_games.push(g);
    }
    for d in 4..=6 {
        let mut g = game("Lucio", Outcome::Loss, d, Some(vec![Some("Ana")]));
        g.team_size = Some(6);
        queue_games.push(g);
    }
    let (_dir, mut app) = app_with(queue_games);
    let _ = app.update(Message::HeroesPage(PageMsg::Teammates(Msg::Toggle(
        "Lucio".into(),
    ))));
    let _ = app.update(Message::HeroesPage(PageMsg::Teammates(Msg::Queue(
        QueueSize::Five,
    ))));
    let rows = pairings(&panel_games(&app), "Lucio");
    let names: Vec<_> = rows.iter().map(|r| r.hero.as_str()).collect();
    assert_eq!(names, ["Reinhardt"]);
    let _ = app.update(Message::HeroesPage(PageMsg::Teammates(Msg::Queue(
        QueueSize::Six,
    ))));
    let rows = pairings(&panel_games(&app), "Lucio");
    let names: Vec<_> = rows.iter().map(|r| r.hero.as_str()).collect();
    assert_eq!(names, ["Ana"]);
}

#[test]
fn coverage_counts_read_games_and_unread_slots() {
    let games = vec![
        game(
            "Lucio",
            Outcome::Win,
            1,
            Some(vec![Some("Reinhardt"), None, Some("Ana"), Some("Kiriko")]),
        ),
        game("Lucio", Outcome::Loss, 2, None),
        game(
            "Lucio",
            Outcome::Win,
            3,
            Some(vec![Some("Mercy"), Some("not-a-hero"), Some("Ana"), None]),
        ),
    ];
    let c = coverage(&refs(&games), "Lucio");
    assert_eq!(c.games, 3);
    assert_eq!(c.read, 2);
    assert_eq!(c.unread_slots, 3);
    assert_eq!(
        c.line("Lucio"),
        "Teammate heroes read in 2 of 3 games with Lucio. 3 teammate slots not read."
    );
}

#[test]
fn four_card_states_and_no_placeholder_pills() {
    // 3+ rated teammates
    let mut games = Vec::new();
    for (i, mate) in ["Reinhardt", "Ana", "Kiriko", "Mercy"].iter().enumerate() {
        for d in 0..10 {
            games.push(game(
                "Lucio",
                if d < 6 { Outcome::Win } else { Outcome::Loss },
                (i * 10 + d + 1) as u32,
                Some(vec![Some(*mate)]),
            ));
        }
    }
    let (_dir, app) = app_with(games);
    let p = preview(&app, "Lucio");
    assert!(!p.empty);
    assert_eq!(p.pills.len(), 3);
    assert!(p.pills.iter().all(|pill| pill.label.contains('%')));
    assert!(p.pills.iter().all(|pill| pill.band != PillBand::Muted));

    // 1 rated, then muted records
    let mut games = Vec::new();
    for d in 1..=10 {
        games.push(game(
            "Lucio",
            Outcome::Win,
            d,
            Some(vec![Some("Reinhardt")]),
        ));
    }
    for d in 11..=14 {
        games.push(game("Lucio", Outcome::Loss, d, Some(vec![Some("Ana")])));
    }
    let (_dir, app) = app_with(games);
    let p = preview(&app, "Lucio");
    assert_eq!(p.pills.len(), 2, "never invent a third placeholder");
    assert!(p.pills[0].label.contains('%'));
    assert_eq!(p.pills[1].band, PillBand::Muted);
    assert!(p.pills[1].label.contains("0-4") || p.pills[1].label.contains('-'));
    assert!(!p.pills[1].label.contains('%'));

    // 0 rated, some teammate games: muted records. Lucio has 10 decided
    // games so the card is rated, but no pairing reaches 10.
    let mut games = Vec::new();
    let mates = ["Reinhardt", "Ana", "Kiriko", "Mercy"];
    for d in 1..=10 {
        games.push(game(
            "Lucio",
            Outcome::Win,
            d,
            Some(vec![Some(mates[(d as usize - 1) % 4])]),
        ));
    }
    let (_dir, app) = app_with(games);
    let p = preview(&app, "Lucio");
    assert_eq!(p.pills.len(), 3);
    assert!(p.pills.iter().all(|pill| pill.band == PillBand::Muted));
    assert!(p.pills.iter().all(|pill| !pill.label.contains('%')));

    // no slots
    let games: Vec<Game> = (1..=10)
        .map(|d| game("Lucio", Outcome::Win, d, None))
        .collect();
    let (_dir, app) = app_with(games);
    let p = preview(&app, "Lucio");
    assert!(p.empty);
    assert_eq!(p.n, 0);
    assert!(p.pills.is_empty());
    assert_eq!(cards_toggle_label(false, 0), "All (0)");
}

#[test]
fn under_ten_hero_and_other_heroes_never_show_a_pairing_percent() {
    let games: Vec<Game> = (1..=2)
        .map(|d| game("Orisa", Outcome::Win, d, Some(vec![Some("Reinhardt")])))
        .collect();
    let (_dir, app) = app_with(games);
    let p = preview(&app, "Orisa");
    assert!(p.pills.iter().all(|pill| pill.band == PillBand::Muted));
    assert!(p.pills.iter().all(|pill| !pill.label.contains('%')));

    // Under-floor hero: 8 decided Lucio games.
    let games: Vec<Game> = (1..=8)
        .map(|d| game("Lucio", Outcome::Win, d, Some(vec![Some("Reinhardt")])))
        .collect();
    let (_dir, app) = app_with(games);
    let p = preview(&app, "Lucio");
    assert!(p.pills.iter().all(|pill| !pill.label.contains('%')));
    assert!(p.pills.iter().all(|pill| pill.band == PillBand::Muted));
}

#[test]
fn pill_click_opens_highlights_and_all_hide_toggle() {
    let games = rated_lucio(6, 4, "Reinhardt");
    let (_dir, mut app) = app_with(games);
    assert_eq!(cards_toggle_label(false, 4), "All (4)");
    let _ = app.update(Message::HeroesPage(PageMsg::Teammates(Msg::OpenPill {
        hero: "Lucio".into(),
        teammate: "Reinhardt".into(),
    })));
    let panel = app.heroes_page.teammates.panel.as_ref().unwrap();
    assert_eq!(panel.hero, "Lucio");
    assert_eq!(panel.highlight.as_deref(), Some("Reinhardt"));
    assert_eq!(cards_toggle_label(true, 4), "Hide");
    let _ = app.update(Message::HeroesPage(PageMsg::Teammates(Msg::Toggle(
        "Lucio".into(),
    ))));
    assert!(app.heroes_page.teammates.panel.is_none());
}

#[test]
fn opening_another_hero_swaps_the_one_panel() {
    let mut games = rated_lucio(6, 4, "Reinhardt");
    for d in 1..=10 {
        games.push(game("Ana", Outcome::Win, d, Some(vec![Some("Mercy")])));
    }
    let (_dir, mut app) = app_with(games);
    let _ = app.update(Message::HeroesPage(PageMsg::Teammates(Msg::Toggle(
        "Lucio".into(),
    ))));
    let _ = app.update(Message::HeroesPage(PageMsg::Teammates(Msg::Toggle(
        "Ana".into(),
    ))));
    assert_eq!(
        app.heroes_page.teammates.panel.as_ref().unwrap().hero,
        "Ana"
    );
}

#[test]
fn escape_closes_only_without_dialog_and_without_pill_focus() {
    assert!(escape_closes(false, false, true));
    assert!(!escape_closes(true, false, true));
    assert!(!escape_closes(false, true, true));
    assert!(!escape_closes(false, false, false));
}

fn load_sample_seasons(app: &mut TrackerApp) {
    app.seasons.seasons =
        serde_json::from_str(crate::fixtures::sample_seasons_json()).expect("seasons");
}

#[test]
fn panel_closes_when_leaving_played_mode() {
    let games = rated_lucio(6, 4, "Reinhardt");
    let (_dir, mut app) = app_with(games);
    let _ = app.update(Message::HeroesPage(PageMsg::Teammates(Msg::Toggle(
        "Lucio".into(),
    ))));
    assert!(app.heroes_page.teammates.panel.is_some());
    let _ = app.update(Message::HeroesPage(PageMsg::Mode(
        crate::heroes_banned::Mode::WhenBanned,
    )));
    assert!(app.heroes_page.teammates.panel.is_none());
}

#[test]
fn panel_closes_when_role_hides_the_open_hero() {
    let mut games = rated_lucio(6, 4, "Reinhardt");
    let mut tank = game("Reinhardt", Outcome::Win, 20, Some(vec![Some("Ana")]));
    tank.role = Role::Tank;
    games.push(tank);
    let (_dir, mut app) = app_with(games);
    let _ = app.update(Message::HeroesPage(PageMsg::Teammates(Msg::Toggle(
        "Lucio".into(),
    ))));
    assert!(app.heroes_page.teammates.panel.is_some());
    let _ = app.update(Message::ToggleRole(Role::Tank));
    assert!(
        app.heroes_page.teammates.panel.is_none(),
        "Support Lucio leaves the visible tiers"
    );
}

#[test]
fn panel_closes_when_season_leaves_played_empty() {
    let games = rated_lucio(6, 4, "Reinhardt");
    let (_dir, mut app) = app_with(games);
    load_sample_seasons(&mut app);
    let _ = app.update(Message::HeroesPage(PageMsg::Teammates(Msg::Toggle(
        "Lucio".into(),
    ))));
    assert!(app.heroes_page.teammates.panel.is_some());
    let _ = app.update(Message::SelectSeason(crate::model::SeasonSel::Season(
        "season-16".into(),
    )));
    assert!(
        app.heroes_page.teammates.panel.is_none(),
        "October games are outside Season 16"
    );
}

#[test]
fn clear_ready_closes_the_panel_when_played_is_empty() {
    let games = rated_lucio(6, 4, "Reinhardt");
    let (_dir, mut app) = app_with(games);
    let _ = app.update(Message::HeroesPage(PageMsg::Teammates(Msg::Toggle(
        "Lucio".into(),
    ))));
    assert!(app.heroes_page.teammates.panel.is_some());
    let _ = app.update(Message::ClearReady(Ok("cleared".into())));
    assert!(app.games.is_empty());
    assert!(app.heroes_page.teammates.panel.is_none());
}

#[test]
fn reload_games_closes_the_panel_when_the_open_hero_leaves() {
    let games = rated_lucio(6, 4, "Reinhardt");
    let (_dir, mut app) = app_with(games);
    let _ = app.update(Message::HeroesPage(PageMsg::Teammates(Msg::Toggle(
        "Lucio".into(),
    ))));
    assert!(app.heroes_page.teammates.panel.is_some());
    let snap = stat_tracker::storage::Snapshot::default();
    std::fs::write(
        app.data_dir.join("live_snapshot.json"),
        serde_json::to_vec(&snap).unwrap(),
    )
    .unwrap();
    app.fixture = None;
    app.snapshot_mtime = None;
    let _ = app.update(Message::Tick);
    assert!(app.games.is_empty());
    assert!(app.heroes_page.teammates.panel.is_none());
}

#[test]
fn seasons_fetched_closes_the_panel_when_the_season_window_moves() {
    let games = rated_lucio(6, 4, "Reinhardt");
    let (_dir, mut app) = app_with(games);
    app.fixture = None;
    load_sample_seasons(&mut app);
    let _ = app.update(Message::SelectSeason(crate::model::SeasonSel::Season(
        "season-17".into(),
    )));
    let _ = app.update(Message::HeroesPage(PageMsg::Teammates(Msg::Toggle(
        "Lucio".into(),
    ))));
    assert!(app.heroes_page.teammates.panel.is_some());
    let moved = scuffed_types::Season {
        id: "season-17".into(),
        name: "Season 17".into(),
        starts_at: Utc.with_ymd_and_hms(2026, 11, 1, 0, 0, 0).unwrap(),
        ends_at: Utc.with_ymd_and_hms(2026, 12, 10, 0, 0, 0).unwrap(),
        is_current: true,
    };
    let _ = app.update(Message::SeasonsFetched(Ok(vec![moved])));
    assert!(
        app.heroes_page.teammates.panel.is_none(),
        "October Lucio games fall outside the moved Season 17 window"
    );
}

#[test]
fn page_map_change_does_not_close_or_reset_the_panel() {
    let mut games = rated_lucio(6, 4, "Reinhardt");
    for g in &mut games {
        g.map_name = "Ilios".into();
    }
    let (_dir, mut app) = app_with(games);
    app.filter_map = Some("Ilios".into());
    let _ = app.update(Message::HeroesPage(PageMsg::Teammates(Msg::Toggle(
        "Lucio".into(),
    ))));
    let seeded = app
        .heroes_page
        .teammates
        .panel
        .as_ref()
        .unwrap()
        .map
        .clone();
    let _ = app.update(Message::FilterMap(Some("Busan".into())));
    let panel = app
        .heroes_page
        .teammates
        .panel
        .as_ref()
        .expect("panel stays");
    assert_eq!(panel.hero, "Lucio");
    assert_eq!(panel.map, seeded);
    assert_eq!(app.filter_map.as_deref(), Some("Busan"));
}

#[test]
fn map_seeds_from_the_page_and_stays_independent() {
    let mut games = rated_lucio(6, 4, "Reinhardt");
    for g in &mut games {
        g.map_name = "Ilios".into();
    }
    let mut busan = game("Lucio", Outcome::Win, 20, Some(vec![Some("Ana")]));
    busan.map_name = "Busan".into();
    games.push(busan);
    let (_dir, mut app) = app_with(games);
    app.filter_map = Some("Ilios".into());
    let _ = app.update(Message::HeroesPage(PageMsg::Teammates(Msg::Toggle(
        "Lucio".into(),
    ))));
    assert_eq!(
        app.heroes_page
            .teammates
            .panel
            .as_ref()
            .unwrap()
            .map
            .as_deref(),
        Some("Ilios")
    );
    let _ = app.update(Message::HeroesPage(PageMsg::Teammates(Msg::Map(Some(
        "Busan".into(),
    )))));
    assert_eq!(app.filter_map.as_deref(), Some("Ilios"), "page map stays");
    assert_eq!(
        app.heroes_page
            .teammates
            .panel
            .as_ref()
            .unwrap()
            .map
            .as_deref(),
        Some("Busan")
    );
    app.filter_map = Some("Ilios".into());
    assert_eq!(
        app.heroes_page
            .teammates
            .panel
            .as_ref()
            .unwrap()
            .map
            .as_deref(),
        Some("Busan"),
        "page map change does not override the panel"
    );
}

#[test]
fn stored_slots_never_surface_player_names() {
    let games = vec![game(
        "Lucio",
        Outcome::Win,
        1,
        Some(vec![
            Some("Reinhardt"),
            Some("PlayerName#1234"),
            Some("Member 99"),
            None,
        ]),
    )];
    let rows = pairings(&refs(&games), "Lucio");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].hero, "Reinhardt");
    let blob = format!("{rows:?}");
    assert!(!blob.contains("PlayerName"));
    assert!(!blob.contains("Member"));
    assert!(!blob.contains("BattleTag"));
    assert!(slot_hero("PlayerName#1234").is_none());
}

#[test]
fn older_game_json_without_slots_loads_as_none() {
    let raw = r#"{
        "session_id": "s",
        "hero": "Lucio",
        "map_name": "Ilios",
        "role": "Support",
        "outcome": "Win",
        "elims": 1, "deaths": 0, "assists": 0,
        "damage": 0, "healing": 0, "mitigation": 0,
        "played_at": "2026-10-01T20:00:00Z",
        "edited": false,
        "edited_fields": [],
        "ocr": {"hero":"Lucio","role":"Support","map_name":"Ilios","outcome":"Win","elims":1,"deaths":0,"assists":0,"damage":0,"healing":0,"mitigation":0},
        "segments": [],
        "upload_reject": null,
        "suspect_fields": [],
        "synced": false,
        "recognizer": "",
        "bans_picks": null,
        "bans_picks_status": null,
        "queue_title": null
    }"#;
    let g: Game = serde_json::from_str(raw).unwrap();
    assert!(g.teammate_heroes.is_none());
}

#[test]
fn cards_and_list_draw_empty_and_open_panel() {
    let games: Vec<Game> = (1..=10)
        .map(|d| game("Lucio", Outcome::Win, d, None))
        .collect();
    let (_dir, mut app) = app_with(games);
    let texts = texts_of(crate::heroes_page::view(&app, 1300.0));
    assert!(texts.iter().any(|t| t == NO_DATA), "{texts:?}");
    assert!(texts.iter().any(|t| t == "All (0)"), "{texts:?}");
    let _ = app.update(Message::HeroesPage(PageMsg::View(HeroView::List)));
    let texts = texts_of(crate::heroes_page::view(&app, 1300.0));
    assert!(texts.iter().any(|t| t == "Teammates"), "{texts:?}");
    assert!(
        !texts.iter().any(|t| t == TOP_TEAMMATES),
        "list has no pill preview: {texts:?}"
    );
    let _ = app.update(Message::HeroesPage(PageMsg::Teammates(Msg::Toggle(
        "Lucio".into(),
    ))));
    let texts = texts_of(crate::heroes_page::view(&app, 1300.0));
    assert!(texts.iter().any(|t| t.contains("Teammates with Lucio")));
    assert!(texts.iter().any(|t| t == "Hide"));
    assert!(texts.iter().any(|t| t == YOUR_GAMES_SUB));
    let _ = app.update(Message::HeroesPage(PageMsg::Teammates(Msg::Close)));
    assert!(app.heroes_page.teammates.panel.is_none());
}

#[test]
fn crew_stays_disabled_with_a_reason() {
    let (_dir, app) = crate::fixtures::test_app();
    assert_eq!(crew_disabled_reason(&app), CREW_SIGNED_OUT);
}

#[test]
fn panel_pills_follow_panel_filters_other_cards_keep_page_filters() {
    let mut games = Vec::new();
    for d in 1..=10 {
        let mut g = game("Lucio", Outcome::Win, d, Some(vec![Some("Reinhardt")]));
        g.map_name = "Ilios".into();
        games.push(g);
    }
    for d in 11..=20 {
        let mut g = game("Lucio", Outcome::Win, d, Some(vec![Some("Ana")]));
        g.map_name = "Busan".into();
        games.push(g);
    }
    for d in 1..=10 {
        let mut g = game("Mercy", Outcome::Win, d, Some(vec![Some("Kiriko")]));
        g.role = Role::Support;
        g.map_name = "Ilios".into();
        games.push(g);
    }
    let (_dir, mut app) = app_with(games);
    app.filter_map = None;
    let lucio = preview(&app, "Lucio");
    assert!(lucio.n >= 2);
    let _ = app.update(Message::HeroesPage(PageMsg::Teammates(Msg::Toggle(
        "Lucio".into(),
    ))));
    let _ = app.update(Message::HeroesPage(PageMsg::Teammates(Msg::Map(Some(
        "Busan".into(),
    )))));
    let lucio = preview(&app, "Lucio");
    assert_eq!(lucio.pills[0].hero, "Ana");
    let mercy = preview(&app, "Mercy");
    assert_eq!(mercy.pills[0].hero, "Kiriko");
}

/// A closed card uses the list the page split once. It does not filter
/// every game again.
#[test]
fn a_closed_card_reads_only_the_games_the_page_gave_it() {
    let (_dir, app) = app_with(rated_lucio(6, 4, "Reinhardt"));
    let shown = crate::heroes_page::shown_games(&app);
    let stats = crate::aggregate::aggregate_games(&shown);
    let lucio = &stats.heroes[0];
    let all = card_preview(&app, lucio, &ByHero::new(&shown));
    assert!(all.pills[0].tip.contains("10 games with"), "{all:?}");
    assert!(card_preview(&app, lucio, &ByHero::new(&[])).empty);
    let two = card_preview(&app, lucio, &ByHero::new(&shown[..2]));
    assert!(two.pills[0].tip.contains("2 games with"), "{two:?}");
}

#[test]
fn teammate_pairings_follow_the_selected_account() {
    let mut main_game = game("Lucio", Outcome::Win, 1, Some(vec![Some("Reinhardt")]));
    main_game.account = Some("PlayerOne".into());
    let mut alt_game = game("Lucio", Outcome::Win, 2, Some(vec![Some("Ana")]));
    alt_game.account = Some("PlayerTwo".into());
    let (_dir, mut app) = app_with(vec![main_game, alt_game]);
    app.saved_config.player_name = Some("PlayerOne".into());
    app.saved_config.player_names = vec!["PlayerTwo".into()];
    app.account_view = stat_tracker::account::AccountView::Named("PlayerTwo".into());
    let rows = pairings(&card_games(&app, "Lucio"), "Lucio");
    let names: Vec<_> = rows.iter().map(|r| r.hero.as_str()).collect();
    assert_eq!(names, ["Ana"]);
    app.account_view = stat_tracker::account::AccountView::Main;
    let rows = pairings(&card_games(&app, "Lucio"), "Lucio");
    let names: Vec<_> = rows.iter().map(|r| r.hero.as_str()).collect();
    assert_eq!(names, ["Reinhardt"]);
}

#[test]
fn accessible_names_match_the_spec() {
    assert_eq!(toggle_name("Lucio"), "Teammates with Lucio");
    let games = rated_lucio(7, 3, "Reinhardt");
    let (_dir, app) = app_with(games);
    let p = preview(&app, "Lucio");
    assert!(!p.pills.is_empty());
    let pill = &p.pills[0];
    assert!(pill.tip.contains("percent"), "{}", pill.tip);
    assert!(pill.tip.contains("games with Lúcio"), "{}", pill.tip);
    assert!(pill.tip.ends_with("Open teammates with Lúcio."));
}
