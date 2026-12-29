//! Scoreboard map vote-candidate gate (#1358).
//!
//! When Random wins the Overwatch map vote, the played map is not one of
//! the 3 named cards. A sure top-bar map-pack read still names it. Weak
//! OCR and text reads outside the list stay rejected.

use crate::{main_tests::*, *};

fn random_vote_candidates() -> Vec<String> {
    vec![
        "New Queen Street".into(),
        "Midtown".into(),
        "Eichenwalde".into(),
    ]
}

fn sure_top_bar(key: &str, ocr_map: Option<String>) -> TopBarChoice {
    choose_top_bar_map(true, || Some(banner_read(key, false)), ocr_map)
}

#[test]
fn a_sure_banner_outside_the_vote_list_is_accepted_when_random_wins() {
    let candidates = random_vote_candidates();
    // Live Samoa match: map pack sure, OCR off so ocr_agrees is false.
    let top = sure_top_bar("samoa", None);
    assert_eq!(top.map.as_deref(), Some("Samoa"));
    assert!(top.from_banner);
    assert_eq!(
        resolved_map(None, top.map.as_deref(), "", &candidates, top.from_banner),
        ("Samoa".to_string(), Some(boundary::MapSource::TopBar)),
        "a sure pack read of the Random map is stored during the match"
    );
}

#[test]
fn a_sure_banner_outside_the_vote_list_is_accepted_when_ocr_disagrees() {
    let candidates = random_vote_candidates();
    // OCR on, but the label names a vote card while the pack names Samoa.
    let top = sure_top_bar("samoa", Some("Midtown".into()));
    assert_eq!(top.map.as_deref(), Some("Samoa"));
    assert!(top.from_banner);
    assert_eq!(
        resolved_map(
            None,
            top.map.as_deref(),
            "Midtown",
            &candidates,
            top.from_banner
        ),
        ("Samoa".to_string(), Some(boundary::MapSource::TopBar))
    );
}

#[test]
fn agreeing_sure_banner_reads_keep_the_random_map() {
    let candidates = random_vote_candidates();
    let first = resolved_map(None, Some("Samoa"), "", &candidates, true);
    assert_eq!(
        first,
        ("Samoa".to_string(), Some(boundary::MapSource::TopBar))
    );
    // A later Tab of the same sure read upgrades / keeps TopBar.
    assert_eq!(
        resolved_map(Some("Samoa"), Some("Samoa"), "", &candidates, true),
        ("Samoa".to_string(), Some(boundary::MapSource::TopBar))
    );
}

#[test]
fn a_weak_read_outside_the_vote_list_is_still_rejected() {
    let candidates = random_vote_candidates();

    // Flagged pack read, OCR off: no top-bar map at all.
    let flagged = choose_top_bar_map(true, || Some(banner_read("samoa", true)), None);
    assert_eq!(flagged.map, None);
    assert!(!flagged.from_banner);
    assert_eq!(
        resolved_map(
            None,
            flagged.map.as_deref(),
            "",
            &candidates,
            flagged.from_banner
        ),
        (String::new(), None)
    );

    // Flagged pack read, OCR on but the OCR name is not a candidate.
    let ocr_fallback = choose_top_bar_map(
        true,
        || Some(banner_read("samoa", true)),
        Some("Samoa".into()),
    );
    assert_eq!(ocr_fallback.map.as_deref(), Some("Samoa"));
    assert!(!ocr_fallback.from_banner);
    assert_eq!(
        resolved_map(
            None,
            ocr_fallback.map.as_deref(),
            "",
            &candidates,
            ocr_fallback.from_banner
        ),
        (String::new(), None),
        "an OCR Samoa outside the 3 cards is not a sure pack read"
    );

    // Full-board text of a non-candidate stays dropped.
    assert_eq!(
        resolved_map(None, None, "Samoa", &candidates, false),
        (String::new(), None)
    );
}

#[test]
fn vote_candidate_reads_still_resolve_as_before() {
    let candidates = random_vote_candidates();

    // OCR / text path: a candidate panel is stored, a miss falls back to a
    // candidate text read, and two misses store nothing.
    assert_eq!(
        resolve_map(None, Some("Midtown"), "", &candidates),
        "Midtown"
    );
    assert_eq!(
        resolve_map(None, Some("Samoa"), "Eichenwalde", &candidates),
        "Eichenwalde"
    );
    assert_eq!(resolve_map(None, Some("Samoa"), "Nepal", &candidates), "");
    assert_eq!(resolve_map(None, None, "", &candidates), "");

    // A sure banner that is itself a candidate is unchanged.
    let top = sure_top_bar("midtown", None);
    assert_eq!(top.map.as_deref(), Some("Midtown"));
    assert!(top.from_banner);
    assert_eq!(
        resolved_map(
            None,
            top.map.as_deref(),
            "Samoa",
            &candidates,
            top.from_banner
        ),
        ("Midtown".to_string(), Some(boundary::MapSource::TopBar))
    );

    // Session map still wins over a later sure Random read.
    assert_eq!(
        resolved_map(Some("Midtown"), Some("Samoa"), "", &candidates, true),
        ("Midtown".to_string(), None)
    );
}

#[test]
fn a_sure_random_banner_replaces_a_text_fallback_candidate() {
    let (mut g, now) = request_with_text_fallback();
    g.map = Some("Midtown".into());
    g.map_candidates = random_vote_candidates();
    let req = build_capture_request(&g, false, now);
    let samoa = banner_facts("Samoa", true);
    assert_eq!(
        banner_replaces_text_fallback(&req, &samoa, false).as_deref(),
        Some("Samoa")
    );
    // The top-bar OCR of that same non-candidate still does not replace.
    assert_eq!(
        banner_replaces_text_fallback(&req, &banner_facts("Samoa", false), false),
        None
    );
}
