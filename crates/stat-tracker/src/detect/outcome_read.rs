//! The screen behind a one-shot outcome read, and the name stored with it.

use super::MatchOutcome;
use super::match_end::{
    FinalScoreSource, OutcomeSource, ResultWords, Titles, detect_outcome_signal_inner,
};
use image::DynamicImage;

impl OutcomeSource {
    /// Name stored with the outcome this screen produced.
    pub fn id(self) -> &'static str {
        match self {
            Self::ResultWord => crate::model::OUTCOME_SOURCE_RESULT_WORD,
            Self::RankScreen => crate::model::OUTCOME_SOURCE_RANK_SCREEN,
            Self::EndTitle => crate::model::OUTCOME_SOURCE_END_TITLE,
        }
    }
}

/// [`super::match_end::detect_outcome_with`] plus the screen that read the word.
pub fn detect_outcome_with_source(
    img: &DynamicImage,
    p4: FinalScoreSource,
    titles: &Titles,
    words: &ResultWords,
) -> Option<(MatchOutcome, OutcomeSource)> {
    let rgb = crate::frame::rgb_view(img);
    detect_outcome_signal_inner(img, &rgb, None, p4, titles, words)
}
