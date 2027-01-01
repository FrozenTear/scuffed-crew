//! Packs their own reader cannot load are refused before the swap, so a
//! restart does not load garbage.

use super::layout::BANS_PICKS_PACK_NAME;
use super::*;

fn tiny_png(seed: u8) -> Vec<u8> {
    let img = image::RgbaImage::from_fn(16, 16, |x, y| {
        image::Rgba([seed, 8 * x as u8, 8 * y as u8, 255])
    });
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

/// Files the layout allows and the reader cannot use. An install that did
/// not ask the reader would put them in place of a pack that loads.
#[tokio::test]
async fn a_pack_its_reader_cannot_load_does_not_replace_a_good_one() {
    let letters = sample_files(layout::NAMES_PACK_NAME);
    let cases = [
        // An atlas that lists no letters.
        (
            layout::MAPS_PACK_NAME,
            pack_bytes(
                layout::MAPS_PACK_NAME,
                "9",
                &[("atlas.json", b"{}"), ("g0041.png", tiny_png(1).as_slice())],
            ),
        ),
        // No DEFEAT word.
        (
            layout::WORDS_PACK_NAME,
            pack_bytes(
                layout::WORDS_PACK_NAME,
                "9",
                &[("accolade_victory.png", tiny_png(1).as_slice())],
            ),
        ),
        // A manifest without the reader's settings.
        (
            layout::NAMES_PACK_NAME,
            build_pack(layout::NAMES_PACK_NAME, "9", &letters),
        ),
    ];
    for (name, bad) in cases {
        let dir = tempfile::tempdir().expect("tempdir");
        let (good, good_tar) = sample_pack(name, "1");
        let served = serve(
            vec![entry_json(name, "1", &good_tar)],
            BTreeMap::from([(name.to_string(), (200, good_tar))]),
        );
        let report = sync(&served, dir.path()).await;
        assert_eq!(outcome(&report, name), &PackSync::Installed, "{name}");

        let served = serve(
            vec![entry_json(name, "9", &bad)],
            BTreeMap::from([(name.to_string(), (200, bad))]),
        );
        let report = sync(&served, dir.path()).await;
        assert_eq!(
            outcome(&report, name),
            &PackSync::Failed(PACK_BAD_TEMPLATES.into()),
            "{name}"
        );
        let live = pack_spec(name).unwrap().dir_in(dir.path());
        for (path, bytes) in &good {
            assert_eq!(
                &std::fs::read(live.join(path)).unwrap(),
                bytes,
                "{name}: {path}"
            );
        }
        assert_eq!(stored_versions(dir.path())[name], "1");
    }
}

/// The reader drops a v2 hero pack that misses a class heroes-v1 has, so
/// such a pack must not take the place of a complete one.
#[tokio::test]
async fn a_v2_hero_pack_that_misses_a_v1_class_does_not_replace_a_full_one() {
    for name in [
        layout::HEROES_PORTRAIT_PACK_NAME,
        layout::HEROES_PORTRAIT_1080_PACK_NAME,
    ] {
        let (good, good_tar) = sample_pack(name, "1");
        let (_, v1_tar) = sample_pack(HEROES_PACK_NAME, "1");
        let site = |version: &str, v2: Vec<u8>| {
            serve(
                vec![
                    entry_json(HEROES_PACK_NAME, "1", &v1_tar),
                    entry_json(name, version, &v2),
                ],
                BTreeMap::from([
                    (HEROES_PACK_NAME.to_string(), (200, v1_tar.clone())),
                    (name.to_string(), (200, v2)),
                ]),
            )
        };
        let dir = tempfile::tempdir().expect("tempdir");
        let report = sync(&site("1", good_tar), dir.path()).await;
        assert_eq!(outcome(&report, name), &PackSync::Installed, "{name}");

        // One pack misses the skull, one misses Ana.
        for gone in ["special/skull_01.png", "ana.png"] {
            let mut files = good.clone();
            files.retain(|(path, _)| path != gone);
            assert_eq!(files.len() + 1, good.len());
            let report = sync(&site("2", build_pack(name, "2", &files)), dir.path()).await;
            assert_eq!(
                outcome(&report, name),
                &PackSync::Failed(PACK_BAD_TEMPLATES.into()),
                "{name} without {gone}"
            );
            let live = pack_spec(name).unwrap().dir_in(dir.path());
            assert!(live.join(gone).exists(), "{name}: the full pack stays");
        }
        assert_eq!(stored_versions(dir.path())[name], "1");
    }
}

/// A download the tracker was stopped in, just before the swap, is not a
/// member's own folder: the sweep removes it and keeps nothing.
#[test]
fn a_download_that_never_went_live_is_swept_and_not_kept() {
    let dir = tempfile::tempdir().expect("tempdir");
    let live = pack_spec(layout::RANK_PACK_NAME)
        .unwrap()
        .dir_in(dir.path());
    let parent = live.parent().unwrap();
    std::fs::create_dir_all(parent).unwrap();
    let staging = layout::make_staging(parent, &live).expect("staging");
    std::fs::write(staging.join("templates.json"), b"{}").unwrap();
    // A folder swapped out to a download's name: same name, other inode.
    let download = layout::make_staging(parent, &live).expect("staging");
    let old = parent.join("old");
    std::fs::create_dir(&old).unwrap();
    std::fs::write(old.join("templates.json"), b"{\"mine\":1}").unwrap();
    std::fs::rename(&download, parent.join("taken")).unwrap();
    std::fs::rename(&old, &download).unwrap();
    let two_hours_ago = std::time::SystemTime::now() - Duration::from_secs(7200);
    for path in [&staging, &download] {
        std::fs::File::open(path)
            .unwrap()
            .set_modified(two_hours_ago)
            .unwrap();
    }

    layout::sweep_stale_staging(dir.path());

    assert!(!staging.exists() && !download.exists());
    let kept: Vec<PathBuf> = walk(dir.path())
        .into_iter()
        .filter(|path| path.ends_with("templates.json"))
        .collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(std::fs::read(&kept[0]).unwrap(), b"{\"mine\":1}");
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}
