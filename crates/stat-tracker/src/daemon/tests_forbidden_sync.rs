//! A site that answers 403: uploads wait and go on by themselves, an upload
//! asked for by hand and a new token do not wait, and the site's reason is
//! kept for the app.

use crate::{main_tests::*, *};

const SUSPENDED: (u16, &str) = (403, r#"{"error":"Member is suspended or banned"}"#);

/// A loopback site that gives one answer per connection, in order. Returns
/// its URL and how many requests came.
fn site(answers: Vec<(u16, String)>) -> (String, std::thread::JoinHandle<usize>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let server = std::thread::spawn(move || {
        let mut seen = 0;
        for (status, body) in answers {
            let deadline = Instant::now() + std::time::Duration::from_secs(5);
            let mut sock = loop {
                match listener.accept() {
                    Ok((sock, _)) => break sock,
                    Err(_) if Instant::now() < deadline => {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(_) => return seen,
                }
            };
            sock.set_nonblocking(false).ok();
            sock.set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .ok();
            // The whole request, so the close below never resets it.
            let (mut got, mut buf) = (Vec::new(), [0u8; 8192]);
            while let Ok(n) = std::io::Read::read(&mut sock, &mut buf) {
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got).to_ascii_lowercase();
                let length = text
                    .split("content-length: ")
                    .nth(1)
                    .and_then(|rest| rest.lines().next()?.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                let end = text.find("\r\n\r\n").map(|at| at + 4 + length);
                if n == 0 || end.is_some_and(|end| got.len() >= end) {
                    break;
                }
            }
            seen += 1;
            let answer = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = std::io::Write::write_all(&mut sock, answer.as_bytes());
        }
        seen
    });
    (url, server)
}

fn answer((status, body): (u16, &str)) -> (u16, String) {
    (status, body.to_string())
}

fn accepted() -> (u16, String) {
    (200, serde_json::to_string(&upload_ok()).unwrap())
}

fn client_for(url: &str, token: &str) -> sync::SyncClient {
    sync::SyncClient::new(config::SyncConfig::new(url, token))
}

#[tokio::test]
async fn a_403_waits_shows_the_reason_and_a_scheduled_upload_goes_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    store
        .insert_match(test_match("s1", "victory"))
        .await
        .unwrap();
    store.queue_tombstones(&["gone".into()]).await.unwrap();
    let (url, server) = site(vec![answer(SUSPENDED), accepted()]);
    let client = client_for(&url, "tok");
    let backoff = std::sync::Mutex::new(sync::SyncBackoff::default());

    let first = upload_once(Some(&client), &backoff, &store, dir.path(), None).await;
    apply_sync_backoff(&backoff, first);
    assert_eq!(first, sync::SyncAttempt::Forbidden);
    assert_eq!(store.get_unsynced().await.unwrap().len(), 1, "kept");
    assert_eq!(store.get_pending_tombstones().await.unwrap().len(), 1);
    let status = sync::auth_pause_status(dir.path(), &url, "tok").expect("status");
    assert!(
        status.contains("The website said: Member is suspended or banned."),
        "{status}"
    );
    // The periodic and the idle upload wait, but not for good.
    {
        let clock = backoff.lock().unwrap();
        let now = Instant::now();
        assert!(!clock.should_attempt(now));
        assert!(clock.should_attempt(now + sync::SYNC_FORBIDDEN_RETRY));
    }
    // Nothing treats the token as refused: packs and a restart go on.
    assert!(!sync_credentials_rejected(dir.path(), Some(&client)));
    assert!(pack_credentials(dir.path(), &client).is_some());

    // A finished game, and a result set or a game deleted in the app, come
    // here without asking the clock. Other edits wait with the rest.
    let again = upload_once(Some(&client), &backoff, &store, dir.path(), None).await;
    apply_sync_backoff(&backoff, again);
    assert_eq!(again, sync::SyncAttempt::Uploaded);
    assert_eq!(sync::auth_pause_status(dir.path(), &url, "tok"), None);
    assert!(store.get_unsynced().await.unwrap().is_empty());
    assert!(store.get_pending_tombstones().await.unwrap().is_empty());
    assert!(backoff.lock().unwrap().should_attempt(Instant::now()));
    assert_eq!(server.join().unwrap(), 2);
}

#[tokio::test]
async fn a_firewalls_html_page_is_not_shown() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    store
        .insert_match(test_match("s1", "victory"))
        .await
        .unwrap();
    let page = "<html><body>Sorry, you have been blocked</body></html>";
    let (url, server) = site(vec![answer((403, page)), answer((403, page))]);
    let client = client_for(&url, "tok");
    let err = client.fetch_daemon_config().await.expect_err("403");
    assert!(!err.message.contains('<'), "{}", err.message);
    let attempt = try_sync(&store, &client, dir.path(), None).await;
    server.join().unwrap();
    assert_eq!(attempt, sync::SyncAttempt::Forbidden);
    let status = sync::auth_pause_status(dir.path(), &url, "tok").expect("status");
    assert!(
        status.contains("gave no reason") && !status.contains("blocked"),
        "{status}"
    );
}

#[test]
fn a_new_token_ends_the_wait_and_the_same_one_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let url = "https://crew.example";
    let client = client_for(url, "old");
    let backoff = std::sync::Mutex::new(sync::SyncBackoff::default());
    backoff
        .lock()
        .unwrap()
        .observe(sync::SyncAttempt::Forbidden, Instant::now());
    let due = || backoff.lock().unwrap().should_attempt(Instant::now());

    // Also with no file to compare with: it would try every few seconds.
    assert!(!resume_sync_with(
        || Some(config::SyncConfig::new(url, "old")),
        &client,
        &backoff,
        dir.path(),
    ));
    assert!(!due());
    sync::write_forbidden(dir.path(), url, "old", None).unwrap();
    assert!(!resume_sync_with(
        || Some(config::SyncConfig::new(url, "old")),
        &client,
        &backoff,
        dir.path(),
    ));
    assert!(!due());

    assert!(resume_sync_with(
        || Some(config::SyncConfig::new(url, "new")),
        &client,
        &backoff,
        dir.path(),
    ));
    assert!(due());
    assert_eq!(client.credentials().token, "new");
    // Sync goes on, so Settings is not read again.
    assert!(!resume_sync_with(
        || panic!("nothing waits"),
        &client,
        &backoff,
        dir.path()
    ));
}

/// The games that waited go up on the tick that sees the new token, not on
/// the idle check up to a minute later. The same token starts nothing.
#[tokio::test]
async fn a_new_token_uploads_the_waiting_games_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::LocalStore::open(dir.path()).await.unwrap();
    store
        .insert_match(test_match("s1", "victory"))
        .await
        .unwrap();
    let (url, server) = site(vec![answer(SUSPENDED), accepted()]);
    let client = client_for(&url, "old");
    let backoff = Arc::new(std::sync::Mutex::new(sync::SyncBackoff::default()));
    let first = upload_once(Some(&client), &backoff, &store, dir.path(), None).await;
    apply_sync_backoff(&backoff, first);
    assert_eq!(first, sync::SyncAttempt::Forbidden);

    let mut sync_task = None;
    for (token, uploads) in [("old", false), ("new", true)] {
        resume_sync_and_upload(
            || Some(config::SyncConfig::new(&url, token)),
            &mut sync_task,
            &backoff,
            &store,
            Some(&client),
            dir.path(),
        );
        assert_eq!(sync_task.is_some(), uploads, "{token}");
    }
    sync_task.take().unwrap().await.unwrap();
    assert!(store.get_unsynced().await.unwrap().is_empty());
    assert_eq!(sync::auth_pause_status(dir.path(), &url, "new"), None);
    assert_eq!(server.join().unwrap(), 2);
}

#[tokio::test]
async fn a_403_on_the_startup_name_fetch_does_not_pause_sync() {
    let dir = tempfile::tempdir().unwrap();
    let (url, server) = site(vec![answer(SUSPENDED)]);
    let client = client_for(&url, "tok");
    let mut config = config::Config {
        data_dir: dir.path().to_path_buf(),
        player_name: None,
        ..config::Config::default()
    };
    fetch_player_name_if_needed(&mut config, &client).await;
    assert_eq!(server.join().unwrap(), 1);
    assert_eq!(
        sync::auth_pause_reason(dir.path(), &url, "tok"),
        Some(sync::AuthPauseReason::Forbidden)
    );
    assert!(!sync_credentials_rejected(dir.path(), Some(&client)));

    // The first upload does not wait, and a token saved before it is used.
    let backoff = std::sync::Mutex::new(startup_backoff(Some(&client), dir.path()));
    assert!(backoff.lock().unwrap().should_attempt(Instant::now()));
    assert!(resume_sync_with(
        || Some(config::SyncConfig::new(&url, "new")),
        &client,
        &backoff,
        dir.path(),
    ));
    assert_eq!(client.credentials().token, "new");
}

#[test]
fn a_refused_token_still_holds_uploads_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let url = "https://crew.example";
    let client = client_for(url, "tok");
    let clock = || startup_backoff(Some(&client), dir.path());
    assert!(clock().should_attempt(Instant::now()));
    sync::write_auth_pause(dir.path(), url, "tok").unwrap();
    assert!(clock().auth_rejected());
    sync::write_delete_pending_pause(dir.path(), url, "tok", None).unwrap();
    assert!(clock().delete_pending());
}
