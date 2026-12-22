//! Page-level queue filter for My Stats and member stats.
//!
//! The select sits beside the season picker. "All queues" omits `?queue=`,
//! so overview, heroes, roles and maps keep the API default of main averages
//! without Stadium. Any other choice sends that [`BreakdownQueue`] wire and
//! combines with `?season=` and the existing match-list params.

use dioxus::prelude::*;

use scuffed_types::BreakdownQueue;

use crate::components::ui::Label;

use super::breakdown::queue_label;

/// Select value that omits `?queue=`.
pub(crate) const ALL_QUEUES: &str = "";
/// Visible label for [`ALL_QUEUES`].
pub(crate) const ALL_QUEUES_LABEL: &str = "All queues";
/// Empty copy when a chosen queue has no games in the current season window.
pub(crate) const EMPTY_QUEUE: &str = "No games in this queue.";

const QUEUE_SELECT_CLASS: &str = "season-select queue-select";

/// Competitive wires, in the same order as the breakdown chips.
const COMPETITIVE: [BreakdownQueue; 4] = [
    BreakdownQueue::Role5v5,
    BreakdownQueue::Open5v5,
    BreakdownQueue::Role6v6,
    BreakdownQueue::Open6v6,
];

/// Quick Play wires. The fallback `quick_play` bucket sits last.
const QUICK_PLAY: [BreakdownQueue; 5] = [
    BreakdownQueue::QuickPlayRole5v5,
    BreakdownQueue::QuickPlayOpen5v5,
    BreakdownQueue::QuickPlayRole6v6,
    BreakdownQueue::QuickPlayOpen6v6,
    BreakdownQueue::QuickPlay,
];

/// Stadium wires.
const STADIUM: [BreakdownQueue; 3] = [
    BreakdownQueue::StadiumComp,
    BreakdownQueue::StadiumQp,
    BreakdownQueue::Stadium,
];

/// Buckets that are not a named mode.
const OTHER: [BreakdownQueue; 2] = [BreakdownQueue::Unknown, BreakdownQueue::None];

/// Parse a `<select>` value. Blank and unknown text are All queues.
pub(crate) fn queue_from_select(raw: &str) -> Option<BreakdownQueue> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        BreakdownQueue::parse(trimmed)
    }
}

/// `<select>` value for the current queue. All queues is the empty string.
pub(crate) fn queue_select_value(queue: Option<BreakdownQueue>) -> &'static str {
    match queue {
        None => ALL_QUEUES,
        Some(queue) => queue.as_str(),
    }
}

/// Append `queue=` when a bucket is chosen. Leaves `path` unchanged for All
/// queues so Stadium stays out of default main averages.
pub(crate) fn with_queue(path: &str, queue: Option<BreakdownQueue>) -> String {
    match queue {
        None => path.to_string(),
        Some(queue) => {
            let sep = if path.contains('?') { '&' } else { '?' };
            format!("{path}{sep}queue={}", queue.as_str())
        }
    }
}

/// Queue `<select>` matching [`crate::components::ui::SeasonSelect`].
#[component]
pub(crate) fn QueueSelect(
    id: String,
    name: String,
    value: Option<BreakdownQueue>,
    onchange: EventHandler<Option<BreakdownQueue>>,
) -> Element {
    let current = queue_select_value(value).to_string();
    let label_for = id.clone();
    rsx! {
        div { class: QUEUE_SELECT_CLASS,
            Label { for_id: label_for, "Queue" }
            select {
                class: "ui-field",
                id: "{id}",
                name: "{name}",
                value: "{current}",
                onchange: move |event| onchange.call(queue_from_select(&event.value())),
                option {
                    key: "all",
                    value: ALL_QUEUES,
                    selected: current.is_empty(),
                    "{ALL_QUEUES_LABEL}"
                }
                optgroup { label: "Competitive",
                    for queue in COMPETITIVE {
                        {queue_option(queue, &current)}
                    }
                }
                optgroup { label: "Quick Play",
                    for queue in QUICK_PLAY {
                        {queue_option(queue, &current)}
                    }
                }
                optgroup { label: "Stadium",
                    for queue in STADIUM {
                        {queue_option(queue, &current)}
                    }
                }
                optgroup { label: "Other",
                    for queue in OTHER {
                        {queue_option(queue, &current)}
                    }
                }
            }
        }
    }
}

fn queue_option(queue: BreakdownQueue, current: &str) -> Element {
    let wire = queue.as_str();
    let label = queue_label(queue);
    rsx! {
        option {
            key: "{wire}",
            value: "{wire}",
            selected: current == wire,
            "{label}"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(view: fn() -> Element) -> String {
        let mut dom = VirtualDom::new(view);
        dom.rebuild_in_place();
        for _ in 0..8 {
            dom.render_immediate(&mut dioxus::dioxus_core::NoOpMutations);
        }
        dioxus_ssr::render(&dom)
    }

    #[test]
    fn all_queues_omits_the_query_and_a_bucket_appends_it() {
        assert_eq!(with_queue("/api/stats/me", None), "/api/stats/me");
        assert_eq!(
            with_queue("/api/stats/me", Some(BreakdownQueue::Role5v5)),
            "/api/stats/me?queue=role_5v5"
        );
        assert_eq!(
            with_queue(
                "/api/stats/me/matches?limit=25&cursor=abc",
                Some(BreakdownQueue::Stadium)
            ),
            "/api/stats/me/matches?limit=25&cursor=abc&queue=stadium"
        );
        assert_eq!(
            with_queue(
                "/api/stats/me/breakdown?group_by=queue,role",
                Some(BreakdownQueue::QuickPlay)
            ),
            "/api/stats/me/breakdown?group_by=queue,role&queue=quick_play"
        );
        assert_eq!(
            with_queue("/api/stats/me?season=s4", Some(BreakdownQueue::None)),
            "/api/stats/me?season=s4&queue=none"
        );
    }

    #[test]
    fn select_values_round_trip_and_blank_is_all_queues() {
        assert_eq!(queue_from_select(""), None);
        assert_eq!(queue_from_select("  "), None);
        assert_eq!(queue_from_select("role_5v5"), Some(BreakdownQueue::Role5v5));
        assert_eq!(queue_from_select("arcade"), None);
        assert_eq!(queue_select_value(None), "");
        assert_eq!(
            queue_select_value(Some(BreakdownQueue::StadiumQp)),
            "stadium_qp"
        );
    }

    #[test]
    fn queue_select_has_a_label_optgroups_and_all_queues() {
        fn view() -> Element {
            rsx! {
                QueueSelect {
                    id: "stats-queue".to_string(),
                    name: "stats-queue".to_string(),
                    value: None,
                    onchange: move |_| {},
                }
            }
        }
        let html = render(view);
        assert!(html.contains("for=\"stats-queue\""), "{html}");
        assert!(html.contains("id=\"stats-queue\""), "{html}");
        assert!(html.contains(">Queue</label>"), "{html}");
        assert!(html.contains(">All queues</option>"), "{html}");
        assert!(html.contains("<optgroup label=\"Competitive\">"), "{html}");
        assert!(html.contains("<optgroup label=\"Quick Play\">"), "{html}");
        assert!(html.contains("<optgroup label=\"Stadium\">"), "{html}");
        assert!(html.contains("value=\"role_5v5\""), "{html}");
        assert!(html.contains("value=\"quick_play\""), "{html}");
        assert!(html.contains("value=\"stadium_comp\""), "{html}");
        assert!(html.contains("value=\"unknown\""), "{html}");
        assert!(html.contains("value=\"none\""), "{html}");
        assert!(
            !html.contains('\u{2014}') && !html.contains('\u{2013}'),
            "{html}"
        );
        assert!(!EMPTY_QUEUE.contains('\u{2014}') && !EMPTY_QUEUE.contains('\u{2013}'));
        assert!(!ALL_QUEUES_LABEL.contains('\u{2014}'));
    }
}
