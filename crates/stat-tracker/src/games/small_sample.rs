//! The one small-sample rule the 0.6 stats pages use (ux.md section 17),
//! next to the shared bar (the GUI's `winrate_bar`). The pages ask this
//! module for the rate and the "Too few games" words instead of keeping
//! their own copy, so the rule cannot drift between them.
//!
//! - Under [`FOLD_UNDER`] games in total: folded into "Other".
//! - Under [`RATE_MIN`] decided games (win, loss or draw; undecided never
//!   count): the record and [`TOO_FEW`], no % and no bar.
//! - [`RATE_MIN`] or more decided games: the win rate.

use crate::games::aggregate::Record;

/// Fewer games than this, counting every game, fold into "Other".
pub const FOLD_UNDER: usize = 3;
/// Decided games a win rate needs.
pub const RATE_MIN: usize = 10;
/// The words in place of a win rate below [`RATE_MIN`] decided games.
pub const TOO_FEW: &str = "Too few games";

/// Which of the three treatments a record gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sample {
    /// Under [`FOLD_UNDER`] games: counted in "Other", not shown alone.
    Fold,
    /// The record and [`TOO_FEW`].
    TooFew,
    /// The win rate as a whole percent.
    Rated(i64),
}

/// Wins, losses and draws: the games with an outcome.
pub fn decided(r: &Record) -> usize {
    r.wins + r.losses + r.draws
}

/// The win rate as a whole percent, from [`RATE_MIN`] decided games.
pub fn rate(r: &Record) -> Option<i64> {
    (decided(r) >= RATE_MIN).then(|| (r.win_rate() * 100.0).round() as i64)
}

/// The companion's small-sample phrase (companion-spec.md section 4) with
/// `n` decided games of the `floor` in force, standing alone: "Not enough
/// games (3 of 5)".
pub fn not_enough(n: usize, floor: usize) -> String {
    format!("Not enough games ({n} of {floor})")
}

/// [`not_enough`] after a label mid-line, with a lowercase "not": "Your
/// record: not enough games (6 of 10)".
pub fn not_enough_after(label: &str, n: usize, floor: usize) -> String {
    let phrase = not_enough(n, floor);
    let rest = phrase.strip_prefix("Not").unwrap_or(&phrase);
    format!("{label}: not{rest}")
}

pub fn sample(r: &Record) -> Sample {
    if r.games < FOLD_UNDER {
        Sample::Fold
    } else {
        rate(r).map_or(Sample::TooFew, Sample::Rated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(games: usize, wins: usize, losses: usize, draws: usize) -> Record {
        Record {
            games,
            wins,
            losses,
            draws,
        }
    }

    #[test]
    fn under_three_games_fold_counting_every_game() {
        assert_eq!(sample(&rec(1, 1, 0, 0)), Sample::Fold);
        assert_eq!(sample(&rec(2, 0, 0, 0)), Sample::Fold);
        assert_eq!(sample(&rec(3, 0, 0, 0)), Sample::TooFew, "3 undecided");
        assert_eq!(sample(&rec(3, 2, 1, 0)), Sample::TooFew);
    }

    #[test]
    fn a_rate_needs_ten_decided_games() {
        assert_eq!(sample(&rec(9, 5, 4, 0)), Sample::TooFew);
        assert_eq!(sample(&rec(10, 6, 4, 0)), Sample::Rated(60));
        assert_eq!(sample(&rec(10, 5, 4, 1)), Sample::Rated(50), "draws count");
        // 40 games with 9 outcomes read is still too few.
        assert_eq!(sample(&rec(40, 5, 4, 0)), Sample::TooFew);
        assert_eq!(rate(&rec(40, 5, 4, 0)), None);
        assert_eq!(rate(&rec(88, 45, 41, 0)), Some(52));
        assert_eq!(decided(&rec(12, 5, 4, 1)), 10);
    }

    #[test]
    fn one_wording() {
        assert_eq!(TOO_FEW, "Too few games");
    }

    #[test]
    fn not_enough_is_capital_alone_and_lowercase_after_a_label() {
        assert_eq!(not_enough(3, 5), "Not enough games (3 of 5)");
        assert_eq!(
            not_enough_after("Your record", 6, 10),
            "Your record: not enough games (6 of 10)"
        );
        assert_eq!(
            not_enough_after("All maps", 0, 10),
            "All maps: not enough games (0 of 10)"
        );
    }
}
