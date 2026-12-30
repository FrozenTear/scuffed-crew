//! Account selector and owner account management for issue 1333.
//!
//! Default stats reads omit `?account=`, which the API treats as main plus
//! untagged games. "All accounts" sends `?account=all`. A specific account
//! sends that id. Crew lists only visible accounts. The owner list includes
//! hidden accounts and aliases.

use dioxus::prelude::*;
use serde::Serialize;

use scuffed_types::{OwAccountCrew, OwAccountOwner, PersonalMatchAccount};

use crate::components::ui::inline_confirm::InlineConfirm;
use crate::components::ui::{Label, btn_class};
use crate::util::encode_query;

/// Select value and `?account=` wire for every visible account together.
pub(crate) const ALL_ACCOUNTS: &str = "all";
/// Visible label for [`ALL_ACCOUNTS`].
pub(crate) const ALL_ACCOUNTS_LABEL: &str = "All accounts";
/// Server 404 reason when `?account=` names an unknown or hidden id.
pub(crate) const ACCOUNT_NOT_FOUND: &str = "Account not found";
/// Owner copy: hiding changes what other members see.
pub(crate) const HIDE_HELP: &str = "Hiding an account keeps its games off crew profiles, leaderboards and other members' views. You still see it here.";
/// Merge cannot be undone.
pub(crate) const MERGE_HELP: &str = "Merge cannot be undone. Games move to the account you keep, and the old name stays as an alias.";

const ACCOUNT_SELECT_CLASS: &str = "season-select account-select";

/// Which account slice a stats request asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AccountChoice {
    /// Omit `?account=`. The API default is main plus untagged games.
    Default,
    /// `?account=all`.
    All,
    /// `?account=<id>`.
    Id(String),
}

impl AccountChoice {
    /// Query value, or `None` when the param is omitted.
    pub(crate) fn wire(&self) -> Option<&str> {
        match self {
            Self::Default => None,
            Self::All => Some(ALL_ACCOUNTS),
            Self::Id(id) => Some(id.as_str()),
        }
    }

    /// Stamp used to tell a held summary from the current filter.
    pub(crate) fn stamp(&self) -> String {
        self.wire().unwrap_or("").to_string()
    }
}

/// Append `account=` when the choice is not the API default.
pub(crate) fn with_account(path: &str, choice: &AccountChoice) -> String {
    if path.is_empty() {
        return String::new();
    }
    match choice.wire() {
        None => path.to_string(),
        Some(wire) => {
            let sep = if path.contains('?') { '&' } else { '?' };
            format!("{path}{sep}account={}", encode_query(wire))
        }
    }
}

/// Season, queue and account on one stats path. Empty stays empty.
pub(crate) fn with_account_and_queue(
    path: &str,
    queue: Option<scuffed_types::StatsQueueQuery>,
    choice: &AccountChoice,
) -> String {
    with_account(&super::queue_filter::with_queue(path, queue), choice)
}

/// Owner list path.
pub(crate) fn owner_accounts_path() -> &'static str {
    "/api/stats/me/accounts"
}

/// Crew list path. Visible accounts only.
pub(crate) fn crew_accounts_path(member_id: &str) -> String {
    format!("/api/stats/member/{}/accounts", encode_query(member_id))
}

/// PATCH path for main or hide.
pub(crate) fn owner_account_path(id: &str) -> String {
    format!("/api/stats/me/accounts/{}", encode_query(id))
}

/// POST path that merges `{id}` into another account.
pub(crate) fn owner_merge_path(id: &str) -> String {
    format!("/api/stats/me/accounts/{}/merge", encode_query(id))
}

/// Combined crew reads that are not a per-account view send `all`.
pub(crate) fn combined_account() -> AccountChoice {
    AccountChoice::All
}

/// Hide the selector when the loaded list has 0 or 1 account.
pub(crate) fn show_selector(account_count: usize) -> bool {
    account_count >= 2
}

/// Owner default is main. Hidden accounts stay in the owner list.
pub(crate) fn owner_default_choice() -> AccountChoice {
    AccountChoice::Default
}

/// Crew default. When main is hidden, omitted `?account=` is empty, so the
/// first visible account is requested by id. That does not name a hidden
/// account.
pub(crate) fn crew_default_choice(accounts: &[OwAccountCrew]) -> AccountChoice {
    if accounts.is_empty() || accounts.iter().any(|account| account.is_main) {
        AccountChoice::Default
    } else {
        AccountChoice::Id(accounts[0].id.clone())
    }
}

/// Drop a selected id the loaded list no longer has.
pub(crate) fn resolve_choice(
    choice: &AccountChoice,
    ids: &[String],
    fallback: AccountChoice,
) -> AccountChoice {
    match choice {
        AccountChoice::Id(id) if !ids.iter().any(|got| got == id) => fallback,
        other => other.clone(),
    }
}

/// True when a stats 404 is the stale-account answer, not a missing member
/// or season.
pub(crate) fn is_account_not_found(error: &str) -> bool {
    crate::components::is_http_status(error, 404) && error.contains(ACCOUNT_NOT_FOUND)
}

/// History rows name the account only for All accounts with 2+ accounts.
pub(crate) fn show_history_account_name(choice: &AccountChoice, account_count: usize) -> bool {
    matches!(choice, AccountChoice::All) && account_count >= 2
}

/// Subtle name for a tagged history row. Untagged rows stay blank.
pub(crate) fn history_account_name(account: Option<&PersonalMatchAccount>) -> Option<&str> {
    account
        .map(|account| account.name.trim())
        .filter(|name| !name.is_empty())
}

/// `<select>` value for the owner control.
pub(crate) fn owner_select_value(choice: &AccountChoice, accounts: &[OwAccountOwner]) -> String {
    match choice {
        AccountChoice::All => ALL_ACCOUNTS.to_string(),
        AccountChoice::Id(id) => id.clone(),
        AccountChoice::Default => accounts
            .iter()
            .find(|account| account.is_main)
            .map(|account| account.id.clone())
            .unwrap_or_default(),
    }
}

/// Owner `<select>` change. Picking main is the API default.
pub(crate) fn owner_choice_from_select(raw: &str, accounts: &[OwAccountOwner]) -> AccountChoice {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case(ALL_ACCOUNTS) {
        AccountChoice::All
    } else if trimmed.is_empty()
        || accounts
            .iter()
            .any(|account| account.is_main && account.id == trimmed)
    {
        AccountChoice::Default
    } else {
        AccountChoice::Id(trimmed.to_string())
    }
}

/// `<select>` value for the crew control.
pub(crate) fn crew_select_value(choice: &AccountChoice, accounts: &[OwAccountCrew]) -> String {
    match choice {
        AccountChoice::All => ALL_ACCOUNTS.to_string(),
        AccountChoice::Id(id) => id.clone(),
        AccountChoice::Default => accounts
            .iter()
            .find(|account| account.is_main)
            .map(|account| account.id.clone())
            .or_else(|| accounts.first().map(|account| account.id.clone()))
            .unwrap_or_default(),
    }
}

/// Crew `<select>` change. Picking the visible main account is the API default.
pub(crate) fn crew_choice_from_select(raw: &str, accounts: &[OwAccountCrew]) -> AccountChoice {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case(ALL_ACCOUNTS) {
        AccountChoice::All
    } else if accounts
        .iter()
        .any(|account| account.is_main && account.id == trimmed)
    {
        AccountChoice::Default
    } else if trimmed.is_empty() {
        crew_default_choice(accounts)
    } else {
        AccountChoice::Id(trimmed.to_string())
    }
}

/// Owner option label. Hidden is owner-only knowledge.
pub(crate) fn owner_option_label(account: &OwAccountOwner) -> String {
    if account.hidden {
        format!("{} (hidden)", account.name)
    } else {
        account.name.clone()
    }
}

/// Warning when making a hidden account main.
pub(crate) fn make_main_warning(account: &OwAccountOwner) -> Option<String> {
    account.hidden.then(|| {
        format!(
            "{} is hidden. Making it main also hides older untagged games from other members.",
            account.name
        )
    })
}

/// Confirm copy for a merge. Extra hide warning when main moves onto a hidden
/// account.
pub(crate) fn merge_confirm_body(source: &OwAccountOwner, target: &OwAccountOwner) -> String {
    let mut body = format!("Merge {} into {}? {MERGE_HELP}", source.name, target.name);
    if source.is_main && target.hidden {
        body.push_str(&format!(
            " {} is hidden, so it becomes main and older untagged games will be hidden from other members.",
            target.name
        ));
    }
    body
}

/// PATCH body that makes this account main.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct PatchMain {
    pub is_main: bool,
}

/// PATCH body that hides or shows this account.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct PatchHidden {
    pub hidden: bool,
}

/// POST body that merges into another account.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct MergeBody {
    pub into: String,
}

/// Account `<select>` matching Season and Queue.
#[component]
pub(crate) fn AccountSelect(
    id: String,
    name: String,
    value: String,
    options: Vec<(String, String)>,
    onchange: EventHandler<String>,
) -> Element {
    let label_for = id.clone();
    rsx! {
        div { class: ACCOUNT_SELECT_CLASS,
            Label { for_id: label_for, "Account" }
            select {
                class: "ui-field",
                id: "{id}",
                name: "{name}",
                value: "{value}",
                onchange: move |event| onchange.call(event.value()),
                for (option_value, label) in options {
                    option {
                        key: "{option_value}",
                        value: "{option_value}",
                        selected: value == option_value,
                        "{label}"
                    }
                }
            }
        }
    }
}

/// Owner options: each account in server order, then All accounts.
pub(crate) fn owner_select_options(accounts: &[OwAccountOwner]) -> Vec<(String, String)> {
    let mut options: Vec<(String, String)> = accounts
        .iter()
        .map(|account| (account.id.clone(), owner_option_label(account)))
        .collect();
    options.push((ALL_ACCOUNTS.to_string(), ALL_ACCOUNTS_LABEL.to_string()));
    options
}

/// Crew options: each visible account in server order, then All accounts.
pub(crate) fn crew_select_options(accounts: &[OwAccountCrew]) -> Vec<(String, String)> {
    let mut options: Vec<(String, String)> = accounts
        .iter()
        .map(|account| (account.id.clone(), account.name.clone()))
        .collect();
    options.push((ALL_ACCOUNTS.to_string(), ALL_ACCOUNTS_LABEL.to_string()));
    options
}

/// Always-rendered polite status. Only the text changes.
#[component]
pub(crate) fn AccountStatus(id: String, text: String) -> Element {
    rsx! {
        p { id: "{id}", class: "stats-view-note", role: "status", "{text}" }
    }
}

/// Owner account row for the management panel. Shared owner types are not
/// PartialEq, so the Site copies the fields it shows.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct OwnerAccountView {
    pub id: String,
    pub name: String,
    pub aliases: Vec<String>,
    pub is_main: bool,
    pub hidden: bool,
    pub matches: u32,
    pub untagged_matches: Option<u32>,
}

impl From<&OwAccountOwner> for OwnerAccountView {
    fn from(account: &OwAccountOwner) -> Self {
        Self {
            id: account.id.clone(),
            name: account.name.clone(),
            aliases: account.aliases.clone(),
            is_main: account.is_main,
            hidden: account.hidden,
            matches: account.matches,
            untagged_matches: account.untagged_matches,
        }
    }
}

impl OwnerAccountView {
    fn as_owner(&self) -> OwAccountOwner {
        OwAccountOwner {
            id: self.id.clone(),
            name: self.name.clone(),
            aliases: self.aliases.clone(),
            is_main: self.is_main,
            hidden: self.hidden,
            matches: self.matches,
            untagged_matches: self.untagged_matches,
            last_played_at: None,
        }
    }
}

/// Owner management: main, hide, merge. Aliases stay on this owner view.
#[component]
pub(crate) fn OwnerAccountsPanel(
    accounts: Vec<OwnerAccountView>,
    busy: bool,
    status: String,
    on_make_main: EventHandler<String>,
    on_set_hidden: EventHandler<(String, bool)>,
    on_merge: EventHandler<(String, String)>,
) -> Element {
    let mut confirming_main: Signal<Option<String>> = use_signal(|| None);
    let mut confirming_merge: Signal<Option<(String, String)>> = use_signal(|| None);
    let mut merge_pick: Signal<Option<(String, String)>> = use_signal(|| None);

    if accounts.is_empty() {
        return rsx! {
            AccountStatus { id: "stats-accounts-status".to_string(), text: status }
        };
    }

    rsx! {
        section { class: "stats-accounts",
            h2 { class: "stats-accounts-title", "Overwatch accounts" }
            p { class: "stats-view-note", "{HIDE_HELP}" }
            AccountStatus { id: "stats-accounts-status".to_string(), text: status }
            ul { class: "stats-accounts-list",
                for account in accounts.iter() {
                    {
                        let account_id = account.id.clone();
                        let hide_id = format!("stats-account-{}-hide", account.id);
                        let merge_select_id = format!("stats-account-{}-into", account.id);
                        let aliases = account.aliases.clone();
                        let others: Vec<OwnerAccountView> = accounts
                            .iter()
                            .filter(|other| other.id != account.id)
                            .cloned()
                            .collect();
                        let warning = make_main_warning(&account.as_owner());
                        let confirming_this_main = confirming_main().as_deref() == Some(account.id.as_str());
                        let confirming_this_merge = confirming_merge()
                            .as_ref()
                            .is_some_and(|(source, _)| source == &account.id);
                        let merge_value = merge_pick()
                            .as_ref()
                            .filter(|(source, _)| source == &account.id)
                            .map(|(_, into)| into.clone())
                            .unwrap_or_default();
                        let main_confirm_id = format!("stats-account-{}-main-confirm", account.id);
                        let merge_confirm_id = format!("stats-account-{}-merge-confirm", account.id);
                        rsx! {
                            li { key: "{account.id}", class: "stats-account-row",
                                div { class: "stats-account-head",
                                    span { class: "stats-account-name", "{account.name}" }
                                    if account.is_main {
                                        span { class: "ui-pill ui-pill--neutral", "Main" }
                                    }
                                    if account.hidden {
                                        span { class: "ui-pill ui-pill--neutral", "Hidden" }
                                    }
                                }
                                if !aliases.is_empty() {
                                    p { class: "stats-view-note", "Also known as {aliases.join(\", \")}" }
                                }
                                p { class: "stats-view-note",
                                    "{account.matches} tagged games"
                                    if let Some(untagged) = account.untagged_matches {
                                        " · {untagged} older untagged games count toward main"
                                    }
                                }
                                div { class: "stats-account-actions",
                                    if !account.is_main {
                                        if confirming_this_main {
                                            InlineConfirm {
                                                id: main_confirm_id.clone(),
                                                title: format!("Make {} main?", account.name),
                                                body: warning.clone(),
                                                confirm_label: "Make main".to_string(),
                                                busy,
                                                on_confirm: {
                                                    let account_id = account_id.clone();
                                                    move |_| {
                                                        confirming_main.set(None);
                                                        on_make_main.call(account_id.clone());
                                                    }
                                                },
                                                on_cancel: move |_| confirming_main.set(None),
                                            }
                                        } else {
                                            button {
                                                r#type: "button",
                                                id: "{main_confirm_id}-trigger",
                                                class: btn_class(false),
                                                disabled: busy,
                                                onclick: {
                                                    let account_id = account_id.clone();
                                                    let needs_confirm = warning.is_some();
                                                    move |_| {
                                                        if needs_confirm {
                                                            confirming_main.set(Some(account_id.clone()));
                                                        } else {
                                                            on_make_main.call(account_id.clone());
                                                        }
                                                    }
                                                },
                                                "Make main"
                                            }
                                        }
                                    }
                                    button {
                                        r#type: "button",
                                        id: "{hide_id}",
                                        class: btn_class(false),
                                        disabled: busy,
                                        onclick: {
                                            let account_id = account_id.clone();
                                            let hidden = account.hidden;
                                            move |_| on_set_hidden.call((account_id.clone(), !hidden))
                                        },
                                        if account.hidden { "Show to others" } else { "Hide from others" }
                                    }
                                }
                                if !others.is_empty() {
                                    div { class: "stats-account-merge",
                                        Label { for_id: merge_select_id.clone(), "Merge into" }
                                        select {
                                            class: "ui-field",
                                            id: "{merge_select_id}",
                                            name: "{merge_select_id}",
                                            value: "{merge_value}",
                                            onchange: {
                                                let account_id = account_id.clone();
                                                move |event: Event<FormData>| {
                                                    merge_pick.set(Some((
                                                        account_id.clone(),
                                                        event.value(),
                                                    )));
                                                }
                                            },
                                            option { value: "", "Choose an account" }
                                            for other in others.iter() {
                                                option {
                                                    key: "{other.id}",
                                                    value: "{other.id}",
                                                    "{other.name}"
                                                }
                                            }
                                        }
                                        if confirming_this_merge {
                                            {
                                                let pair = confirming_merge().clone();
                                                let body = pair.as_ref().and_then(|(source_id, into_id)| {
                                                    let source = accounts.iter().find(|row| row.id == *source_id)?;
                                                    let target = accounts.iter().find(|row| row.id == *into_id)?;
                                                    Some(merge_confirm_body(&source.as_owner(), &target.as_owner()))
                                                });
                                                rsx! {
                                                    InlineConfirm {
                                                        id: merge_confirm_id.clone(),
                                                        title: format!("Merge {}?", account.name),
                                                        body,
                                                        confirm_label: "Merge".to_string(),
                                                        busy,
                                                        on_confirm: {
                                                            move |_| {
                                                                if let Some((source, into)) = confirming_merge() {
                                                                    confirming_merge.set(None);
                                                                    on_merge.call((source, into));
                                                                }
                                                            }
                                                        },
                                                        on_cancel: move |_| confirming_merge.set(None),
                                                    }
                                                }
                                            }
                                        } else {
                                            button {
                                                r#type: "button",
                                                id: "{merge_confirm_id}-trigger",
                                                class: btn_class(false),
                                                disabled: busy || merge_value.is_empty() || merge_value == account.id,
                                                onclick: {
                                                    let account_id = account_id.clone();
                                                    let merge_value = merge_value.clone();
                                                    move |_| {
                                                        if !merge_value.is_empty() && merge_value != account_id {
                                                            confirming_merge.set(Some((
                                                                account_id.clone(),
                                                                merge_value.clone(),
                                                            )));
                                                        }
                                                    }
                                                },
                                                "Merge"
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
}

/// Styles for the account select and the owner panel. Tokens only.
pub(crate) const ACCOUNTS_CSS: &str = r#"
.account-select { display: flex; flex-direction: column; gap: var(--space-1); }
.stats-accounts { display: flex; flex-direction: column; gap: var(--space-3); min-width: 0; }
.stats-accounts-title { margin: 0; font-size: var(--text-lg); }
.stats-accounts-list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: var(--space-3); }
.stats-account-row { display: flex; flex-direction: column; gap: var(--space-2); padding: var(--space-3); border: 1px solid var(--border); border-radius: var(--radius-control); }
.stats-account-head { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-2); }
.stats-account-name { font-weight: 600; }
.stats-account-actions, .stats-account-merge { display: flex; flex-wrap: wrap; align-items: flex-end; gap: var(--space-2); }
.match-account { color: var(--text-subtle); font-size: var(--text-xs); }
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use scuffed_types::StatsQueueQuery;

    fn owner(id: &str, name: &str, is_main: bool, hidden: bool) -> OwAccountOwner {
        OwAccountOwner {
            id: id.to_string(),
            name: name.to_string(),
            aliases: Vec::new(),
            is_main,
            hidden,
            matches: 3,
            untagged_matches: is_main.then_some(1),
            last_played_at: None,
        }
    }

    fn crew(id: &str, name: &str, is_main: bool) -> OwAccountCrew {
        OwAccountCrew {
            id: id.to_string(),
            name: name.to_string(),
            is_main,
        }
    }

    #[test]
    fn default_omits_account_and_all_or_id_appends_it() {
        assert_eq!(
            with_account("/api/stats/me", &AccountChoice::Default),
            "/api/stats/me"
        );
        assert_eq!(
            with_account("/api/stats/me", &AccountChoice::All),
            "/api/stats/me?account=all"
        );
        assert_eq!(
            with_account(
                "/api/stats/me?season=s4",
                &AccountChoice::Id("acc-1".into())
            ),
            "/api/stats/me?season=s4&account=acc-1"
        );
        assert_eq!(with_account("", &AccountChoice::All), "");
        assert_eq!(
            with_account_and_queue(
                "/api/stats/me",
                Some(StatsQueueQuery::Competitive),
                &AccountChoice::All
            ),
            "/api/stats/me?queue=competitive&account=all"
        );
    }

    #[test]
    fn selector_hides_for_zero_or_one_account() {
        assert!(!show_selector(0));
        assert!(!show_selector(1));
        assert!(show_selector(2));
    }

    #[test]
    fn crew_hidden_main_with_one_visible_account_requests_that_id() {
        let visible = [crew("alt-1", "PlayerAlt", false)];
        assert_eq!(
            crew_default_choice(&visible),
            AccountChoice::Id("alt-1".into())
        );
        assert!(!show_selector(visible.len()));
        assert_eq!(
            with_account("/api/stats/member/m1", &crew_default_choice(&visible)),
            "/api/stats/member/m1?account=alt-1"
        );
        let with_main = [
            crew("main-1", "PlayerOne", true),
            crew("alt-1", "PlayerAlt", false),
        ];
        assert_eq!(crew_default_choice(&with_main), AccountChoice::Default);
        let two_visible_hidden_main = [
            crew("alt-1", "PlayerAlt", false),
            crew("alt-2", "PlayerTwo", false),
        ];
        assert_eq!(
            crew_default_choice(&two_visible_hidden_main),
            AccountChoice::Id("alt-1".into())
        );
        assert!(show_selector(two_visible_hidden_main.len()));
    }

    #[test]
    fn stale_id_falls_back_and_account_404_is_distinct() {
        let ids = vec!["main-1".to_string(), "alt-1".to_string()];
        assert_eq!(
            resolve_choice(
                &AccountChoice::Id("gone".into()),
                &ids,
                AccountChoice::Default
            ),
            AccountChoice::Default
        );
        assert_eq!(
            resolve_choice(&AccountChoice::All, &ids, AccountChoice::Default),
            AccountChoice::All
        );
        assert!(is_account_not_found("HTTP error 404: Account not found"));
        assert!(!is_account_not_found("HTTP error 404: Member not found"));
        assert!(!is_account_not_found("HTTP error 404: Season not found"));
    }

    #[test]
    fn history_name_only_for_all_accounts_with_two_or_more() {
        assert!(!show_history_account_name(&AccountChoice::Default, 2));
        assert!(!show_history_account_name(&AccountChoice::All, 1));
        assert!(show_history_account_name(&AccountChoice::All, 2));
        let tagged = PersonalMatchAccount {
            id: "main-1".into(),
            name: "PlayerOne".into(),
        };
        assert_eq!(history_account_name(Some(&tagged)), Some("PlayerOne"));
        assert_eq!(history_account_name(None), None);
    }

    #[test]
    fn owner_select_lists_real_names_in_server_order_plus_all() {
        let accounts = [
            owner("main-1", "PlayerOne", true, false),
            owner("alt-1", "PlayerAlt", false, true),
        ];
        assert_eq!(
            owner_select_options(&accounts),
            vec![
                ("main-1".into(), "PlayerOne".into()),
                ("alt-1".into(), "PlayerAlt (hidden)".into()),
                ("all".into(), "All accounts".into()),
            ]
        );
        assert_eq!(
            owner_choice_from_select("main-1", &accounts),
            AccountChoice::Default
        );
        assert_eq!(
            owner_choice_from_select("all", &accounts),
            AccountChoice::All
        );
        assert_eq!(
            owner_choice_from_select("alt-1", &accounts),
            AccountChoice::Id("alt-1".into())
        );
        assert_eq!(owner_default_choice(), AccountChoice::Default);
    }

    #[test]
    fn management_copy_covers_hide_main_and_merge() {
        let hidden_alt = owner("alt-1", "PlayerAlt", false, true);
        let hidden_main_target = owner("alt-1", "PlayerAlt", false, true);
        let main = owner("main-1", "PlayerOne", true, false);
        assert!(HIDE_HELP.contains("other members"));
        assert_eq!(
            make_main_warning(&hidden_alt).as_deref(),
            Some(
                "PlayerAlt is hidden. Making it main also hides older untagged games from other members."
            )
        );
        assert_eq!(make_main_warning(&main), None);
        let merge = merge_confirm_body(&main, &hidden_main_target);
        assert!(merge.contains("cannot be undone"), "{merge}");
        assert!(merge.contains("untagged games will be hidden"), "{merge}");
        let plain = merge_confirm_body(&owner("alt-1", "PlayerAlt", false, false), &main);
        assert!(plain.contains("Merge PlayerAlt into PlayerOne?"), "{plain}");
        assert!(!plain.contains("untagged"), "{plain}");
        assert_eq!(
            serde_json::to_value(PatchMain { is_main: true }).unwrap(),
            serde_json::json!({"is_main": true})
        );
        assert_eq!(
            serde_json::to_value(PatchHidden { hidden: true }).unwrap(),
            serde_json::json!({"hidden": true})
        );
        assert_eq!(
            serde_json::to_value(MergeBody {
                into: "main-1".into()
            })
            .unwrap(),
            serde_json::json!({"into": "main-1"})
        );
        assert_eq!(owner_account_path("a/b"), "/api/stats/me/accounts/a%2Fb");
        assert_eq!(
            owner_merge_path("a/b"),
            "/api/stats/me/accounts/a%2Fb/merge"
        );
        assert_eq!(
            crew_accounts_path("m/1"),
            "/api/stats/member/m%2F1/accounts"
        );
        assert_eq!(combined_account(), AccountChoice::All);
    }

    #[test]
    fn aliases_are_owner_fields_only() {
        let mut row = owner("main-1", "PlayerOne", true, false);
        row.aliases = vec!["PlayerOld".into()];
        assert_eq!(row.aliases, ["PlayerOld"]);
        let crew_row = crew("main-1", "PlayerOne", true);
        let raw = serde_json::to_value(&crew_row).unwrap();
        assert!(raw.get("aliases").is_none());
        assert!(raw.get("hidden").is_none());
    }
}
