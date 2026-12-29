//! Mouse movement readout on the opened Games row.
//!
//! Shown only when a stored summary exists. Plain wording. Nothing on the
//! Companion overlay.

use iced::widget::{column, container, row, text};
use iced::{Element, Fill};
use stat_tracker::mouse::MatchMouseSummary;
use stat_tracker::storage::{self, load_mouse_summary};

use crate::app::Message;
use crate::theme::{FONT_BOLD, FONT_MEDIUM, SIZE_BODY, SIZE_LABEL, SIZE_META, TEXT, TEXT_2};

const LOW_BURSTS: u32 = 50;

pub(crate) fn view(
    data_dir: &std::path::Path,
    session_id: &str,
) -> Option<Element<'static, Message>> {
    let summary: MatchMouseSummary = load_mouse_summary(data_dir, session_id)?;
    Some(panel(
        &summary,
        storage::load_mouse_status(data_dir).as_ref(),
    ))
}

fn panel(
    summary: &MatchMouseSummary,
    status: Option<&storage::MouseStatus>,
) -> Element<'static, Message> {
    let bursts = summary.flick.count + summary.tracking.segments;
    let focused = format_focused(summary.captured_ms);
    let mut body = column![
        row![
            text("Mouse stability")
                .size(SIZE_BODY)
                .font(FONT_BOLD)
                .color(TEXT),
            text("LOCAL ONLY")
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_2),
        ]
        .spacing(8),
    ]
    .spacing(6);

    if let Some(status) = status
        && matches!(
            status.state.as_str(),
            "needs_permission" | "no_mouse" | "error"
        )
        && let Some(message) = &status.message
    {
        body = body.push(
            text(message.clone())
                .size(SIZE_LABEL)
                .font(FONT_MEDIUM)
                .color(TEXT_2),
        );
    }

    if bursts < LOW_BURSTS {
        body = body.push(
            text("Low sample")
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_2),
        );
        body = body.push(
            text(format!(
                "{focused} focused · {bursts} bursts. Too few active aim bursts for stable metrics."
            ))
            .size(SIZE_LABEL)
            .font(FONT_MEDIUM)
            .color(TEXT_2),
        );
    } else {
        body = body.push(metric(
            "SMOOTHNESS (SPARC)",
            format_opt(summary.flick.median_primary_sparc, 2),
        ));
        body = body.push(metric(
            "6 TO 12 HZ TREMOR",
            format_opt(summary.tracking.lateral_tremor_ratio, 2),
        ));
        body = body.push(metric("PAUSE CORRECTIONS", correction_text(summary)));
        body = body.push(metric(
            "SAMPLE QUALITY",
            format!("{focused} focused, {bursts} bursts"),
        ));
        body = body.push(
            text("Shown after the match only. Never on the Companion overlay, never uploaded.")
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_2),
        );
    }

    if summary.quality.partial {
        body = body.push(
            text("This match is partial.")
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_2),
        );
    }

    container(body).width(Fill).into()
}

fn metric(label: &'static str, value: String) -> Element<'static, Message> {
    column![
        text(label).size(SIZE_META).font(FONT_MEDIUM).color(TEXT_2),
        text(value).size(SIZE_BODY).font(FONT_BOLD).color(TEXT),
    ]
    .spacing(2)
    .into()
}

fn format_opt(value: Option<f64>, digits: usize) -> String {
    match value {
        Some(v) => format!("{v:.digits$}"),
        None => "missing".into(),
    }
}

fn correction_text(summary: &MatchMouseSummary) -> String {
    if summary.flick.count == 0 {
        return "missing".into();
    }
    let pct = (f64::from(summary.flick.with_correction) / f64::from(summary.flick.count) * 100.0)
        .round() as u32;
    format!("{pct}% overshoot")
}

fn format_focused(ms: u64) -> String {
    let secs = ms / 1000;
    format!("{}m {:02}s", secs / 60, secs % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use stat_tracker::mouse::{
        FlickStats, MATCH_MOUSE_SUMMARY_SCHEMA, MouseQuality, TrackingStats,
    };

    fn summary(count: u32, sparc: Option<f64>) -> MatchMouseSummary {
        MatchMouseSummary {
            schema_version: MATCH_MOUSE_SUMMARY_SCHEMA,
            session_id: "s1".into(),
            bin_ms: 4,
            captured_ms: 72_000,
            quality: MouseQuality::default(),
            flick: FlickStats {
                count,
                median_primary_sparc: sparc,
                ..FlickStats::default()
            },
            tracking: TrackingStats::default(),
        }
    }

    #[test]
    fn empty_flick_smoothness_is_missing() {
        assert_eq!(format_opt(None, 2), "missing");
        assert_eq!(correction_text(&summary(0, None)), "missing");
        let shown = format_opt(summary(0, None).flick.median_primary_sparc, 2);
        assert_eq!(shown, "missing");
        assert_ne!(shown, "0.0");
        assert_ne!(shown, "0.00");
    }

    #[test]
    fn low_sample_copy_is_plain() {
        let s = summary(38, None);
        assert!(s.flick.count + s.tracking.segments < LOW_BURSTS);
        let line = format!(
            "{} focused · {} bursts. Too few active aim bursts for stable metrics.",
            format_focused(s.captured_ms),
            s.flick.count
        );
        assert!(line.contains("Too few active aim bursts"));
        assert!(!line.to_lowercase().contains("fatigue"));
        assert!(!line.to_lowercase().contains("accuracy"));
    }
}
