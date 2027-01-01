//! Every website answer the client reads is capped. The server here sends
//! more than the cap and never finishes the body, so a read without a cap
//! waits for the rest and runs into the deadline.

use super::tests::client;
use super::tests_consent_fetch::{DEADLINE, serve_and_hold};
use super::visibility::MAX_BODY_BYTES;

/// A head with no length, then `bytes` of body that never end.
fn endless(status: u16, bytes: usize) -> Vec<u8> {
    let mut reply = format!("HTTP/1.1 {status} X\r\nConnection: close\r\n\r\n").into_bytes();
    reply.resize(reply.len() + bytes, b' ');
    reply
}

async fn in_time<T>(call: impl Future<Output = T>) -> T {
    tokio::time::timeout(DEADLINE, call)
        .await
        .expect("answers without waiting for the rest of the body")
}

/// An error keeps its status, so a 401 still pauses sync.
#[tokio::test]
async fn an_endless_error_body_still_counts_by_its_status() {
    for status in [401, 403, 502] {
        let (url, _server) = serve_and_hold(endless(status, MAX_BODY_BYTES + 1));
        let err = in_time(client(&url).upload_matches(&[], &[]))
            .await
            .unwrap_err();
        assert_eq!(err.status, Some(status));
        let (url, _server) = serve_and_hold(endless(status, MAX_BODY_BYTES + 1));
        let err = in_time(client(&url).fetch_daemon_config())
            .await
            .unwrap_err();
        assert_eq!(err.status, Some(status));
        let (url, _server) = serve_and_hold(endless(status, MAX_BODY_BYTES + 1));
        let err = in_time(client(&url).fetch_training_consent())
            .await
            .unwrap_err();
        assert_eq!(err.status(), Some(status));
    }
}

#[tokio::test]
async fn an_endless_success_body_is_an_error() {
    let small = || serve_and_hold(endless(200, MAX_BODY_BYTES + 1));
    let (url, _server) = small();
    let err = in_time(client(&url).upload_matches(&[], &[]))
        .await
        .unwrap_err();
    assert_eq!(err.status, None);
    let (url, _server) = small();
    assert!(in_time(client(&url).fetch_daemon_config()).await.is_err());
    let (url, _server) = small();
    assert_eq!(in_time(client(&url).fetch_stats_visibility()).await, None);
    let (url, _server) = serve_and_hold(endless(200, 256 * 1024 + 1));
    let err = in_time(client(&url).fetch_training_consent())
        .await
        .unwrap_err();
    assert_eq!(err.status(), None);
}
