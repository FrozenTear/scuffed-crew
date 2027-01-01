//! The in-game name fetched from the website while the daemon runs: a slow
//! site costs no Tab, the next Tab uses the name, a failed try is made
//! again, and a refused token reaches the upload clock.

use super::site_name::Fetch;
use super::tests_forbidden_sync::{client_for, site};
use crate::{main_tests::*, *};
use std::time::Duration;

fn config_in(dir: &std::path::Path) -> config::Config {
    config::Config {
        data_dir: dir.to_path_buf(),
        player_names: vec!["SmurfTwo".into()],
        playing_on: Some("frozentear".into()),
        ..config::Config::default()
    }
}

fn named(name: &str) -> (u16, String) {
    (200, format!(r#"{{"player_name":"{name}"}}"#))
}

/// The listener takes the request and answers only after the first Tab.
#[tokio::test]
async fn a_tab_is_stored_while_the_site_is_slow_and_the_next_one_has_the_name() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let config = config_in(dir.path());
    let mut ctx = o8_ctx(dir.path(), true).await;
    ctx.own_names = config.own_player_names();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (release, held) = std::sync::mpsc::channel::<()>();
    let server = std::thread::spawn(move || {
        let (mut sock, _) = listener.accept().unwrap();
        held.recv().unwrap();
        let _ = std::io::Read::read(&mut sock, &mut [0u8; 8192]);
        let body = named("FrozenTear").1;
        let answer = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        std::io::Write::write_all(&mut sock, answer.as_bytes()).unwrap();
    });
    let client = client_for(&url, "tok");
    let fetch = Fetch::new(
        move || Some(client.clone()),
        config,
        None,
        Arc::clone(&ctx.site_name),
    );
    let task = std::cell::RefCell::new(Some(tokio::spawn(fetch.run())));

    let tab = || (o8_analysis(None, Some("Ana")), Some(o8_board(Some("Ana"))));
    let (rows, _) = o8_tabs(&ctx, vec![tab(), tab()], async |ctx, i| {
        if i == 1 {
            assert_eq!(ctx.names_now(), (&["SmurfTwo".to_string()][..], None));
            release.send(()).unwrap();
            let task = task.borrow_mut().take().unwrap();
            task.await.unwrap();
        }
    })
    .await;
    server.join().unwrap();
    let accounts: Vec<_> = rows.iter().map(|row| row.account.as_deref()).collect();
    assert_eq!(accounts, [None, Some("FrozenTear")]);
    let (names, playing_on) = ctx.names_now();
    assert_eq!(names, ["FrozenTear", "SmurfTwo"]);
    assert_eq!(playing_on, Some("FrozenTear"));
}

#[tokio::test]
async fn a_failed_name_request_is_made_again() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), true).await;
    let (url, server) = site(vec![(502, "{}".into()), named("FrozenTear")]);
    let client = client_for(&url, "tok");
    let mut fetch = Fetch::new(
        || Some(client.clone()),
        config_in(dir.path()),
        None,
        Arc::clone(&ctx.site_name),
    );
    let wait = fetch.attempt().await.expect("another try");
    assert!(wait >= Duration::from_secs(10), "{wait:?}");
    assert_eq!(fetch.attempt().await, None, "the site answered");
    assert_eq!(server.join().unwrap(), 2);
    assert_eq!(ctx.names_now().0, ["FrozenTear", "SmurfTwo"]);
}

/// The clock was made before the answer came, so it must learn of it: only
/// a waiting clock looks for a new token in Settings.
#[tokio::test]
async fn a_token_the_name_request_finds_refused_waits_for_a_new_one() {
    let dir = tempfile::tempdir().unwrap();
    let (url, server) = site(vec![(401, "{}".into()), named("FrozenTear")]);
    let client = client_for(&url, "old");
    let backoff = std::sync::Mutex::new(startup_backoff(Some(&client), dir.path()));
    let site_name = Arc::new(SiteName::default());
    let mut fetch = Fetch::new(
        || Some(client.clone()),
        config_in(dir.path()),
        None,
        Arc::clone(&site_name),
    );
    assert!(fetch.attempt().await.is_some());
    assert!(sync_credentials_rejected(dir.path(), Some(&client)));
    assert!(fetch.attempt().await.is_some(), "paused: nothing is sent");
    site_name.tell_refusal(&backoff);
    assert!(backoff.lock().unwrap().auth_rejected());
    assert!(resume_sync_with(
        || Some(config::SyncConfig::new(&url, "new")),
        &client,
        &backoff,
        dir.path(),
    ));
    site_name.tell_refusal(&backoff);
    assert!(!backoff.lock().unwrap().auth_rejected(), "told once");
    assert_eq!(fetch.attempt().await, None);
    assert_eq!(server.join().unwrap(), 2, "one refused, one answered");
}

/// The old token's refusal comes after Settings saved a new one.
#[tokio::test]
async fn a_late_refusal_of_the_old_token_does_not_pause_the_new_one() {
    let dir = tempfile::tempdir().unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let client = client_for(&url, "old");
    let (swap, new) = (client.clone(), config::SyncConfig::new(&url, "new"));
    let server = std::thread::spawn(move || {
        let (mut sock, _) = listener.accept().unwrap();
        let _ = std::io::Read::read(&mut sock, &mut [0u8; 8192]);
        swap.replace_credentials(new);
        let answer = "HTTP/1.1 401 X\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";
        std::io::Write::write_all(&mut sock, answer.as_bytes()).unwrap();
    });
    let asked = super::site_name::ask(&client, dir.path(), true).await;
    server.join().unwrap();
    assert_eq!(asked, Err(sync::SyncAttempt::NoServerCall));
    assert!(!sync_credentials_rejected(dir.path(), Some(&client)));
    assert_eq!(sync::auth_pause_reason(dir.path(), &url, "old"), None);
}

/// Suspended members get a 403 and the next try is an hour away. A new token
/// saved meanwhile is asked with at the next look.
#[tokio::test]
async fn a_new_token_ends_the_hour_after_a_403() {
    let dir = tempfile::tempdir().unwrap();
    let (url, server) = site(vec![(403, "{}".into()), named("FrozenTear")]);
    let client = client_for(&url, "old");
    let site_name = Arc::new(SiteName::default());
    let mut fetch = Fetch::new(
        || Some(client.clone()),
        config_in(dir.path()),
        None,
        Arc::clone(&site_name),
    );
    let minute = Duration::from_secs(60);
    assert_eq!(fetch.attempt().await, Some(minute));
    assert_eq!(fetch.attempt().await, Some(minute), "nothing is sent");
    assert!(site_name.names.get().is_none());
    client.replace_credentials(config::SyncConfig::new(&url, "new"));
    assert_eq!(fetch.attempt().await, None);
    assert!(site_name.names.get().is_some());
    assert_eq!(server.join().unwrap(), 2, "one refused, one answered");
}

/// The seeds were learned under another name, and the open game spent its
/// own-row name reads on the names saved here.
#[tokio::test]
async fn the_name_reaches_the_seeds_and_frees_the_games_name_reads() {
    use detect::own_row::{SeedStore, seed_dir};
    use stat_tracker::account_tag::{MAX_TAG_ATTEMPTS, may_attempt, note_attempt};
    let dir = tempfile::tempdir().unwrap();
    let file = seed_dir(dir.path()).join("seeds.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, r#"{"version":2,"name_hash":"other","trusted":[]}"#).unwrap();
    let seeds = Arc::new(std::sync::Mutex::new(SeedStore::open(dir.path(), None)));
    assert!(file.exists());
    for _ in 0..MAX_TAG_ATTEMPTS {
        note_attempt("name-comes-later");
    }
    let (url, server) = site(vec![named("FrozenTear")]);
    let client = client_for(&url, "tok");
    let mut fetch = Fetch::new(
        || Some(client.clone()),
        config_in(dir.path()),
        Some(seeds),
        Arc::default(),
    );
    assert_eq!(fetch.attempt().await, None);
    assert_eq!(server.join().unwrap(), 1);
    assert!(!file.exists(), "seeds of another name are cleared");
    assert!(may_attempt("name-comes-later", false));
}

/// The daemon's own calls, by their source.
#[test]
fn the_daemon_wires_the_name_the_refusal_and_the_first_hero_pack() {
    let flat = |name| -> String { fn_source(name).split_whitespace().collect() };
    let run = flat("run");
    let fetch = &run[run.find("site_name::Fetch::new(").expect("the fetch")..];
    let fetch = &fetch[..fetch.find(");").unwrap()];
    assert!(fetch.contains("own_name.clone(),Arc::clone(&site_name),"));
    let main_loop = flat("run_loop");
    let tick = &main_loop[main_loop.find("cmd_timer.tick()=>{").expect("the tick")..];
    assert!(
        tick[..400].contains("ctx.site_name.tell_refusal(&sync_backoff);"),
        "told in the command tick"
    );
    assert!(
        flat("between_games")
            .contains("no_portraits:portrait_matcher(&ctx.portrait_matcher).is_empty(),")
    );
}
