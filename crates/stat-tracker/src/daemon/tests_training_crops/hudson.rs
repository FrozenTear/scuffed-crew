//! Hudson (Season 6) through `handle_capture`: a Tab whose hero authority
//! and career panel name Hudson stores Hudson as a `HeroPack` hero, cuts the
//! career panel `hero_icon` and labels the stat digits, exactly as an older
//! hero does. Torbjorn and Sierra are the controls; the field build
//! labelled their games and not the Hudson ones. A Hudson read only from the
//! portrait matcher (no authority) is stored but labels nothing, which is
//! the field symptom.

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

/// The 9 Dec Hudson games: no icon read passed its gate, so there is no
/// authority, and the stored Hudson came from a non-authority source (here
/// the portrait matcher confirming a held Hudson). That Tab keeps its
/// digits unlabelled and cuts no hero icon, by design: a non-authority hero
/// may be the last game's.
#[tokio::test]
async fn a_portrait_only_hudson_is_stored_but_labels_no_crop() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), true).await;
    set_consent(dir.path(), true, true);
    let mut analysis = sure_tab(None);
    analysis.portrait_hero = Some(("hudson".to_string(), 0.95));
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
    assert!(sync::queued_crops(dir.path(), UploadKind::HeroIcon).is_empty());
    for crop in sync::queued_crops(dir.path(), UploadKind::StatDigits) {
        assert_eq!(crop.meta.hero, None, "not an authority read");
    }
}
