//! Page-level queue filter for My Stats and member stats.
//!
//! The select sits beside the season picker. "All main queues" omits
//! `?queue=`, so overview, heroes, roles and maps keep the API default of
//! main averages without Stadium. History and Breakdown still list Stadium
//! buckets. Any other choice sends that [`BreakdownQueue`] wire and combines
//! with `?season=` and the existing match-list params.

use dioxus::prelude::*;
use serde::de::DeserializeOwned;

use scuffed_api_client::ApiClient;
use scuffed_types::{BreakdownQueue, BreakdownStats};

use crate::components::ui::Label;
use crate::hooks::ApiResource;

use super::breakdown::queue_label;

/// Select value that omits `?queue=`.
pub(crate) const ALL_QUEUES: &str = "";
/// Visible label for [`ALL_QUEUES`].
pub(crate) const ALL_QUEUES_LABEL: &str = "All main queues";
/// Empty copy when a chosen queue has no games in the current season window.
pub(crate) const EMPTY_QUEUE: &str = "No games in this queue.";
/// Note under the queue select. Main averages and list views disagree on Stadium.
pub(crate) const MAIN_QUEUES_NOTE: &str = "All main queues leaves Stadium out of overview, heroes, roles and maps. History and Breakdown still show Stadium buckets. Pick a Stadium queue to see Stadium stats.";
/// Stadium-only members on the default filter. Their games are not in main averages.
pub(crate) const STADIUM_ONLY_TITLE: &str = "Your logged games are in Stadium";
pub(crate) const STADIUM_ONLY_MESSAGE: &str = "Main averages leave Stadium out. History and Breakdown still list those games. Switch to Stadium to see Stadium stats.";
pub(crate) const SHOW_STADIUM: &str = "Show Stadium";

/// Stadium buckets, in the order the empty-filter card prefers.
const STADIUM_BUCKETS: [BreakdownQueue; 3] = [
    BreakdownQueue::Stadium,
    BreakdownQueue::StadiumComp,
    BreakdownQueue::StadiumQp,
];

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

/// Parse a `<select>` value. Blank and unknown text are All main queues.
pub(crate) fn queue_from_select(raw: &str) -> Option<BreakdownQueue> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        BreakdownQueue::parse(trimmed)
    }
}

/// `<select>` value for the current queue. All main queues is the empty string.
pub(crate) fn queue_select_value(queue: Option<BreakdownQueue>) -> &'static str {
    match queue {
        None => ALL_QUEUES,
        Some(queue) => queue.as_str(),
    }
}

/// Append `queue=` when a bucket is chosen. Leaves `path` unchanged for All
/// main queues so Stadium stays out of default main averages.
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

/// Held summary whose queue stamp matches the current filter.
pub(crate) fn summary_for_queue<T>(
    held: Option<&(Option<BreakdownQueue>, T)>,
    queue: Option<BreakdownQueue>,
) -> Option<&T> {
    held.and_then(|(got, stats)| (*got == queue).then_some(stats))
}

/// Held member summary whose member and queue stamps match the current page.
pub(crate) fn summary_for_member<'a, T>(
    held: Option<&'a (String, Option<BreakdownQueue>, T)>,
    member_id: &str,
    queue: Option<BreakdownQueue>,
) -> Option<&'a T> {
    held.and_then(|(got_id, got_queue, stats)| {
        (got_id == member_id && *got_queue == queue).then_some(stats)
    })
}

/// First Stadium bucket with games in an unfiltered breakdown, if any.
pub(crate) fn stadium_queue_with_games(rows: &[BreakdownStats]) -> Option<BreakdownQueue> {
    STADIUM_BUCKETS.into_iter().find(|queue| {
        rows.iter()
            .any(|row| row.queue == Some(*queue) && row.matches > 0)
    })
}

/// Summary fetch that stamps the queue used for the request. Dioxus keeps the
/// previous `Some` while a refetch is pending, so the stamp lets the page
/// treat a mismatch as still loading.
pub(crate) fn use_summary_for_queue<T: DeserializeOwned + 'static>(
    request: impl Fn() -> (String, Option<BreakdownQueue>) + 'static,
) -> ApiResource<(Option<BreakdownQueue>, T)> {
    let refresh = use_signal(|| 0u64);
    let mut error = use_signal(|| Option::<String>::None);
    let mut failed = use_signal(|| false);
    let truncated = use_signal(|| false);
    let shown = use_signal(|| 0usize);
    let page_budget = use_signal(|| 10usize);
    let data = use_resource(move || {
        let (url, queue) = request();
        async move {
            let _ = refresh();
            error.set(None);
            if url.is_empty() {
                failed.set(false);
                return None;
            }
            match ApiClient::web().fetch::<T>(&url).await {
                Ok(v) => {
                    failed.set(false);
                    Some((queue, v))
                }
                Err(e) => {
                    error.set(Some(crate::client_error::logged_message(&url, &e)));
                    failed.set(true);
                    None
                }
            }
        }
    });
    ApiResource {
        data,
        refresh,
        error,
        failed,
        truncated,
        shown,
        page_budget,
    }
}

/// Member summary fetch that stamps the member id and queue used for the request.
pub(crate) fn use_summary_for_member<T: DeserializeOwned + 'static>(
    request: impl Fn() -> (String, String, Option<BreakdownQueue>) + 'static,
) -> ApiResource<(String, Option<BreakdownQueue>, T)> {
    let refresh = use_signal(|| 0u64);
    let mut error = use_signal(|| Option::<String>::None);
    let mut failed = use_signal(|| false);
    let truncated = use_signal(|| false);
    let shown = use_signal(|| 0usize);
    let page_budget = use_signal(|| 10usize);
    let data = use_resource(move || {
        let (url, member_id, queue) = request();
        async move {
            let _ = refresh();
            error.set(None);
            if url.is_empty() {
                failed.set(false);
                return None;
            }
            match ApiClient::web().fetch::<T>(&url).await {
                Ok(v) => {
                    failed.set(false);
                    Some((member_id, queue, v))
                }
                Err(e) => {
                    error.set(Some(crate::client_error::logged_message(&url, &e)));
                    failed.set(true);
                    None
                }
            }
        }
    });
    ApiResource {
        data,
        refresh,
        error,
        failed,
        truncated,
        shown,
        page_budget,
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
    fn select_values_round_trip_and_blank_is_all_main_queues() {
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
    fn queue_select_has_a_label_optgroups_and_all_main_queues() {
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
        assert!(html.contains(">All main queues</option>"), "{html}");
        assert!(!html.contains(">All queues</option>"), "{html}");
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
        assert!(!MAIN_QUEUES_NOTE.contains('\u{2014}') && !MAIN_QUEUES_NOTE.contains('\u{2013}'));
        assert!(!STADIUM_ONLY_MESSAGE.contains('\u{2014}'));
    }

    #[test]
    fn held_summary_is_pending_when_the_queue_stamp_differs() {
        let held = (Some(BreakdownQueue::Stadium), 0u32);
        assert_eq!(
            summary_for_queue(Some(&held), Some(BreakdownQueue::Stadium)),
            Some(&0)
        );
        assert_eq!(summary_for_queue(Some(&held), None), None);
        assert_eq!(summary_for_queue::<u32>(None, None), None);
    }

    #[test]
    fn held_member_summary_is_pending_when_member_or_queue_differs() {
        let held = ("devmember".to_string(), Some(BreakdownQueue::Stadium), 0u32);
        assert_eq!(
            summary_for_member(Some(&held), "devmember", Some(BreakdownQueue::Stadium)),
            Some(&0)
        );
        assert_eq!(
            summary_for_member(Some(&held), "other", Some(BreakdownQueue::Stadium)),
            None
        );
        assert_eq!(summary_for_member(Some(&held), "devmember", None), None);
    }

    fn breakdown_row(queue: BreakdownQueue, matches: u32) -> BreakdownStats {
        BreakdownStats {
            queue: Some(queue),
            role: None,
            matches,
            wins: matches,
            losses: 0,
            draws: 0,
            avg_elims: 0.0,
            avg_deaths: 0.0,
            avg_damage: 0.0,
            avg_healing: 0.0,
        }
    }

    #[test]
    fn stadium_games_pick_the_bucket_that_has_matches() {
        assert_eq!(stadium_queue_with_games(&[]), None);
        assert_eq!(
            stadium_queue_with_games(&[breakdown_row(BreakdownQueue::Role5v5, 4)]),
            None
        );
        assert_eq!(
            stadium_queue_with_games(&[breakdown_row(BreakdownQueue::StadiumComp, 2)]),
            Some(BreakdownQueue::StadiumComp)
        );
        assert_eq!(
            stadium_queue_with_games(&[
                breakdown_row(BreakdownQueue::StadiumQp, 1),
                breakdown_row(BreakdownQueue::Stadium, 3),
            ]),
            Some(BreakdownQueue::Stadium)
        );
        assert_eq!(
            stadium_queue_with_games(&[breakdown_row(BreakdownQueue::Stadium, 0)]),
            None
        );
    }
}
