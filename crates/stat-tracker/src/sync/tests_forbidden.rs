//! HTTP 403: a long wait instead of a pause for good, and the site's own
//! reason made safe to show.

use super::errors::{forbidden_reason, shown_reason};
use super::*;

const URL: &str = "https://crew.example";

#[test]
fn a_403_waits_an_hour_and_then_tries_again() {
    let t0 = std::time::Instant::now();
    let err = SyncUploadError {
        status: Some(403),
        ..SyncUploadError::plain("no")
    };
    let mut backoff = SyncBackoff::default();
    backoff.observe(err.attempt(), t0);
    assert!(!backoff.auth_rejected());
    assert_eq!(backoff.failures(), 0, "not a server-error streak");
    assert_eq!(backoff.retry_after(t0), SYNC_FORBIDDEN_RETRY);
    assert!(!backoff.should_attempt(t0 + SYNC_BACKOFF_CAP * 2));
    assert!(backoff.should_attempt(t0 + SYNC_FORBIDDEN_RETRY));

    // A saved credential change does not wait.
    backoff.clear_auth_rejected();
    assert!(backoff.should_attempt(t0));

    backoff.observe(SyncAttempt::Forbidden, t0);
    backoff.observe(SyncAttempt::Uploaded, t0);
    assert!(!backoff.forbidden() && backoff.should_attempt(t0));
}

#[test]
fn the_sites_reason_is_one_safe_line() {
    assert_eq!(
        forbidden_reason(r#"{"error":"Member is suspended or banned"}"#).as_deref(),
        Some("Member is suspended or banned")
    );
    // A firewall's page, a code, and an empty or odd body give none.
    for body in [
        "<!DOCTYPE html><html><title>Access denied</title></html>",
        r#"{"error":"<b>Access denied</b> by the wall"}"#,
        r#"{"error":"forbidden"}"#,
        r#"{"error":""}"#,
        r#"{"error":7}"#,
        r#"{"message":"no error field"}"#,
        "Access denied",
        "",
    ] {
        assert_eq!(forbidden_reason(body), None, "{body}");
    }
    assert_eq!(
        shown_reason("Member\u{1b}[31m is\r\n\tsuspended \u{202e}or\u{200b} banned.").as_deref(),
        Some("Member [31m is suspended or banned")
    );
    let long = shown_reason(&"very long ".repeat(500)).expect("reason");
    assert!(long.chars().count() <= 163, "{}", long.len());
    assert!(long.ends_with("..."));
}

#[test]
fn the_status_gives_the_reason_and_never_the_token() {
    let dir = tempfile::tempdir().expect("tempdir");
    write_forbidden(
        dir.path(),
        URL,
        "tok",
        Some("Member is suspended or banned"),
    )
    .unwrap();
    assert_eq!(
        auth_pause_status(dir.path(), URL, "tok").as_deref(),
        Some(
            "Uploads are on hold. The website said: Member is suspended or banned. The tracker tries again about every hour."
        )
    );
    assert!(
        !auth_pause_matches(dir.path(), URL, "tok"),
        "sync goes on by itself"
    );
    assert_eq!(auth_pause_reason(dir.path(), URL, "other"), None);

    write_forbidden(dir.path(), URL, "tok", None).unwrap();
    let status = auth_pause_status(dir.path(), URL, "tok").expect("status");
    assert!(status.contains("gave no reason"), "{status}");
    assert!(!status.contains("token"), "{status}");
}

#[test]
fn a_recorded_403_stops_counting_after_its_retry() {
    let dir = tempfile::tempdir().expect("tempdir");
    write_forbidden(dir.path(), URL, "tok", None).unwrap();
    let path = dir.path().join(AUTH_PAUSE_FILE);
    let mut file: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let at = file["forbidden_at"].as_i64().expect("time");
    for (age, counts) in [(3_600, true), (3 * 3_600, false)] {
        file["forbidden_at"] = (at - age).into();
        std::fs::write(&path, file.to_string()).unwrap();
        assert_eq!(
            auth_pause_status(dir.path(), URL, "tok").is_some(),
            counts,
            "{age}"
        );
    }
}

/// `sync_auth.json` as trackers up to 0.8.0-alpha.2 wrote it for a 401 and a
/// 403 alike.
#[test]
fn an_old_pause_that_names_no_reason_goes_at_start_and_others_stay() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join(AUTH_PAUSE_FILE);
    write_auth_pause(dir.path(), URL, "tok").unwrap();
    let mut file: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    file.as_object_mut().unwrap().remove("reason");
    std::fs::write(&path, file.to_string()).unwrap();
    assert!(auth_pause_matches(dir.path(), URL, "tok"));
    drop_unnamed_auth_pause(dir.path());
    assert!(!path.exists(), "a 403 may be behind it");

    for reason in [
        AuthPauseReason::Rejected,
        AuthPauseReason::Expired,
        AuthPauseReason::DeletePending,
    ] {
        write_auth_pause_reason(dir.path(), URL, "tok", reason).unwrap();
        drop_unnamed_auth_pause(dir.path());
        assert_eq!(auth_pause_reason(dir.path(), URL, "tok"), Some(reason));
    }
}

#[test]
fn a_403_on_a_training_route_does_not_blame_the_token() {
    let text = |status, code: Option<&str>| {
        TrainingCallError::Status {
            status,
            code: code.map(str::to_string),
            retry_after: None,
        }
        .plain_text()
    };
    assert_eq!(
        text(403, Some("Member is suspended or banned")),
        "The website refused it: Member is suspended or banned."
    );
    for code in [None, Some("some_code")] {
        assert_eq!(
            text(403, code),
            "The website refused the request (HTTP 403)."
        );
    }
    assert!(text(401, None).contains("token"));
}
