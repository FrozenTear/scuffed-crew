//! The "Include rank screen" switch of a game report, and the preview lines
//! for files a report left out to stay within the site's limits
//! (`report-bundle.md` sections 3 and 8).

use iced::Element;
use iced::widget::{column, container, row, text};
use iced::{Alignment, Fill};
use stat_tracker::report::ReportZip;

use super::{ReportDialog, ReportMessage, msg};
use crate::app::Message;
use crate::theme::{FONT_MEDIUM, FONT_SEMIBOLD, SIZE_LABEL, SIZE_META, TEXT, TEXT_2, TEXT_3};

/// Label of the "Include rank screen" switch.
pub const RANK_BOX_LABEL: &str = "Include rank screen";
/// The line under it. Matches what a report actually sends after #954:
/// the rank panel only. The queue banner stays on this PC because voice
/// overlays can show other people's names.
pub const RANK_BOX_HINT: &str = "Sends only the rank panel cut-out of the rank screen. The queue banner stays on this PC because voice overlays can show other people's names.";

/// The "Include rank screen" switch of a game report, and its hint.
pub(super) fn rank_box(d: &ReportDialog) -> Element<'_, Message> {
    let toggle = if d.busy() || d.sent() {
        None
    } else {
        Some(Box::new(|on| msg(ReportMessage::RankIncluded(on))) as Box<dyn Fn(bool) -> Message>)
    };
    container(
        row![
            column![
                text(RANK_BOX_LABEL)
                    .size(SIZE_META)
                    .font(FONT_SEMIBOLD)
                    .color(TEXT),
                text(RANK_BOX_HINT)
                    .size(SIZE_LABEL)
                    .font(FONT_MEDIUM)
                    .color(TEXT_3)
                    .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
            ]
            .spacing(2)
            .width(Fill),
            crate::settings_rows::switch(d.rank_included, toggle),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding(12)
    .style(crate::theme::stat_box)
    .into()
}

/// One short plain line per file the report left out, such as
/// "Rank screen left out: over the size limit."
pub fn left_out_lines(zip: &ReportZip) -> Vec<String> {
    zip.left_out.iter().map(|l| l.preview_line()).collect()
}

/// The preview's left-out lines, under the file list.
pub(super) fn left_out_text<'a>(line: String) -> Element<'a, Message> {
    text(line)
        .size(SIZE_META)
        .font(FONT_MEDIUM)
        .color(TEXT_2)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use stat_tracker::report::{LeftOut, LeftOutReason};

    fn zip(left_out: Vec<LeftOut>) -> ReportZip {
        ReportZip {
            bytes: Vec::new(),
            manifest_json: String::new(),
            files: Vec::new(),
            log_text: String::new(),
            images: Vec::new(),
            left_out,
        }
    }

    /// The hint says exactly what leaves the PC: the rank panel, never
    /// the queue banner.
    #[test]
    fn the_rank_box_hint_names_the_rank_panel_only() {
        assert_eq!(
            RANK_BOX_HINT,
            "Sends only the rank panel cut-out of the rank screen. The queue banner stays on this PC because voice overlays can show other people's names."
        );
        assert!(!RANK_BOX_HINT.contains("two cut-outs"));
    }

    #[test]
    fn the_preview_says_which_rank_crop_was_left_out_and_why() {
        assert!(left_out_lines(&zip(Vec::new())).is_empty());
        let lines = left_out_lines(&zip(vec![
            LeftOut {
                path: "crops/rank.png".into(),
                reason: LeftOutReason::OverSizeLimit,
            },
            LeftOut {
                path: "crops/rank_banner.png".into(),
                reason: LeftOutReason::TooManyFiles,
            },
        ]));
        assert_eq!(
            lines,
            [
                "Rank screen left out: over the size limit.",
                "Rank banner left out: too many files for one report.",
            ]
        );
        for line in &lines {
            assert!(
                !line.contains('\u{2014}') && !line.contains('\u{2013}'),
                "{line}"
            );
        }
    }
}
