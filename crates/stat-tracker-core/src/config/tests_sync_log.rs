//! What a log may show of `[sync]`: never the token, never a login in the
//! website URL.

use super::*;

#[test]
fn a_logged_url_has_no_user_or_password() {
    for (raw, shown) in [
        ("https://bob:hunter2@crew.example", "https://crew.example/"),
        ("http://hunter2@10.0.0.5:8080/x", "http://10.0.0.5:8080/x"),
        // No login: as the member wrote it.
        ("http://crew.example", "http://crew.example"),
        ("not a url", "not a url"),
        // It does not parse, so where the password ends is a guess.
        ("bob:hunter2@crew.example", "[address not shown]"),
        ("https://bob:hunt/er2@crew.example", "[address not shown]"),
        // It parses, with parts of the login as host, port and path.
        ("http://bob:12/34@crew.example", "[address not shown]"),
        ("https://bob:?er2@crew.example", "[address not shown]"),
        ("https://bob:#er2@crew.example", "[address not shown]"),
        ("https://bob:hunt@er/2@crew.example", "[address not shown]"),
    ] {
        assert_eq!(url_for_log(raw), shown, "{raw}");
    }
}

#[test]
fn debug_shows_neither_the_token_nor_a_password() {
    let sync = SyncConfig::new("https://bob:hunter2@crew.example", "sct_SECRET");
    let text = format!("{sync:?}");
    assert!(text.contains("crew.example"), "{text}");
    assert!(text.contains("[redacted]"), "{text}");
    for secret in ["sct_SECRET", "hunter2", "bob"] {
        assert!(!text.contains(secret), "{text}");
    }
}
