//! The daemon's background job from its first request
//! ([`PackKeeper::run_from_start`]), against the fake site.

use super::*;

/// The daemon loads its portraits before this job runs, so it must hear of
/// the hero pack as of any other, and before the other downloads.
#[tokio::test]
async fn the_job_installs_the_hero_pack_first_and_reports_every_install() {
    let (list, files, contents) = all_packs();
    let served = serve(list, files);
    let dir = tempfile::tempdir().expect("tempdir");
    let mut keeper = rig(&served.base, dir.path(), None, 8, no_nap).keeper;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (hook_seen, paths) = (seen.clone(), served.requested.clone());
    keeper.on_installed(move |pack| {
        let asked = paths.lock().unwrap().len();
        hook_seen.lock().unwrap().push((pack.name, asked));
    });
    let first = keeper.first_try_done();
    keeper.run_from_start().await;
    assert_eq!(requests(&served), list_then(&pack_names()));
    assert_all_installed(dir.path(), &contents);
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen[0], (HEROES_PACK_NAME, 2), "told before the others");
    let names: Vec<_> = seen.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, pack_names(), "once each");
    assert!(first.await.expect("sent").missing.is_empty());
}

/// `ocr = "off"` waits at startup for this signal. With no pack list there
/// is nothing to wait for: it ends at once, also when the next try is soon.
#[tokio::test]
async fn a_first_try_without_a_pack_list_ends_the_wait_at_once() {
    let closed = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let down = format!("http://{}", closed.local_addr().expect("addr"));
    drop(closed);
    let limited = serve_script(|_, _| {
        let body = br#"{"error":"rate_limited","retry_after":7}"#;
        Some((429, body.to_vec(), Some(7)))
    });
    for (what, base, busy, wait) in [
        ("down", &down, false, secs(60)),
        ("429", &limited.base, false, secs(7) + TEST_JITTER),
        ("busy lock", &limited.base, true, secs(5)),
    ] {
        let dir = tempfile::tempdir().expect("tempdir");
        let _lock = busy.then(|| {
            SyncLock::try_acquire(dir.path())
                .expect("lock")
                .expect("free")
        });
        let Rig {
            mut keeper,
            parked,
            naps,
        } = rig(base, dir.path(), None, 0, no_nap);
        let first = keeper.first_try_done();
        tokio::select! {
            () = keeper.run_from_start() => panic!("{what}: it keeps trying"),
            () = parked.notified() => {}
        }
        assert!(first.await.is_err(), "{what}: closed");
        assert_eq!(*naps.lock().unwrap(), [wait], "{what}");
    }
}

/// The list came and heroes-v1 is in place, then a download gets a 429: the
/// rest can still arrive in time, so the signal says when.
#[tokio::test]
async fn a_429_after_the_list_still_says_when_the_next_try_is() {
    let (list, files, _) = all_packs_for_script();
    let served = serve_script(move |path, asked| {
        if path.ends_with("/heroes-v2.tar") && asked == 0 {
            let body = br#"{"error":"rate_limited","retry_after":7}"#;
            return Some((429, body.to_vec(), Some(7)));
        }
        healthy(&list, &files, path)
    });
    let dir = tempfile::tempdir().expect("tempdir");
    let Rig {
        mut keeper, parked, ..
    } = rig(&served.base, dir.path(), None, 0, no_nap);
    let first = keeper.first_try_done();
    tokio::select! {
        () = keeper.run_from_start() => panic!("it keeps trying"),
        () = parked.notified() => {}
    }
    let first = first.await.expect("sent");
    assert_eq!(first.missing, pack_names()[1..].to_vec());
    assert_eq!(first.next_try_in, Some(secs(7) + TEST_JITTER));
}
