//! `pick_txn_error` and the pair-conflict matcher on typed errors built
//! directly, plus the 4.x `IndexBuildFailed` text that must not count as a
//! roster race.

use std::collections::HashMap;

use surrealdb_types::{AlreadyExistsError, QueryError};

use super::*;

fn placeholder() -> surrealdb::Error {
    surrealdb::Error::query(
        "The query was not executed due to a failed transaction".into(),
        QueryError::NotExecuted,
    )
}

fn index_build_failed() -> String {
    format!(
        "Database index `{PLAYS_ON_PAIR_INDEX}` on table `plays_on` failed to build, so it \
         cannot enforce UNIQUE for this write: fix the duplicate values and run REBUILD INDEX, \
         or REMOVE INDEX"
    )
}

fn slots(errors: Vec<surrealdb::Error>) -> HashMap<usize, surrealdb::Error> {
    errors.into_iter().enumerate().collect()
}

#[test]
fn add_retries_once() {
    assert_eq!(ADD_ATTEMPTS, 2);
}

#[test]
fn typed_conflict_on_the_commit_slot_is_picked_and_retried() {
    // Reworded on purpose: the typed kind alone must carry it.
    let commit = surrealdb::Error::query(
        "Cannot COMMIT: clash on a shared key".into(),
        QueryError::TransactionConflict,
    );
    assert!(is_plays_on_pair_conflict(&commit));
    let picked = pick_txn_error(slots(vec![placeholder(), placeholder(), commit.clone()]))
        .expect("an error");
    assert_eq!(picked, commit);
    assert!(is_plays_on_pair_conflict(&picked));
}

#[test]
fn a_pair_conflict_beats_an_earlier_specific_error() {
    let other = surrealdb::Error::thrown("An error occurred: db7 injected write failure".into());
    let conflict = surrealdb::Error::query(
        "Transaction conflict: Transaction write conflict. This transaction can be retried".into(),
        QueryError::TransactionConflict,
    );
    let picked = pick_txn_error(slots(vec![other, conflict.clone()])).expect("an error");
    assert_eq!(picked, conflict);
}

#[test]
fn typed_record_exists_is_a_pair_conflict_only_on_plays_on() {
    let edge = surrealdb::Error::already_exists(
        "Database record `plays_on:5_alice_t1` already exists".into(),
        AlreadyExistsError::Record {
            id: "plays_on:5_alice_t1".into(),
        },
    );
    assert!(is_plays_on_pair_conflict(&edge));
    let member = surrealdb::Error::already_exists(
        "Database record `member:alice` already exists".into(),
        AlreadyExistsError::Record {
            id: "member:alice".into(),
        },
    );
    assert!(!is_plays_on_pair_conflict(&member));
}

#[test]
fn index_build_failed_is_not_a_race() {
    let text = index_build_failed();
    assert!(!is_plays_on_pair_conflict_text(&text), "{text}");
    let err = surrealdb::Error::query(text, None);
    assert!(!is_plays_on_pair_conflict(&err));
    // Still reported as the real cause, ahead of the placeholders.
    let picked =
        pick_txn_error(slots(vec![placeholder(), err.clone(), placeholder()])).expect("an error");
    assert_eq!(picked, err);
    assert!(!is_plays_on_pair_conflict(&picked));
}

#[test]
fn loose_needles_no_longer_count_as_a_race() {
    for text in [
        "Database index `member_user_idx` already contains 'u', with record `member:x`",
        "IndexExists { index: \"plays_on_member_team_idx\" }",
        "plays_on_member_team_idx",
    ] {
        assert!(!is_plays_on_pair_conflict_text(text), "{text}");
    }
}

#[test]
fn a_real_commit_failure_typed_not_executed_is_not_hidden() {
    let commit = surrealdb::Error::query(
        "Cannot COMMIT: Database index `member_user_idx` already contains 'u'".into(),
        QueryError::NotExecuted,
    );
    let picked = pick_txn_error(slots(vec![placeholder(), placeholder(), commit.clone()]))
        .expect("an error");
    assert_eq!(picked, commit);
}

#[test]
fn only_placeholders_report_slot_zero() {
    let first = surrealdb::Error::query(
        "The query was not executed due to a cancelled transaction".into(),
        QueryError::Cancelled,
    );
    let aborted = surrealdb::Error::query(
        "Cannot COMMIT: the transaction was aborted due to a prior error".into(),
        QueryError::NotExecuted,
    );
    let picked =
        pick_txn_error(slots(vec![first.clone(), placeholder(), aborted])).expect("an error");
    assert_eq!(picked, first);
    assert!(pick_txn_error(HashMap::new()).is_none());
}
