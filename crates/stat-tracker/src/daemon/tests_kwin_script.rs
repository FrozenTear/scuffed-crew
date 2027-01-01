//! The KWin focus script is loaded once, not every 30 s: it is loaded again
//! only when KWin restarted, lost the script, or the script never reported.
//! KWin is played by the other end of a socket pair.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ashpd::zbus;
use futures_util::StreamExt as _;

use super::focus::FocusRead;
use super::focus::kwin::*;

/// What the fake KWin answers, and the calls it got.
#[derive(Default)]
struct FakeKwin {
    owner: &'static str,
    loaded: bool,
    loads: usize,
    unloads: usize,
}

async fn connection(socket: tokio::net::UnixStream, guid: &str) -> zbus::Connection {
    zbus::connection::Builder::authenticated_socket(socket, guid)
        .unwrap()
        .build()
        .await
        .unwrap()
}

/// The daemon's end, and a fake KWin answering on the other one.
async fn fake_kwin() -> (zbus::Connection, Arc<Mutex<FakeKwin>>) {
    let (ours, theirs) = tokio::net::UnixStream::pair().unwrap();
    let guid = "0123456789abcdef0123456789abcdef";
    let (daemon, kwin) = (connection(ours, guid).await, connection(theirs, guid).await);
    let fake = Arc::new(Mutex::new(FakeKwin {
        owner: ":1.7",
        ..FakeKwin::default()
    }));
    let answers = Arc::clone(&fake);
    let mut calls = zbus::MessageStream::from(&kwin);
    tokio::spawn(async move {
        while let Some(Ok(msg)) = calls.next().await {
            let header = msg.header();
            let member = header.member().map(|m| m.as_str().to_string());
            let (owner, loaded) = {
                let mut fake = answers.lock().unwrap();
                let was_loaded = fake.loaded;
                match member.as_deref() {
                    Some("loadScript") => {
                        fake.loads += 1;
                        fake.loaded = true;
                    }
                    Some("unloadScript") => {
                        fake.unloads += 1;
                        fake.loaded = false;
                    }
                    _ => {}
                }
                (fake.owner, was_loaded)
            };
            match member.as_deref() {
                Some("GetNameOwner") => kwin.reply(&header, &owner).await,
                Some("loadScript") => kwin.reply(&header, &3i32).await,
                Some("isScriptLoaded" | "unloadScript") => kwin.reply(&header, &loaded).await,
                _ => kwin.reply(&header, &()).await,
            }
            .unwrap();
        }
    });
    (daemon, fake)
}

fn report(state: &Mutex<KwinState>, class: &str, at: Instant) {
    state
        .lock()
        .unwrap()
        .note_report(parse_kwin_report((class.into(), String::new())), at);
}

#[tokio::test]
async fn the_script_is_loaded_again_only_when_it_does_not_run() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join(SCRIPT_FILE);
    let (bus, kwin) = fake_kwin().await;
    let (state, owner) = (Mutex::new(KwinState::default()), Mutex::new(None));
    let loads = || kwin.lock().unwrap().loads;
    let round = || async { round(&bus, &state, &owner, &script).await.unwrap() };

    round().await;
    assert_eq!(loads(), 1, "the first round loads it");
    assert_eq!(std::fs::read_to_string(&script).unwrap(), kwin_script());
    round().await;
    assert_eq!(loads(), 2, "it never reported: loaded again");

    report(&state, "overwatch.exe", Instant::now());
    for _ in 0..3 {
        round().await;
    }
    assert_eq!(loads(), 2, "it runs: left alone");
    assert_eq!(kwin.lock().unwrap().unloads, 2, "and not unloaded");

    // KWin dropped the script.
    kwin.lock().unwrap().loaded = false;
    round().await;
    assert_eq!(loads(), 3);
    round().await;
    assert_eq!(loads(), 4, "the old copy's report does not vouch for it");

    // KWin restarted: a new owner, whatever it says about the script.
    report(&state, "overwatch.exe", Instant::now());
    round().await;
    assert_eq!(loads(), 4);
    kwin.lock().unwrap().owner = ":1.9";
    round().await;
    assert_eq!(loads(), 5);
    assert_eq!(owner.lock().unwrap().as_deref(), Some(":1.9"));
}

/// A window that stays focused for hours sends no new report. Its one report
/// stays readable while the script runs.
#[tokio::test]
async fn a_running_script_keeps_its_last_report_fresh() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join(SCRIPT_FILE);
    let (bus, _kwin) = fake_kwin().await;
    let (state, owner) = (Mutex::new(KwinState::default()), Mutex::new(None));
    round(&bus, &state, &owner, &script).await.unwrap();
    let now = Instant::now();
    let long_ago = now.checked_sub(KWIN_STALE * 2).expect("uptime");
    report(&state, "overwatch.exe", long_ago);
    assert!(matches!(
        state.lock().unwrap().read(now),
        FocusRead::Unreadable(_)
    ));
    round(&bus, &state, &owner, &script).await.unwrap();
    assert_eq!(
        state.lock().unwrap().read(now),
        FocusRead::Window(vec!["overwatch.exe".into()])
    );
}

/// A report from before a reload says nothing about the new copy: it goes
/// stale as it always did.
#[test]
fn an_old_copys_report_is_not_kept_fresh() {
    let t0 = Instant::now();
    let mut state = KwinState::default();
    assert!(!state.note_running(t0), "no report yet");
    state.note_report(parse_kwin_report(("discord".into(), String::new())), t0);
    state.note_loaded();
    let later = t0 + KWIN_STALE + Duration::from_secs(1);
    assert!(!state.note_running(later));
    assert!(matches!(state.read(later), FocusRead::Unreadable(_)));
    state.note_report(parse_kwin_report(("discord".into(), String::new())), later);
    assert!(state.note_running(later + KWIN_REFRESH));
    // A failed round drops the report, so nothing is left to keep.
    state.note_error("KWin loadScript did not answer".into());
    assert!(!state.note_running(later));
}
