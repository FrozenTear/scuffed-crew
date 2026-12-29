//! The keeper's check for newer packs once every pack is settled
//! ([`PackKeeper::check_for_updates`]), against the fake site.

use super::*;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

const HOUR: Duration = Duration::from_secs(3600);
const NEWER: &str = "154088.2";

/// [`rig`] with an hourly check and no jitter; `game_on` stands for the
/// daemon's "a game is in progress".
fn checking_rig(
    base: &str,
    dir: &Path,
    max_naps: usize,
    on_nap: impl FnMut(usize) -> Nap + Send + 'static,
    game_on: &Arc<AtomicBool>,
) -> Rig {
    let mut rig = rig(base, dir, None, max_naps, on_nap);
    let game_on = Arc::clone(game_on);
    rig.keeper.check_for_updates(Recheck {
        every: HOUR,
        jitter: Duration::ZERO,
        game_on: Box::new(move || game_on.load(SeqCst)),
    });
    rig
}

/// Every pack at its first version, and the list with heroes-v2 at
/// [`NEWER`] once `published` is set. Its tar is `newer_body(asked)` for
/// the n-th download of it after that.
fn site_with_a_newer_heroes_v2(
    published: &Arc<AtomicBool>,
    newer_body: impl Fn(usize, &[u8]) -> Vec<u8> + Send + 'static,
) -> (Served, PackContents) {
    site_answering_a_newer_heroes_v2(published, move |nth, tar| {
        Some((200, newer_body(nth, tar), None))
    })
}

/// [`site_with_a_newer_heroes_v2`], with the n-th download of the newer
/// tar answered by `answer(n, tar)`: status, body and `Retry-After`.
fn site_answering_a_newer_heroes_v2(
    published: &Arc<AtomicBool>,
    answer: impl Fn(usize, &[u8]) -> Answer + Send + 'static,
) -> (Served, PackContents) {
    let (list, files, contents) = all_packs();
    let newer_tar = build_pack("heroes-v2.tar", NEWER, &contents["heroes-v2.tar"]);
    let newer_list: Vec<serde_json::Value> = list
        .iter()
        .map(|entry| {
            if entry["name"] == "heroes-v2.tar" {
                entry_json("heroes-v2.tar", NEWER, &newer_tar)
            } else {
                entry.clone()
            }
        })
        .collect();
    let (list, newer_list) = (
        serde_json::to_vec(&list).unwrap(),
        serde_json::to_vec(&newer_list).unwrap(),
    );
    let published = Arc::clone(published);
    let newer_from = Arc::new(Mutex::new(None::<usize>));
    let served = serve_script(move |path, asked| {
        if !published.load(SeqCst) {
            return healthy(&list, &files, path);
        }
        if path == LIST_PATH {
            return Some((200, newer_list.clone(), None));
        }
        if path.ends_with("/heroes-v2.tar") {
            let first = *newer_from.lock().unwrap().get_or_insert(asked);
            return answer(asked - first, &newer_tar);
        }
        healthy(&list, &files, path)
    });
    (served, contents)
}

fn fetched(served: &Served, name: &str) -> usize {
    requests(served)
        .iter()
        .filter(|path| path.ends_with(&format!("/{name}")))
        .count()
}

#[tokio::test]
async fn a_newer_version_published_after_settle_is_installed_on_the_next_check() {
    let published = Arc::new(AtomicBool::new(false));
    let (served, contents) = site_with_a_newer_heroes_v2(&published, |_, tar| tar.to_vec());
    let dir = tempfile::tempdir().expect("tempdir");
    let game_on = Arc::new(AtomicBool::new(false));
    let (now_published, paths) = (Arc::clone(&published), Arc::clone(&served.requested));
    let sent_by_nap = Arc::new(Mutex::new(Vec::new()));
    let sent = Arc::clone(&sent_by_nap);
    let on_nap = move |_| -> Nap {
        sent.lock().unwrap().push(paths.lock().unwrap().len());
        now_published.store(true, SeqCst);
        Box::pin(std::future::ready(()))
    };
    let mut job = checking_rig(&served.base, dir.path(), 2, on_nap, &game_on);
    let installed = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&installed);
    job.keeper
        .on_installed(move |pack| seen.lock().unwrap().push(pack.clone()));
    let (finished, waits) = job.run().await;

    assert!(!finished, "a checking keeper does not return");
    assert_eq!(waits, [HOUR, HOUR, HOUR], "settled: one check an hour");
    assert_all_installed(dir.path(), &contents);
    assert_eq!(stored_versions(dir.path())["heroes-v2.tar"], NEWER);
    // the first check reads the list and downloads the one changed pack,
    // the second reads the list only
    let first = sent_by_nap.lock().unwrap()[0];
    assert_eq!(*sent_by_nap.lock().unwrap(), [first, first + 2]);
    assert_eq!(requests(&served).len(), first + 3);
    assert_eq!(list_requests(&served), 3);
    assert_eq!(fetched(&served, "heroes-v2.tar"), 2);
    assert_eq!(fetched(&served, "rank-v1.tar"), 1);
    // the install hook saw the newer pack, once
    let installed = installed.lock().unwrap();
    let last = installed.last().expect("installs");
    assert_eq!((last.name, last.version.as_str()), ("heroes-v2.tar", NEWER));
    let names: Vec<&str> = installed.iter().map(|pack| pack.name).collect();
    assert_eq!(
        names[..names.len() - 1],
        pack_names()[..],
        "every pack once"
    );
    assert_eq!(installed.len(), PACKS.len() + 1);
}

#[tokio::test]
async fn a_check_waits_while_a_game_is_in_progress() {
    let published = Arc::new(AtomicBool::new(false));
    let (served, contents) = site_with_a_newer_heroes_v2(&published, |_, tar| tar.to_vec());
    let dir = tempfile::tempdir().expect("tempdir");
    let game_on = Arc::new(AtomicBool::new(true));
    let (playing, paths) = (Arc::clone(&game_on), Arc::clone(&served.requested));
    let now_published = Arc::clone(&published);
    let sent_by_nap = Arc::new(Mutex::new(Vec::new()));
    let sent = Arc::clone(&sent_by_nap);
    let on_nap = move |nap| -> Nap {
        sent.lock().unwrap().push(paths.lock().unwrap().len());
        now_published.store(true, SeqCst);
        if nap == 2 {
            // the game ends during the second wait for it
            playing.store(false, SeqCst);
        }
        Box::pin(std::future::ready(()))
    };
    let (finished, waits) = checking_rig(&served.base, dir.path(), 3, on_nap, &game_on)
        .run()
        .await;

    assert!(!finished);
    let game_wait = secs(60);
    assert_eq!(waits, [HOUR, game_wait, game_wait, HOUR]);
    // nothing is sent while the game runs, though a newer pack is listed
    let first = sent_by_nap.lock().unwrap()[0];
    assert_eq!(*sent_by_nap.lock().unwrap(), [first, first, first]);
    // then the check: the list and the changed pack
    assert_eq!(requests(&served).len(), first + 2);
    assert_all_installed(dir.path(), &contents);
    assert_eq!(stored_versions(dir.path())["heroes-v2.tar"], NEWER);
}

#[tokio::test]
async fn a_download_that_did_not_match_the_list_is_tried_again_at_the_next_check() {
    let published = Arc::new(AtomicBool::new(false));
    // the first download of the newer pack is cut short, the next is whole
    let (served, contents) = site_with_a_newer_heroes_v2(&published, |nth, tar| {
        if nth == 0 {
            tar[..tar.len() / 2].to_vec()
        } else {
            tar.to_vec()
        }
    });
    let dir = tempfile::tempdir().expect("tempdir");
    let game_on = Arc::new(AtomicBool::new(false));
    let now_published = Arc::clone(&published);
    let on_nap = move |_| -> Nap {
        now_published.store(true, SeqCst);
        Box::pin(std::future::ready(()))
    };
    let (finished, waits) = checking_rig(&served.base, dir.path(), 6, on_nap, &game_on)
        .run()
        .await;

    assert!(!finished);
    // the check refuses it, and the tries after it skip it (the list is
    // unchanged) until the next check, an hour after the last: the last
    // retry's wait is cut short to meet it
    assert_eq!(
        waits,
        [
            HOUR,
            secs(60),
            secs(300),
            secs(900),
            secs(1800),
            secs(540),
            HOUR
        ]
    );
    assert_eq!(fetched(&served, "heroes-v2.tar"), 3);
    assert_all_installed(dir.path(), &contents);
    assert_eq!(stored_versions(dir.path())["heroes-v2.tar"], NEWER);
}

#[test]
fn the_check_jitter_stays_within_its_bound_and_varies() {
    use keeper_run::random_up_to;
    assert_eq!(random_up_to(Duration::ZERO), Duration::ZERO);
    let draws: Vec<Duration> = (0..200).map(|_| random_up_to(RECHECK_JITTER)).collect();
    assert!(draws.iter().all(|draw| *draw <= RECHECK_JITTER));
    assert!(draws.iter().any(|draw| *draw != draws[0]), "random");
    let hourly = Recheck::hourly(|| false);
    assert_eq!(
        (hourly.every, hourly.jitter),
        (RECHECK_EVERY, RECHECK_JITTER)
    );
    assert!(!(hourly.game_on)());
}

#[tokio::test]
async fn each_settled_wait_is_the_interval_plus_at_most_the_jitter() {
    let published = Arc::new(AtomicBool::new(false));
    let (served, _) = site_with_a_newer_heroes_v2(&published, |_, tar| tar.to_vec());
    let dir = tempfile::tempdir().expect("tempdir");
    let mut job = rig(&served.base, dir.path(), None, 5, no_nap);
    job.keeper.check_for_updates(Recheck {
        every: HOUR,
        jitter: RECHECK_JITTER,
        game_on: Box::new(|| false),
    });
    let (finished, waits) = job.run().await;
    assert!(!finished);
    assert_eq!(waits.len(), 6);
    for wait in &waits {
        assert!(*wait >= HOUR && *wait <= HOUR + RECHECK_JITTER, "{wait:?}");
    }
    assert!(waits.iter().any(|wait| *wait != waits[0]), "{waits:?}");
}

#[tokio::test]
async fn a_check_sooner_than_the_list_max_age_still_reads_the_list() {
    // checks 10 minutes apart: the list kept from the last try is younger
    // than LIST_MAX_AGE_SECS, and a check reads it again all the same
    let published = Arc::new(AtomicBool::new(false));
    let (served, contents) = site_with_a_newer_heroes_v2(&published, |_, tar| tar.to_vec());
    let dir = tempfile::tempdir().expect("tempdir");
    let now_published = Arc::clone(&published);
    let on_nap = move |_| -> Nap {
        now_published.store(true, SeqCst);
        Box::pin(std::future::ready(()))
    };
    let mut job = rig(&served.base, dir.path(), None, 1, on_nap);
    let every = secs(600);
    assert!(every < secs(LIST_MAX_AGE_SECS));
    job.keeper.check_for_updates(Recheck {
        every,
        jitter: Duration::ZERO,
        game_on: Box::new(|| false),
    });
    let (finished, waits) = job.run().await;
    assert!(!finished);
    assert_eq!(waits, [every, every]);
    assert_eq!(list_requests(&served), 2);
    assert_all_installed(dir.path(), &contents);
    assert_eq!(stored_versions(dir.path())["heroes-v2.tar"], NEWER);
}

/// A keeper with a check every `every` and no jitter, whose naps set
/// `published` and are over at once.
fn publishing_rig(
    served: &Served,
    dir: &Path,
    every: Duration,
    max_naps: usize,
    published: &Arc<AtomicBool>,
) -> Rig {
    let now_published = Arc::clone(published);
    let on_nap = move |_| -> Nap {
        now_published.store(true, SeqCst);
        Box::pin(std::future::ready(()))
    };
    let mut rig = rig(&served.base, dir, None, max_naps, on_nap);
    rig.keeper.check_for_updates(Recheck {
        every,
        jitter: Duration::ZERO,
        game_on: Box::new(|| false),
    });
    rig
}

#[tokio::test]
async fn a_429_during_a_check_keeps_its_wait_past_the_next_check() {
    let published = Arc::new(AtomicBool::new(false));
    // the first download of the newer pack is a 429 that asks for 100 s
    let (served, contents) = site_answering_a_newer_heroes_v2(&published, |nth, tar| {
        if nth == 0 {
            let body = br#"{"error":"rate_limited","retry_after":100}"#.to_vec();
            Some((429, body, None))
        } else {
            Some((200, tar.to_vec(), None))
        }
    });
    let dir = tempfile::tempdir().expect("tempdir");
    let (finished, waits) = publishing_rig(&served, dir.path(), secs(60), 3, &published)
        .run()
        .await;

    assert!(!finished);
    // the 429's wait is the site's, though a check falls due 60 s after
    // the last one; then one request per try: the list, and the paced gap
    // before the download
    assert_eq!(
        waits,
        [secs(60), secs(100) + TEST_JITTER, secs(10), secs(60)]
    );
    assert_all_installed(dir.path(), &contents);
    assert_eq!(stored_versions(dir.path())["heroes-v2.tar"], NEWER);
}

#[tokio::test]
async fn a_retry_cut_short_to_meet_a_check_still_waits_the_floor() {
    let published = Arc::new(AtomicBool::new(false));
    // the first download of the newer pack is cut short, the next is whole
    let (served, contents) = site_with_a_newer_heroes_v2(&published, |nth, tar| {
        if nth == 0 {
            tar[..tar.len() / 2].to_vec()
        } else {
            tar.to_vec()
        }
    });
    let dir = tempfile::tempdir().expect("tempdir");
    let (finished, waits) = publishing_rig(&served, dir.path(), secs(62), 3, &published)
        .run()
        .await;

    assert!(!finished);
    // the second retry would wait 300 s, cut to the 2 s left before the
    // check falls due, and no wait is under RETRY_FLOOR_SECS
    assert_eq!(
        waits,
        [secs(62), secs(60), secs(RETRY_FLOOR_SECS), secs(62)]
    );
    assert_eq!(fetched(&served, "heroes-v2.tar"), 3);
    assert_all_installed(dir.path(), &contents);
    assert_eq!(stored_versions(dir.path())["heroes-v2.tar"], NEWER);
}

#[tokio::test]
async fn after_a_settled_check_the_next_failure_waits_the_first_step() {
    // the list read of the first and of the second check fails
    let (list, files, _) = all_packs_for_script();
    let served = serve_script(move |path, asked| {
        if path == LIST_PATH && (asked == 1 || asked == 3) {
            return Some((500, br#"{"error":"internal"}"#.to_vec(), None));
        }
        healthy(&list, &files, path)
    });
    let dir = tempfile::tempdir().expect("tempdir");
    let game_on = Arc::new(AtomicBool::new(false));
    let logs = capture_logs();
    let (finished, waits) = checking_rig(&served.base, dir.path(), 3, no_nap, &game_on)
        .run()
        .await;
    let logs = logs.text();

    assert!(!finished);
    // each failure is the first since the keeper last settled: 1 min,
    // not the 5 min a second failure in a row waits
    assert_eq!(waits, [HOUR, secs(60), HOUR, secs(60)]);
    assert_eq!(list_requests(&served), 4);
    // the keeper goes on checking, and its log line says so
    let done = lines_with(&logs, SAID_DONE_CHECKING);
    assert_eq!(done.len(), 1, "{logs}");
    assert!(done[0].contains("tries=2"), "{logs}");
    assert!(lines_with(&logs, "stopped retrying").is_empty(), "{logs}");
}

const SAID_DONE_CHECKING: &str =
    "reader pack sync finished; every listed pack is current; the next check is in about an hour";

#[tokio::test]
async fn an_inner_manifest_mismatch_is_not_retried_at_the_next_check() {
    let (list, files, contents) = all_packs();
    let bad = finish_tar(ustar_file(
        "manifest.json",
        &manifest_json("heroes-v2.tar", NEWER, &[]),
    ));
    let newer_list: Vec<serde_json::Value> = list
        .iter()
        .map(|entry| {
            if entry["name"] == "heroes-v2.tar" {
                entry_json("heroes-v2.tar", NEWER, &bad)
            } else {
                entry.clone()
            }
        })
        .collect();
    let published = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&published);
    let (list, newer_list) = (
        serde_json::to_vec(&list).unwrap(),
        serde_json::to_vec(&newer_list).unwrap(),
    );
    let served = serve_script(move |path, _| {
        if !flag.load(SeqCst) {
            return healthy(&list, &files, path);
        }
        if path == LIST_PATH {
            return Some((200, newer_list.clone(), None));
        }
        if path.ends_with("/heroes-v2.tar") {
            return Some((200, bad.clone(), None));
        }
        healthy(&list, &files, path)
    });
    let dir = tempfile::tempdir().expect("tempdir");
    let game_on = Arc::new(AtomicBool::new(false));
    let now_published = Arc::clone(&published);
    let on_nap = move |_| -> Nap {
        now_published.store(true, SeqCst);
        Box::pin(std::future::ready(()))
    };
    let (finished, waits) = checking_rig(&served.base, dir.path(), 3, on_nap, &game_on)
        .run()
        .await;
    assert!(!finished);
    assert_eq!(
        fetched(&served, "heroes-v2.tar"),
        2,
        "first install, then one refused download; later checks skip it"
    );
    assert!(waits.contains(&HOUR), "later checks still run: {waits:?}");
    assert_eq!(
        stored_versions(dir.path())["heroes-v2.tar"],
        "154088.1",
        "the old pack stays"
    );
    let _ = contents;
}

#[tokio::test]
async fn a_retry_of_a_check_waits_while_a_game_is_in_progress() {
    let published = Arc::new(AtomicBool::new(false));
    let (served, contents) = site_with_a_newer_heroes_v2(&published, |nth, tar| {
        if nth == 0 {
            tar[..tar.len() / 2].to_vec()
        } else {
            tar.to_vec()
        }
    });
    let dir = tempfile::tempdir().expect("tempdir");
    let game_on = Arc::new(AtomicBool::new(false));
    let (playing, now_published) = (Arc::clone(&game_on), Arc::clone(&published));
    let on_nap = move |nap| -> Nap {
        now_published.store(true, SeqCst);
        if nap == 1 {
            // the first check ran; a game starts before the retry
            playing.store(true, SeqCst);
        }
        if nap == 3 {
            playing.store(false, SeqCst);
        }
        Box::pin(std::future::ready(()))
    };
    let (finished, waits) = checking_rig(&served.base, dir.path(), 8, on_nap, &game_on)
        .run()
        .await;
    assert!(!finished);
    let game_wait = secs(60);
    assert!(
        waits.contains(&game_wait),
        "a retry waits for the game: {waits:?}"
    );
    assert_eq!(stored_versions(dir.path())["heroes-v2.tar"], NEWER);
    assert_all_installed(dir.path(), &contents);
}

#[tokio::test]
async fn a_due_check_does_not_cut_a_paced_gap() {
    let (list, files, contents) = all_packs();
    let newer_v2 = build_pack("heroes-v2.tar", NEWER, &contents["heroes-v2.tar"]);
    let newer_1080 = build_pack("heroes-v2-1080.tar", NEWER, &contents["heroes-v2-1080.tar"]);
    let newer_list: Vec<serde_json::Value> = list
        .iter()
        .map(|entry| match entry["name"].as_str() {
            Some("heroes-v2.tar") => entry_json("heroes-v2.tar", NEWER, &newer_v2),
            Some("heroes-v2-1080.tar") => entry_json("heroes-v2-1080.tar", NEWER, &newer_1080),
            _ => entry.clone(),
        })
        .collect();
    let published = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&published);
    let (list, newer_list) = (
        serde_json::to_vec(&list).unwrap(),
        serde_json::to_vec(&newer_list).unwrap(),
    );
    let served = serve_script(move |path, asked| {
        if path.ends_with("/heroes-v2.tar") && asked == 0 {
            let body = br#"{"error":"rate_limited","retry_after":1}"#.to_vec();
            return Some((429, body, None));
        }
        if flag.load(SeqCst) {
            if path == LIST_PATH {
                return Some((200, newer_list.clone(), None));
            }
            if path.ends_with("/heroes-v2.tar") {
                return Some((200, newer_v2.clone(), None));
            }
            if path.ends_with("/heroes-v2-1080.tar") {
                return Some((200, newer_1080.clone(), None));
            }
        }
        healthy(&list, &files, path)
    });
    let dir = tempfile::tempdir().expect("tempdir");
    let published_on_nap = Arc::clone(&published);
    let on_nap = move |nap| -> Nap {
        // Publish only after the first install has settled (the 25 s wait).
        if nap >= 17 {
            published_on_nap.store(true, SeqCst);
        }
        Box::pin(std::future::ready(()))
    };
    let mut rig = rig(&served.base, dir.path(), None, 28, on_nap);
    rig.keeper.check_for_updates(Recheck {
        every: secs(25),
        jitter: Duration::ZERO,
        game_on: Box::new(|| false),
    });
    let (finished, waits) = rig.run().await;
    assert!(!finished);
    let after_settle: Vec<_> = waits
        .iter()
        .copied()
        .skip_while(|wait| *wait != secs(25))
        .collect();
    assert!(
        after_settle
            .iter()
            .any(|wait| *wait == secs(PACED_GAP_SECS)),
        "a check after settle still waits the paced gap: {waits:?}"
    );
    assert!(
        !after_settle.contains(&secs(RETRY_FLOOR_SECS)),
        "a due check must not cut the paced gap to the floor: {waits:?}"
    );
    assert_eq!(stored_versions(dir.path())["heroes-v2.tar"], NEWER);
    assert_eq!(stored_versions(dir.path())["heroes-v2-1080.tar"], NEWER);
}
