//! Keeping a crop, drawing a game token and forgetting the crops all wait
//! for the owner lock, so a crop cut for one account never lands in the
//! queue of the next one.

use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use scuffed_types::api::training_crops::TrainingCropConsent;

use super::tests_training::{all_consent, consent, png, token};
use super::training_store::{while_owner, write_cached_consent};
use super::*;

const SITE: &str = "https://crew.example";

/// Start `work` on another thread while this one holds the owner lock. It
/// must not finish. Then run `change` (what an owner change does under the
/// lock), let go, and return what `work` gives.
fn after_owner_change<T: Send + 'static>(
    dir: &Path,
    work: impl FnOnce(&Path) -> T + Send + 'static,
    change: impl FnOnce(&Path),
) -> T {
    adopt_training_owner(dir, SITE, "token-a");
    let (started_tx, started) = mpsc::channel();
    let (done_tx, done) = mpsc::channel();
    while_owner(dir, SITE, "token-a", || {
        let path = dir.to_path_buf();
        std::thread::spawn(move || {
            started_tx.send(()).unwrap();
            let _ = done_tx.send(work(&path));
        });
        started.recv().unwrap();
        assert!(
            done.recv_timeout(Duration::from_millis(300)).is_err(),
            "it ran while the owner was being changed"
        );
        change(dir);
    })
    .expect("the owner just adopted");
    done.recv_timeout(Duration::from_secs(30))
        .expect("it runs once the lock is free")
}

/// What [`adopt_training_owner`] drops for a new token.
fn drop_old_account(dir: &Path) {
    clear_training_outbox(dir);
    write_cached_consent(dir, TrainingCropConsent::default()).unwrap();
}

#[test]
fn a_crop_is_not_kept_across_an_owner_change() {
    let dir = tempfile::tempdir().unwrap();
    consent(dir.path(), all_consent());
    let meta = map_name_meta(&token(), 1920, 1080);
    let crop = png(400, 40, false);
    let kept = after_owner_change(
        dir.path(),
        move |dir| keep_training_crop(dir, UploadKind::MapName, meta, crop),
        drop_old_account,
    );
    assert!(!kept, "the old account's consent is gone");
    assert!(!has_queued_crops(dir.path()));
}

#[test]
fn old_game_tokens_are_not_written_back_after_an_owner_change() {
    let dir = tempfile::tempdir().unwrap();
    let old = game_token_for(dir.path(), "s1").unwrap();
    after_owner_change(
        dir.path(),
        |dir| game_token_for(dir, "s2").unwrap(),
        drop_old_account,
    );
    assert_ne!(game_token_for(dir.path(), "s1").unwrap(), old);
}

/// Sign out forgets the crops under the lock too: a crop being kept is
/// written before it, and then dropped, or finds its consent gone.
#[test]
fn forgetting_the_crops_waits_for_the_owner_lock() {
    let dir = tempfile::tempdir().unwrap();
    consent(dir.path(), all_consent());
    after_owner_change(dir.path(), forget_training_crops, |dir| {
        assert_eq!(cached_training_consent(dir), all_consent());
    });
    assert_eq!(
        cached_training_consent(dir.path()),
        TrainingCropConsent::default()
    );
}
