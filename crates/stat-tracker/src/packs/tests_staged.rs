//! Hero and bans-picks packs whose pngs do not open are refused before
//! the swap, so a restart does not load garbage.

use super::layout::BANS_PICKS_PACK_NAME;
use super::*;

fn tiny_png(seed: u8) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(1, 1, image::Rgba([seed, 7, 9, 255]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)
        .expect("png");
    out.into_inner()
}

#[tokio::test]
async fn a_hero_pack_whose_png_does_not_open_is_not_installed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let heroes = HeroTemplates::dir_in(dir.path());
    std::fs::create_dir_all(&heroes).unwrap();
    std::fs::write(heroes.join("keep.txt"), b"old").unwrap();
    let good = tiny_png(1);
    let first = pack_bytes(HEROES_PACK_NAME, "1", &[("ana.png", good.as_slice())]);
    let served = serve(
        vec![entry_json(HEROES_PACK_NAME, "1", &first)],
        BTreeMap::from([(HEROES_PACK_NAME.to_string(), (200, first))]),
    );
    assert_eq!(
        sync(&served, dir.path()).await.heroes().clone(),
        PackSync::Installed
    );

    let bad = pack_bytes(HEROES_PACK_NAME, "2", &[("ana.png", b"not a png")]);
    let served = serve(
        vec![entry_json(HEROES_PACK_NAME, "2", &bad)],
        BTreeMap::from([(HEROES_PACK_NAME.to_string(), (200, bad))]),
    );
    assert_eq!(
        sync(&served, dir.path()).await.heroes().clone(),
        PackSync::Failed(PACK_BAD_TEMPLATES.into())
    );
    assert_eq!(std::fs::read(heroes.join("ana.png")).unwrap(), good);
    assert_eq!(stored_versions(dir.path())[HEROES_PACK_NAME], "1");
}

#[tokio::test]
async fn a_bans_picks_pack_whose_png_does_not_open_is_not_installed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let live = dir.path().join(layout::BANS_PICKS_PACK_DIR);
    std::fs::create_dir_all(&live).unwrap();
    std::fs::write(live.join("keep.txt"), b"old").unwrap();
    let bad = pack_bytes(
        BANS_PICKS_PACK_NAME,
        "2",
        &[("ana.png", b"not a png"), ("no-preference.png", b"junk")],
    );
    let served = serve(
        vec![entry_json(BANS_PICKS_PACK_NAME, "2", &bad)],
        BTreeMap::from([(BANS_PICKS_PACK_NAME.to_string(), (200, bad))]),
    );
    let report = sync(&served, dir.path()).await;
    assert_eq!(
        outcome(&report, BANS_PICKS_PACK_NAME),
        &PackSync::Failed(PACK_BAD_TEMPLATES.into())
    );
    assert_eq!(std::fs::read(live.join("keep.txt")).unwrap(), b"old");
    assert!(!live.join("ana.png").exists());
}
