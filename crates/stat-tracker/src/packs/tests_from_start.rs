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

/// `ocr = "off"` waits at startup for this signal: a site that is down must
/// send it at once.
#[tokio::test]
async fn a_site_that_is_down_ends_the_first_try_at_once() {
    let dir = tempfile::tempdir().expect("tempdir");
    let closed = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let base = format!("http://{}", closed.local_addr().expect("addr"));
    drop(closed);
    let Rig {
        mut keeper, parked, ..
    } = rig(&base, dir.path(), None, 0, no_nap);
    let first = keeper.first_try_done();
    tokio::select! {
        () = keeper.run_from_start() => panic!("it keeps trying"),
        () = parked.notified() => {}
    }
    let first = first.await.expect("sent");
    assert_eq!(first.missing, pack_names());
    assert_eq!(first.next_try_in, Some(secs(60)));
}
