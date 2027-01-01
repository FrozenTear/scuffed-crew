//! Tests for `account.rs`.

use super::tag_parsed_account;

#[test]
fn playing_on_wins_over_the_row_read() {
    let saved = vec!["PlayerOne".to_string(), "PlayerTwo".to_string()];
    let tag = |playing_on| tag_parsed_account(&saved, playing_on, Some("PlayerOne".into()));
    assert_eq!(tag(None).as_deref(), Some("PlayerOne"));
    assert_eq!(tag(Some("PlayerTwo")).as_deref(), Some("PlayerTwo"));
    assert_eq!(tag(Some("NotSaved")).as_deref(), Some("PlayerOne"));
    assert_eq!(tag_parsed_account(&saved, None, None), None);
}
