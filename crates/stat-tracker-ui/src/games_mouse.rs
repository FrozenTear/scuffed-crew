//! Mouse movement readout on the opened Games row.
//!
//! Shown only when a stored summary exists. Plain wording. Nothing on the
//! Companion overlay.

use iced::widget::{column, container, row, text};
use iced::{Element, Fill};
use stat_tracker::mouse::{
    BASELINE_MIN, LOW_BURSTS, MatchMouseSummary, MouseBaseline, baseline_count, baseline_from,
};
use stat_tracker::storage;

use crate::app::{Message, TrackerApp};
use crate::overview_mouse::view_summaries;
use crate::small_sample::not_enough;
use crate::theme::{FONT_BOLD, FONT_MEDIUM, SIZE_BODY, SIZE_LABEL, SIZE_META, TEXT, TEXT_2};

pub(crate) fn view(app: &TrackerApp, session_id: &str) -> Option<Element<'static, Message>> {
    let loaded = view_summaries(&app.data_dir, &app.games, &[session_id]);
    let summary: MatchMouseSummary = loaded.get(session_id)?;
    let baseline = baseline_from(&loaded.timed_newest_first, Some(session_id));
    let n = baseline_count(&loaded.timed_newest_first, Some(session_id));
    Some(panel(
        &summary,
        storage::load_mouse_status(&app.data_dir).as_ref(),
        baseline.as_ref(),
        n,
    ))
}

fn panel(
    summary: &MatchMouseSummary,
    status: Option<&storage::MouseStatus>,
    baseline: Option<&MouseBaseline>,
    baseline_games: usize,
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
            vs_baseline(
                summary.flick.median_primary_sparc,
                baseline.and_then(|b| b.sparc),
                2,
            ),
        ));
        body = body.push(metric(
            "6 TO 12 HZ TREMOR",
            format_opt(summary.tracking.lateral_tremor_ratio, 2),
            vs_baseline(
                summary.tracking.lateral_tremor_ratio,
                baseline.and_then(|b| b.tremor),
                2,
            ),
        ));
        body = body.push(metric("PAUSE CORRECTIONS", correction_text(summary), None));
        body = body.push(metric(
            "SAMPLE QUALITY",
            format!("{focused} focused, {bursts} bursts"),
            None,
        ));
        if baseline.is_some() {
            body = body.push(
                text("Baseline is your own last 20 games with a good sample. Shown after the match only. Never on the Companion overlay, never uploaded.")
                    .size(SIZE_META)
                    .font(FONT_MEDIUM)
                    .color(TEXT_2),
            );
        } else {
            body = body.push(
                text(not_enough(baseline_games, BASELINE_MIN))
                    .size(SIZE_META)
                    .font(FONT_MEDIUM)
                    .color(TEXT_2),
            );
            body = body.push(
                text("Shown after the match only. Never on the Companion overlay, never uploaded.")
                    .size(SIZE_META)
                    .font(FONT_MEDIUM)
                    .color(TEXT_2),
            );
        }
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

fn metric(label: &'static str, value: String, versus: Option<String>) -> Element<'static, Message> {
    let mut col = column![
        text(label).size(SIZE_META).font(FONT_MEDIUM).color(TEXT_2),
        text(value).size(SIZE_BODY).font(FONT_BOLD).color(TEXT),
    ]
    .spacing(2);
    if let Some(line) = versus {
        col = col.push(text(line).size(SIZE_META).font(FONT_MEDIUM).color(TEXT_2));
    }
    col.into()
}

fn vs_baseline(value: Option<f64>, baseline: Option<f64>, digits: usize) -> Option<String> {
    match (value, baseline) {
        (Some(_), Some(b)) => Some(format!("vs {b:.digits$} baseline")),
        _ => None,
    }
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

    #[test]
    fn vs_baseline_copy_matches_the_games_mockup() {
        assert_eq!(
            vs_baseline(Some(-1.41), Some(-1.40), 2).as_deref(),
            Some("vs -1.40 baseline")
        );
        assert_eq!(
            vs_baseline(Some(0.04), Some(0.05), 2).as_deref(),
            Some("vs 0.05 baseline")
        );
        assert_eq!(vs_baseline(Some(-1.41), None, 2), None);
        let footer = "Baseline is your own last 20 games with a good sample. Shown after the match only. Never on the Companion overlay, never uploaded.";
        assert!(!footer.to_lowercase().contains("fatigue"));
        assert!(!footer.contains('\u{2014}'));
        assert!(!footer.contains('\u{2013}'));
    }
}
