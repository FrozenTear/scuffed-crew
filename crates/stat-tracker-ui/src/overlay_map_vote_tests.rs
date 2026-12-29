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
    let bad: [Option<Vec<String>>; 9] = [
        None,
        Some(Vec::new()),
        Some(names(&["Havana"])),
        Some(names(&["Havana", "Dorado"])),
        Some(names(&["Havana", " ", "Dorado"])),
        Some(names(&["Havana", "Dorado", "Ilio5"])),
        Some(names(&["Havana", "Dorado", "Havana"])),
        Some(names(&["Havana", "Dorado", "Busan", "Ilios"])),
        // The catalog match is exact-case.
        Some(names(&["havana", "Dorado", "Busan"])),
    ];
    for names in bad {
        let page = build_page(&stats, names.as_deref());
        assert_eq!(page, MapVotePage::NotRead, "{names:?}");
        let strings = page_strings(&page);
        assert!(strings.contains(&NOT_READ.to_string()));
        assert_eq!(strings.len(), 2, "the intro and the one line");
    }
    // A padded name is trimmed and read.
    let padded = cards(build_page(
        &stats,
        Some(&names(&[" Havana ", "Dorado", "Busan"])),
    ));
    let got: Vec<&str> = padded.iter().map(|c| c.map.as_str()).collect();
    assert_eq!(got, ["Havana", "Dorado", "Busan"]);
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
    // A companion_stage of a bad shape reads as no stage: no names.
    std::fs::write(&status, r#"{"pid":7,"companion_stage":5}"#).unwrap();
    assert_eq!(vote_names(dir.path(), &on_vote, now, poll), None);
    std::fs::write(
        &status,
        r#"{"pid":7,"companion_stage":{"kind":"map_vote","maps":"Havana"}}"#,
    )
    .unwrap();
    assert_eq!(vote_names(dir.path(), &on_vote, now, poll), None);
    // A status file that does not parse, is missing, or cannot be read (a
    // directory in its place): no names.
    std::fs::write(&status, "{not json").unwrap();
    assert_eq!(vote_names(dir.path(), &on_vote, now, poll), None);
    std::fs::remove_file(&status).unwrap();
    assert_eq!(vote_names(dir.path(), &on_vote, now, poll), None);
    std::fs::create_dir(&status).unwrap();
    assert_eq!(vote_names(dir.path(), &on_vote, now, poll), None);
    std::fs::remove_dir(&status).unwrap();
    // A good file reads again, so each `None` above came from its own case.
    write(7, "map_vote", now);
    assert!(vote_names(dir.path(), &on_vote, now, poll).is_some());
    // No pid file: no names.
    write(7, "map_vote", now);
    std::fs::remove_file(crate::daemon::pid_file(dir.path())).unwrap();
    assert_eq!(vote_names(dir.path(), &on_vote, now, poll), None);
}

fn tracker_standin() -> std::path::PathBuf {
    use std::sync::OnceLock;
    static BIN: OnceLock<std::path::PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!(
            "scuffed-stat-tracker-standin-ui-vote-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("standin.c");
        let bin = dir.join("scuffed-stat-tracker");
        std::fs::write(
            &src,
            "#include <unistd.h>\nint main(void){for(;;)pause();}\n",
        )
        .unwrap();
        let status = std::process::Command::new("cc")
            .args(["-O2", "-o"])
            .arg(&bin)
            .arg(&src)
            .status()
            .expect("cc");
        assert!(status.success(), "stand-in compile failed");
        bin
    })
    .clone()
}

struct LiveDaemon {
    child: std::process::Child,
}

impl Drop for LiveDaemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn write_live_daemon(dir: &std::path::Path) -> LiveDaemon {
    let mut child = std::process::Command::new(tracker_standin())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    assert!(
        child.try_wait().unwrap().is_none(),
        "stand-in tracker exited immediately"
    );
    let pid = child.id();
    let ticks = stat_tracker::proc_id::proc_start_ticks(pid).expect("start ticks");
    std::fs::write(dir.join("daemon.pid"), format!("{pid}\n{ticks}\n")).unwrap();
    LiveDaemon { child }
}

fn write_game_memory(
    dir: &std::path::Path,
    vote: &[&str],
    locked: Option<&str>,
    updated_at: i64,
) -> LiveDaemon {
    let pid = std::process::id();
    let ticks = stat_tracker::proc_id::proc_start_ticks(pid).expect("start ticks");
    let body = serde_json::json!({
        "ow_pid": pid,
        "ow_start_ticks": ticks,
        "vote_maps": vote,
        "locked_map": locked,
        "updated_at": updated_at,
    });
    std::fs::write(
        dir.join(stat_tracker::companion_game::FILE_NAME),
        serde_json::to_vec(&body).unwrap(),
    )
    .unwrap();
    write_live_daemon(dir)
}

#[test]
fn vote_names_stay_after_the_stage_goes_stale_or_moves_on() {
    let dir = tempfile::tempdir().unwrap();
    let poll = stat_tracker::config::NEW_READER_POLL_INTERVAL;
    let now = chrono::Utc::now().timestamp();
    let on_vote = PageState {
        page: Page::MapVote,
        ..PageState::default()
    };
    let _daemon = write_game_memory(
        dir.path(),
        &["Havana", "Busan", "Rialto"],
        Some("Havana"),
        now,
    );
    let pid = std::process::id();
    std::fs::write(
        stat_tracker::ocr_status::status_path(dir.path()),
        format!(
            r#"{{"pid":{pid},"companion_stage":{{"kind":"hero_ban","maps":["Havana"],"since":{now},"seen":{now}}}}}"#
        ),
    )
    .unwrap();
    assert_eq!(
        vote_names(dir.path(), &on_vote, now, poll),
        Some(names(&["Havana", "Busan", "Rialto"]))
    );
    // A GUI restart does not clear the file: the same read still works.
    assert_eq!(
        vote_names(dir.path(), &on_vote, now, poll).as_deref(),
        Some(names(&["Havana", "Busan", "Rialto"]).as_slice())
    );
}

#[test]
fn vote_names_do_not_use_another_process_memory() {
    let dir = tempfile::tempdir().unwrap();
    let poll = stat_tracker::config::NEW_READER_POLL_INTERVAL;
    let now = chrono::Utc::now().timestamp();
    let on_vote = PageState {
        page: Page::MapVote,
        ..PageState::default()
    };
    let body = serde_json::json!({
        "ow_pid": 1,
        "ow_start_ticks": 1,
        "vote_maps": ["Havana", "Busan", "Rialto"],
        "locked_map": "Havana",
        "updated_at": now,
    });
    std::fs::write(
        dir.path().join(stat_tracker::companion_game::FILE_NAME),
        serde_json::to_vec(&body).unwrap(),
    )
    .unwrap();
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

/// Width of `s` as iced lays it out in `font` at `SIZE_META`, with the
/// bundled Urbanist loaded (the headless renderer loads it).
fn drawn_text_width(s: &str, font: iced::Font) -> f32 {
    use iced::advanced::graphics::text::Paragraph;
    use iced::advanced::text::{self as core_text, Paragraph as _};
    use iced::widget::text::{LineHeight, Shaping, Wrapping};
    Paragraph::with_text(core_text::Text {
        content: s,
        bounds: iced::Size::new(10_000.0, 1_000.0),
        size: iced::Pixels(SIZE_META),
        line_height: LineHeight::default(),
        font,
        align_x: core_text::Alignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping: Shaping::default(),
        wrapping: Wrapping::None,
    })
    .min_bounds()
    .width
}

/// Width of a hero pill as drawn: name in Medium, value in Bold, the 5 px
/// gap between them and 10 px padding on each side. The 1 px border is
/// drawn inside the pill.
fn drawn_pill_width(h: &HeroPill) -> f32 {
    drawn_text_width(&h.name, FONT_MEDIUM)
        + drawn_text_width(&h.value, FONT_BOLD)
        + 5.0
        + 2.0 * 10.0
}

/// Room for pills in a card as drawn: 360 less 12 px padding on each side
/// of the panel and of the card.
const DRAWN_ROW_W: f32 = (360 - 2 * 12 - 2 * 12) as f32;

/// Rows the drawn pills take in a card, by iced's wrap rule for a wrapped
/// row: a pill starts a new row when it ends past the width.
fn drawn_rows(pills: &[HeroPill]) -> u32 {
    let mut rows = 0;
    let mut x = 0.0_f32;
    for p in pills {
        let w = drawn_pill_width(p);
        if rows == 0 {
            rows = 1;
        } else if x + w > DRAWN_ROW_W {
            rows += 1;
            x = 0.0;
        }
        x += w + PILL_GAP as f32;
    }
    rows
}

fn hero_pill_with(name: &str, value: &str) -> HeroPill {
    HeroPill {
        name: name.into(),
        value: value.into(),
        band: None,
        accessible: String::new(),
    }
}

/// Every value a hero pill shows: "0%" to "100%", each with an up or down
/// mark, and "n of 5" under the floor.
fn pill_values() -> Vec<String> {
    let mut v: Vec<String> = (0..=100).map(|p| format!("{p}%")).collect();
    for p in 0..=100 {
        v.push(format!("{p}% \u{2191}"));
        v.push(format!("{p}% \u{2193}"));
    }
    for n in 0..HERO_MIN {
        v.push(format!("{n} of {HERO_MIN}"));
    }
    v
}

/// Every hero display name as drawn on a pill (short names applied).
fn drawn_names() -> Vec<&'static str> {
    // The display names the stats group under (with accents, "Lúcio"),
    // plus the plain list, short names applied.
    let mut names: Vec<&'static str> = scuffed_types::HERO_NAMES
        .iter()
        .map(|h| short_hero(h.display))
        .chain(scuffed_types::HEROES.iter().map(|n| short_hero(n)))
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// Allowed f32 rounding between the advance table and iced's layout.
const FLOAT_SLACK_PX: f32 = 0.01;

#[test]
fn pill_width_is_never_under_the_drawn_urbanist_width() {
    let _renderer = crate::games_bans_view::tests::headless();
    // The drawn width comes from iced's text layout with the bundled
    // Urbanist, so this checks the advance table against the real font.
    let one = drawn_text_width("Mauga", FONT_MEDIUM);
    assert!(one > 40.0 && one < 45.0, "fonts not loaded: {one}");
    let mut checked = 0;
    for name in drawn_names() {
        for value in pill_values() {
            let p = hero_pill_with(name, &value);
            let (est, drawn) = (pill_width(&p), drawn_pill_width(&p));
            // The table and the layout sum the same advances in a different
            // order, so f32 rounding can leave the estimate a few millionths
            // of a pixel under. A real underestimate is a whole glyph off.
            assert!(
                est + FLOAT_SLACK_PX >= drawn,
                "{name} {value}: estimate {est} under drawn {drawn}"
            );
            // No upper bound: the table leaves out Urbanist kerning, which
            // for these names and values nets to tightening (the assert
            // above), so the estimate runs a few px over. Over only makes
            // the surface taller and cannot cut it. An estimate that wraps
            // too early is caught only on the one-row Circuit Royal card in
            // pills_never_overflow_two_rows, not on every combination of
            // names and values.
            checked += 1;
        }
    }
    assert!(checked > 10_000, "{checked}");
}

#[test]
fn pill_width_covers_a_character_not_in_the_advance_table() {
    let _renderer = crate::games_bans_view::tests::headless();
    // "Æ" is in Urbanist but not in the table, so it takes the fallback
    // arm: the widest glyph plus the largest positive kerning pair.
    assert_eq!(urbanist_units('\u{c6}'), (2130 + 191, 2175 + 219));
    for (name, value) in [("\u{c6}", "50%"), ("Mauga", "5\u{c6}%")] {
        let p = hero_pill_with(name, value);
        let (est, drawn) = (pill_width(&p), drawn_pill_width(&p));
        assert!(
            est + FLOAT_SLACK_PX >= drawn,
            "{name} {value}: estimate {est} under drawn {drawn}"
        );
    }
}

#[test]
fn site_and_qa_example_card_is_counted_as_two_rows() {
    let _renderer = crate::games_bans_view::tests::headless();
    // Site's and QA's example: Roadhog 50%, Mauga 50%, Symmetra 40% down.
    // The drawn pills plus two 6 px gaps need about 330 px, more than the
    // 312 px row, so iced wraps Symmetra to a second row. The old 7 px a
    // character guess gave 310 px and counted one row.
    let example = [
        hero_pill_with("Roadhog", "50%"),
        hero_pill_with("Mauga", "50%"),
        hero_pill_with("Symmetra", "40% \u{2193}"),
    ];
    let drawn: f32 = example.iter().map(drawn_pill_width).sum::<f32>() + 2.0 * PILL_GAP as f32;
    assert!(drawn > DRAWN_ROW_W, "drawn row {drawn}");
    assert_eq!(drawn_rows(&example), 2);
    assert_eq!(pill_rows(&example), 2);

    // The same three heroes, each with a down mark.
    let down = [
        hero_pill_with("Roadhog", "50% \u{2193}"),
        hero_pill_with("Mauga", "50% \u{2193}"),
        hero_pill_with("Symmetra", "40% \u{2193}"),
    ];
    assert_eq!(drawn_rows(&down), 2);
    assert_eq!(pill_rows(&down), 2);
}

#[test]
fn body_height_counts_the_spacing_before_the_pill_block() {
    // Dorado has hero pills on one row; Havana and Busan have no games, so
    // no pills and the "not enough games" line.
    let stats = vec![map("Dorado", rec(8, 4, 0), vec![hero("Ashe", 4, 3, 0)])];
    let page = build_page(&stats, Some(&names(&["Dorado", "Havana", "Busan"])));
    let c = cards(page.clone());
    assert_eq!(c.len(), 3);
    assert!(!c[0].heroes.is_empty());
    assert_eq!(pill_rows(&c[0].heroes), 1);
    assert!(c[1].heroes.is_empty() && c[2].heroes.is_empty());
    assert!(matches!(c[1].record, RecordShow::UnderFloor(_)));
    // Hand-computed from the view: intro 36; each card the 12 px gap, 24 px
    // card padding, 26 px name row, 2 px spacing and 16 px mode line (80);
    // the under-floor line adds 2 + 18; the pill block adds the column's
    // 2 px spacing, its 6 px top padding and one 26 px pill row.
    let dorado = 80 + 2 + 6 + 26;
    let no_games = 80 + 2 + 18;
    assert_eq!(body_height(&page), 36 + dorado + 2 * no_games);
}
