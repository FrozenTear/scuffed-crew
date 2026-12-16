//! Hudson (Season 6) through `handle_capture`: a Tab whose hero authority
//! and career panel name Hudson stores Hudson as a `HeroPack` hero, cuts the
//! career panel `hero_icon` and labels the stat digits, exactly as an older
//! hero does. Torbjorn and Sierra are the controls; the field build
//! labelled their games and not the Hudson ones.
//!
//! A Tab with no hero authority (the 9 Dec Hudson games: the pack's
//! `hudson.png` is not the in-game icon, so no icon read passed its gate)
//! keeps the career panel card unlabeled, one per game, under the same
//! consent, snap and caps, for the site to label. Its stat digits stay
//! unlabeled: a hero held without authority may be the last game's.

use super::super::training_crops::{offer_key, offered};
use super::*;

/// A sure Tab whose own row read and career panel read both name `key`.
fn hero_tab(key: &str) -> FrameAnalysis {
    let mut analysis = sure_tab(Some(key));
    analysis.career_portrait = Some(panel((1600, 200, 1800, 400), key, 0.97));
    analysis
}

#[tokio::test]
async fn a_hudson_tab_cuts_its_hero_icon_and_labels_its_digits_like_torbjorn() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    for (key, display) in [
        ("hudson", "Hudson"),
        ("torbjorn", "Torbjörn"),
        ("sierra", "Sierra"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let ctx = o8_ctx(dir.path(), true).await;
        set_consent(dir.path(), true, true);
        let session = format!("tc-{key}");
        let (recorded, rows) = record_tab(&ctx, &session, hero_tab(key), sure_board()).await;
        assert!(recorded, "{key}");
        assert_eq!(rows, 1, "{key}");
        let stored = ctx.store.get_session_snapshots(&session).await.unwrap();
        assert_eq!(stored[0].hero, display, "{key}: the game hero");

        let digits = || sync::queued_crops(dir.path(), UploadKind::StatDigits).len() == 6;
        assert!(wait_for(digits).await, "{key}: six stat digit cells");
        assert!(crops_settled().await, "{key}: crop tasks finished");
        let icons = sync::queued_crops(dir.path(), UploadKind::HeroIcon);
        assert_eq!(icons.len(), 1, "{key}: one hero icon");
        assert_eq!(icons[0].meta.hero.as_deref(), Some(key), "{key}");
        assert_eq!(icons[0].meta.slot_type.as_deref(), Some("career_panel"));
        let (left, top, side) = TAB_CARD;
        assert_eq!(
            decode(&icons[0].png),
            tab_frame().crop_imm(left, top, side, side).to_rgb8(),
            "{key}: the raw career panel card"
        );
        for crop in sync::queued_crops(dir.path(), UploadKind::StatDigits) {
            assert_eq!(crop.meta.hero.as_deref(), Some(key), "{key}: digit label");
        }
    }
}

/// A panel read that abstained: its best box sits on the card, but no
/// template passed the panel gate (a hero the pack has no real icon for).
fn abstained() -> PanelRead {
    panel((1600, 200, 1800, 400), "sombra", 0.6)
}

/// A Tab offer with this `panel` read and no hero authority, so no hero
/// for the digits either.
fn no_authority(panel: Option<&PanelRead>) -> TabCropSource<'_> {
    TabCropSource {
        hero: None,
        ..source(panel, None)
    }
}

/// The one queued `hero_icon`: unlabeled, the career panel's raw card.
fn assert_one_unlabeled_card(dir: &Path, score: f64) {
    let icons = sync::queued_crops(dir, UploadKind::HeroIcon);
    assert_eq!(icons.len(), 1, "one unlabeled hero icon");
    let meta = &icons[0].meta;
    assert_eq!(meta.hero, None, "no hero label");
    assert_eq!(meta.slot_type.as_deref(), Some("career_panel"));
    assert_eq!(meta.icon_set_version.as_deref(), Some("heroes-v2"));
    assert!((meta.score.unwrap() - score).abs() < 1e-6);
    assert!((meta.margin.unwrap() - 0.5).abs() < 1e-6);
    assert!(sync::game_token_ok(meta.game_token.as_deref().unwrap()));
    let (left, top, side) = TAB_CARD;
    assert_eq!(
        decode(&icons[0].png),
        tab_frame().crop_imm(left, top, side, side).to_rgb8(),
        "the raw career panel card, same size rules"
    );
}

/// The 9 Dec Hudson games: no icon read passed its gate, so there is no
/// authority, and the stored Hudson came from a non-authority source (here
/// the portrait matcher confirming a held Hudson). The Tab now keeps the
/// career panel card unlabeled. Its digits stay unlabeled, by design: a
/// non-authority hero may be the last game's.
#[tokio::test]
async fn a_portrait_only_hudson_keeps_an_unlabeled_hero_icon_and_unlabeled_digits() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), true).await;
    set_consent(dir.path(), true, true);
    let mut analysis = sure_tab(None);
    analysis.portrait_hero = Some(("hudson".to_string(), 0.95));
    analysis.career_portrait = Some(abstained());
    let (recorded, rows) = record_tab_holding(
        &ctx,
        "tc-hudson-portrait",
        analysis,
        sure_board(),
        Some("Hudson"),
    )
    .await;
    assert!(recorded);
    assert_eq!(rows, 1);
    let stored = ctx
        .store
        .get_session_snapshots("tc-hudson-portrait")
        .await
        .unwrap();
    assert_eq!(stored[0].hero, "Hudson");
    let digits = || sync::queued_crops(dir.path(), UploadKind::StatDigits).len() == 6;
    assert!(wait_for(digits).await);
    assert!(crops_settled().await);
    assert_one_unlabeled_card(dir.path(), 0.6);
    for crop in sync::queued_crops(dir.path(), UploadKind::StatDigits) {
        assert_eq!(crop.meta.hero, None, "not an authority read");
    }
}

/// Opt-in only: with `hero_icon` consent off the same Tab keeps no icon
/// (its digits still follow their own consent), and with only `hero_icon`
/// on it keeps the icon and no digits.
#[tokio::test]
async fn no_authority_keeps_no_hero_icon_without_hero_icon_consent() {
    let frame = tab_frame();
    let read = abstained();
    let dir = tempfile::tempdir().unwrap();
    let digits_only = no_authority(Some(&read));
    assert!(!run(dir.path(), "tc-na-none", &frame, no_authority(Some(&read))).await);
    assert!(!sync::has_queued_crops(dir.path()));

    set_consent(dir.path(), false, true);
    assert!(run(dir.path(), "tc-na-digits", &frame, digits_only).await);
    assert!(sync::queued_crops(dir.path(), UploadKind::HeroIcon).is_empty());
    let digits = sync::queued_crops(dir.path(), UploadKind::StatDigits);
    assert_eq!(digits.len(), 6);
    assert!(digits.iter().all(|c| c.meta.hero.is_none()));

    let dir = tempfile::tempdir().unwrap();
    set_consent(dir.path(), true, false);
    assert!(run(dir.path(), "tc-na-icon", &frame, no_authority(Some(&read))).await);
    assert_one_unlabeled_card(dir.path(), 0.6);
    assert!(sync::queued_crops(dir.path(), UploadKind::StatDigits).is_empty());
}

/// One unlabeled card per game: a second Tab with no authority adds none.
/// A later Tab of the game that does name its hero still cuts the labeled
/// card under its own key, as before.
#[tokio::test]
async fn no_authority_keeps_one_unlabeled_card_per_game() {
    let dir = tempfile::tempdir().unwrap();
    set_consent(dir.path(), true, false);
    let frame = tab_frame();
    let read = abstained();
    let session = "tc-na-once";
    assert!(run(dir.path(), session, &frame, no_authority(Some(&read))).await);
    assert!(!run(dir.path(), session, &frame, no_authority(Some(&read))).await);
    assert_one_unlabeled_card(dir.path(), 0.6);
    // Another game keeps its own.
    assert!(run(dir.path(), "tc-na-other", &frame, no_authority(Some(&read))).await);
    assert_eq!(
        sync::queued_crops(dir.path(), UploadKind::HeroIcon).len(),
        2
    );
    let good = panel((1600, 200, 1800, 400), "hudson", 0.97);
    assert!(
        run(
            dir.path(),
            session,
            &frame,
            source(Some(&good), Some("hudson"))
        )
        .await
    );
    let heroes: Vec<_> = sync::queued_crops(dir.path(), UploadKind::HeroIcon)
        .into_iter()
        .map(|c| c.meta.hero)
        .collect();
    assert_eq!(heroes.len(), 3);
    assert_eq!(
        heroes
            .iter()
            .filter(|h| h.as_deref() == Some("hudson"))
            .count(),
        1
    );
}

/// The geometry guards hold for an unlabeled card: no panel read (ocr-v1,
/// no pack), a box past the frame, or a box with no card edge in reach
/// keeps nothing, and a miss releases nothing it did not claim.
#[tokio::test]
async fn no_authority_with_no_box_or_no_card_keeps_none() {
    let dir = tempfile::tempdir().unwrap();
    set_consent(dir.path(), true, false);
    let frame = tab_frame();
    let outside = panel((1800, 200, 2000, 400), "sombra", 0.6);
    let off_card = panel((1500, 100, 1800, 400), "sombra", 0.6);
    for (i, read) in [None, Some(&outside), Some(&off_card)]
        .into_iter()
        .enumerate()
    {
        let session = format!("tc-na-miss-{i}");
        assert!(
            !run(dir.path(), &session, &frame, no_authority(read)).await,
            "case {i}"
        );
        assert!(!offered(&offer_key(&session, UploadKind::HeroIcon, "")));
    }
    // A frame with no card where the box points.
    let blank = DynamicImage::ImageRgb8(RgbImage::from_pixel(1920, 1080, Rgb([GAP_LUMA; 3])));
    let read = abstained();
    assert!(!run(dir.path(), "tc-na-blank", &blank, no_authority(Some(&read))).await);
    assert!(!sync::has_queued_crops(dir.path()));
}

/// The own row and the panel named different heroes, so there is no
/// authority: the card is verified by the snap and kept unlabeled, never
/// with the panel's hero.
#[tokio::test]
async fn a_disagreeing_own_row_and_panel_keep_the_card_unlabeled() {
    let dir = tempfile::tempdir().unwrap();
    set_consent(dir.path(), true, false);
    let frame = tab_frame();
    let read = panel((1600, 200, 1800, 400), "ana", 0.97);
    assert!(read.accepted().is_some(), "the panel alone passed its gate");
    assert!(
        run(
            dir.path(),
            "tc-na-disagree",
            &frame,
            no_authority(Some(&read))
        )
        .await
    );
    assert_one_unlabeled_card(dir.path(), 0.97);
}
