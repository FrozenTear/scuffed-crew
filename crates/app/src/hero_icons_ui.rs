//! Copy, ids and small rules for the hero icon screens.
//!
//! The server side is `/api/hero-icons` (see `docs/api/hero-icons.md`). Icons
//! are private training data. A member sees and deletes their own. Officers
//! see only a count per member. Admins see the count and can delete.
//!
//! Every element id here is built from a record id plus a field name, so ids
//! stay stable across renders and never come from a global counter.

use chrono::{DateTime, Utc};
use dioxus::prelude::spawn;
use scuffed_api_client::ClientError;
use scuffed_types::api::HERO_ICON_ERR_DISABLED;

/// Give focus back to a button that is being mounted again after the confirm
/// strip closes. The shared strip asks for focus on the next tick, which can
/// run before the trigger is back in the page, so this waits a few frames.
pub fn focus_when_rendered(id: String) {
    spawn(async move {
        #[cfg(feature = "web")]
        {
            gloo_timers::future::TimeoutFuture::new(60).await;
        }
        crate::components::ui::inline_confirm::focus_element_by_id(&id);
    });
}

/// What a member wants done with icons already on the server when they turn
/// sharing off. Keep is the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OptOutChoice {
    #[default]
    Keep,
    Delete,
}

impl OptOutChoice {
    pub fn as_str(self) -> &'static str {
        match self {
            OptOutChoice::Keep => "keep",
            OptOutChoice::Delete => "delete",
        }
    }

    /// Radio value back to a choice. Unknown text is `None`.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "keep" => Some(OptOutChoice::Keep),
            "delete" => Some(OptOutChoice::Delete),
            _ => None,
        }
    }
}

/// Turning sharing off only needs a question when icons are stored.
pub fn opt_out_needs_question(icon_count: u32) -> bool {
    icon_count > 0
}

/// "1 icon" or "12 icons".
pub fn icons_phrase(n: u32) -> String {
    if n == 1 {
        "1 icon".to_string()
    } else {
        format!("{n} icons")
    }
}

pub const STORE_DISABLED: &str = "Hero icon sharing is not switched on for this server.";

pub const LOADING: &str = "Loading your hero icons...";

/// The list line while Delete all runs. Setting it empties the alert, so a
/// repeated identical failure is a new alert and is announced again (Vision
/// nit 5, round 4 on 748).
pub const DELETING_ALL: &str = "Deleting your icons...";

pub const KEPT_HIDDEN_NOTE: &str = "Your icons are kept on the server and hidden while sharing is off. Admins can delete them but cannot open them.";

pub const NONE_SENT: &str = "You have not sent any icons yet.";

pub fn opt_out_question(icon_count: u32) -> String {
    format!(
        "You have {} on the server. What should happen to them?",
        icons_phrase(icon_count)
    )
}

pub const KEEP_LABEL: &str = "Keep my icons. Nobody can open them. Admins can still delete them.";
pub const DELETE_LABEL: &str = "Delete my icons from the server.";

pub fn delete_all_title(icon_count: u32) -> String {
    format!("Delete all {}?", icons_phrase(icon_count))
}

pub const DELETE_ALL_BODY: &str =
    "This removes them from the server for good. Your sharing choice stays as it is.";

/// What happened to stored icons when hero icon sharing was turned off.
/// Nothing to say when none were stored.
pub fn opt_out_detail(choice: OptOutChoice, kept_or_deleted: u32) -> Option<String> {
    match choice {
        _ if kept_or_deleted == 0 => None,
        OptOutChoice::Keep => Some(format!(
            "{} kept and hidden.",
            icons_phrase(kept_or_deleted)
        )),
        OptOutChoice::Delete => Some(format!("Deleted {}.", icons_phrase(kept_or_deleted))),
    }
}

pub fn status_deleted_all(deleted: u32) -> String {
    format!("Deleted {}.", icons_phrase(deleted))
}

/// True when the server answered that the icon store is switched off.
pub fn is_store_disabled(err: &ClientError) -> bool {
    err.http_status() == Some(503)
        && err
            .http_body()
            .is_some_and(|b| b.contains(HERO_ICON_ERR_DISABLED))
}

/// Plain sentence for a failed call: "{what} failed." and why. A 401, 403
/// or 503 keep their hero icon copy; everything else (no answer, an
/// unreadable answer, other statuses) is the one mapping
/// ([`crate::client_error::user_message`]), so an unreadable answer is not
/// blamed on the connection (QA on 748). Never the raw server body: only a
/// JSON `error` reason, as everywhere. The raw error always goes to the
/// console ([`crate::client_error::logged_message`]).
pub fn failure_text(what: &str, err: &ClientError) -> String {
    let lead = format!("{what} failed.");
    let mapped = crate::client_error::logged_message(&lead, err);
    let why = match err.http_status() {
        Some(401) => "Sign in again and retry.".to_string(),
        Some(403) => "You are not allowed to do that.".to_string(),
        Some(503) => "Hero icons are not switched on for this server.".to_string(),
        _ => mapped,
    };
    crate::client_error::join_lead(&lead, &why)
}

/// Caption and alt text for a hero that is empty or only whitespace.
pub const UNLABELED: &str = "Unlabeled";

/// True when `hero` is empty or only whitespace, including Unicode
/// spaces. Zero-width characters are not whitespace and stay visible.
pub fn is_unlabeled(hero: &str) -> bool {
    hero.trim().is_empty()
}

/// Caption under one thumbnail. A hero that is empty or only whitespace
/// (an unlabeled career panel crop) reads [`UNLABELED`]. Any other value is
/// shown as the server sent it.
pub fn hero_caption(hero: &str) -> &str {
    if is_unlabeled(hero) { UNLABELED } else { hero }
}

/// Alt text for one thumbnail: the hero and the day it was sent.
/// A blank hero reads "Unlabeled hero icon" in place of the hero name.
pub fn icon_alt(hero: &str, uploaded_at: &DateTime<Utc>) -> String {
    let sent = uploaded_at.format("%Y-%m-%d");
    if is_unlabeled(hero) {
        format!("{UNLABELED} hero icon, sent {sent}")
    } else {
        format!("{hero} icon, sent {sent}")
    }
}

// Member screen ids.

pub fn section_id(member_id: &str) -> String {
    format!("hero-icons-{member_id}")
}

pub fn status_id(member_id: &str) -> String {
    format!("hero-icons-{member_id}-status")
}

pub fn question_id(member_id: &str) -> String {
    format!("hero-icons-{member_id}-opt-out")
}

pub fn choice_id(member_id: &str, choice: OptOutChoice) -> String {
    format!("hero-icons-{member_id}-opt-out-{}", choice.as_str())
}

pub fn thumb_id(icon_id: &str) -> String {
    format!("hero-icon-{icon_id}-image")
}

/// Id prefix for the delete all strip. Its trigger button is `{prefix}-trigger`.
pub fn delete_all_prefix(member_id: &str) -> String {
    format!("hero-icons-{member_id}-delete-all")
}

// Admin screen ids.

pub fn admin_status_id() -> &'static str {
    "hero-icons-admin-status"
}

pub fn admin_count_id(member_id: &str) -> String {
    format!("hero-icons-admin-{member_id}-count")
}

/// Id prefix for one member's delete strip. The trigger is `{prefix}-trigger`.
pub fn admin_delete_prefix(member_id: &str) -> String {
    format!("hero-icons-admin-{member_id}-delete")
}

/// Name for a row. The server sends an empty string when a record has no name.
pub fn member_label(display_name: &str) -> String {
    let name = display_name.trim();
    if name.is_empty() {
        "Unnamed member".to_string()
    } else {
        name.to_string()
    }
}

pub fn admin_delete_aria(display_name: &str) -> String {
    format!("Delete all icons for {}", member_label(display_name))
}

/// Id of the visible "Sharing off" label in a row.
pub fn admin_sharing_id(member_id: &str) -> String {
    format!("hero-icons-admin-{member_id}-sharing")
}

pub const SHARING_OFF_LABEL: &str = "Sharing off";

/// True when the server marks the member as not sharing. Admins get these
/// rows (hidden icons only). Officers never do, so no filtering happens here.
pub fn sharing_is_off(row: &scuffed_types::api::HeroIconMemberCount) -> bool {
    !(row.opted_in || row.icon_contribution_opt_in)
}

pub fn admin_delete_title(display_name: &str, icon_count: u32) -> String {
    format!(
        "Delete {} of {}?",
        icons_phrase(icon_count),
        member_label(display_name)
    )
}

pub const ADMIN_DELETE_BODY: &str = "This removes them from the server for good.";

pub const ADMIN_DELETE_BODY_HIDDEN: &str = "Sharing is off for this member, so the icons are hidden. This removes them from the server for good.";

pub const ADMIN_INTRO: &str = "This page shows how many hero icons each member has sent for tracker training, not the icons themselves. Only admins can delete them. Admins also see members marked Sharing off who still have icons stored. Admins can delete those hidden icons but cannot open them.";

pub const ADMIN_EMPTY: &str = "No member has turned on hero icon sharing yet.";

pub const ADMIN_LOADING: &str = "Loading hero icon counts...";

pub fn admin_loaded(members: usize, sharing_off: usize) -> String {
    let base = match members {
        1 => "1 member listed.".to_string(),
        n => format!("{n} members listed."),
    };
    if sharing_off == 0 {
        base
    } else {
        format!("{base} {sharing_off} with sharing off.")
    }
}

pub fn admin_deleted(display_name: &str, deleted: u32) -> String {
    format!(
        "Deleted {} of {}.",
        icons_phrase(deleted),
        member_label(display_name)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn keep_is_the_default_choice() {
        assert_eq!(OptOutChoice::default(), OptOutChoice::Keep);
    }

    #[test]
    fn choice_round_trips_and_rejects_unknown_text() {
        for c in [OptOutChoice::Keep, OptOutChoice::Delete] {
            assert_eq!(OptOutChoice::parse(c.as_str()), Some(c));
        }
        assert_eq!(OptOutChoice::parse(""), None);
        assert_eq!(OptOutChoice::parse("Keep"), None);
    }

    #[test]
    fn only_a_member_with_icons_gets_the_question() {
        assert!(!opt_out_needs_question(0));
        assert!(opt_out_needs_question(1));
        assert!(opt_out_needs_question(500));
    }

    #[test]
    fn counts_read_in_the_singular_and_plural() {
        assert_eq!(icons_phrase(0), "0 icons");
        assert_eq!(icons_phrase(1), "1 icon");
        assert_eq!(icons_phrase(12), "12 icons");
        assert_eq!(
            opt_out_question(1),
            "You have 1 icon on the server. What should happen to them?"
        );
    }

    #[test]
    fn opt_out_detail_says_what_happened_to_the_icons() {
        assert_eq!(opt_out_detail(OptOutChoice::Keep, 0), None);
        assert_eq!(opt_out_detail(OptOutChoice::Delete, 0), None);
        assert_eq!(
            opt_out_detail(OptOutChoice::Keep, 3).as_deref(),
            Some("3 icons kept and hidden.")
        );
        assert_eq!(
            opt_out_detail(OptOutChoice::Delete, 1).as_deref(),
            Some("Deleted 1 icon.")
        );
        assert_eq!(status_deleted_all(0), "Deleted 0 icons.");
    }

    #[test]
    fn ids_come_from_record_ids_and_field_names() {
        assert_eq!(status_id("m1"), "hero-icons-m1-status");
        assert_ne!(status_id("m1"), status_id("m2"));
        assert_eq!(
            choice_id("m1", OptOutChoice::Delete),
            "hero-icons-m1-opt-out-delete"
        );
        assert_eq!(thumb_id("abc"), "hero-icon-abc-image");
        assert_eq!(
            format!("{}-trigger", delete_all_prefix("m1")),
            "hero-icons-m1-delete-all-trigger"
        );
        assert_eq!(admin_count_id("k2"), "hero-icons-admin-k2-count");
        assert_eq!(
            format!("{}-trigger", admin_delete_prefix("k2")),
            "hero-icons-admin-k2-delete-trigger"
        );
    }

    #[test]
    fn alt_text_names_the_hero_and_the_day() {
        let at = Utc.with_ymd_and_hms(2026, 11, 2, 18, 4, 5).unwrap();
        assert_eq!(icon_alt("Ana", &at), "Ana icon, sent 2026-11-02");
    }

    #[test]
    fn empty_or_whitespace_hero_caption_reads_unlabeled() {
        assert_eq!(hero_caption(""), "Unlabeled");
        assert_eq!(hero_caption("   "), "Unlabeled");
        assert_eq!(hero_caption("\n\t"), "Unlabeled");
        assert_eq!(hero_caption("Ana"), "Ana");
        assert_eq!(hero_caption("Lúcio"), "Lúcio");
        assert_eq!(hero_caption("Soldier: 76"), "Soldier: 76");
    }

    #[test]
    fn empty_hero_alt_reads_unlabeled_hero_icon() {
        let at = Utc.with_ymd_and_hms(2026, 11, 2, 18, 4, 5).unwrap();
        assert_eq!(icon_alt("", &at), "Unlabeled hero icon, sent 2026-11-02");
        assert_eq!(
            icon_alt(" \t\n", &at),
            "Unlabeled hero icon, sent 2026-11-02"
        );
        assert_eq!(icon_alt("Ana", &at), "Ana icon, sent 2026-11-02");
        assert_eq!(icon_alt("Lúcio", &at), "Lúcio icon, sent 2026-11-02");
        assert_eq!(
            icon_alt("Soldier: 76", &at),
            "Soldier: 76 icon, sent 2026-11-02"
        );
    }

    #[test]
    fn unicode_whitespace_is_unlabeled_and_zero_width_is_kept() {
        let at = Utc.with_ymd_and_hms(2026, 11, 2, 18, 4, 5).unwrap();
        let spaces = [
            '\u{00A0}', '\u{2000}', '\u{2001}', '\u{2002}', '\u{2003}', '\u{2004}', '\u{2005}',
            '\u{2006}', '\u{2007}', '\u{2008}', '\u{2009}', '\u{200A}', '\u{3000}',
        ];
        for ch in spaces {
            let hero = format!("{ch}{ch}");
            assert!(is_unlabeled(&hero), "U+{:04X} should trim", u32::from(ch));
            assert_eq!(hero_caption(&hero), UNLABELED);
            assert_eq!(icon_alt(&hero, &at), "Unlabeled hero icon, sent 2026-11-02");
        }
        assert!(is_unlabeled(" \u{00A0}\t"));
        assert!(!is_unlabeled("Ana\u{00A0}"));
        assert_eq!(hero_caption("Ana\u{00A0}"), "Ana\u{00A0}");
        for ch in ['\u{200B}', '\u{FEFF}'] {
            let hero = ch.to_string();
            assert!(
                !is_unlabeled(&hero),
                "U+{:04X} is not trimmed",
                u32::from(ch)
            );
            assert_eq!(hero_caption(&hero), hero.as_str());
            assert_eq!(
                icon_alt(&hero, &at),
                format!("{hero} icon, sent 2026-11-02")
            );
        }
    }

    #[test]
    fn a_member_without_a_name_still_gets_a_readable_label() {
        assert_eq!(member_label("  "), "Unnamed member");
        assert_eq!(member_label(" FrozenTear "), "FrozenTear");
        assert_eq!(admin_delete_aria(""), "Delete all icons for Unnamed member");
        assert_eq!(
            admin_deleted("FrozenTear", 2),
            "Deleted 2 icons of FrozenTear."
        );
    }

    #[test]
    fn store_disabled_needs_the_503_and_the_code() {
        let off = ClientError::http(503, r#"{"error":"hero_icons_disabled"}"#, None);
        assert!(is_store_disabled(&off));
        let other = ClientError::http(503, r#"{"error":"busy"}"#, None);
        assert!(!is_store_disabled(&other));
        let wrong_status = ClientError::http(500, "hero_icons_disabled", None);
        assert!(!is_store_disabled(&wrong_status));
    }

    #[test]
    fn failures_never_echo_the_server_body() {
        let err = ClientError::http(500, "secret internal detail", None);
        let text = failure_text("Delete", &err);
        assert!(!text.contains("secret"), "{text}");
        assert!(text.starts_with("Delete failed."), "{text}");
    }

    /// QA on 748: every failure goes through the one mapping. An unreadable
    /// answer is the read-error copy, never the connection, and is logged;
    /// no answer is the unreachable sentence.
    #[test]
    fn failures_use_the_one_mapping_and_log() {
        use crate::client_error::{
            NETWORK_ERROR_MESSAGE, SERVER_TROUBLE_MESSAGE, UNREADABLE_ANSWER_MESSAGE,
        };
        let _ = crate::util::take_logged();
        let unreadable = ClientError::Deserialize("expected value at line 1 column 1".into());
        assert_eq!(
            failure_text("Loading your hero icons", &unreadable),
            format!("Loading your hero icons failed. {UNREADABLE_ANSWER_MESSAGE}")
        );
        let logged = crate::util::take_logged();
        assert_eq!(logged.len(), 1, "{logged:?}");
        assert!(logged[0].contains("expected value at line 1"), "{logged:?}");
        assert!(!failure_text("Loading", &unreadable).contains("connection"));

        assert_eq!(
            failure_text(
                "Deleting your icons",
                &ClientError::Network("offline".into())
            ),
            format!("Deleting your icons failed. {NETWORK_ERROR_MESSAGE}")
        );
        assert_eq!(
            failure_text("Deleting your icons", &ClientError::http(502, "", None)),
            format!("Deleting your icons failed. {SERVER_TROUBLE_MESSAGE}")
        );
        assert_eq!(
            failure_text(
                "Deleting your icons",
                &ClientError::http(409, r#"{"error":"busy"}"#, None)
            ),
            "Deleting your icons failed. HTTP error 409: busy"
        );
        assert_eq!(
            failure_text("Delete", &ClientError::http(401, "", None)),
            "Delete failed. Sign in again and retry."
        );
        assert_eq!(
            failure_text("Delete", &ClientError::http(403, "", None)),
            "Delete failed. You are not allowed to do that."
        );
        assert_eq!(
            failure_text("Delete", &ClientError::http(503, "", None)),
            "Delete failed. Hero icons are not switched on for this server."
        );
        // No hard-coded connection copy is left here: it comes from the
        // mapping only.
        let prod = include_str!("hero_icons_ui.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("prod part");
        assert!(!prod.contains("Check your connection"));
        assert!(!prod.contains("Try again in a moment"));
    }

    #[test]
    fn copy_has_no_long_dashes() {
        let all = [
            STORE_DISABLED,
            LOADING,
            KEPT_HIDDEN_NOTE,
            NONE_SENT,
            KEEP_LABEL,
            DELETE_LABEL,
            DELETE_ALL_BODY,
            ADMIN_DELETE_BODY,
            ADMIN_DELETE_BODY_HIDDEN,
            SHARING_OFF_LABEL,
            ADMIN_INTRO,
            ADMIN_EMPTY,
            ADMIN_LOADING,
            UNLABELED,
        ];
        for text in all {
            assert!(
                !text.chars().any(|c| matches!(c, '\u{2014}' | '\u{2013}')),
                "{text}"
            );
        }
        let at = Utc.with_ymd_and_hms(2026, 11, 2, 18, 4, 5).unwrap();
        for text in [
            opt_out_question(3),
            delete_all_title(2),
            opt_out_detail(OptOutChoice::Keep, 2).unwrap(),
            admin_delete_title("FrozenTear", 2),
            admin_loaded(2, 1),
            icon_alt("", &at),
            icon_alt("Soldier: 76", &at),
        ] {
            assert!(
                !text.chars().any(|c| matches!(c, '\u{2014}' | '\u{2013}')),
                "{text}"
            );
        }
    }

    #[test]
    fn member_counts_parse_as_a_cursor_page() {
        let page: crate::hooks::CursorPage<scuffed_types::api::HeroIconMemberCount> =
            serde_json::from_str(
                r#"{"data":[{"member_id":"m1","display_name":"Frost","icon_count":3,"icon_contribution_opt_in":true}],"next_cursor":"100"}"#,
            )
            .unwrap();
        assert_eq!(page.data.len(), 1);
        assert_eq!(page.data[0].icon_count, 3);
        assert_eq!(page.next_cursor.as_deref(), Some("100"));
        let last: crate::hooks::CursorPage<scuffed_types::api::HeroIconMemberCount> =
            serde_json::from_str(r#"{"data":[]}"#).unwrap();
        assert!(last.next_cursor.is_none());
    }

    #[test]
    fn keep_copy_names_who_can_open_icons() {
        assert!(KEEP_LABEL.contains("Admins can still delete them"));
        assert!(KEPT_HIDDEN_NOTE.contains("delete them but cannot open them"));
    }

    #[test]
    fn opted_out_rows_parse_and_are_marked() {
        let page: crate::hooks::CursorPage<scuffed_types::api::HeroIconMemberCount> =
            serde_json::from_str(
                r#"{"data":[
                {"member_id":"m1","display_name":"Frost","icon_count":3,"opted_in":true,"icon_contribution_opt_in":true},
                {"member_id":"m2","display_name":"Ember","icon_count":2,"opted_in":false,"icon_contribution_opt_in":false}
                ],"next_cursor":null}"#,
            )
            .unwrap();
        assert!(!sharing_is_off(&page.data[0]));
        assert!(sharing_is_off(&page.data[1]));
        assert!(!page.data[1].opted_in);
    }

    #[test]
    fn opted_in_rows_from_an_older_server_are_not_marked_off() {
        let row: scuffed_types::api::HeroIconMemberCount = serde_json::from_str(
            r#"{"member_id":"m1","display_name":"Frost","icon_count":3,"icon_contribution_opt_in":true}"#,
        )
        .unwrap();
        assert!(!row.opted_in);
        assert!(!sharing_is_off(&row));
    }

    #[test]
    fn admin_labels_and_ids_come_from_the_member() {
        assert_eq!(admin_delete_aria("Ember"), "Delete all icons for Ember");
        assert_eq!(admin_sharing_id("k2"), "hero-icons-admin-k2-sharing");
        assert_eq!(admin_loaded(3, 1), "3 members listed. 1 with sharing off.");
        assert_eq!(admin_loaded(1, 0), "1 member listed.");
    }
}
