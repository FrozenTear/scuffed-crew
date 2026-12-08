use super::*;
use crate::aggregate::Record;

fn rec(wins: usize, losses: usize, draws: usize) -> Record {
    Record {
        games: wins + losses + draws,
        wins,
        losses,
        draws,
    }
}

fn hero(name: &str, wins: usize, losses: usize, draws: usize) -> HeroOnMap {
    HeroOnMap {
        hero: name.into(),
        record: rec(wins, losses, draws),
    }
}

fn map(name: &str, record: Record, heroes: Vec<HeroOnMap>) -> MapStats {
    MapStats {
        map: name.into(),
        record,
        heroes,
    }
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn sample_stats() -> Vec<MapStats> {
    vec![
        map(
            "Dorado",
            rec(5, 5, 0),
            vec![hero("Ashe", 4, 3, 0), hero("Cassidy", 2, 2, 0)],
        ),
        map(
            "Circuit Royal",
            rec(8, 4, 0),
            vec![
                hero("Ashe", 7, 5, 0),
                hero("Widowmaker", 5, 3, 0),
                hero("Cassidy", 11, 9, 0),
                hero("Mercy", 1, 0, 0),
            ],
        ),
        map(
            "Havana",
            rec(5, 6, 1),
            vec![
                hero("Sojourn", 2, 1, 0),
                hero("Ana", 2, 3, 0),
                hero("Kiriko", 5, 3, 0),
            ],
        ),
    ]
}

fn cards(page: MapVotePage) -> Vec<MapCard> {
    match page {
        MapVotePage::Cards(c) => c,
        MapVotePage::NotRead => panic!("expected cards"),
    }
}

fn pill_of(stats: &MapStats) -> RecordPill {
    match record_show(stats) {
        RecordShow::Pill(p) => p,
        RecordShow::UnderFloor(l) => panic!("under floor: {l}"),
    }
}

#[test]
fn matches_the_record_pill_frame() {
    let page = build_page(
        &sample_stats(),
        Some(&names(&["Circuit Royal", "Havana", "Dorado"])),
    );
    let c = cards(page);
    assert_eq!(c.len(), 3);
    assert_eq!(c[0].map, "Circuit Royal");
    assert_eq!(c[0].mode, "Escort");
    let shown: Vec<(String, String)> = c[0]
        .heroes
        .iter()
        .map(|h| (h.name.clone(), h.value.clone()))
        .collect();
    assert_eq!(
        shown,
        [
            ("Widow".to_string(), "63% \u{2191}".to_string()),
            ("Ashe".to_string(), "58% \u{2191}".to_string()),
            ("Cassidy".to_string(), "55% \u{2191}".to_string()),
        ]
    );
    let havana: Vec<(String, String)> = c[1]
        .heroes
        .iter()
        .map(|h| (h.name.clone(), h.value.clone()))
        .collect();
    assert_eq!(
        havana,
        [
            ("Kiriko".to_string(), "63% \u{2191}".to_string()),
            ("Ana".to_string(), "40% \u{2193}".to_string()),
            ("Sojourn".to_string(), "3 of 5".to_string()),
        ]
    );
    let dorado = &c[2];
    assert_eq!(
        dorado.record,
        RecordShow::Pill(RecordPill {
            text: "5-5 50%".into(),
            band: Band::Neutral,
            accessible: "Your record on Dorado: 5-5, 50%".into(),
        })
    );
    assert_eq!(dorado.heroes[1].name, "Cassidy");
    assert_eq!(dorado.heroes[1].value, "4 of 5");
    assert_eq!(dorado.heroes[1].band, None);
}

#[test]
fn record_pill_band_edges() {
    // 45%: 9-11. 46%: 6-7. 54%: 7-6. 55%: 11-9.
    let cases = [
        (rec(9, 11, 0), "9-11 45% \u{2193}", Band::Low),
        (rec(6, 7, 0), "6-7 46%", Band::Neutral),
        (rec(7, 6, 0), "7-6 54%", Band::Neutral),
        (rec(11, 9, 0), "11-9 55% \u{2191}", Band::High),
    ];
    for (r, text, band) in cases {
        let p = pill_of(&map("Busan", r, Vec::new()));
        assert_eq!(p.text, text);
        assert_eq!(p.band, band);
        assert_eq!(arrow(band).is_some(), band != Band::Neutral);
    }
}

#[test]
fn hero_pill_band_edges() {
    let cases = [
        (hero("Ana", 9, 11, 0), "45% \u{2193}", Band::Low),
        (hero("Ana", 6, 7, 0), "46%", Band::Neutral),
        (hero("Ana", 7, 6, 0), "54%", Band::Neutral),
        (hero("Ana", 11, 9, 0), "55% \u{2191}", Band::High),
    ];
    for (h, value, band) in cases {
        let p = hero_pill(&h);
        assert_eq!(p.value, value);
        assert_eq!(p.band, Some(band));
    }
}

#[test]
fn record_floor_is_ten_decided_games() {
    let nine = record_show(&map("Dorado", rec(5, 4, 0), Vec::new()));
    assert_eq!(
        nine,
        RecordShow::UnderFloor("Your record: not enough games (9 of 10)".into())
    );
    let mut undecided = rec(5, 4, 0);
    undecided.games = 15;
    assert_eq!(
        record_show(&map("Dorado", undecided, Vec::new())),
        RecordShow::UnderFloor("Your record: not enough games (9 of 10)".into()),
        "undecided games do not count"
    );
    assert!(matches!(
        record_show(&map("Dorado", rec(5, 5, 0), Vec::new())),
        RecordShow::Pill(_)
    ));
    // Under the floor the frame shows no pill, only the line.
    let c = cards(build_page(
        &[map("Dorado", rec(3, 3, 0), vec![hero("Ashe", 4, 3, 0)])],
        Some(&names(&["Dorado", "Havana", "Busan"])),
    ));
    assert_eq!(
        c[0].record,
        RecordShow::UnderFloor("Your record: not enough games (6 of 10)".into())
    );
    let strings = page_strings(&MapVotePage::Cards(c.clone()));
    assert!(strings.contains(&"Your record: not enough games (6 of 10)".to_string()));
    // A map never played: 0 of 10 and no pills.
    assert_eq!(
        c[1].record,
        RecordShow::UnderFloor("Your record: not enough games (0 of 10)".into())
    );
    assert!(c[1].heroes.is_empty());
}

#[test]
fn hero_floor_is_five_decided_games() {
    let four = hero_pill(&hero("Cassidy", 2, 2, 0));
    assert_eq!(four.value, "4 of 5");
    assert!(!four.value.contains('%'));
    assert_eq!(four.band, None);
    assert_eq!(four.accessible, "Cassidy. Not enough games (4 of 5)");
    let five = hero_pill(&hero("Cassidy", 3, 2, 0));
    assert_eq!(five.value, "60% \u{2191}");
    assert_eq!(five.accessible, "Cassidy: 60%");
}

#[test]
fn draws_are_in_the_record_and_the_denominator() {
    let p = pill_of(&map("Havana", rec(5, 6, 1), Vec::new()));
    assert_eq!(p.text, "5-6-1 42% \u{2193}");
    assert_eq!(p.band, Band::Low);
    assert_eq!(p.accessible, "Your record on Havana: 5-6-1, 42%");
}

#[test]
fn record_pill_accessible_name() {
    let p = pill_of(&map("Circuit Royal", rec(8, 4, 0), Vec::new()));
    assert_eq!(p.text, "8-4 67% \u{2191}");
    assert_eq!(p.accessible, "Your record on Circuit Royal: 8-4, 67%");
}

#[test]
fn not_is_lowercase_after_a_label_and_capital_alone() {
    let line = match record_show(&map("Busan", rec(1, 1, 0), Vec::new())) {
        RecordShow::UnderFloor(l) => l,
        RecordShow::Pill(_) => panic!("pill"),
    };
    assert_eq!(line, "Your record: not enough games (2 of 10)");
    let alone = hero_pill(&hero("Sojourn", 2, 1, 0)).accessible;
    assert!(alone.contains("Not enough games (3 of 5)"), "{alone}");
}

#[test]
fn short_names_with_the_full_name_in_the_accessible_name() {
    let cases = [
        ("Widowmaker", "Widow"),
        ("Reinhardt", "Rein"),
        ("Junker Queen", "Queen"),
        ("Soldier: 76", "Soldier"),
        ("Wrecking Ball", "Ball"),
        ("Lifeweaver", "Lifeweaver"),
        ("Torbjörn", "Torbjörn"),
    ];
    for (full, short) in cases {
        assert_eq!(short_hero(full), short);
        let rated = hero_pill(&hero(full, 3, 2, 0));
        assert_eq!(rated.name, short);
        assert!(rated.accessible.starts_with(full), "{}", rated.accessible);
        let under = hero_pill(&hero(full, 1, 0, 0));
        assert_eq!(under.name, short);
        assert!(under.accessible.starts_with(full), "{}", under.accessible);
    }
}

#[test]
fn cards_keep_the_published_order() {
    // Dorado has the lowest record and sorts first by name, Circuit Royal
    // the highest: the cards keep the order the names came in all the same.
    for order in [
        ["Havana", "Dorado", "Circuit Royal"],
        ["Dorado", "Circuit Royal", "Havana"],
        ["Circuit Royal", "Havana", "Dorado"],
    ] {
        let c = cards(build_page(&sample_stats(), Some(&names(&order))));
        let got: Vec<&str> = c.iter().map(|c| c.map.as_str()).collect();
        assert_eq!(got, order);
    }
}

#[test]
fn unread_partial_or_unknown_names_show_the_empty_state() {
    let stats = sample_stats();
    let bad: [Option<Vec<String>>; 8] = [
        None,
        Some(Vec::new()),
        Some(names(&["Havana"])),
        Some(names(&["Havana", "Dorado"])),
        Some(names(&["Havana", " ", "Dorado"])),
        Some(names(&["Havana", "Dorado", "Ilio5"])),
        Some(names(&["Havana", "Dorado", "Havana"])),
        Some(names(&["Havana", "Dorado", "Busan", "Ilios"])),
    ];
    for names in bad {
        let page = build_page(&stats, names.as_deref());
        assert_eq!(page, MapVotePage::NotRead, "{names:?}");
        let strings = page_strings(&page);
        assert!(strings.contains(&NOT_READ.to_string()));
        assert_eq!(strings.len(), 2, "the intro and the one line");
    }
    assert_eq!(MapVotePage::default(), MapVotePage::NotRead);
    assert_eq!(NOT_READ, "Map names were not read for this vote.");
}

#[test]
fn sample_data_never_ships() {
    let pages = [
        MapVotePage::NotRead,
        build_page(
            &sample_stats(),
            Some(&names(&["Circuit Royal", "Havana", "Dorado"])),
        ),
        build_page(&[], Some(&names(&["Busan", "Ilios", "Rialto"]))),
    ];
    for page in &pages {
        for s in page_strings(page) {
            assert!(!s.to_lowercase().contains("sample"), "{s}");
        }
        if let MapVotePage::Cards(cards) = page {
            for c in cards {
                if let RecordShow::Pill(p) = &c.record {
                    assert!(!p.accessible.to_lowercase().contains("sample"));
                }
                for h in &c.heroes {
                    assert!(!h.accessible.to_lowercase().contains("sample"));
                }
            }
        }
    }
    let src = include_str!("overlay_map_vote.rs");
    assert!(!src.contains(concat!("Sample", " data")));
}

#[test]
fn header_copy_matches_the_frames() {
    // "Map vote" shows once: the page indicator names the page, the body
    // never repeats it.
    let labels = crate::overlay_marks::page_indicator_labels(&PageState {
        page: Page::MapVote,
        ..PageState::default()
    });
    assert_eq!(labels.iter().filter(|l| **l == "Map vote").count(), 1);
    for page in [
        MapVotePage::NotRead,
        build_page(
            &sample_stats(),
            Some(&names(&["Circuit Royal", "Havana", "Dorado"])),
        ),
    ] {
        assert!(!page_strings(&page).iter().any(|s| s == "Map vote"));
    }
    assert_eq!(
        INTRO,
        "Your best heroes on the maps in this vote. Past results, not a suggestion."
    );
}

#[test]
fn pills_never_overflow_two_rows() {
    // The widest names at the cap still fit two rows at 360 px.
    let wide = [
        hero_pill(&hero("Lifeweaver", 11, 9, 0)),
        hero_pill(&hero("Baptiste", 11, 9, 0)),
        hero_pill(&hero("Brigitte", 11, 9, 0)),
    ];
    assert!(pill_rows(&wide) <= 2);
    // The estimate errs wide but stays close: Circuit Royal's frame row
    // (97 + 6 + 90 + 6 + 111 = 310 px estimated) is one line, as drawn.
    let c = cards(build_page(
        &sample_stats(),
        Some(&names(&["Circuit Royal", "Havana", "Dorado"])),
    ));
    assert_eq!(pill_rows(&c[0].heroes), 1);
    for card in &c {
        assert!(pill_rows(&card.heroes) <= 2, "{}", card.map);
    }
    assert_eq!(pill_rows(&[]), 0);
    assert_eq!(HERO_PILLS_MAX, 3);
    let page = build_page(
        &sample_stats(),
        Some(&names(&["Circuit Royal", "Havana", "Dorado"])),
    );
    let h = body_height(&page);
    assert!(h > body_height(&MapVotePage::NotRead));
    assert!(h < 700, "{h}");
}

#[test]
fn vote_names_need_the_map_vote_page_and_a_current_stage() {
    let dir = tempfile::tempdir().unwrap();
    let poll = stat_tracker::config::NEW_READER_POLL_INTERVAL;
    let now = 1_000;
    std::fs::write(crate::daemon::pid_file(dir.path()), "7").unwrap();
    let status = stat_tracker::ocr_status::status_path(dir.path());
    let write = |pid: u32, kind: &str, seen: i64| {
        std::fs::write(
            &status,
            format!(
                r#"{{"pid":{pid},"companion_stage":{{"kind":"{kind}","maps":["Havana","Busan","Rialto"],"since":{seen},"seen":{seen}}}}}"#
            ),
        )
        .unwrap();
    };
    let on_vote = PageState {
        page: Page::MapVote,
        ..PageState::default()
    };
    write(7, "map_vote", now);
    assert_eq!(
        vote_names(dir.path(), &on_vote, now, poll),
        Some(names(&["Havana", "Busan", "Rialto"]))
    );
    // Other pages do not read the status.
    assert_eq!(
        vote_names(dir.path(), &PageState::default(), now, poll),
        None
    );
    // Another pid, a stale seen, or another stage: no names.
    write(8, "map_vote", now);
    assert_eq!(vote_names(dir.path(), &on_vote, now, poll), None);
    write(7, "map_vote", now - 1_000);
    assert_eq!(vote_names(dir.path(), &on_vote, now, poll), None);
    write(7, "hero_select", now);
    assert_eq!(vote_names(dir.path(), &on_vote, now, poll), None);
    // No pid file: no names.
    write(7, "map_vote", now);
    std::fs::remove_file(crate::daemon::pid_file(dir.path())).unwrap();
    assert_eq!(vote_names(dir.path(), &on_vote, now, poll), None);
}

#[test]
fn the_overlay_draws_the_page_and_grows_for_it() {
    use crate::model::SeasonSel;
    let clock = chrono::Utc::now();
    let mut model = crate::overlay::build_model(&[], &[], &SeasonSel::AllTime, clock, false, true);
    model.pages = PageState {
        page: Page::MapVote,
        ..PageState::default()
    };
    let unread_h = crate::overlay::content_height(&model);
    let _ = crate::overlay::view(&model);
    model.map_vote = build_page(
        &sample_stats(),
        Some(&names(&["Circuit Royal", "Havana", "Dorado"])),
    );
    let _ = crate::overlay::view(&model);
    let cards_h = crate::overlay::content_height(&model);
    assert!(cards_h > unread_h);
    assert!(cards_h < 900, "{cards_h}");
    // Tonight never draws the vote, whatever the model holds.
    model.pages = PageState::default();
    let _ = crate::overlay::view(&model);
}
