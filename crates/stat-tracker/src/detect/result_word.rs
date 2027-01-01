//! The result word (VICTORY, DEFEAT, DRAW) in a line of OCR text.

use super::MatchOutcome;

/// Game words within the edit distance of a result word. A text closer to
/// one of these than to the result word is not that result: DEFEND is two
/// letters from DEFEAT.
const NOT_RESULTS: &[&str] = &["DEFEND"];

/// The result word in an end-title OCR text.
pub(super) fn fuzzy_outcome_word(raw: &str) -> MatchOutcome {
    fuzzy_outcome_word_inner(raw, 2)
}

/// Accolade/rank (Tab) path: same VICTORY/DEFEAT window as EndTitle, but DRAW
/// is exact-contains only. Tab has no sat-mass gate and no two-read confirm;
/// lev≤1 still accepts `DRA`/`RAW` (distance 1 from DRAW).
pub(super) fn fuzzy_outcome_word_accolade(raw: &str) -> MatchOutcome {
    fuzzy_outcome_word_inner(raw, 0)
}

fn fuzzy_outcome_word_inner(raw: &str, draw_max_dist: usize) -> MatchOutcome {
    let letters: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if letters.is_empty() {
        return MatchOutcome::Unknown;
    }
    const TARGETS: &[(&str, MatchOutcome)] = &[
        ("VICTORY", MatchOutcome::Victory),
        ("DEFEAT", MatchOutcome::Defeat),
        ("DRAW", MatchOutcome::Draw),
    ];
    let hits: Vec<MatchOutcome> = TARGETS
        .iter()
        .filter(|(word, outcome)| {
            if letters.contains(word) {
                return true;
            }
            if letters.len() + 1 < word.len() {
                return false;
            }
            let max_dist = if matches!(outcome, MatchOutcome::Draw) {
                draw_max_dist
            } else {
                2
            };
            let dist = strsim::levenshtein(&letters, word);
            dist <= max_dist
                && NOT_RESULTS
                    .iter()
                    .all(|other| strsim::levenshtein(&letters, other) >= dist)
        })
        .map(|(_, outcome)| *outcome)
        .collect();
    if hits.len() == 1 {
        hits[0]
    } else {
        MatchOutcome::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defend_objective_is_not_a_defeat() {
        for text in ["DEFEND", "DEFEND!", "DEFEN", "DEFFEND", "DEFEMD"] {
            assert_eq!(fuzzy_outcome_word(text), MatchOutcome::Unknown, "{text}");
            assert_eq!(
                fuzzy_outcome_word_accolade(text),
                MatchOutcome::Unknown,
                "{text}"
            );
        }
    }

    #[test]
    fn a_misread_defeat_is_still_a_defeat() {
        for text in ["DEFEAT", "DEFEA", "DEFEAI", "OEFEAT", "DEFEAD", "DEFEATM"] {
            assert_eq!(fuzzy_outcome_word(text), MatchOutcome::Defeat, "{text}");
        }
    }
}
