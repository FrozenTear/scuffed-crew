//! Queue and role breakdown for My Stats.
//!
//! Overview reads `GET /api/stats/me/breakdown?group_by=queue,role` and shows
//! one server row per queue and role. Filters hide rows. They never add
//! averages back together: a mean rebuilt as `avg * matches` counts games the
//! server left out of that average (nit 3 of issue 1265). A rolled-up total would
//! have to come from `group_by=queue` or `group_by=role`. This view does not
//! draw one, so it does not call those groupings.
//!
//! History uses the same rows only to list queue chips. The match list itself
//! is filtered on the server with `?queue=`.

use dioxus::prelude::*;

use scuffed_types::{BreakdownQueue, BreakdownStats, RankQueue, StatsQueueQuery};

use crate::components::ui::inline_confirm::focus_element_by_id_soon;
use crate::components::ui::{ChipButton, ChipRow, SkeletonBars};
use crate::hooks::ApiResource;
use crate::pages::stats_member::{Col, StatsTable, rate_cell, stats_load_error};
use crate::sample::Tally;

use super::history_filter::ALL;
use super::queue_filter::{
    COMPETITIVE_LABEL, bucket_from_query, query_from_bucket, queue_wire, row_matches_queue,
};
use super::role::{known_role, role_result};
use super::wr_text_class;

/// Buckets in chip order. 5v5 and 6v6 stay separate.
const QUEUE_ORDER: [BreakdownQueue; 14] = [
    BreakdownQueue::Role5v5,
    BreakdownQueue::Open5v5,
    BreakdownQueue::Role6v6,
    BreakdownQueue::Open6v6,
    BreakdownQueue::QuickPlayRole5v5,
    BreakdownQueue::QuickPlayOpen5v5,
    BreakdownQueue::QuickPlayRole6v6,
    BreakdownQueue::QuickPlayOpen6v6,
    BreakdownQueue::QuickPlay,
    BreakdownQueue::StadiumComp,
    BreakdownQueue::StadiumQp,
    BreakdownQueue::Stadium,
    BreakdownQueue::Unknown,
    BreakdownQueue::None,
];

/// Roles that always get a chip, before any extra bucket the rows contain.
const ALWAYS_ROLES: [&str; 3] = ["Tank", "Damage", "Support"];

pub(super) const QUEUE_UNKNOWN_NOTE: &str =
    "Queue not read: unrecognized or newer queue values from the title, team size, or role line.";
pub(super) const QUEUE_NONE_NOTE: &str = "Games with no rank field or confident queue title.";

pub(super) const HISTORY_FILTER_NOTE: &str = "Queue applies to the whole season. Outcome, Role and Mode apply to the games loaded on this page.";

const BREAKDOWN_TITLE_ID: &str = "breakdown-title";
const LOADING_STATUS: &str = "Loading queue and role breakdown";
const EMPTY_FILTER: &str = "No games for this queue and role.";

/// Empty breakdown copy. All time has no season to name, matching `stats_lead`.
pub(super) fn empty_breakdown_line(season: Option<&str>) -> &'static str {
    match season.map(str::trim).filter(|id| !id.is_empty()) {
        None => "No games logged yet.",
        Some("current") => "No games in this season.",
        Some(_) => "No games in the season you picked.",
    }
}

/// `rank.queue` as a breakdown bucket. No value is [`BreakdownQueue::None`].
pub(super) fn breakdown_queue_from_rank(queue: Option<RankQueue>) -> BreakdownQueue {
    match queue {
        Some(RankQueue::Role5v5) => BreakdownQueue::Role5v5,
        Some(RankQueue::Open5v5) => BreakdownQueue::Open5v5,
        Some(RankQueue::Role6v6) => BreakdownQueue::Role6v6,
        Some(RankQueue::Open6v6) => BreakdownQueue::Open6v6,
        Some(RankQueue::QuickPlayRole5v5) => BreakdownQueue::QuickPlayRole5v5,
        Some(RankQueue::QuickPlayOpen5v5) => BreakdownQueue::QuickPlayOpen5v5,
        Some(RankQueue::QuickPlayRole6v6) => BreakdownQueue::QuickPlayRole6v6,
        Some(RankQueue::QuickPlayOpen6v6) => BreakdownQueue::QuickPlayOpen6v6,
        Some(RankQueue::QuickPlay) => BreakdownQueue::QuickPlay,
        Some(RankQueue::StadiumComp) => BreakdownQueue::StadiumComp,
        Some(RankQueue::StadiumQp) => BreakdownQueue::StadiumQp,
        Some(RankQueue::Stadium) => BreakdownQueue::Stadium,
        Some(RankQueue::Unknown) => BreakdownQueue::Unknown,
        None => BreakdownQueue::None,
    }
}

/// Label a player reads for one queue bucket.
pub(super) fn queue_label(queue: BreakdownQueue) -> &'static str {
    match queue {
        BreakdownQueue::Role5v5 => "Role Queue 5v5",
        BreakdownQueue::Open5v5 => "Open Queue 5v5",
        BreakdownQueue::Role6v6 => "Role Queue 6v6",
        BreakdownQueue::Open6v6 => "Open Queue 6v6",
        BreakdownQueue::QuickPlayRole5v5 => "Quick Play Role Queue 5v5",
        BreakdownQueue::QuickPlayOpen5v5 => "Quick Play Open Queue 5v5",
        BreakdownQueue::QuickPlayRole6v6 => "Quick Play Role Queue 6v6",
        BreakdownQueue::QuickPlayOpen6v6 => "Quick Play Open Queue 6v6",
        BreakdownQueue::QuickPlay => "Quick Play",
        BreakdownQueue::StadiumComp => "Stadium Competitive",
        BreakdownQueue::StadiumQp => "Stadium Quick Play",
        BreakdownQueue::Stadium => "Stadium",
        BreakdownQueue::Unknown => "Queue not read",
        BreakdownQueue::None => "Not Competitive or older upload",
    }
}

/// One-line explanation for a bucket whose name is not the queue itself.
pub(super) fn queue_note(queue: BreakdownQueue) -> Option<&'static str> {
    match queue {
        BreakdownQueue::Unknown => Some(QUEUE_UNKNOWN_NOTE),
        BreakdownQueue::None => Some(QUEUE_NONE_NOTE),
        _ => None,
    }
}

/// Chip and table order for a queue label. Unknown labels sort last.
pub(super) fn queue_label_order(label: Option<&str>) -> u8 {
    match label {
        Some(label) => QUEUE_ORDER
            .iter()
            .position(|queue| queue_label(*queue) == label)
            .map(|index| index as u8)
            .unwrap_or(QUEUE_ORDER.len() as u8),
        None => QUEUE_ORDER.len() as u8 + 1,
    }
}

/// Role the way `/me/roles` maps a stored role in [`known_role`]: Tank,
/// Damage, Support, or Unknown for an empty or unrecognized role.
pub(super) fn role_bucket(role: &str) -> String {
    known_role(role).unwrap_or("Unknown").to_string()
}

/// One role chip. `value` is what the filter compares (`all` or a bucket).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct BreakdownChip {
    pub value: String,
    pub label: String,
}

/// All, Tank, Damage and Support always. Any other bucket only when a row
/// uses it, the same way Mode chips appear only for modes on the page.
pub(super) fn role_chips(rows: &[BreakdownStats]) -> Vec<BreakdownChip> {
    let mut chips = vec![BreakdownChip {
        value: ALL.to_string(),
        label: "All".to_string(),
    }];
    for role in ALWAYS_ROLES {
        chips.push(BreakdownChip {
            value: role.to_string(),
            label: role.to_string(),
        });
    }
    let mut extras: Vec<String> = rows
        .iter()
        .filter_map(|row| row.role.as_deref())
        .map(role_bucket)
        .filter(|bucket| !ALWAYS_ROLES.contains(&bucket.as_str()))
        .collect();
    extras.sort();
    extras.dedup();
    for extra in extras {
        chips.push(BreakdownChip {
            label: extra.clone(),
            value: extra,
        });
    }
    chips
}

/// Queue chips from the season breakdown, in [`QUEUE_ORDER`]. `active` stays
/// listed when the season has no row for it, so it can still be cleared.
pub(super) fn queue_chips(
    rows: &[BreakdownStats],
    active: Option<BreakdownQueue>,
) -> Vec<BreakdownQueue> {
    QUEUE_ORDER
        .into_iter()
        .filter(|queue| rows.iter().any(|row| row.queue == Some(*queue)) || active == Some(*queue))
        .collect()
}

pub(super) fn breakdown_queue_chip_id(queue: Option<BreakdownQueue>) -> String {
    match queue {
        None => "breakdown-queue-all".to_string(),
        Some(queue) => format!("breakdown-queue-{}", queue.as_str()),
    }
}

pub(super) fn breakdown_competitive_chip_id() -> String {
    "breakdown-queue-competitive".to_string()
}

pub(super) fn breakdown_role_chip_id(role: &str) -> String {
    let slug = if role.eq_ignore_ascii_case(ALL) {
        ALL.to_string()
    } else if role.trim().is_empty() {
        "unknown".to_string()
    } else {
        role.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .collect()
    };
    format!("breakdown-role-{slug}")
}

pub(super) fn history_queue_chip_id(queue: Option<BreakdownQueue>) -> String {
    match queue {
        None => "history-queue-all".to_string(),
        Some(queue) => format!("history-queue-{}", queue.as_str()),
    }
}

pub(super) fn history_competitive_chip_id() -> String {
    "history-queue-competitive".to_string()
}

/// Visible queue cell. A missing `queue` is a dash, not the Unknown chip
/// label: clicking Queue not read hides a row whose queue was never stored.
pub(super) fn breakdown_queue_cell(queue: Option<BreakdownQueue>) -> &'static str {
    match queue {
        Some(queue) => queue_label(queue),
        None => "-",
    }
}

pub(super) fn breakdown_row_key(row: &BreakdownStats) -> String {
    let queue = row.queue.map(|queue| queue.as_str()).unwrap_or("missing");
    let role = row.role.as_deref().unwrap_or("");
    format!("{queue}-{role}")
}

pub(super) fn breakdown_tally(row: &BreakdownStats) -> Tally {
    Tally::new(row.matches, row.wins, row.losses, row.draws)
}

/// Win-rate cell text. Under 10 decided games this is the muted record line
/// from [`role_result`], for example "Too few games, 5W-3L-1D".
pub(super) fn breakdown_rate_text(tally: Tally) -> String {
    role_result(tally)
}

/// K/D from this row's own averages. Deaths of 0 have no ratio.
pub(super) fn kd_text(avg_elims: f64, avg_deaths: f64) -> String {
    if !avg_elims.is_finite() || !avg_deaths.is_finite() || avg_deaths <= 0.0 {
        "-".to_string()
    } else {
        format!("{:.2}", avg_elims / avg_deaths)
    }
}

/// Damage or healing per game, the server average for this row.
pub(super) fn per_game_text(value: f64) -> String {
    if !value.is_finite() {
        "0".to_string()
    } else {
        format!("{value:.0}")
    }
}

/// Rows the table shows. Averages are the server's, unchanged.
pub(super) fn visible_breakdown_rows<'a>(
    rows: &'a [BreakdownStats],
    queue: Option<StatsQueueQuery>,
    role: &str,
) -> Vec<&'a BreakdownStats> {
    rows.iter()
        .filter(|row| {
            let queue_ok = row_matches_queue(row.queue, queue);
            let role_ok = role.eq_ignore_ascii_case(ALL)
                || row
                    .role
                    .as_deref()
                    .is_some_and(|stored| role_bucket(stored) == role);
            queue_ok && role_ok
        })
        .collect()
}

pub(super) fn filters_active(queue: Option<StatsQueueQuery>, role: &str) -> bool {
    queue.is_some() || !role.eq_ignore_ascii_case(ALL)
}

pub(super) fn page_local_filter_active(outcome: &str, role: &str, mode: &str) -> bool {
    !outcome.eq_ignore_ascii_case(ALL) || !role.eq_ignore_ascii_case(ALL) || mode != ALL
}

/// Empty line under History. A page-local filter wins over a queue filter,
/// because Outcome, Role and Mode are what emptied the loaded page.
pub(super) fn history_empty_line(page_local: bool) -> &'static str {
    if page_local {
        "No games on this page match these filters."
    } else {
        "No games in this queue this season."
    }
}

/// Match list path. `queue` is applied before paging, so the cursor walks
/// the filtered season.
pub(super) fn my_matches_path(cursor: Option<&str>, queue: Option<StatsQueueQuery>) -> String {
    let mut path = match cursor {
        Some(cursor) => format!("/api/stats/me/matches?limit=25&cursor={cursor}"),
        None => "/api/stats/me/matches?limit=25".to_string(),
    };
    if let Some(wire) = queue_wire(queue) {
        path.push_str("&queue=");
        path.push_str(wire);
    }
    path
}

/// Unfiltered breakdown. Queue chips need every season bucket, so this path
/// never takes `?queue=`. Season still comes from `fetch_path`.
pub(super) fn my_breakdown_path() -> String {
    "/api/stats/me/breakdown?group_by=queue,role".to_string()
}

/// Status line for this section only. Empty on failure so the error card
/// is the announcement. Empty once rows are on screen.
pub(super) fn breakdown_status(
    loading: bool,
    failed: bool,
    total: usize,
    visible: usize,
    filtered: bool,
    season: Option<&str>,
) -> String {
    if loading {
        return LOADING_STATUS.to_string();
    }
    if failed {
        return String::new();
    }
    if total == 0 {
        return empty_breakdown_line(season).to_string();
    }
    if visible == 0 && filtered {
        return EMPTY_FILTER.to_string();
    }
    String::new()
}

fn reset_page(
    mut page_cursor: Signal<Option<String>>,
    mut cursor_history: Signal<Vec<Option<String>>>,
) {
    page_cursor.set(None);
    cursor_history.set(vec![None]);
}

/// The breakdown's own fetch and filters. Kept as one value so Overview's
/// argument list stays within the clippy cap.
pub(super) struct BreakdownControls {
    pub rows: ApiResource<Vec<BreakdownStats>>,
    pub queue: Signal<Option<StatsQueueQuery>>,
    pub role: Signal<String>,
    pub page_cursor: Signal<Option<String>>,
    pub cursor_history: Signal<Vec<Option<String>>>,
    /// Picker value: `None` is all time, `current` follows the current season.
    pub season: Option<String>,
}

/// "By queue and role", full width under Role results. Queue chips write the
/// page queue and restart History paging, the same as a History chip.
pub(super) fn queue_role_section(
    breakdown: ApiResource<Vec<BreakdownStats>>,
    queue_filter: Signal<Option<StatsQueueQuery>>,
    mut role_filter: Signal<String>,
    page_cursor: Signal<Option<String>>,
    cursor_history: Signal<Vec<Option<String>>>,
    season: Option<String>,
) -> Element {
    let failed = breakdown.error.read().is_some();
    let guard = breakdown.data.read();
    let loaded = guard.as_ref().and_then(|data| data.as_ref());
    let loading = loaded.is_none() && !failed;
    let rows = loaded.cloned().unwrap_or_default();
    drop(guard);

    let selected_queue = queue_filter();
    let selected_role = role_filter();
    let filtered = filters_active(selected_queue, &selected_role);
    let visible: Vec<BreakdownStats> =
        visible_breakdown_rows(&rows, selected_queue, &selected_role)
            .into_iter()
            .cloned()
            .collect();
    let error = breakdown.error.read().clone();
    let status = crate::pages::stats_member::status_or_refusal(
        breakdown_status(
            loading,
            failed,
            rows.len(),
            visible.len(),
            filtered,
            season.as_deref(),
        ),
        "queue and role breakdown",
        error.as_deref().filter(|_| failed),
    );
    let queues = queue_chips(&rows, bucket_from_query(selected_queue));
    let roles = role_chips(&rows);
    let notes: Vec<(BreakdownQueue, &'static str)> = queues
        .iter()
        .copied()
        .filter_map(|queue| queue_note(queue).map(|note| (queue, note)))
        .collect();
    let refresh = breakdown.refresh;
    let competitive_pressed = selected_queue == Some(StatsQueueQuery::Competitive);

    rsx! {
        section { class: "ui-stack", aria_labelledby: BREAKDOWN_TITLE_ID,
            h2 { class: "ui-section-title", id: BREAKDOWN_TITLE_ID, "By queue and role" }
            p { class: "visually-hidden", role: "status", "{status}" }
            if loading {
                SkeletonBars { rows: 4 }
            } else if failed {
                {stats_load_error("queue and role breakdown", error, refresh)}
            } else if rows.is_empty() {
                p { class: "stats-state is-empty", "{empty_breakdown_line(season.as_deref())}" }
            } else {
                div { class: "stats-view-toolbar",
                    div { class: "stats-view-filter",
                        span { class: "stats-view-filter-label", aria_hidden: "true", "Queue" }
                        ChipRow { label: "Queue".to_string(), scroll: true,
                            ChipButton {
                                key: "{ALL}",
                                id: breakdown_queue_chip_id(None),
                                class: "chip".to_string(),
                                label: "All".to_string(),
                                pressed: selected_queue.is_none(),
                                onclick: move |_| {
                                    select_history_queue(
                                        queue_filter,
                                        page_cursor,
                                        cursor_history,
                                        None,
                                    )
                                },
                            }
                            {
                                rsx! {
                                    ChipButton {
                                        key: "{COMPETITIVE_LABEL}",
                                        id: breakdown_competitive_chip_id(),
                                        class: "chip".to_string(),
                                        label: COMPETITIVE_LABEL.to_string(),
                                        pressed: competitive_pressed,
                                        onclick: move |_| {
                                            select_history_queue(
                                                queue_filter,
                                                page_cursor,
                                                cursor_history,
                                                Some(StatsQueueQuery::Competitive),
                                            )
                                        },
                                    }
                                }
                            }
                            for queue in queues {
                                Fragment { key: "{queue.as_str()}",
                                    {
                                        let label = queue_label(queue).to_string();
                                        rsx! {
                                            ChipButton {
                                                key: "{queue.as_str()}",
                                                id: breakdown_queue_chip_id(Some(queue)),
                                                class: "chip".to_string(),
                                                label: label,
                                                pressed: selected_queue == query_from_bucket(Some(queue)),
                                                onclick: move |_| {
                                                    select_history_queue(
                                                        queue_filter,
                                                        page_cursor,
                                                        cursor_history,
                                                        query_from_bucket(Some(queue)),
                                                    )
                                                },
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    div { class: "stats-view-filter",
                        span { class: "stats-view-filter-label", aria_hidden: "true", "Role" }
                        ChipRow { label: "Role".to_string(), scroll: true,
                            for chip in roles {
                                Fragment { key: "{chip.value}",
                                    {
                                        let value = chip.value.clone();
                                        let pick = value.clone();
                                        rsx! {
                                            ChipButton {
                                                key: "{value}",
                                                id: breakdown_role_chip_id(&value),
                                                class: "chip".to_string(),
                                                label: chip.label.clone(),
                                                pressed: selected_role.eq_ignore_ascii_case(&value),
                                                onclick: move |_| role_filter.set(pick.clone()),
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                for (queue, note) in notes {
                    p {
                        key: "{queue.as_str()}",
                        class: "stats-view-note",
                        id: "breakdown-note-{queue.as_str()}",
                        "{note}"
                    }
                }
                if visible.is_empty() {
                    div { class: "stats-view-card history-no-match",
                        p { class: "stats-view-note", "{EMPTY_FILTER}" }
                        button {
                            r#type: "button",
                            id: "breakdown-clear-filters",
                            class: "btn is-ghost",
                            onclick: move |_| {
                                // Clear filters drops the queue restriction
                                // (All main queues), not the Competitive
                                // page default. History uses the same target.
                                select_history_queue(
                                    queue_filter,
                                    page_cursor,
                                    cursor_history,
                                    None,
                                );
                                role_filter.set(ALL.to_string());
                                focus_element_by_id_soon(breakdown_queue_chip_id(None));
                            },
                            "Clear filters"
                        }
                    }
                } else {
                    StatsTable {
                        labelled_by: BREAKDOWN_TITLE_ID.to_string(),
                        wide: true,
                        cols: vec![
                            Col::Text("Queue"),
                            Col::Text("Role"),
                            Col::Text("Record"),
                            Col::Rate("Win rate"),
                            Col::Num("K/D"),
                            Col::Num("Damage per game"),
                            Col::Num("Healing per game"),
                        ],
                        for row in visible.iter() {
                            Fragment { key: "{breakdown_row_key(row)}",
                                {
                                    let tally = breakdown_tally(row);
                                    let rate = breakdown_rate_text(tally);
                                    let rate_class = wr_text_class(tally);
                                    let queue = breakdown_queue_cell(row.queue);
                                    let role = role_bucket(row.role.as_deref().unwrap_or(""));
                                    let record = tally.record();
                                    let kd = kd_text(row.avg_elims, row.avg_deaths);
                                    let damage = per_game_text(row.avg_damage);
                                    let healing = per_game_text(row.avg_healing);
                                    let key = breakdown_row_key(row);
                                    rsx! {
                                        tr { key: "{key}",
                                            th { scope: "row", "{queue}" }
                                            td { "{role}" }
                                            td { "{record}" }
                                            {rate_cell(tally, &rate, rate_class)}
                                            td { class: "num", "{kd}" }
                                            td { class: "num", "{damage}" }
                                            td { class: "num", "{healing}" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// History queue chip click: remember the bucket and start the filtered
/// list again at the first page. The cursor belongs to the previous filter.
pub(super) fn select_history_queue(
    mut queue_filter: Signal<Option<StatsQueueQuery>>,
    page_cursor: Signal<Option<String>>,
    cursor_history: Signal<Vec<Option<String>>>,
    queue: Option<StatsQueueQuery>,
) {
    queue_filter.set(queue);
    reset_page(page_cursor, cursor_history);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(
        queue: BreakdownQueue,
        role: &str,
        record: (u32, u32, u32, u32),
        avgs: (f64, f64, f64, f64),
    ) -> BreakdownStats {
        let (matches, wins, losses, draws) = record;
        let (avg_elims, avg_deaths, avg_damage, avg_healing) = avgs;
        BreakdownStats {
            queue: Some(queue),
            role: Some(role.to_string()),
            matches,
            wins,
            losses,
            draws,
            avg_elims,
            avg_deaths,
            avg_damage,
            avg_healing,
        }
    }

    fn sample_rows() -> Vec<BreakdownStats> {
        vec![
            row(
                BreakdownQueue::None,
                "Support",
                (20, 10, 10, 0),
                (8.0, 4.0, 100.0, 4000.0),
            ),
            row(
                BreakdownQueue::Role6v6,
                "Damage",
                (4, 2, 2, 0),
                (12.0, 4.0, 9000.0, 200.0),
            ),
            row(
                BreakdownQueue::Role5v5,
                "Tank",
                (9, 5, 3, 1),
                (10.0, 4.0, 3000.0, 500.0),
            ),
            row(
                BreakdownQueue::Role5v5,
                "Damage",
                (12, 6, 3, 1),
                (10.0, 4.0, 8000.0, 100.0),
            ),
        ]
    }

    #[test]
    fn queue_labels_keep_5v5_and_6v6_apart_and_name_the_gaps() {
        assert_eq!(queue_label(BreakdownQueue::Role5v5), "Role Queue 5v5");
        assert_eq!(queue_label(BreakdownQueue::Open5v5), "Open Queue 5v5");
        assert_eq!(queue_label(BreakdownQueue::Role6v6), "Role Queue 6v6");
        assert_eq!(queue_label(BreakdownQueue::Open6v6), "Open Queue 6v6");
        assert_eq!(queue_label(BreakdownQueue::Unknown), "Queue not read");
        assert_eq!(
            queue_label(BreakdownQueue::None),
            "Not Competitive or older upload"
        );
        assert_eq!(
            queue_label(BreakdownQueue::QuickPlayRole5v5),
            "Quick Play Role Queue 5v5"
        );
        assert_eq!(
            queue_label(BreakdownQueue::QuickPlayOpen5v5),
            "Quick Play Open Queue 5v5"
        );
        assert_eq!(
            queue_label(BreakdownQueue::QuickPlayRole6v6),
            "Quick Play Role Queue 6v6"
        );
        assert_eq!(
            queue_label(BreakdownQueue::QuickPlayOpen6v6),
            "Quick Play Open Queue 6v6"
        );
        assert_eq!(queue_label(BreakdownQueue::QuickPlay), "Quick Play");
        assert_eq!(
            queue_label(BreakdownQueue::StadiumComp),
            "Stadium Competitive"
        );
        assert_eq!(queue_label(BreakdownQueue::StadiumQp), "Stadium Quick Play");
        assert_eq!(queue_label(BreakdownQueue::Stadium), "Stadium");
        assert_eq!(
            queue_note(BreakdownQueue::Unknown),
            Some(QUEUE_UNKNOWN_NOTE)
        );
        assert_eq!(queue_note(BreakdownQueue::None), Some(QUEUE_NONE_NOTE));
        assert_eq!(queue_note(BreakdownQueue::Role5v5), None);
        assert!(
            !QUEUE_NONE_NOTE.to_lowercase().contains("quick play"),
            "{QUEUE_NONE_NOTE}"
        );
        assert!(
            QUEUE_NONE_NOTE.contains("no rank field")
                || QUEUE_NONE_NOTE.contains("confident queue title"),
            "{QUEUE_NONE_NOTE}"
        );
        assert!(
            QUEUE_UNKNOWN_NOTE.contains("title")
                && QUEUE_UNKNOWN_NOTE.contains("team size")
                && QUEUE_UNKNOWN_NOTE.contains("role line"),
            "{QUEUE_UNKNOWN_NOTE}"
        );
        assert_eq!(breakdown_queue_cell(None), "-");
        assert_eq!(
            breakdown_queue_cell(Some(BreakdownQueue::Unknown)),
            "Queue not read"
        );
        assert_ne!(
            queue_label(BreakdownQueue::Role5v5),
            queue_label(BreakdownQueue::Role6v6)
        );
        for text in [
            QUEUE_UNKNOWN_NOTE,
            QUEUE_NONE_NOTE,
            HISTORY_FILTER_NOTE,
            LOADING_STATUS,
        ] {
            assert!(
                !text.contains('\u{2014}') && !text.contains('\u{2013}'),
                "{text}"
            );
            assert!(!text.to_lowercase().contains("streamer"), "{text}");
        }
    }

    #[test]
    fn rank_queue_maps_onto_the_same_labels() {
        assert_eq!(
            queue_label(breakdown_queue_from_rank(Some(RankQueue::Role6v6))),
            "Role Queue 6v6"
        );
        assert_eq!(
            queue_label(breakdown_queue_from_rank(Some(RankQueue::Unknown))),
            "Queue not read"
        );
        assert_eq!(
            queue_label(breakdown_queue_from_rank(None)),
            "Not Competitive or older upload"
        );
    }

    #[test]
    fn groups_under_ten_decided_games_use_the_role_record_line() {
        let nine = Tally::new(9, 5, 3, 1);
        assert_eq!(nine.decided(), 9);
        assert_eq!(breakdown_rate_text(nine), "Too few games, 5W-3L-1D");
        assert!(wr_text_class(nine).contains("muted"));

        let twelve_with_nine_decided = Tally::new(12, 5, 3, 1);
        assert_eq!(twelve_with_nine_decided.decided(), 9);
        assert_eq!(
            breakdown_rate_text(twelve_with_nine_decided),
            "Too few games, 5W-3L-1D"
        );

        let ten = Tally::new(10, 6, 3, 1);
        assert_eq!(ten.decided(), 10);
        assert_eq!(breakdown_rate_text(ten), "60.0%");
        assert!(!wr_text_class(ten).contains("muted"));
        assert_eq!(ten.record(), "6W-3L-1D");
    }

    #[test]
    fn rows_keep_the_server_average_instead_of_rebuilding_one() {
        let rows = sample_rows();
        let visible = visible_breakdown_rows(&rows, None, ALL);
        assert_eq!(visible.len(), 4);
        let damage: Vec<String> = visible
            .iter()
            .map(|row| per_game_text(row.avg_damage))
            .collect();
        assert_eq!(damage, ["100", "9000", "3000", "8000"]);
        let forbidden = (100.0 * 20.0 + 9000.0 * 4.0 + 3000.0 * 9.0 + 8000.0 * 12.0)
            / f64::from(20 + 4 + 9 + 12);
        assert!(
            visible
                .iter()
                .all(|row| (row.avg_damage - forbidden).abs() > 1.0),
            "a folded mean would not equal any server row: {forbidden}"
        );
        let tank = visible_breakdown_rows(
            &rows,
            Some(StatsQueueQuery::Bucket(BreakdownQueue::Role5v5)),
            "Tank",
        );
        assert_eq!(tank.len(), 1);
        let competitive = visible_breakdown_rows(&rows, Some(StatsQueueQuery::Competitive), ALL);
        assert!(
            competitive.iter().all(|row| matches!(
                row.queue,
                Some(
                    BreakdownQueue::Role5v5
                        | BreakdownQueue::Open5v5
                        | BreakdownQueue::Role6v6
                        | BreakdownQueue::Open6v6
                )
            )),
            "{competitive:?}"
        );
        assert_eq!(per_game_text(tank[0].avg_damage), "3000");
        assert_eq!(kd_text(tank[0].avg_elims, tank[0].avg_deaths), "2.50");
        assert_eq!(kd_text(4.0, 0.0), "-");
    }

    #[test]
    fn role_chips_always_list_the_three_roles_and_unknown_only_when_present() {
        let labels = |rows: &[BreakdownStats]| -> Vec<String> {
            role_chips(rows)
                .into_iter()
                .map(|chip| chip.label)
                .collect()
        };
        assert_eq!(labels(&sample_rows()), ["All", "Tank", "Damage", "Support"]);
        assert_eq!(
            labels(&[row(
                BreakdownQueue::Role5v5,
                "Tank",
                (1, 1, 0, 0),
                (1.0, 1.0, 1.0, 1.0)
            )]),
            ["All", "Tank", "Damage", "Support"]
        );
        let with_unknown = labels(&[row(
            BreakdownQueue::Open5v5,
            "",
            (2, 1, 1, 0),
            (1.0, 1.0, 1.0, 1.0),
        )]);
        assert_eq!(
            with_unknown,
            ["All", "Tank", "Damage", "Support", "Unknown"]
        );
        assert_eq!(role_bucket(""), "Unknown");
        assert_eq!(role_bucket("flex"), "Unknown");
        assert_eq!(breakdown_role_chip_id("Unknown"), "breakdown-role-unknown");
        assert_eq!(
            breakdown_queue_chip_id(Some(BreakdownQueue::Role5v5)),
            "breakdown-queue-role_5v5"
        );
        assert_eq!(breakdown_queue_chip_id(None), "breakdown-queue-all");
    }

    #[test]
    fn queue_chips_follow_the_season_buckets_in_a_fixed_order() {
        let rows = sample_rows();
        let chips = queue_chips(&rows, None);
        assert_eq!(
            chips,
            vec![
                BreakdownQueue::Role5v5,
                BreakdownQueue::Role6v6,
                BreakdownQueue::None,
            ]
        );
        assert!(!chips.contains(&BreakdownQueue::Open6v6));
        let kept = queue_chips(&rows, Some(BreakdownQueue::Open6v6));
        assert_eq!(
            kept,
            vec![
                BreakdownQueue::Role5v5,
                BreakdownQueue::Role6v6,
                BreakdownQueue::Open6v6,
                BreakdownQueue::None,
            ]
        );
    }

    #[test]
    fn history_note_and_empty_line_name_which_filter_applies() {
        assert_eq!(
            HISTORY_FILTER_NOTE,
            "Queue applies to the whole season. Outcome, Role and Mode apply to the games loaded on this page."
        );
        assert_eq!(
            history_empty_line(true),
            "No games on this page match these filters."
        );
        assert_eq!(
            history_empty_line(false),
            "No games in this queue this season."
        );
        assert!(page_local_filter_active("win", ALL, ALL));
        assert!(page_local_filter_active(ALL, "Tank", ALL));
        assert!(page_local_filter_active(ALL, ALL, "Escort"));
        assert!(!page_local_filter_active(ALL, ALL, ALL));
        assert_eq!(
            my_matches_path(None, None),
            "/api/stats/me/matches?limit=25"
        );
        assert_eq!(
            my_matches_path(
                Some("abc"),
                Some(StatsQueueQuery::Bucket(BreakdownQueue::Role5v5))
            ),
            "/api/stats/me/matches?limit=25&cursor=abc&queue=role_5v5"
        );
        assert_eq!(
            my_matches_path(None, Some(StatsQueueQuery::Bucket(BreakdownQueue::None))),
            "/api/stats/me/matches?limit=25&queue=none"
        );
        assert_eq!(
            my_matches_path(None, Some(StatsQueueQuery::Competitive)),
            "/api/stats/me/matches?limit=25&queue=competitive"
        );
        assert_eq!(
            my_breakdown_path(),
            "/api/stats/me/breakdown?group_by=queue,role"
        );
        assert!(!my_breakdown_path().contains("queue="));
        assert_eq!(
            breakdown_status(true, false, 0, 0, false, None),
            "Loading queue and role breakdown"
        );
        assert_eq!(breakdown_status(false, true, 0, 0, false, None), "");
        assert_eq!(
            breakdown_status(false, false, 0, 0, false, None),
            "No games logged yet."
        );
        assert_eq!(
            breakdown_status(false, false, 0, 0, false, Some("current")),
            "No games in this season."
        );
        assert_eq!(
            breakdown_status(false, false, 0, 0, false, Some("s4")),
            "No games in the season you picked."
        );
        assert_eq!(empty_breakdown_line(None), "No games logged yet.");
        assert!(!empty_breakdown_line(None).contains("season"));
        assert_eq!(breakdown_status(false, false, 3, 3, false, None), "");
        assert_eq!(
            breakdown_competitive_chip_id(),
            "breakdown-queue-competitive"
        );
        assert_eq!(history_competitive_chip_id(), "history-queue-competitive");
    }

    fn resource_of<T: Clone + 'static>(value: Option<T>) -> ApiResource<T> {
        let refresh = use_signal(|| 0u64);
        let error = use_signal(|| None::<String>);
        let failed = use_signal(|| false);
        let truncated = use_signal(|| false);
        let shown = use_signal(|| 0usize);
        let page_budget = use_signal(|| 1usize);
        let data = use_resource(move || {
            let value = value.clone();
            async move { value }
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

    fn pump(dom: &mut VirtualDom) {
        for _ in 0..8 {
            dom.render_immediate(&mut dioxus::dioxus_core::NoOpMutations);
        }
    }

    fn render(view: fn() -> Element) -> String {
        let mut dom = VirtualDom::new(view);
        dom.rebuild_in_place();
        pump(&mut dom);
        dioxus_ssr::render(&dom)
    }

    #[test]
    fn section_renders_a_table_chips_and_the_sample_floor() {
        fn view() -> Element {
            queue_role_section(
                resource_of(Some(sample_rows())),
                use_signal(|| None),
                use_signal(|| ALL.to_string()),
                use_signal(|| None),
                use_signal(|| vec![None]),
                None,
            )
        }
        let html = render(view);
        assert!(html.contains(">By queue and role</h2>"), "{html}");
        assert!(html.contains("id=\"breakdown-queue-all\""), "{html}");
        assert!(
            html.contains("id=\"breakdown-queue-competitive\""),
            "{html}"
        );
        assert!(html.contains("id=\"breakdown-queue-role_5v5\""), "{html}");
        assert!(html.contains("id=\"breakdown-queue-role_6v6\""), "{html}");
        assert!(html.contains("id=\"breakdown-queue-none\""), "{html}");
        assert!(!html.contains("id=\"breakdown-queue-open_6v6\""), "{html}");
        assert!(html.contains("id=\"breakdown-role-all\""), "{html}");
        assert!(html.contains("id=\"breakdown-role-tank\""), "{html}");
        assert!(html.contains("id=\"breakdown-role-damage\""), "{html}");
        assert!(html.contains("id=\"breakdown-role-support\""), "{html}");
        assert!(!html.contains("id=\"breakdown-role-unknown\""), "{html}");
        let role_5v5 = html.find("breakdown-queue-role_5v5").unwrap();
        let role_6v6 = html.find("breakdown-queue-role_6v6").unwrap();
        let none = html.find("breakdown-queue-none").unwrap();
        assert!(role_5v5 < role_6v6 && role_6v6 < none, "{html}");
        assert!(html.contains("Too few games, 5W-3L-1D"), "{html}");
        assert!(html.contains("stats-wr muted"), "{html}");
        assert!(html.contains("50.0%"), "{html}");
        assert!(html.contains("5W-3L-1D"), "{html}");
        assert!(html.contains("6W-3L-1D"), "{html}");
        assert!(html.contains("2.50"), "{html}");
        assert!(html.contains(">8000<"), "{html}");
        assert!(
            html.contains("Scroll sideways to see every column."),
            "{html}"
        );
        assert!(html.contains("role=\"region\""), "{html}");
        assert!(html.contains("tabindex=\"0\""), "{html}");
        assert!(html.contains("<table"), "{html}");
        assert!(html.contains(QUEUE_NONE_NOTE), "{html}");
        assert!(!html.contains("breakdown-clear-filters"), "{html}");
        assert!(
            html.contains("<p class=\"visually-hidden\" role=\"status\"></p>"),
            "{html}"
        );
        assert!(!html.contains('\u{2014}'), "{html}");
        let rate = html.find("stats-rate-fill").expect("neutral bar");
        let cell = &html[rate.saturating_sub(200)..rate + 80];
        assert!(!cell.contains("color:"), "{cell}");
    }

    #[test]
    fn unknown_role_chip_and_clear_filters_show_only_when_needed() {
        fn with_unknown() -> Element {
            queue_role_section(
                resource_of(Some(vec![row(
                    BreakdownQueue::Open5v5,
                    "",
                    (2, 1, 1, 0),
                    (1.0, 1.0, 10.0, 20.0),
                )])),
                use_signal(|| None),
                use_signal(|| ALL.to_string()),
                use_signal(|| None),
                use_signal(|| vec![None]),
                None,
            )
        }
        let html = render(with_unknown);
        assert!(html.contains("id=\"breakdown-role-unknown\""), "{html}");
        assert!(html.contains(">Unknown<"), "{html}");
        assert!(html.contains("Open Queue 5v5"), "{html}");
        assert!(!html.contains("Queue not read"), "{html}");

        fn filtered_away() -> Element {
            queue_role_section(
                resource_of(Some(sample_rows())),
                use_signal(|| Some(StatsQueueQuery::Bucket(BreakdownQueue::Open6v6))),
                use_signal(|| "Tank".to_string()),
                use_signal(|| None),
                use_signal(|| vec![None]),
                None,
            )
        }
        let html = render(filtered_away);
        assert!(html.contains("id=\"breakdown-clear-filters\""), "{html}");
        assert!(html.contains(EMPTY_FILTER), "{html}");
        assert!(html.contains("id=\"breakdown-queue-open_6v6\""), "{html}");
        assert!(
            html.contains("focus_element_by_id_soon") || html.contains("breakdown-queue-all"),
            "{html}"
        );
        let src = include_str!("breakdown.rs");
        let body = &src[..src.find("#[cfg(test)]").unwrap()];
        let clear = body.find("\"Clear filters\"").unwrap();
        let handler = &body[body[..clear].rfind("onclick:").unwrap()..clear];
        assert!(
            handler.contains("focus_element_by_id_soon(breakdown_queue_chip_id(None))"),
            "{handler}"
        );
        assert!(
            handler.contains("select_history_queue(") && handler.contains("None"),
            "{handler}"
        );
        assert!(
            handler.contains("role_filter.set(ALL.to_string())"),
            "{handler}"
        );
        assert!(!handler.contains("hist_"), "{handler}");
    }

    #[test]
    fn loading_error_and_empty_season_keep_one_status_line() {
        fn loading() -> Element {
            queue_role_section(
                resource_of(None::<Vec<BreakdownStats>>),
                use_signal(|| None),
                use_signal(|| ALL.to_string()),
                use_signal(|| None),
                use_signal(|| vec![None]),
                None,
            )
        }
        let html = render(loading);
        assert_eq!(html.matches("role=\"status\"").count(), 1, "{html}");
        assert!(
            html.contains("role=\"status\">Loading queue and role breakdown</p>"),
            "{html}"
        );
        assert!(html.contains("ui-skel"), "{html}");
        assert!(!html.contains("Loading your overview"), "{html}");

        fn empty() -> Element {
            queue_role_section(
                resource_of(Some(Vec::new())),
                use_signal(|| None),
                use_signal(|| ALL.to_string()),
                use_signal(|| None),
                use_signal(|| vec![None]),
                None,
            )
        }
        let html = render(empty);
        assert!(html.contains(empty_breakdown_line(None)), "{html}");
        assert!(!html.contains("season"), "{html}");
        assert!(html.contains("stats-state is-empty"), "{html}");
        assert!(!html.contains("<table"), "{html}");

        fn failed() -> Element {
            let error = use_signal(|| Some("HTTP error 500: Internal error".to_string()));
            let breakdown = ApiResource {
                error,
                ..resource_of(None::<Vec<BreakdownStats>>)
            };
            queue_role_section(
                breakdown,
                use_signal(|| None),
                use_signal(|| ALL.to_string()),
                use_signal(|| None),
                use_signal(|| vec![None]),
                None,
            )
        }
        let html = render(failed);
        assert!(html.contains(">Retry</button>"), "{html}");
        assert!(html.contains("role=\"alert\""), "{html}");
        assert!(
            html.contains("<p class=\"visually-hidden\" role=\"status\"></p>"),
            "{html}"
        );

        fn refused() -> Element {
            let error = use_signal(|| Some("HTTP error 403: Forbidden".to_string()));
            let breakdown = ApiResource {
                error,
                ..resource_of(None::<Vec<BreakdownStats>>)
            };
            queue_role_section(
                breakdown,
                use_signal(|| None),
                use_signal(|| ALL.to_string()),
                use_signal(|| None),
                use_signal(|| vec![None]),
                None,
            )
        }
        let html = render(refused);
        assert!(
            html.contains("role=\"status\">Couldn&#39;t load queue and role breakdown"),
            "a 403 must be announced on the status line: {html}"
        );
        assert!(!html.contains(">Retry</button>"), "{html}");
    }

    #[test]
    fn competitive_chip_is_pressed_and_clear_filters_returns_to_all() {
        fn competitive() -> Element {
            queue_role_section(
                resource_of(Some(sample_rows())),
                use_signal(|| Some(StatsQueueQuery::Competitive)),
                use_signal(|| ALL.to_string()),
                use_signal(|| None),
                use_signal(|| vec![None]),
                None,
            )
        }
        let html = render(competitive);
        assert!(
            html.contains("id=\"breakdown-queue-competitive\""),
            "{html}"
        );
        let competitive_at = html.find("id=\"breakdown-queue-competitive\"").unwrap();
        let competitive_tag = &html[html[..competitive_at].rfind('<').unwrap()
            ..=competitive_at + html[competitive_at..].find('>').unwrap()];
        assert!(
            competitive_tag.contains("aria-pressed=\"true\""),
            "{competitive_tag}"
        );
        let all_at = html.find("id=\"breakdown-queue-all\"").unwrap();
        let all_tag =
            &html[html[..all_at].rfind('<').unwrap()..=all_at + html[all_at..].find('>').unwrap()];
        assert!(all_tag.contains("aria-pressed=\"false\""), "{all_tag}");

        fn missing_queue() -> Element {
            queue_role_section(
                resource_of(Some(vec![BreakdownStats {
                    queue: None,
                    role: Some("Tank".into()),
                    matches: 2,
                    wins: 1,
                    losses: 1,
                    draws: 0,
                    avg_elims: 1.0,
                    avg_deaths: 1.0,
                    avg_damage: 10.0,
                    avg_healing: 20.0,
                }])),
                use_signal(|| None),
                use_signal(|| ALL.to_string()),
                use_signal(|| None),
                use_signal(|| vec![None]),
                None,
            )
        }
        let html = render(missing_queue);
        assert!(html.contains(">-</th>") || html.contains(">-</"), "{html}");
        assert!(!html.contains("Queue not read"), "{html}");
    }
}
