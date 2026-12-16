//! Helpers for the labels and dots the Tonight strip, the page indicator,
//! and the safe-page footer pass to the view. Tests that call `view` and then
//! read these helpers check the labels the view was given; they do not
//! parse the view tree.

use crate::model::Outcome;
use crate::overlay::outcome_letter;
use crate::overlay_pages::{self, Page, PageState};

/// Newest games kept as squares in the Tonight strip; the rest is "+N".
pub(crate) const TONIGHT_STRIP_MAX: usize = 13;

/// The Tonight pip letter, so colour is never the only cue for that page.
pub(crate) const TONIGHT_PIP: &str = "T";

/// The squares to draw (newest first) and, when there are more than
/// [`TONIGHT_STRIP_MAX`], the count hidden behind "+N".
pub(crate) fn tonight_strip_cells(outcomes: &[Outcome]) -> (&[Outcome], Option<usize>) {
    if outcomes.len() <= TONIGHT_STRIP_MAX {
        (outcomes, None)
    } else {
        (
            &outcomes[..TONIGHT_STRIP_MAX],
            Some(outcomes.len() - TONIGHT_STRIP_MAX),
        )
    }
}

/// Labels the Tonight strip draws: a letter per shown square, or "-", and
/// "+N" when games past the cap are hidden.
pub(crate) fn tonight_strip_labels(outcomes: &[Outcome]) -> Vec<String> {
    if outcomes.is_empty() {
        return vec!["-".into()];
    }
    let (shown, extra) = tonight_strip_cells(outcomes);
    let mut labels: Vec<String> = shown
        .iter()
        .map(|o| outcome_letter(*o).to_string())
        .collect();
    if let Some(n) = extra {
        labels.push(format!("+{n}"));
    }
    labels
}

/// The page indicator's words, each in its own slot, so the view takes
/// them by name and not by their place in a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct IndicatorLabels {
    /// The Tonight pip beside the first dot, or `None` on Tip (no dots).
    pub(crate) pip: Option<&'static str>,
    /// The page name.
    pub(crate) name: &'static str,
    /// The held tag, while the hold is on.
    pub(crate) tag: Option<&'static str>,
}

/// The words the page indicator draws.
pub(crate) fn indicator_labels(pages: &PageState) -> IndicatorLabels {
    let ind = overlay_pages::indicator(pages);
    IndicatorLabels {
        pip: ind.dot.map(|_| TONIGHT_PIP),
        name: ind.name,
        tag: ind.held.then_some(overlay_pages::HELD_TAG),
    }
}

/// Labels the page indicator draws, in order: the Tonight pip, the page
/// name, and the held tag when it is on. Tests read [`indicator_labels`]
/// through this list.
#[cfg(test)]
pub(crate) fn page_indicator_labels(pages: &PageState) -> Vec<&'static str> {
    let labels = indicator_labels(pages);
    labels
        .pip
        .into_iter()
        .chain([labels.name])
        .chain(labels.tag)
        .collect()
}

/// The dots the page indicator draws, in order, `true` for the lit one:
/// one per in-match page, or none on Tip.
pub(crate) fn page_indicator_dots(pages: &PageState) -> Vec<bool> {
    match overlay_pages::indicator(pages).dot {
        Some(lit) => (0..Page::IN_MATCH.len()).map(|i| i == lit).collect(),
        None => Vec::new(),
    }
}

/// The safe-page footer line the view is given, or `None` when the hold
/// is off.
pub(crate) fn safe_page_footer_label(pages: &PageState, bind: &str) -> Option<String> {
    pages.held.then(|| overlay_pages::safe_page_footer(bind))
}
