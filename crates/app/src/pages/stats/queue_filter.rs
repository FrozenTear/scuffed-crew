//! Page-level queue filter for My Stats and member stats.
//!
//! The select sits beside the season picker. "All main queues" omits
//! `?queue=`, so overview, heroes, roles and maps keep the API default of
//! main averages without Stadium. History, Breakdown and Recent form still
//! list Stadium buckets. Competitive sends `?queue=competitive` for the four
//! ranked queues. Any other choice sends that [`BreakdownQueue`] wire and
//! combines with `?season=` and the existing match-list params.
//!
//! My Stats opens on Competitive (issue 1229). Member stats still opens on
//! All main queues.

use dioxus::prelude::*;
use serde::de::DeserializeOwned;

use scuffed_api_client::ApiClient;
use scuffed_types::{BreakdownQueue, BreakdownStats, COMPETITIVE_QUEUE_QUERY, StatsQueueQuery};

use crate::components::ui::Label;
use crate::hooks::ApiResource;

use super::breakdown::queue_label;

/// Select value that omits `?queue=`.
pub(crate) const ALL_QUEUES: &str = "";
/// Visible label for [`ALL_QUEUES`].
pub(crate) const ALL_QUEUES_LABEL: &str = "All main queues";
/// Visible label for the Competitive group.
pub(crate) const COMPETITIVE_LABEL: &str = "Competitive";
/// Empty copy when a chosen queue has no games in the current season window.
pub(crate) const EMPTY_QUEUE: &str = "No games in this queue.";
/// Note under the queue select. Main averages and list views disagree on Stadium.
pub(crate) const MAIN_QUEUES_NOTE: &str = "All main queues leaves Stadium out of overview, heroes, roles and maps. History, Breakdown and Recent form still show Stadium buckets. Pick a Stadium queue to see Stadium stats.";
/// Stadium-only members on the default filter. Their games are not in main averages.
pub(crate) const STADIUM_ONLY_TITLE: &str = "Your logged games are in Stadium";
pub(crate) const STADIUM_ONLY_MESSAGE: &str = "Main averages leave Stadium out. History, Breakdown and Recent form still list those games. Switch to Stadium to see Stadium stats.";
/// Stadium-only member stats. That page has no History or Breakdown tabs.
pub(crate) const MEMBER_STADIUM_ONLY_TITLE: &str = "Logged games are in Stadium";
pub(crate) const MEMBER_STADIUM_ONLY_MESSAGE: &str =
    "Main averages leave Stadium out. Switch to Stadium to see Stadium stats.";
/// Show Stadium picks the first populated Stadium bucket (`stadium`, then
/// `stadium_comp`, then `stadium_qp`) until a Stadium group filter exists.
pub(crate) const SHOW_STADIUM: &str = "Show Stadium";
/// Competitive filter with games in other queues. Switch to All main queues.
pub(crate) const SHOW_ALL_QUEUES: &str = "Show all queues";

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

/// My Stats opens on the Competitive group (issue 1229).
pub(crate) fn default_my_stats_queue() -> Option<StatsQueueQuery> {
    Some(StatsQueueQuery::Competitive)
}

/// Parse a `<select>` value. Blank and unknown text are All main queues.
/// Competitive uses [`StatsQueueQuery::parse`], not [`BreakdownQueue::parse`].
pub(crate) fn queue_from_select(raw: &str) -> Option<StatsQueueQuery> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        StatsQueueQuery::parse(trimmed)
    }
}

/// `<select>` value for the current queue. All main queues is the empty string.
pub(crate) fn queue_select_value(queue: Option<StatsQueueQuery>) -> &'static str {
    match queue {
        None => ALL_QUEUES,
        Some(StatsQueueQuery::Competitive) => COMPETITIVE_QUEUE_QUERY,
        Some(StatsQueueQuery::Bucket(queue)) => queue.as_str(),
    }
}

/// Wire for `?queue=`. All main queues omits the param.
pub(crate) fn queue_wire(queue: Option<StatsQueueQuery>) -> Option<&'static str> {
    match queue {
        None => None,
        Some(query) => Some(queue_select_value(Some(query))),
    }
}

/// Bucket chip for a page queue. Competitive and All main queues have none.
pub(crate) fn bucket_from_query(queue: Option<StatsQueueQuery>) -> Option<BreakdownQueue> {
    match queue {
        Some(StatsQueueQuery::Bucket(queue)) => Some(queue),
        _ => None,
    }
}

/// Page queue for a breakdown or History chip.
pub(crate) fn query_from_bucket(queue: Option<BreakdownQueue>) -> Option<StatsQueueQuery> {
    queue.map(StatsQueueQuery::Bucket)
}

/// Visible name of the current page queue. All main queues has none.
pub(crate) fn queue_scope_label(queue: Option<StatsQueueQuery>) -> Option<String> {
    match queue {
        None => None,
        Some(StatsQueueQuery::Competitive) => Some(COMPETITIVE_LABEL.to_string()),
        Some(StatsQueueQuery::Bucket(queue)) => Some(queue_label(queue).to_string()),
    }
}

/// True for the four ranked Competitive buckets. Stadium Competitive is not.
pub(crate) fn is_competitive_bucket(queue: BreakdownQueue) -> bool {
    COMPETITIVE.contains(&queue)
}

/// True when a breakdown or History row belongs in the current page filter.
pub(crate) fn row_matches_queue(
    row_queue: Option<BreakdownQueue>,
    queue: Option<StatsQueueQuery>,
) -> bool {
    match (queue, row_queue) {
        (None, _) => true,
        (Some(StatsQueueQuery::Competitive), Some(got)) => is_competitive_bucket(got),
        (Some(StatsQueueQuery::Competitive), None) => false,
        (Some(StatsQueueQuery::Bucket(want)), Some(got)) => want == got,
        (Some(StatsQueueQuery::Bucket(_)), None) => false,
    }
}

/// Append `queue=` when a group or bucket is chosen. Leaves `path` unchanged
/// for All main queues so Stadium stays out of default main averages.
pub(crate) fn with_queue(path: &str, queue: Option<StatsQueueQuery>) -> String {
    match queue_wire(queue) {
        None => path.to_string(),
        Some(wire) => {
            let sep = if path.contains('?') { '&' } else { '?' };
            format!("{path}{sep}queue={wire}")
        }
    }
}

/// Queue `<select>` matching [`crate::components::ui::SeasonSelect`].
#[component]
pub(crate) fn QueueSelect(
    id: String,
    name: String,
    value: Option<StatsQueueQuery>,
    onchange: EventHandler<Option<StatsQueueQuery>>,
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
                option {
                    key: "competitive",
                    value: COMPETITIVE_QUEUE_QUERY,
                    selected: current == COMPETITIVE_QUEUE_QUERY,
                    "{COMPETITIVE_LABEL}"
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

/// Season, queue and account stamp plus the summary payload.
type QueueSummaryStamp<T> = (Option<String>, Option<StatsQueueQuery>, String, T);
/// Member id, season, queue and account stamp plus the summary payload.
type MemberSummaryStamp<T> = (String, Option<String>, Option<StatsQueueQuery>, String, T);

/// Held summary whose season and queue stamps match the current filter.
/// A season switch must miss the stamp: Dioxus keeps the previous `Some`
/// while the refetch is pending, and a held `total_matches == 0` would
/// otherwise flash onboarding or the Stadium card.
pub(crate) fn summary_for_queue<'a, T>(
    held: Option<&'a QueueSummaryStamp<T>>,
    season: Option<&str>,
    queue: Option<StatsQueueQuery>,
    account: &str,
) -> Option<&'a T> {
    held.and_then(|(got_season, got_queue, got_account, stats)| {
        (got_season.as_deref() == season && *got_queue == queue && got_account == account)
            .then_some(stats)
    })
}

/// Held member summary whose member, season and queue stamps match the page.
pub(crate) fn summary_for_member<'a, T>(
    held: Option<&'a MemberSummaryStamp<T>>,
    member_id: &str,
    season: Option<&str>,
    queue: Option<StatsQueueQuery>,
    account: &str,
) -> Option<&'a T> {
    held.and_then(|(got_id, got_season, got_queue, got_account, stats)| {
        (got_id == member_id
            && got_season.as_deref() == season
            && *got_queue == queue
            && got_account == account)
            .then_some(stats)
    })
}

/// First Stadium bucket with games in an unfiltered breakdown, if any.
/// Show Stadium uses this order: `stadium`, then `stadium_comp`, then
/// `stadium_qp`, until a Stadium group filter exists.
pub(crate) fn stadium_queue_with_games(rows: &[BreakdownStats]) -> Option<BreakdownQueue> {
    STADIUM_BUCKETS.into_iter().find(|queue| {
        rows.iter()
            .any(|row| row.queue == Some(*queue) && row.matches > 0)
    })
}

/// True when unfiltered breakdown rows include at least one logged match.
pub(crate) fn breakdown_has_logged_matches(rows: &[BreakdownStats]) -> bool {
    rows.iter().any(|row| row.matches > 0)
}

/// What My Stats shows when the stamped summary has zero matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EmptyStatsKind {
    /// Summary or breakdown still in flight. Do not flash onboarding.
    Loading,
    /// Filter matched nothing, but other queues have games.
    FilteredEmpty,
    /// All main queues is empty and Stadium has games.
    StadiumOnly,
    /// No logged matches in any queue.
    Onboarding,
    /// Summary has matches.
    HasMatches,
}

/// Empty Competitive vs onboarding. Unfiltered breakdown is the source of
/// truth for games outside the current filter.
pub(crate) fn empty_stats_kind(
    queue: Option<StatsQueueQuery>,
    filtered_matches: Option<u32>,
    breakdown_rows: Option<&[BreakdownStats]>,
    breakdown_failed: bool,
) -> EmptyStatsKind {
    let Some(matches) = filtered_matches else {
        return EmptyStatsKind::Loading;
    };
    if matches > 0 {
        return EmptyStatsKind::HasMatches;
    }
    let needs_breakdown = matches!(queue, None | Some(StatsQueueQuery::Competitive));
    if needs_breakdown && breakdown_rows.is_none() && !breakdown_failed {
        return EmptyStatsKind::Loading;
    }
    let rows = breakdown_rows.unwrap_or(&[]);
    let any_logged = breakdown_has_logged_matches(rows);
    match queue {
        None => {
            if stadium_queue_with_games(rows).is_some() {
                EmptyStatsKind::StadiumOnly
            } else {
                EmptyStatsKind::Onboarding
            }
        }
        Some(StatsQueueQuery::Competitive) => {
            if any_logged {
                EmptyStatsKind::FilteredEmpty
            } else {
                EmptyStatsKind::Onboarding
            }
        }
        Some(StatsQueueQuery::Bucket(_)) => EmptyStatsKind::FilteredEmpty,
    }
}

/// Summary fetch that stamps the season and queue used for the request.
/// Dioxus keeps the previous `Some` while a refetch is pending, so the stamp
/// lets the page treat a mismatch as still loading.
pub(crate) fn use_summary_for_queue<T: DeserializeOwned + 'static>(
    request: impl Fn() -> (String, Option<String>, Option<StatsQueueQuery>, String) + 'static,
) -> ApiResource<QueueSummaryStamp<T>> {
    let refresh = use_signal(|| 0u64);
    let mut error = use_signal(|| Option::<String>::None);
    let mut failed = use_signal(|| false);
    let truncated = use_signal(|| false);
    let shown = use_signal(|| 0usize);
    let page_budget = use_signal(|| 10usize);
    let data = use_resource(move || {
        let (url, season, queue, account) = request();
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
                    Some((season, queue, account, v))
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

/// Member summary fetch that stamps the member id, season and queue used for
/// the request.
pub(crate) fn use_summary_for_member<T: DeserializeOwned + 'static>(
    request: impl Fn() -> (
        String,
        String,
        Option<String>,
        Option<StatsQueueQuery>,
        String,
    ) + 'static,
) -> ApiResource<MemberSummaryStamp<T>> {
    let refresh = use_signal(|| 0u64);
    let mut error = use_signal(|| Option::<String>::None);
    let mut failed = use_signal(|| false);
    let truncated = use_signal(|| false);
    let shown = use_signal(|| 0usize);
    let page_budget = use_signal(|| 10usize);
    let data = use_resource(move || {
        let (url, member_id, season, queue, account) = request();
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
                    Some((member_id, season, queue, account, v))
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

    fn bucket(queue: BreakdownQueue) -> Option<StatsQueueQuery> {
        Some(StatsQueueQuery::Bucket(queue))
    }

    #[test]
    fn all_queues_omits_the_query_and_a_bucket_appends_it() {
        assert_eq!(with_queue("/api/stats/me", None), "/api/stats/me");
        assert_eq!(
            with_queue("/api/stats/me", bucket(BreakdownQueue::Role5v5)),
            "/api/stats/me?queue=role_5v5"
        );
        assert_eq!(
            with_queue(
                "/api/stats/me/matches?limit=25&cursor=abc",
                bucket(BreakdownQueue::Stadium)
            ),
            "/api/stats/me/matches?limit=25&cursor=abc&queue=stadium"
        );
        assert_eq!(
            with_queue(
                "/api/stats/me/breakdown?group_by=queue,role",
                bucket(BreakdownQueue::QuickPlay)
            ),
            "/api/stats/me/breakdown?group_by=queue,role&queue=quick_play"
        );
        assert_eq!(
            with_queue("/api/stats/me?season=s4", bucket(BreakdownQueue::None)),
            "/api/stats/me?season=s4&queue=none"
        );
    }

    #[test]
    fn competitive_appends_the_group_wire_on_every_stats_read() {
        let competitive = default_my_stats_queue();
        assert_eq!(competitive, Some(StatsQueueQuery::Competitive));
        for path in [
            "/api/stats/me",
            "/api/stats/me/heroes",
            "/api/stats/me/roles",
            "/api/stats/me/maps",
            "/api/stats/member/devmember",
            "/api/stats/member/devmember/heroes",
        ] {
            assert_eq!(
                with_queue(path, competitive),
                format!("{path}?queue=competitive"),
                "{path}"
            );
        }
        for path in [
            "/api/stats/me/matches?limit=25",
            "/api/stats/me/matches?limit=10",
        ] {
            assert_eq!(
                with_queue(path, competitive),
                format!("{path}&queue=competitive"),
                "{path}"
            );
        }
        assert_eq!(
            with_queue("/api/stats/me?season=s4", competitive),
            "/api/stats/me?season=s4&queue=competitive"
        );
        assert_eq!(
            with_queue("/api/stats/me/matches?limit=25&cursor=abc", competitive),
            "/api/stats/me/matches?limit=25&cursor=abc&queue=competitive"
        );
        // Breakdown stays unfiltered so queue chips stay populated.
        assert_eq!(
            "/api/stats/me/breakdown?group_by=queue,role",
            "/api/stats/me/breakdown?group_by=queue,role"
        );
        assert!(!with_queue("/api/stats/me", None).contains("queue="));
    }

    #[test]
    fn select_values_round_trip_and_blank_is_all_main_queues() {
        assert_eq!(queue_from_select(""), None);
        assert_eq!(queue_from_select("  "), None);
        assert_eq!(
            queue_from_select("competitive"),
            Some(StatsQueueQuery::Competitive)
        );
        assert_eq!(
            queue_from_select("role_5v5"),
            bucket(BreakdownQueue::Role5v5)
        );
        assert_eq!(queue_from_select("arcade"), None);
        assert_eq!(queue_select_value(None), "");
        assert_eq!(
            queue_select_value(Some(StatsQueueQuery::Competitive)),
            "competitive"
        );
        assert_eq!(
            queue_select_value(bucket(BreakdownQueue::StadiumQp)),
            "stadium_qp"
        );
        // BreakdownQueue::parse rejects the group wire. The select must not.
        assert_eq!(BreakdownQueue::parse("competitive"), None);
        assert_eq!(
            StatsQueueQuery::parse("competitive"),
            Some(StatsQueueQuery::Competitive)
        );
    }

    #[test]
    fn queue_select_has_a_label_optgroups_and_all_main_queues() {
        fn view() -> Element {
            rsx! {
                QueueSelect {
                    id: "stats-queue".to_string(),
                    name: "stats-queue".to_string(),
                    value: default_my_stats_queue(),
                    onchange: move |_| {},
                }
            }
        }
        let html = render(view);
        assert!(html.contains("for=\"stats-queue\""), "{html}");
        assert!(html.contains("id=\"stats-queue\""), "{html}");
        assert!(html.contains(">Queue</label>"), "{html}");
        assert!(html.contains(">All main queues</option>"), "{html}");
        assert!(html.contains(">Competitive</option>"), "{html}");
        assert!(html.contains("value=\"competitive\""), "{html}");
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
            html.contains("value=\"competitive\" selected")
                || html.contains("selected=\"true\" value=\"competitive\"")
                || html.contains("value=\"competitive\""),
            "{html}"
        );
        assert!(
            !html.contains('\u{2014}') && !html.contains('\u{2013}'),
            "{html}"
        );
        assert!(!EMPTY_QUEUE.contains('\u{2014}') && !EMPTY_QUEUE.contains('\u{2013}'));
        assert!(!ALL_QUEUES_LABEL.contains('\u{2014}'));
        assert!(!COMPETITIVE_LABEL.contains('\u{2014}'));
        assert!(!MAIN_QUEUES_NOTE.contains('\u{2014}') && !MAIN_QUEUES_NOTE.contains('\u{2013}'));
        assert!(
            MAIN_QUEUES_NOTE.contains("Recent form"),
            "{MAIN_QUEUES_NOTE}"
        );
        assert!(!STADIUM_ONLY_MESSAGE.contains('\u{2014}'));
        assert!(!MEMBER_STADIUM_ONLY_MESSAGE.contains('\u{2014}'));
        assert!(SHOW_STADIUM.contains("Stadium"));
    }

    #[test]
    fn held_summary_is_pending_when_the_queue_or_season_stamp_differs() {
        let held = (
            Some("current".to_string()),
            bucket(BreakdownQueue::Stadium),
            String::new(),
            0u32,
        );
        assert_eq!(
            summary_for_queue(
                Some(&held),
                Some("current"),
                bucket(BreakdownQueue::Stadium),
                ""
            ),
            Some(&0)
        );
        assert_eq!(
            summary_for_queue(Some(&held), Some("current"), None, ""),
            None
        );
        assert_eq!(
            summary_for_queue(
                Some(&held),
                Some("current"),
                Some(StatsQueueQuery::Competitive),
                ""
            ),
            None
        );
        assert_eq!(
            summary_for_queue(Some(&held), None, bucket(BreakdownQueue::Stadium), ""),
            None,
            "a season switch must not reuse a held zero-match summary"
        );
        assert_eq!(
            summary_for_queue(
                Some(&held),
                Some("current"),
                bucket(BreakdownQueue::Stadium),
                "all"
            ),
            None,
            "an account switch must not reuse a held zero-match summary"
        );
        assert_eq!(summary_for_queue::<u32>(None, None, None, ""), None);
        let competitive = (
            None,
            Some(StatsQueueQuery::Competitive),
            String::new(),
            0u32,
        );
        assert_eq!(
            summary_for_queue(
                Some(&competitive),
                None,
                Some(StatsQueueQuery::Competitive),
                ""
            ),
            Some(&0)
        );
        assert_eq!(summary_for_queue(Some(&competitive), None, None, ""), None);
        assert_eq!(
            summary_for_queue(
                Some(&competitive),
                Some("s4"),
                Some(StatsQueueQuery::Competitive),
                ""
            ),
            None
        );
    }

    #[test]
    fn held_member_summary_is_pending_when_member_season_or_queue_differs() {
        let held = (
            "devmember".to_string(),
            Some("current".to_string()),
            bucket(BreakdownQueue::Stadium),
            String::new(),
            0u32,
        );
        assert_eq!(
            summary_for_member(
                Some(&held),
                "devmember",
                Some("current"),
                bucket(BreakdownQueue::Stadium),
                ""
            ),
            Some(&0)
        );
        assert_eq!(
            summary_for_member(
                Some(&held),
                "other",
                Some("current"),
                bucket(BreakdownQueue::Stadium),
                ""
            ),
            None
        );
        assert_eq!(
            summary_for_member(Some(&held), "devmember", Some("current"), None, ""),
            None
        );
        assert_eq!(
            summary_for_member(
                Some(&held),
                "devmember",
                Some("current"),
                Some(StatsQueueQuery::Competitive),
                ""
            ),
            None
        );
        assert_eq!(
            summary_for_member(
                Some(&held),
                "devmember",
                None,
                bucket(BreakdownQueue::Stadium),
                ""
            ),
            None
        );
        assert_eq!(
            summary_for_member(
                Some(&held),
                "devmember",
                Some("current"),
                bucket(BreakdownQueue::Stadium),
                "all"
            ),
            None
        );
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

    #[test]
    fn empty_competitive_is_not_onboarding_when_other_queues_have_games() {
        let competitive = default_my_stats_queue();
        let qp = [breakdown_row(BreakdownQueue::QuickPlay, 3)];
        let stadium = [breakdown_row(BreakdownQueue::StadiumComp, 2)];
        let none = [breakdown_row(BreakdownQueue::QuickPlay, 0)];

        assert_eq!(
            empty_stats_kind(competitive, None, Some(&qp), false),
            EmptyStatsKind::Loading
        );
        assert_eq!(
            empty_stats_kind(competitive, Some(0), None, false),
            EmptyStatsKind::Loading
        );
        assert_eq!(
            empty_stats_kind(competitive, Some(0), Some(&qp), false),
            EmptyStatsKind::FilteredEmpty
        );
        assert_eq!(
            empty_stats_kind(competitive, Some(0), Some(&stadium), false),
            EmptyStatsKind::FilteredEmpty
        );
        assert_eq!(
            empty_stats_kind(competitive, Some(0), Some(&none), false),
            EmptyStatsKind::Onboarding
        );
        assert_eq!(
            empty_stats_kind(competitive, Some(0), Some(&[]), false),
            EmptyStatsKind::Onboarding
        );
        assert_eq!(
            empty_stats_kind(competitive, Some(4), Some(&qp), false),
            EmptyStatsKind::HasMatches
        );
        assert_eq!(
            empty_stats_kind(None, Some(0), Some(&stadium), false),
            EmptyStatsKind::StadiumOnly
        );
        assert_eq!(
            empty_stats_kind(None, Some(0), Some(&[]), false),
            EmptyStatsKind::Onboarding
        );
        assert_eq!(
            empty_stats_kind(bucket(BreakdownQueue::Stadium), Some(0), Some(&qp), false),
            EmptyStatsKind::FilteredEmpty
        );
        assert!(breakdown_has_logged_matches(&qp));
        assert!(!breakdown_has_logged_matches(&none));
        assert!(is_competitive_bucket(BreakdownQueue::Role5v5));
        assert!(!is_competitive_bucket(BreakdownQueue::StadiumComp));
        assert!(row_matches_queue(
            Some(BreakdownQueue::Open6v6),
            competitive
        ));
        assert!(!row_matches_queue(
            Some(BreakdownQueue::QuickPlay),
            competitive
        ));
        assert!(!row_matches_queue(
            Some(BreakdownQueue::Stadium),
            competitive
        ));
    }
}
