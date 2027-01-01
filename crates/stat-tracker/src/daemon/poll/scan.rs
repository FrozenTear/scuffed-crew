//! One focused poll tick's phase and end-of-match scans.
//!
//! Pregame phase is read first. A confirmed Map Vote, Hero Ban, Preferred
//! Hero or Hero Select skips the end-title read, the outcome signal and
//! the end-reel wake. The first sighting of a phase screen stays Unknown,
//! so those scans still run until the phase confirms. A Tab-busy
//! outcome-only tick does not read the phase and still runs the end scans.

use crate::*;

/// Detector results of one focused poll tick.
pub(crate) struct PollScan {
    pub(crate) phase: detect::GamePhase,
    pub(crate) words: detect::match_end::ResultWords,
    pub(crate) signal: Option<(detect::MatchOutcome, detect::match_end::OutcomeSource)>,
    pub(crate) rank_held_back: bool,
    pub(crate) end_reel: bool,
    pub(crate) end_title_seen: bool,
}

/// Confirmed pregame screens skip end-of-match scans. Unknown and InGame
/// do not: those ticks still need the outcome and wake paths.
pub(crate) fn pregame_phase_skips_end_scans(phase: &detect::GamePhase) -> bool {
    matches!(
        phase,
        detect::GamePhase::MapVote { .. }
            | detect::GamePhase::PreferredHero
            | detect::GamePhase::HeroBan
            | detect::GamePhase::HeroSelect
    )
}

/// The sure card names of a vote that published no maps, because a card is
/// unsure. Empty on any other screen, and under `ocr-v1`: `cards`, the read
/// of the sure cards (`shadow::map_vote::sure_map_queries`), is not run there.
pub(crate) fn sure_vote_maps(
    phase: &detect::GamePhase,
    use_new_reader: bool,
    cards: impl FnOnce() -> Vec<String>,
) -> Vec<String> {
    match phase {
        detect::GamePhase::MapVote { maps } if use_new_reader && maps.is_empty() => {
            sure_names(cards())
        }
        _ => Vec::new(),
    }
}

/// The canonical names of the sure cards, when there are at least two. One
/// name alone says too little about the other two cards. Two cards of one
/// vote are never the same map, so a repeated name means a wrong read and no
/// card of that vote counts.
pub(crate) fn sure_names(cards: Vec<String>) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for name in cards.iter().filter_map(|m| parse::canonical_map(m)) {
        if names.contains(&name) {
            return Vec::new();
        }
        names.push(name);
    }
    if names.len() < 2 {
        names.clear();
    }
    names
}

/// Production scan: real phase, title, outcome and wake detectors.
pub(crate) fn scan_poll_tick(
    img: &image::DynamicImage,
    rgb: &image::RgbImage,
    stability: &mut detect::stability::FrameStability,
    use_new_reader: bool,
    outcome_only: bool,
    rank_holds: bool,
) -> PollScan {
    scan_poll_tick_with(
        img,
        rgb,
        stability,
        use_new_reader,
        outcome_only,
        rank_holds,
        |img, rgb, stability, source| {
            detect::match_start::detect_phase_polled(img, rgb, stability, source)
        },
        detect::match_end::Titles::for_rgb,
        |img, rgb, stability, p4, titles, words| {
            detect::match_end::detect_outcome_signal_polled(img, rgb, stability, p4, titles, words)
        },
        detect::match_end::detect_end_reel_with,
    )
}

/// [`scan_poll_tick`] with the detectors as arguments (tests).
#[allow(clippy::too_many_arguments)]
pub(crate) fn scan_poll_tick_with(
    img: &image::DynamicImage,
    rgb: &image::RgbImage,
    stability: &mut detect::stability::FrameStability,
    use_new_reader: bool,
    outcome_only: bool,
    rank_holds: bool,
    detect_phase: impl FnOnce(
        &image::DynamicImage,
        &image::RgbImage,
        &mut detect::stability::FrameStability,
        detect::match_start::PhaseSource,
    ) -> detect::GamePhase,
    read_titles: impl FnOnce(bool, &image::RgbImage) -> detect::match_end::Titles,
    read_outcome: impl FnOnce(
        &image::DynamicImage,
        &image::RgbImage,
        &mut detect::stability::FrameStability,
        detect::match_end::FinalScoreSource,
        &detect::match_end::Titles,
        &detect::match_end::ResultWords,
    ) -> Option<(detect::MatchOutcome, detect::match_end::OutcomeSource)>,
    read_wake: impl FnOnce(&image::DynamicImage, &image::RgbImage, &detect::match_end::Titles) -> bool,
) -> PollScan {
    // Rank held-back is this tick's first sighting: forget before any
    // gated crop check, including the phase top crop.
    stability.forget_first_seen();
    // `reader = "new"` confirms the vote, ban and select screens with the
    // words-v1 phrase masks, not OCR (alpha.7 O7). A Tab-busy tick skips
    // the phase so cell OCR keeps the pool.
    let phase = if outcome_only {
        detect::GamePhase::Unknown
    } else {
        detect_phase(
            img,
            rgb,
            stability,
            detect::match_start::PhaseSource::for_reader(use_new_reader),
        )
    };
    let words = detect::match_end::ResultWords::for_reader(use_new_reader);
    if !outcome_only && pregame_phase_skips_end_scans(&phase) {
        // End-title and outcome stability stay frozen until the next
        // Unknown or InGame scan, matching the unfocused pregame path.
        return PollScan {
            phase,
            words,
            signal: None,
            rank_held_back: false,
            end_reel: false,
            end_title_seen: false,
        };
    }
    // `reader = "new"` reads the end title from the words-v1 pack, once
    // per tick, for the outcome signal and for the wake, and no OCR reads
    // it (alpha.7 O2). A first sure read only wakes; the same word on the
    // next tick is the signal. With no end-title templates loaded the
    // titles fall back to OCR, as before O2.
    let titles = read_titles(use_new_reader, rgb);
    let signal = read_outcome(
        img,
        rgb,
        stability,
        detect::match_end::FinalScoreSource::for_reader(use_new_reader),
        &titles,
        &words,
    );
    // The gate held the rank word back on a first sighting while a rank
    // screen is held: rank-v1 reads it.
    let rank_held_back = daemon::rank::rank_held_back(
        rank_holds,
        stability.first_seen(detect::RANK_SCREEN_CONTEXT),
    );
    // Wake hint only, does not confirm an outcome. Ban Heroes is excluded
    // inside detect_end_reel.
    let end_reel = read_wake(img, rgb, &titles);
    let end_title_seen = titles.sure_end_title().is_some();
    PollScan {
        phase,
        words,
        signal,
        rank_held_back,
        end_reel,
        end_title_seen,
    }
}
