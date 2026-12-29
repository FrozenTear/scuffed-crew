use super::*;
use crate::games_rows::tests::game;
use crate::games_rows::{Col, Grid, Width, columns};
use crate::model::Outcome;
use stat_tracker::model::{QueueTitle, RankNumber, RankText, RankUpdate};

fn title(value: &str) -> QueueTitle {
    QueueTitle {
        value: Some(value.into()),
        confidence: 0.95,
        ..QueueTitle::default()
    }
}

/// A game with `title` read on its pre-game screens and `rank` read on its
/// rank screen, with the queue fields the app gets from the store.
fn game_with(title_word: Option<&str>, rank: Option<RankUpdate>) -> Game {
    let mut g = game(Outcome::Win, "2026-12-06T21:14:00Z", &[]);
    crate::games_queue::tests::set_queue(&mut g, title_word.map(title), Some(6), rank);
    g
}

fn tier_read() -> RankUpdate {
    RankUpdate {
        role_rank: Some(RankText {
            value: "DIAMOND".into(),
            confidence: 0.9,
        }),
        division: Some(RankNumber {
            value: 3,
            confidence: 0.9,
        }),
        ..RankUpdate::default()
    }
}

#[test]
fn a_competitive_game_with_no_rank_read_says_rank_not_read() {
    for word in [
        "OPEN QUEUE",
        "6V6 OPEN QUEUE",
        "5V5 ROLE QUEUE",
        "COMPETITIVE 6V6 ROLE QUEUE",
    ] {
        let g = game_with(Some(word), None);
        assert!(
            g.rank_slot.is_some(),
            "{word}: the upload sends a rank object"
        );
        assert!(rank_not_read(&g, false), "{word}");
    }
}

#[test]
fn a_rank_that_was_read_is_not_a_gap() {
    let g = game_with(Some("OPEN QUEUE"), Some(tier_read()));
    assert!(RankShown::from_game(&g).is_some());
    assert!(!rank_not_read(&g, false));
}

#[test]
fn a_game_the_readers_did_not_touch_keeps_the_plain_dash() {
    // no title: the queue title reader was off, so nothing says Competitive
    assert!(!rank_not_read(&game_with(None, None), false));
    // Arcade and Custom send no rank at all. Quick Play and Stadium send
    // a queue-only rank and still keep the plain "-": they are not a
    // Competitive rank gap.
    for word in ["ARCADE", "CUSTOM GAME"] {
        let g = game_with(Some(word), None);
        assert!(g.rank_slot.is_none(), "{word}");
        assert!(!rank_not_read(&g, false), "{word}");
    }
    for word in ["QUICK PLAY", "UNRANKED", "STADIUM"] {
        let g = game_with(Some(word), None);
        assert!(
            g.rank_slot.is_some_and(|s| !s.queue.is_competitive_slot()),
            "{word}"
        );
        assert!(!rank_not_read(&g, false), "{word}");
    }
}

#[test]
fn a_game_with_a_rank_screen_field_is_not_a_gap() {
    // hero SR alone is a field read on the rank screen that the upload keeps:
    // the game has a read, so the cell does not claim the rank was not read
    let sr = RankUpdate {
        hero_sr: Some(RankNumber {
            value: 3300,
            confidence: 0.9,
        }),
        ..RankUpdate::default()
    };
    let g = game_with(Some("OPEN QUEUE"), Some(sr));
    assert!(g.rank_slot.is_some_and(|s| s.rank_read));
    assert!(!rank_not_read(&g, false));
}

/// The note fits the Rank column at every grid, measured the way the rank
/// cell's own width test does: the cell does not wrap and clips to the
/// column, so a wider note would lose its last word.
#[test]
fn the_note_fits_the_rank_column_at_every_grid() {
    use iced::advanced::layout::Limits;
    use iced::advanced::widget::Tree;
    let renderer = crate::games_bans_view::tests::headless();
    let mut cell = empty_cell(&game_with(Some("OPEN QUEUE"), None), false);
    let mut tree = Tree::new(&cell);
    let limits = Limits::new(iced::Size::ZERO, iced::Size::new(10_000.0, 400.0));
    let width = cell
        .as_widget_mut()
        .layout(&mut tree, &renderer, &limits)
        .bounds()
        .width;
    eprintln!("Rank not read needs {width}");
    for grid in [Grid::Wide, Grid::Mid, Grid::Narrow] {
        let rank_w = columns(grid)
            .into_iter()
            .find_map(|(c, w)| match (c, w) {
                (Col::Rank, Width::Px(px)) => Some(px),
                _ => None,
            })
            .expect("a fixed Rank column");
        assert!(width <= rank_w, "{grid:?}: {width} is wider than {rank_w}");
    }
}

/// The texts the real Rank cell draws, read back through a headless
/// layout at the column width. Same Operation collector as
/// `heroes_banned_view_tests`.
fn drawn(g: &Game) -> Vec<String> {
    use iced::Rectangle;
    use iced::advanced::Layout;
    use iced::advanced::layout::Limits;
    use iced::advanced::widget::operation::Operation;
    use iced::advanced::widget::{Id, Tree};
    struct Collect(Vec<String>);
    impl Operation<()> for Collect {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<()>)) {
            operate(self);
        }
        fn text(&mut self, _id: Option<&Id>, _bounds: Rectangle, text: &str) {
            self.0.push(text.to_string());
        }
    }
    let renderer = crate::games_bans_view::tests::headless();
    let mut cell = crate::games_rank::cell(g, false);
    let mut tree = Tree::new(&cell);
    let node = cell.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &Limits::new(iced::Size::ZERO, iced::Size::new(96.0, 400.0)),
    );
    let mut collect = Collect(Vec::new());
    cell.as_widget_mut()
        .operate(&mut tree, Layout::new(&node), &renderer, &mut collect);
    collect.0
}

/// What `games_rank::cell` actually draws: the note for a Competitive game
/// with no rank read, and "-" for Quick Play, no queue title, and hero SR
/// alone. Predicate and width tests do not read this text.
#[test]
fn the_rank_cell_draws_the_note() {
    assert_eq!(drawn(&game_with(Some("5V5 ROLE QUEUE"), None)), [NOT_READ]);
    assert_eq!(drawn(&game_with(Some("OPEN QUEUE"), None)), [NOT_READ]);
    assert_eq!(drawn(&game_with(Some("QUICK PLAY"), None)), ["-"]);
    assert_eq!(drawn(&game_with(None, None)), ["-"]);
    let sr = RankUpdate {
        hero_sr: Some(RankNumber {
            value: 3300,
            confidence: 0.9,
        }),
        ..RankUpdate::default()
    };
    assert_eq!(drawn(&game_with(Some("OPEN QUEUE"), Some(sr))), ["-"]);
}

/// Texts the real Rank cell of a Games table row draws, plus every text
/// on that row, read back through a headless layout of `game_row`.
fn drawn_row(g: &Game, in_progress: bool) -> (Vec<String>, Vec<String>) {
    use iced::Rectangle;
    use iced::advanced::Layout;
    use iced::advanced::layout::Limits;
    use iced::advanced::widget::operation::Operation;
    use iced::advanced::widget::{Id, Tree};

    struct Collect {
        bounds: Rectangle,
        all: Vec<String>,
        in_rank: Vec<String>,
    }
    impl Operation<()> for Collect {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<()>)) {
            operate(self);
        }
        fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, text: &str) {
            self.all.push(text.to_string());
            if self.bounds.contains(bounds.center()) {
                self.in_rank.push(text.to_string());
            }
        }
    }

    fn row_node(node: &iced::advanced::layout::Node) -> &iced::advanced::layout::Node {
        match node.children() {
            [only] => row_node(only),
            [] => panic!("no row under {:?}", node.bounds()),
            _ => node,
        }
    }

    let window = 1440.0;
    let width = window - 2.0 * crate::theme::page_gutter(window);
    let cols = columns(Grid::Wide);
    let rank_at = cols
        .iter()
        .position(|(c, _)| *c == Col::Rank)
        .expect("a Rank column");
    let renderer = crate::games_bans_view::tests::headless();
    let mut row = crate::games_table::game_row(
        g,
        &cols,
        crate::games_rows::TabState::default(),
        in_progress,
        in_progress,
        false,
        false,
        None,
    );
    let mut tree = Tree::new(&row);
    let node = row.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &Limits::new(iced::Size::ZERO, iced::Size::new(width, 400.0)),
    );
    let cells = row_node(&node).children();
    let mut collect = Collect {
        bounds: cells[rank_at].bounds(),
        all: Vec::new(),
        in_rank: Vec::new(),
    };
    row.as_widget_mut()
        .operate(&mut tree, Layout::new(&node), &renderer, &mut collect);
    (collect.all, collect.in_rank)
}

/// A Competitive game that is still being played keeps "-" in the Rank
/// cell. The queue title is already stored on the open game, and the rank
/// only arrives after the game ends, so the note must not fire while the
/// row still says Playing.
#[test]
fn a_live_competitive_game_keeps_the_plain_dash() {
    let mut g = game_with(Some("5V5 ROLE QUEUE"), None);
    g.outcome = Outcome::Unknown;
    let (texts, rank) = drawn_row(&g, true);
    assert!(texts.iter().any(|t| t == "Playing"), "{texts:?}");
    assert_eq!(rank, ["-"], "{texts:?}");
}

/// After the result is stored the row is no longer Playing, but the
/// tracker still has the game open while the rank settles. The Rank cell
/// keeps "-" until that session closes.
#[test]
fn a_finished_open_competitive_game_keeps_the_plain_dash_until_rank_settles() {
    let g = game_with(Some("5V5 ROLE QUEUE"), None);
    assert_eq!(g.outcome, Outcome::Win);
    assert!(!rank_not_read(&g, true));
    let (texts, rank) = drawn_row_waiting(&g, false, true);
    assert!(
        !texts.iter().any(|t| t == "Playing"),
        "the result is stored: {texts:?}"
    );
    assert_eq!(rank, ["-"], "{texts:?}");
    let (closed_texts, closed_rank) = drawn_row_waiting(&g, false, false);
    assert_eq!(closed_rank, ["Rank not read"], "{closed_texts:?}");
    assert!(rank_not_read(&g, false), "once the session closes");
}

fn drawn_row_waiting(
    g: &Game,
    in_progress: bool,
    rank_waiting: bool,
) -> (Vec<String>, Vec<String>) {
    use iced::Rectangle;
    use iced::advanced::Layout;
    use iced::advanced::layout::Limits;
    use iced::advanced::widget::operation::Operation;
    use iced::advanced::widget::{Id, Tree};

    struct Collect {
        bounds: Rectangle,
        all: Vec<String>,
        in_rank: Vec<String>,
    }
    impl Operation<()> for Collect {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<()>)) {
            operate(self);
        }
        fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, text: &str) {
            self.all.push(text.to_string());
            if self.bounds.contains(bounds.center()) {
                self.in_rank.push(text.to_string());
            }
        }
    }

    fn row_node(node: &iced::advanced::layout::Node) -> &iced::advanced::layout::Node {
        match node.children() {
            [only] => row_node(only),
            [] => panic!("no row under {:?}", node.bounds()),
            _ => node,
        }
    }

    let window = 1440.0;
    let width = window - 2.0 * crate::theme::page_gutter(window);
    let cols = columns(Grid::Wide);
    let rank_at = cols
        .iter()
        .position(|(c, _)| *c == Col::Rank)
        .expect("a Rank column");
    let renderer = crate::games_bans_view::tests::headless();
    let mut row = crate::games_table::game_row(
        g,
        &cols,
        crate::games_rows::TabState::default(),
        in_progress,
        rank_waiting,
        false,
        false,
        None,
    );
    let mut tree = Tree::new(&row);
    let node = row.as_widget_mut().layout(
        &mut tree,
        &renderer,
        &Limits::new(iced::Size::ZERO, iced::Size::new(width, 400.0)),
    );
    let cells = row_node(&node).children();
    let mut collect = Collect {
        bounds: cells[rank_at].bounds(),
        all: Vec::new(),
        in_rank: Vec::new(),
    };
    row.as_widget_mut()
        .operate(&mut tree, Layout::new(&node), &renderer, &mut collect);
    (collect.all, collect.in_rank)
}
