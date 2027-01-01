//! A no to the capture size notice also counts for hero icons that were
//! already waiting: the next pass drops them and sends none. Other kinds
//! and other sizes stay.

use super::*;
use stat_tracker::packs::layout::vision_sizes::{Answer, ScreenSize, asks_path, record_answer};
use sync::UploadKind::{HeroIcon, MapName};

const UW: ScreenSize = ScreenSize::new(3440, 1440);

/// A data dir with one hero icon of each width waiting, and one map name.
fn waiting(widths: &[u32]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    queue_map_crop(dir.path());
    let consent = TrainingCropConsent {
        hero_icon: true,
        map_name: true,
        ..TrainingCropConsent::default()
    };
    std::fs::write(
        dir.path().join("training_crops").join("consent.json"),
        serde_json::to_vec(&consent).unwrap(),
    )
    .unwrap();
    for width in widths {
        let mut meta = sync::hero_icon_meta(*width, 1440, "ana", 0.97, 0.5, "heroes-v2").unwrap();
        meta.game_token = sync::random_token();
        let crop = png(200, 200);
        assert!(sync::keep_training_crop(dir.path(), HeroIcon, meta, crop));
    }
    dir
}

/// Run one pass against a site that reads the consent and fails every
/// upload, so what is not dropped first stays on disk. Returns the request
/// lines.
async fn one_pass(dir: &std::path::Path, connections: usize) -> Vec<String> {
    let (url, server) = site(connections, |line| {
        let answer = if line.starts_with("GET /api/training-crops/consent") {
            let body = r#"{"hero_icon":true,"stat_digits":false,"map_name":false}"#;
            http(200, body)
        } else {
            http(500, r#"{"error":"internal"}"#)
        };
        (std::time::Duration::ZERO, answer)
    });
    let client = sync::SyncClient::new(config::SyncConfig {
        server_url: url,
        token: "tok".into(),
    });
    let mut training = TrainingSched::default();
    training.tick(Some(&client), false, dir, Instant::now());
    training.take_task().unwrap().await.unwrap();
    server.join().unwrap()
}

#[tokio::test]
async fn a_pass_after_a_no_sends_no_waiting_hero_icon() {
    for unreadable in [false, true] {
        let dir = waiting(&[UW.width]);
        if unreadable {
            std::fs::write(asks_path(dir.path()), b"{").unwrap();
        } else {
            record_answer(dir.path(), UW, Answer::Dismissed).unwrap();
        }
        let lines = one_pass(dir.path(), 1).await;
        assert!(lines[0].starts_with("GET "), "{lines:?}");
        assert!(sync::queued_crops(dir.path(), HeroIcon).is_empty());
        assert_eq!(
            sync::training_warning(dir.path()),
            None,
            "no upload was tried"
        );
    }
}

#[tokio::test]
async fn a_pass_without_a_no_still_sends_the_waiting_hero_icon() {
    let dir = waiting(&[UW.width]);
    record_answer(dir.path(), ScreenSize::new(3840, 1600), Answer::Dismissed).unwrap();
    let lines = one_pass(dir.path(), 2).await;
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("POST /api/training-crops?kind=hero_icon")),
        "{lines:?}"
    );
}

#[test]
fn only_hero_icons_of_the_refused_size_are_dropped() {
    // The last width is over what the server takes, so its meta has none.
    let dir = waiting(&[UW.width, 2560, 100_000]);
    let dropped = sync::drop_hero_icons_of_sizes(dir.path(), |w, h| (w, h) == (3440, 1440));
    assert_eq!(dropped, 1);
    let mut left: Vec<_> = sync::queued_crops(dir.path(), HeroIcon)
        .iter()
        .map(|crop| crop.meta.screen_width)
        .collect();
    left.sort();
    assert_eq!(left, [None, Some(2560)]);
    assert_eq!(sync::queued_crops(dir.path(), MapName).len(), 1);
}
