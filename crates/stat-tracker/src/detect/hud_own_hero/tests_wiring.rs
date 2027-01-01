//! Tests for what the wiring relies on: the crop on the 16:9 game rect of
//! ultrawide and 16:10 frames, linked folders refused on load, the setting
//! under its env override, and where the module may be named.

use super::tests::{file_cache, hero_1440, hk, learned};
use super::*;
use image::{Rgb, RgbImage};

/// An ultrawide frame is pillarboxed: the 16:9 game rect is 2560 wide,
/// 440 px in from each side, so the crop moves right by 440.
#[test]
fn crop_box_sits_on_the_game_rect_of_an_ultrawide_frame() {
    assert_eq!(
        crate::frame::geometry::game_rect_16_9(3440, 1440),
        (440, 0, 2560, 1440)
    );
    let b = crop_box(3440, 1440);
    assert_eq!((b.x0, b.y0, b.x1, b.y1), (510.0, 1200.0, 650.0, 1362.0));
}

/// A 16:10 frame is letterboxed: the 16:9 game rect is 1440 tall with an
/// 80 px bar above and below, so the crop moves up by 80.
#[test]
fn crop_box_sits_on_the_game_rect_of_a_16_10_frame() {
    assert_eq!(
        crate::frame::geometry::game_rect_16_9(2560, 1600),
        (0, 80, 2560, 1440)
    );
    let b = crop_box(2560, 1600);
    assert_eq!((b.x0, b.y0, b.x1, b.y1), (70.0, 1280.0, 210.0, 1442.0));
}

/// The same hero on a 2560x1440 frame, placed in the game rect of a
/// 3440x1440 and of a 2560x1600 frame, reads as the same portrait: the
/// bars around the game rect never reach the crop.
#[test]
fn a_hero_in_a_pillarboxed_or_letterboxed_frame_reads_the_same() {
    let reference = hero_1440(3);
    let place = |w: u32, h: u32, dx: u32, dy: u32| {
        let mut img = RgbImage::from_pixel(w, h, Rgb([0, 0, 0]));
        image::imageops::replace(&mut img, &reference, dx as i64, dy as i64);
        img
    };
    let mask = hex_mask();
    let want = extract(&reference, &mask);
    for (w, h, dx, dy) in [(3440, 1440, 440, 0), (2560, 1600, 0, 80)] {
        let got = extract(&place(w, h, dx, dy), &mask);
        // Same pixels up to f32 rounding: the crop sits at a different
        // offset in the wider or taller frame, so the area resample rounds
        // a little differently (measured max 0.00023).
        assert_eq!(got.masked.len(), want.masked.len(), "{w}x{h}");
        let worst = got
            .masked
            .iter()
            .zip(&want.masked)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        assert!(worst < 0.001, "{w}x{h}: masked portrait differs by {worst}");
        // Without the game rect the crop would land on the black bar
        // (ultrawide) or off the portrait (16:10).
        let cache = learned(&[3]);
        assert_eq!(
            cache.match_frame(&place(w, h, dx, dy)).hero(),
            Some(hk(3)),
            "{w}x{h}"
        );
    }
}

/// Nit b: a linked `private` or `hud-own-hero` folder is refused on load,
/// as `own_row::SeedStore::open` refuses one: a good cache behind the link
/// is not read, and a stale temp file behind it is not swept. A symlinked
/// saved-games `data_dir` itself is allowed when `private` and
/// `hud-own-hero` inside it are plain folders.
#[cfg(unix)]
#[test]
fn load_refuses_a_linked_folder_and_sweeps_nothing_behind_it() {
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    let stale_in = |dir: &std::path::Path| {
        let stale = dir.join(".cache.bin.1.0.tmp");
        std::fs::write(&stale, b"{}").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&stale)
            .unwrap()
            .set_modified(old)
            .unwrap();
        stale
    };
    for linked in ["private", "private/hud-own-hero"] {
        let dir = tempfile::tempdir().unwrap();
        // A good cache and a stale temp in a real folder elsewhere.
        let src = dir.path().join("src");
        std::fs::create_dir(&src).unwrap();
        file_cache().save_to_data_dir(&src).unwrap();
        let real_path = cache_path(&src);
        let stale = stale_in(real_path.parent().unwrap());
        let data = dir.path().join("data");
        match linked {
            "private" => {
                std::fs::create_dir(&data).unwrap();
                std::os::unix::fs::symlink(src.join("private"), data.join("private")).unwrap();
            }
            _ => {
                std::fs::create_dir_all(data.join("private")).unwrap();
                std::os::unix::fs::symlink(cache_dir(&src), cache_dir(&data)).unwrap();
            }
        }
        let path = cache_path(&data);
        assert!(
            path.is_file(),
            "{linked}: the cache is reachable through the link"
        );
        let err = HudPortraitCache::load_from_data_dir(&data).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput, "{linked}");
        assert!(stale.exists(), "{linked}: swept through the link");
        assert!(real_path.is_file(), "{linked}");
    }

    // A symlinked saved-games data_dir itself works for both load and save
    // without changing the target directory's permissions.
    {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        std::fs::create_dir(&src).unwrap();
        std::fs::set_permissions(&src, std::fs::Permissions::from_mode(0o755)).unwrap();
        let data = dir.path().join("data");
        std::os::unix::fs::symlink(&src, &data).unwrap();

        file_cache().save_to_data_dir(&data).unwrap();
        assert_eq!(
            std::fs::metadata(&src).unwrap().permissions().mode() & 0o777,
            0o755,
            "save must not chmod the target of a linked data_dir"
        );
        let loaded = HudPortraitCache::load_from_data_dir(&data).unwrap();
        assert_eq!(loaded.variant_count(hk(1)), 1);
    }
}

/// Nit b / #1279-21: the sweep removes only plain stale temp files. A link
/// or a folder under a temp name is left, and so are the files inside or
/// behind them.
#[cfg(unix)]
#[test]
fn the_stale_sweep_skips_links_and_folders_under_a_temp_name() {
    let dir = tempfile::tempdir().unwrap();
    file_cache().save_to_data_dir(dir.path()).unwrap();
    let folder = cache_dir(dir.path());
    let victim = dir.path().join("victim.txt");
    std::fs::write(&victim, b"mine").unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    std::fs::File::options()
        .write(true)
        .open(&victim)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let link = folder.join(".cache.bin.9.9.tmp");
    std::os::unix::fs::symlink(&victim, &link).unwrap();
    let temp_dir = folder.join(".cache.bin.8.8.tmp");
    std::fs::create_dir(&temp_dir).unwrap();
    let inside = temp_dir.join("keep.txt");
    std::fs::write(&inside, b"folder-contents").unwrap();
    HudPortraitCache::load_from_data_dir(dir.path()).unwrap();
    assert!(
        std::fs::symlink_metadata(&link).is_ok(),
        "the link was removed"
    );
    assert_eq!(std::fs::read(&victim).unwrap(), b"mine");
    assert!(temp_dir.is_dir(), "the temp folder was removed");
    assert_eq!(std::fs::read(&inside).unwrap(), b"folder-contents");
}

/// #1279-21: saving when `cache.bin` is a symlink replaces the link itself
/// with a plain 0600 file and never writes through to the link target.
#[cfg(unix)]
#[test]
fn save_over_a_symlinked_cache_file_replaces_only_the_link() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(cache_dir(&data)).unwrap();
    let victim = dir.path().join("victim.txt");
    std::fs::write(&victim, b"untouched").unwrap();
    let path = cache_path(&data);
    std::os::unix::fs::symlink(&victim, &path).unwrap();
    file_cache().save_to_data_dir(&data).unwrap();
    let meta = std::fs::symlink_metadata(&path).unwrap();
    assert!(meta.is_file() && !meta.file_type().is_symlink());
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::read(&victim).unwrap(), b"untouched");
    assert_eq!(
        HudPortraitCache::load_from_data_dir(&data)
            .unwrap()
            .template_count(),
        5
    );
}

/// #1281-8 / #1281-10: `HudReader::read_frame` (which crops the portrait
/// corner first) matches `HudReader::read` and `extract` on the whole frame
/// within 1e-3 across 16:9, ultrawide, 16:10, and an `Rgba8` frame.
#[test]
fn read_frame_matches_extract_across_resolutions_and_rgba8() {
    let reader = HudReader::default();
    let mask = hex_mask();
    let reference = hero_1440(2);
    let place = |w: u32, h: u32, dx: u32, dy: u32| {
        let mut img = RgbImage::from_pixel(w, h, Rgb([15, 25, 35]));
        image::imageops::replace(&mut img, &reference, dx as i64, dy as i64);
        img
    };
    let f1080 = super::tests::resize_bilinear(&reference, 1920, 1080);
    let cases = [
        ("2560x1440", reference.clone()),
        ("1920x1080", f1080.clone()),
        ("3440x1440", place(3440, 1440, 440, 0)),
        ("2560x1600", place(2560, 1600, 0, 80)),
    ];
    let assert_close = |label: &str, got: &Portrait, want: &Portrait| {
        assert_eq!(got.masked.len(), want.masked.len(), "{label}");
        let worst = got
            .masked
            .iter()
            .zip(&want.masked)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        assert!(worst < 1e-3, "{label}: masked differs by {worst}");
        assert!((got.mean_chroma - want.mean_chroma).abs() < 1e-3, "{label}");
        assert!((got.mean_luma - want.mean_luma).abs() < 1e-3, "{label}");
        assert!((got.luma_std - want.luma_std).abs() < 1e-3, "{label}");
    };
    for (label, rgb) in cases {
        let via_extract = extract(&rgb, &mask);
        let via_read = reader.read(&rgb).expect("read rgb");
        let via_frame = reader
            .read_frame(&image::DynamicImage::ImageRgb8(rgb))
            .expect("read_frame rgb");
        assert_close(label, &via_read, &via_extract);
        assert_close(label, &via_frame, &via_extract);
    }
    // Rgba8 frame with non-255 alpha (tests format conversion in read_frame).
    let mut rgba = image::RgbaImage::new(f1080.width(), f1080.height());
    for (x, y, px) in f1080.enumerate_pixels() {
        rgba.put_pixel(
            x,
            y,
            image::Rgba([px[0], px[1], px[2], ((x + y) % 256) as u8]),
        );
    }
    let want = extract(&f1080, &mask);
    let got = reader
        .read_frame(&image::DynamicImage::ImageRgba8(rgba))
        .expect("read_frame rgba");
    assert_close("1920x1080 Rgba8", &got, &want);
}

/// #1281-2: a long run of dim or flat gate rejects drops the confirmed hero
/// (so swapping to a hero whose portrait the gate always rejects does not
/// leave the old hero stuck), while short Tab holds and dead frames do not.
#[test]
fn a_long_run_of_dim_or_flat_rejects_drops_the_confirmed_hero() {
    assert_eq!(GATED_UNKNOWN_FRAMES, 20);
    let matched = |h: &str| HudMatch::Matched {
        hero_id: h.into(),
        score: 0.99,
        margin: 0.5,
        runner_up: None,
    };
    let reject = |reason| HudMatch::Rejected {
        reason,
        best_score: None,
        best_hero: None,
    };
    let mut t = StableHeroTracker::default();
    for _ in 0..STABLE_FRAMES {
        t.observe(&matched("dmon"));
    }
    assert_eq!(t.confirmed(), Some("dmon"));
    // Short Tab hold (fewer than GATED_UNKNOWN_FRAMES) neither drops the
    // hero nor clears a pending switch.
    t.observe(&matched("hudson"));
    for i in 0..GATED_UNKNOWN_FRAMES - 1 {
        let r = if i % 2 == 0 {
            RejectReason::TooDim
        } else {
            RejectReason::LowContrast
        };
        assert_eq!(t.observe(&reject(r)), Some("dmon"));
    }
    assert_eq!(t.pending(), Some(("hudson", 1)));
    // A matched frame resets the gated-reject run.
    assert_eq!(t.observe(&matched("dmon")), Some("dmon"));
    // Dead frames do not count toward GATED_UNKNOWN_FRAMES.
    for _ in 0..GATED_UNKNOWN_FRAMES + 5 {
        assert_eq!(
            t.observe(&reject(RejectReason::GreyscaleOrDead)),
            Some("dmon")
        );
    }
    // GATED_UNKNOWN_FRAMES dim/flat rejects in a row drop confirmed and pending.
    t.observe(&matched("hudson"));
    for _ in 0..GATED_UNKNOWN_FRAMES - 1 {
        assert_eq!(t.observe(&reject(RejectReason::TooDim)), Some("dmon"));
    }
    assert_eq!(t.observe(&reject(RejectReason::LowContrast)), None);
    assert_eq!((t.confirmed(), t.pending()), (None, None));
}

/// Config `hud_own_hero_reader` decides unless [`ENV`] is set and not
/// blank; then the variable decides, on or off, whatever the file says.
/// Off by default. The process read itself is not tested: tests never set
/// the environment.
#[test]
fn the_setting_follows_the_config_under_the_env_override() {
    use HudOwnHeroSetting::{Off, On};
    assert_eq!(HudOwnHeroSetting::default(), Off);
    assert_eq!(HudOwnHeroSetting::for_config(false, None), Off);
    assert_eq!(HudOwnHeroSetting::for_config(true, None), On);
    for (value, want) in [
        (None, None),
        (Some(""), None),
        (Some("  "), None),
        (Some("on"), Some(On)),
        (Some(" YES "), Some(On)),
        (Some("off"), Some(Off)),
        (Some("0"), Some(Off)),
        (Some("typo"), Some(Off)),
    ] {
        let env = HudOwnHeroSetting::override_of(value);
        assert_eq!(env, want, "{value:?}");
        for config in [false, true] {
            let got = HudOwnHeroSetting::for_config(config, env);
            assert_eq!(got, want.unwrap_or(if config { On } else { Off }));
        }
    }
    assert!(On.is_on() && !Off.is_on());
}

/// The module is named only where it is wired: `detect/mod.rs`, the
/// daemon's wiring (`daemon/hud_own_hero.rs` and its tests, the poll tick
/// and the capture report in `daemon/event_loop.rs`, the feed made in
/// `daemon/lifecycle.rs` and held in `main.rs`), the warning line in
/// `ocr_status` and `ocr_switch.rs`, the config key and its tests, and the
/// app's Settings row, uninstall and delete test. Nothing in storage, sync, upload or
/// reports names it.
#[test]
fn only_the_wiring_references_it() {
    let allowed = [
        "src/detect/mod.rs",
        "src/daemon/mod.rs",
        "src/daemon/hud_own_hero.rs",
        "src/daemon/tests_hud_own_hero.rs",
        "src/daemon/event_loop.rs",
        "src/daemon/lifecycle.rs",
        "src/main.rs",
        "src/main_tests/mod.rs",
        "src/main_tests/new_reader_capture.rs",
        "src/ocr_switch.rs",
        "../stat-tracker-ui/src/lib.rs",
        "../stat-tracker-ui/src/capture.rs",
        "../stat-tracker-ui/src/capture_reading.rs",
        "../stat-tracker-ui/src/hud_own_hero_setting.rs",
        "../stat-tracker-ui/src/settings_model.rs",
        "../stat-tracker-ui/src/settings_model_tests.rs",
        "../stat-tracker-ui/src/tests_settings_to_config.rs",
        "../stat-tracker-ui/src/uninstall.rs",
        "../stat-tracker-ui/src/uninstall_private.rs",
        "../stat-tracker-ui/src/uninstall_tests.rs",
        "../stat-tracker-core/src/config.rs",
        "../stat-tracker-core/src/config/tests_pins.rs",
        "../stat-tracker-core/src/config/tests_format.rs",
        "../stat-tracker-core/src/ocr_status.rs",
        "../stat-tracker-core/src/ocr_status/hud.rs",
    ];
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let own = root.join("src/detect/hud_own_hero");
    let mut seen = 0;
    let mut stack = vec![
        root.join("src"),
        root.join("examples"),
        root.join("tests"),
        root.join("../stat-tracker-ui/src"),
        root.join("../stat-tracker-core/src"),
    ];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if path != own {
                    stack.push(path);
                }
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            seen += 1;
            let text = std::fs::read_to_string(&path).unwrap();
            let hits: Vec<&str> = text
                .lines()
                .filter(|l| l.contains("hud_own_hero") || l.contains(ENV))
                .collect();
            if path == root.join("src/detect/mod.rs") {
                assert_eq!(hits, ["pub mod hud_own_hero;"], "detect/mod.rs");
            } else if !allowed.iter().any(|a| path == root.join(a)) {
                assert!(
                    hits.is_empty(),
                    "{} names the module: {hits:?}",
                    path.display()
                );
            }
        }
    }
    assert!(seen > 100, "walked only {seen} files");
}
