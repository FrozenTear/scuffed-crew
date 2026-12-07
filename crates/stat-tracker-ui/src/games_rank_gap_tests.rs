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
        assert!(rank_not_read(&g), "{word}");
    }
}

#[test]
fn a_rank_that_was_read_is_not_a_gap() {
    let g = game_with(Some("OPEN QUEUE"), Some(tier_read()));
    assert!(RankShown::from_game(&g).is_some());
    assert!(!rank_not_read(&g));
}

#[test]
fn a_game_the_readers_did_not_touch_keeps_the_plain_dash() {
    // no title: the queue title reader was off, so nothing says Competitive
    assert!(!rank_not_read(&game_with(None, None)));
    // modes that are not Competitive send no rank at all
    for word in ["QUICK PLAY", "UNRANKED", "ARCADE", "STADIUM", "CUSTOM GAME"] {
        let g = game_with(Some(word), None);
        assert!(g.rank_slot.is_none(), "{word}");
        assert!(!rank_not_read(&g), "{word}");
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
    assert!(!rank_not_read(&g));
}

/// The note fits the Rank column at every grid, measured the way the rank
/// cell's own width test does: the cell does not wrap and clips to the
/// column, so a wider note would lose its last word.
#[test]
fn the_note_fits_the_rank_column_at_every_grid() {
    use iced::advanced::layout::Limits;
    use iced::advanced::widget::Tree;
    let renderer = crate::games_bans_view::tests::headless();
    let mut cell = empty_cell(&game_with(Some("OPEN QUEUE"), None));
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
    let mut cell = crate::games_rank::cell(g);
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
