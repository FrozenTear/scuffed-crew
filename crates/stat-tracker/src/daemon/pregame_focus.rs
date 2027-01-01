//! A pre-game poll while another window is focused, on the screencast
//! route only.
//!
//! The phase detector and the screen classifier run. Outcome, end-reel,
//! accolade, result and rank reads do not, so a dropped frame's text is
//! never logged. A dropped tick keeps the phase thumbnail: the confirm on
//! the next tick needs it, and clearing it makes every tabbed-out tick a
//! first sighting.

use super::pregame_ban_title::BanTitleExamples;
use super::pregame_dump::{Classified, PregameWant, classify_checked, keeps_unfocused_pregame};
use super::sure_vote_maps;
use stat_tracker::detect::GamePhase;
use stat_tracker::detect::match_start::PhaseSource;
use stat_tracker::detect::phase_quiet::detect_phase_polled_quiet;
use stat_tracker::frame::stability::FrameStability;
use stat_tracker::shadow::map_vote::sure_map_queries;
use std::sync::Arc;

/// One tabbed-out pre-game poll: the phase, the classifier's keep bit, and
/// the stability the next poll must keep.
pub(crate) struct UnfocusedRead {
    pub(crate) phase: GamePhase,
    /// `None` when this tick has no pre-game want (a Tab-busy outcome poll).
    pub(crate) seen: Option<(Classified, bool)>,
    pub(crate) stability: FrameStability,
    /// [`sure_vote_maps`].
    pub(crate) vote_sure: Vec<String>,
}

/// Phase detect and classify only. No text read of the outcome, the end
/// reel, the accolade, the result or the rank.
pub(crate) fn read_unfocused(
    img: &image::DynamicImage,
    rgb: &image::RgbImage,
    mut stability: FrameStability,
    want: Option<(PregameWant, Arc<BanTitleExamples>)>,
    use_new_reader: bool,
) -> UnfocusedRead {
    stability.forget_first_seen();
    let phase = detect_phase_polled_quiet(
        img,
        rgb,
        &mut stability,
        PhaseSource::for_reader(use_new_reader),
    );
    let seen = want.map(|(want, examples)| {
        let classified = classify_checked(want, &phase, rgb, &examples);
        let keep = keeps_unfocused_pregame(want, &classified);
        (classified, keep)
    });
    let vote_sure = sure_vote_maps(&phase, use_new_reader, || sure_map_queries(rgb));
    UnfocusedRead {
        phase,
        seen,
        stability,
        vote_sure,
    }
}

/// The owned frame for one tabbed-out poll: phase, classifier, and the
/// stability the next poll keeps. No text read and no saved picture.
pub(crate) struct UnfocusedPoll {
    pub(crate) phase: GamePhase,
    pub(crate) stability: FrameStability,
    pub(crate) pregame: Option<(Classified, Option<Arc<image::DynamicImage>>)>,
    pub(crate) vote_sure: Vec<String>,
}

pub(crate) fn unfocused_poll(
    img: image::DynamicImage,
    stability: FrameStability,
    want: Option<(PregameWant, Arc<BanTitleExamples>)>,
    use_new_reader: bool,
) -> UnfocusedPoll {
    let read = {
        let rgb = stat_tracker::frame::rgb_view(&img);
        read_unfocused(&img, rgb.as_ref(), stability, want, use_new_reader)
    };
    finish_unfocused(img, read)
}

/// [`unfocused_poll`] with the phase detector the caller supplies. The
/// event loop uses [`read_unfocused`]. A test passes a detector whose OCR
/// is fixed. The stability handed back is what the next tick keeps.
#[cfg(test)]
pub(crate) fn unfocused_poll_with(
    img: image::DynamicImage,
    stability: FrameStability,
    want: Option<(PregameWant, Arc<BanTitleExamples>)>,
    detect: impl FnOnce(&image::DynamicImage, &image::RgbImage, &mut FrameStability) -> GamePhase,
) -> UnfocusedPoll {
    let read = {
        let rgb = stat_tracker::frame::rgb_view(&img);
        let mut stability = stability;
        stability.forget_first_seen();
        let phase = detect(&img, rgb.as_ref(), &mut stability);
        let seen = want.map(|(want, examples)| {
            let classified = classify_checked(want, &phase, rgb.as_ref(), &examples);
            let keep = keeps_unfocused_pregame(want, &classified);
            (classified, keep)
        });
        UnfocusedRead {
            phase,
            seen,
            stability,
            vote_sure: Vec::new(),
        }
    };
    finish_unfocused(img, read)
}

fn finish_unfocused(img: image::DynamicImage, read: UnfocusedRead) -> UnfocusedPoll {
    let pregame = read
        .seen
        .map(|(classified, keep)| (classified, keep.then(|| Arc::new(img))));
    UnfocusedPoll {
        phase: read.phase,
        stability: phase_history_after_unfocused(read.stability),
        pregame,
        vote_sure: read.vote_sure,
    }
}

/// Stability after a tabbed-out pre-game tick. The tick's history is kept,
/// including when the frame was dropped: the next tick's phase confirm
/// compares against this thumbnail. Clearing it here makes every tabbed-out
/// tick a first sighting, so a map vote, hero ban or hero select never
/// confirms.
pub(crate) fn phase_history_after_unfocused(tick: FrameStability) -> FrameStability {
    tick
}

/// The event loop's analyze-task tuple for a tabbed-out pre-game poll.
/// Same shape as the focused poll's result, with only phase, stability and
/// the classifier output filled, and in the last field the sure maps of a
/// vote with an unsure card. No text read and no saved picture. The field
/// before it is the locked-map read, always `None` here: a tabbed-out tick
/// does not OCR the pick or ban map name.
pub(crate) type UnfocusedAnalyze = (
    Option<(
        stat_tracker::model::MatchOutcome,
        stat_tracker::detect::match_end::OutcomeSource,
    )>,
    GamePhase,
    Option<String>,
    bool,
    bool,
    FrameStability,
    Option<stat_tracker::shadow::result::ResultRead>,
    Option<stat_tracker::report::kit::RankScreenPngs>,
    Option<Option<stat_tracker::model::RankUpdate>>,
    bool,
    Option<(Classified, Option<Arc<image::DynamicImage>>)>,
    Option<Arc<image::DynamicImage>>,
    Option<String>,
    Vec<String>,
);

/// Phase and classifier only. The event loop's tabbed-out poll branch
/// returns this and does no other work.
pub(crate) fn unfocused_analyze(
    img: image::DynamicImage,
    stability: FrameStability,
    want: Option<(PregameWant, Arc<BanTitleExamples>)>,
    use_new_reader: bool,
) -> UnfocusedAnalyze {
    let read = unfocused_poll(img, stability, want, use_new_reader);
    (
        None,
        read.phase,
        None,
        false,
        false,
        read.stability,
        None,
        None,
        None,
        false,
        read.pregame,
        None,
        None,
        read.vote_sure,
    )
}
