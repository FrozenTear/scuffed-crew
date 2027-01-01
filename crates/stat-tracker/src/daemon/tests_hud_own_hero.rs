//! The HUD hero reader's wiring (`daemon::hud_own_hero`): off does nothing
//! at all, on learns only from a trusted hero, follows the game, and fails
//! safe.

use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use image::{DynamicImage, Rgb, RgbImage};
use stat_tracker::detect::hud_own_hero::{
    GateConfig, HudOwnHeroSetting, HudReader, MatchSource, Portrait, STABLE_FRAMES, TPL_H, TPL_W,
    cache_path, gate_reason, parity_masked, parity_masked_glow,
};
use stat_tracker::detect::{GamePhase, MatchOutcome};

use super::companion_stage::publish;
use super::hud_own_hero::{HudOwnHeroFeed, LEARN_WINDOW, after_capture, tick};

fn wave(x: f32, y: f32, freq: f32, angle: f32, phase: f32) -> f32 {
    (freq * (angle.cos() * x + angle.sin() * y) + phase).sin()
}

/// A 2560x1440 frame with synthetic hero `k` drawn over the HUD portrait
/// corner: colour waves bright and detailed enough to pass the gate.
fn hero_frame(k: usize) -> DynamicImage {
    let kf = k as f32;
    let mut img = RgbImage::from_pixel(2560, 1440, Rgb([20, 20, 20]));
    for y in 1180..1380 {
        for x in 50..240 {
            let (fx, fy) = (x as f32, y as f32);
            let common = 70.0 * wave(fx, fy, 0.08 + 0.025 * (k % 3) as f32, kf * 0.61, kf * 1.3);
            let mut px = [0u8; 3];
            for (c, v) in px.iter_mut().enumerate() {
                let angle = kf * 0.61 + 1.1 + c as f32 * 0.9;
                let freq = 0.11 + 0.015 * ((k + c) % 4) as f32;
                let phase = kf * 0.7 + c as f32 * 2.1;
                let value = 128.0 + common + 45.0 * wave(fx, fy, freq, angle, phase);
                *v = value.round().clamp(0.0, 255.0) as u8;
            }
            img.put_pixel(x, y, Rgb(px));
        }
    }
    DynamicImage::ImageRgb8(img)
}

fn game(session: &str) -> crate::ActiveGame {
    crate::ActiveGame::open_at(
        session.to_string(),
        MatchOutcome::Unknown,
        Vec::new(),
        Instant::now(),
    )
}

/// Everything under `dir`, as paths relative to it.
fn tree(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            out.push(p.strip_prefix(dir).unwrap().display().to_string());
            if p.is_dir() {
                stack.push(p);
            }
        }
    }
    out.sort();
    out
}

fn trusted_report(session: &str, hero: &str) -> crate::CaptureReport {
    let mut report = crate::main_tests::rejected_report(session);
    report.recorded = true;
    report.career_panel = true;
    report.hero_auth.accepted_hero = Some(hero.to_string());
    report
}

fn on(dir: &Path) -> Mutex<HudOwnHeroFeed> {
    Mutex::new(HudOwnHeroFeed::with_setting(HudOwnHeroSetting::On, dir).expect("on"))
}

fn flush(feed: &Mutex<HudOwnHeroFeed>) {
    let mut feed = feed.lock().unwrap();
    feed.wait_io();
    feed.wait_edge();
}

/// Start the background cache load on an open game and wait for it so the
/// next tick sees the loaded cache deterministically.
fn prime(feed: &Mutex<HudOwnHeroFeed>, g: &crate::ActiveGame, frame: &DynamicImage) {
    tick(Some(feed), Some(g), false, frame);
    flush(feed);
}

/// Teach `hero` frame `k` the way the loop does: load cache, a live
/// portrait, a trusted Tab read, then the next live portrait and save.
fn teach(feed: &Mutex<HudOwnHeroFeed>, g: &crate::ActiveGame, k: usize, hero: &str) {
    let frame = hero_frame(k);
    prime(feed, g, &frame);
    tick(Some(feed), Some(g), false, &frame);
    after_capture(Some(feed), &Ok(trusted_report(&g.session_id, hero)));
    tick(Some(feed), Some(g), false, &frame);
    flush(feed);
}

/// Toggle off: no feed, and every entry point returns at once. Nothing is
/// read, loaded or created in the data folder: no `private/`, no
/// `private/hud-own-hero`, no status file.
#[test]
fn off_builds_nothing_and_the_entry_points_touch_nothing() {
    let dir = tempfile::tempdir().unwrap();
    assert!(HudOwnHeroFeed::with_setting(HudOwnHeroSetting::Off, dir.path()).is_none());
    // The config switch alone, as the daemon resolves it when the
    // variable is unset.
    let setting = HudOwnHeroSetting::for_config(false, None);
    assert!(HudOwnHeroFeed::with_setting(setting, dir.path()).is_none());
    let g = game("s1");
    for k in 0..3 {
        tick(None, Some(&g), false, &hero_frame(k));
        after_capture(None, &Ok(trusted_report("s1", "Ana")));
    }
    assert!(tree(dir.path()).is_empty(), "{:?}", tree(dir.path()));
}

/// On, but no game open, a finished game, or a cheap tick: nothing is
/// read and no file is made. Making the feed makes no file either.
#[test]
fn on_reads_only_the_frames_of_an_open_game() {
    let dir = tempfile::tempdir().unwrap();
    let feed = on(dir.path());
    assert!(tree(dir.path()).is_empty());
    let frame = hero_frame(0);
    tick(Some(&feed), None, false, &frame);
    let mut finished = game("s1");
    finished.record_outcome(MatchOutcome::Victory);
    tick(Some(&feed), Some(&finished), false, &frame);
    tick(Some(&feed), Some(&game("s2")), true, &frame);
    assert!(tree(dir.path()).is_empty(), "{:?}", tree(dir.path()));
    assert!(!feed.lock().unwrap().warned());
}

/// A trusted Tab hero with the same live portrait before and after it is
/// learned and saved under `private/hud-own-hero`, and the portrait then
/// confirms the hero after STABLE_FRAMES ticks.
#[test]
fn a_trusted_hero_is_learned_and_then_confirmed() {
    let dir = tempfile::tempdir().unwrap();
    let feed = on(dir.path());
    let g = game("s1");
    teach(&feed, &g, 0, "D.Va");
    assert!(cache_path(dir.path()).is_file());
    for _ in 0..STABLE_FRAMES {
        tick(Some(&feed), Some(&g), false, &hero_frame(0));
    }
    assert_eq!(feed.lock().unwrap().confirmed(), Some("dva"));
    assert!(!feed.lock().unwrap().warned());
    // A new feed (the next run) loads what was saved on its worker thread.
    let next = on(dir.path());
    prime(&next, &g, &hero_frame(0));
    for _ in 0..STABLE_FRAMES {
        tick(Some(&next), Some(&g), false, &hero_frame(0));
    }
    assert_eq!(next.lock().unwrap().confirmed(), Some("dva"));
}

/// The confirmed hero is published as a name only, tied to this process
/// and the open session, and cleared when the game ends or a new one
/// opens. The saved game hero is not written.
#[test]
fn confirmed_hero_is_published_for_the_companion_and_cleared_with_the_game() {
    let dir = tempfile::tempdir().unwrap();
    let feed = on(dir.path());
    let g = game("s1");
    teach(&feed, &g, 0, "D.Va");
    for _ in 0..STABLE_FRAMES {
        tick(Some(&feed), Some(&g), false, &hero_frame(0));
    }
    assert_eq!(feed.lock().unwrap().confirmed(), Some("dva"));
    let published: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("companion_hud_hero.json")).unwrap())
            .unwrap();
    assert_eq!(published["pid"], std::process::id());
    assert_eq!(published["session_id"], "s1");
    assert_eq!(published["hero"], "dva");
    assert!(published.get("portrait").is_none());

    tick(Some(&feed), None, false, &hero_frame(0));
    assert!(!dir.path().join("companion_hud_hero.json").exists());

    let next = game("s2");
    tick(Some(&feed), Some(&next), false, &hero_frame(0));
    assert!(!dir.path().join("companion_hud_hero.json").exists());
    assert!(feed.lock().unwrap().confirmed().is_none());
}

/// A current lock screen is not a gameplay portrait, so the reader does
/// not confirm from it. After that stage goes stale, portraits read again.
#[test]
fn a_current_lock_screen_is_not_read_as_a_gameplay_portrait() {
    let dir = tempfile::tempdir().unwrap();
    let feed = on(dir.path());
    let g = game("s1");
    teach(&feed, &g, 0, "D.Va");
    publish(
        dir.path(),
        &GamePhase::HeroBan,
        &crate::daemon::ResolvedWordTick {
            signal: None,
            signal_confirmed: false,
            accolade_map: None,
            source: None,
        },
        None,
    );
    for _ in 0..STABLE_FRAMES {
        tick(Some(&feed), Some(&g), false, &hero_frame(0));
    }
    assert!(feed.lock().unwrap().confirmed().is_none());
}

/// Nothing is learned without a trusted source, when the board was not
/// taken, on an `Err` or split report, when the portrait changed around
/// the Tab (a swap), or when the trusted read came too late.
#[test]
fn nothing_is_learned_from_an_untrusted_or_changed_portrait() {
    let dir = tempfile::tempdir().unwrap();
    let feed = on(dir.path());
    let g = game("s1");
    prime(&feed, &g, &hero_frame(0));
    // Not trusted: the hero did not come from the career panel or pack.
    let mut untrusted = trusted_report("s1", "Ana");
    untrusted.career_panel = false;
    tick(Some(&feed), Some(&g), false, &hero_frame(0));
    after_capture(Some(&feed), &Ok(untrusted));
    tick(Some(&feed), Some(&g), false, &hero_frame(0));
    // Career panel true, but the board was not taken.
    let mut not_taken = trusted_report("s1", "Ana");
    not_taken.recorded = false;
    not_taken.armed_reset = false;
    not_taken.gate_state = None;
    assert!(!not_taken.board_taken());
    after_capture(Some(&feed), &Ok(not_taken));
    tick(Some(&feed), Some(&g), false, &hero_frame(0));
    // Capture failed (`Err` report).
    after_capture(Some(&feed), &Err("capture failed".to_string()));
    tick(Some(&feed), Some(&g), false, &hero_frame(0));
    // A split report opened a new session ("s2") while the feed still holds
    // the pre-Tab portrait of "s1".
    let mut split = trusted_report("s2", "Ana");
    split.split = true;
    after_capture(Some(&feed), &Ok(split));
    tick(Some(&feed), Some(&g), false, &hero_frame(0));
    // Trusted, but another game's board.
    after_capture(Some(&feed), &Ok(trusted_report("other", "Ana")));
    tick(Some(&feed), Some(&g), false, &hero_frame(0));
    // Trusted, but the portrait after the Tab is another picture.
    after_capture(Some(&feed), &Ok(trusted_report("s1", "Ana")));
    tick(Some(&feed), Some(&g), false, &hero_frame(4));
    // A name that is no hero.
    after_capture(Some(&feed), &Ok(trusted_report("s1", "Unknown")));
    tick(Some(&feed), Some(&g), false, &hero_frame(4));
    flush(&feed);
    assert!(!cache_path(dir.path()).exists(), "{:?}", tree(dir.path()));
    // A trusted read long after the last live portrait arms nothing.
    let mut f = feed.lock().unwrap();
    let reader = HudReader::default();
    let p = reader.read_frame(&hero_frame(1)).unwrap();
    let long_ago = Instant::now();
    f.observe(Ok(p.clone()), long_ago);
    f.trusted_hero(
        "s1",
        "Ana",
        long_ago + LEARN_WINDOW + Duration::from_secs(1),
    );
    f.observe(Ok(p), long_ago + LEARN_WINDOW + Duration::from_secs(2));
    f.wait_io();
    drop(f);
    assert!(!cache_path(dir.path()).exists());
}

/// What a run that loads `dir` afresh calls frame `k`.
fn named_after_a_restart(dir: &Path, g: &crate::ActiveGame, k: usize) -> Option<String> {
    let feed = on(dir);
    prime(&feed, g, &hero_frame(k));
    for _ in 0..STABLE_FRAMES {
        tick(Some(&feed), Some(g), false, &hero_frame(k));
    }
    let feed = feed.lock().unwrap();
    feed.confirmed().map(str::to_string)
}

/// A picture learned under the wrong hero is dropped and learned again
/// once two trusted Tabs in a row name the same other hero. The other
/// pictures stay, and the change is saved.
#[test]
fn two_tabs_that_disagree_correct_a_wrong_picture() {
    let dir = tempfile::tempdir().unwrap();
    let feed = on(dir.path());
    let g = game("s1");
    teach(&feed, &g, 0, "D.Va");
    teach(&feed, &g, 2, "D.Va");

    teach(&feed, &g, 0, "Mercy");
    assert_eq!(
        named_after_a_restart(dir.path(), &g, 0).as_deref(),
        Some("dva")
    );

    teach(&feed, &game("s2"), 0, "Mercy");
    assert_eq!(
        named_after_a_restart(dir.path(), &g, 0).as_deref(),
        Some("mercy")
    );
    assert_eq!(
        named_after_a_restart(dir.path(), &g, 2).as_deref(),
        Some("dva")
    );
}

/// Tabs that do not agree with each other correct nothing: one wrong Tab
/// must not undo a right picture.
#[test]
fn a_tab_that_agrees_or_names_a_third_hero_starts_the_count_again() {
    let dir = tempfile::tempdir().unwrap();
    let feed = on(dir.path());
    let g = game("s1");
    for hero in ["D.Va", "Mercy", "D.Va", "Mercy", "Ana", "Mercy"] {
        teach(&feed, &g, 0, hero);
    }
    assert_eq!(
        named_after_a_restart(dir.path(), &g, 0).as_deref(),
        Some("dva")
    );
}

/// Nit d: a new game (another session, or the open game finishing) resets
/// the confirmed hero.
#[test]
fn a_new_game_starts_with_no_confirmed_hero() {
    let dir = tempfile::tempdir().unwrap();
    let feed = on(dir.path());
    let g = game("s1");
    teach(&feed, &g, 2, "Mercy");
    for _ in 0..STABLE_FRAMES {
        tick(Some(&feed), Some(&g), false, &hero_frame(2));
    }
    assert_eq!(feed.lock().unwrap().confirmed(), Some("mercy"));
    // The game ends: the result is in.
    let mut ended = game("s1");
    ended.record_outcome(MatchOutcome::Defeat);
    tick(Some(&feed), Some(&ended), false, &hero_frame(2));
    assert_eq!(feed.lock().unwrap().confirmed(), None);
    // The next game needs its own five frames.
    let next = game("s2");
    for _ in 0..STABLE_FRAMES - 1 {
        tick(Some(&feed), Some(&next), false, &hero_frame(2));
        assert_eq!(feed.lock().unwrap().confirmed(), None);
    }
    tick(Some(&feed), Some(&next), false, &hero_frame(2));
    assert_eq!(feed.lock().unwrap().confirmed(), Some("mercy"));
    // A session change with no end seen in between resets too.
    tick(Some(&feed), Some(&game("s3")), true, &hero_frame(2));
    assert_eq!(feed.lock().unwrap().confirmed(), None);
}

/// FAIL SAFE: a cache that does not load stops the reader for this run.
/// The tick returns normally every time (the game goes on recording), one
/// warning is logged and put in Tracker health, the bad file is left as it
/// was, and no frame is read after that.
#[test]
fn a_corrupt_cache_stops_the_reader_with_one_warning_and_the_game_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let path = cache_path(dir.path());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"not a cache at all").unwrap();
    let feed = on(dir.path());
    let g = game("s1");
    prime(&feed, &g, &hero_frame(0));
    for k in 0..5 {
        tick(Some(&feed), Some(&g), false, &hero_frame(k));
        after_capture(Some(&feed), &Ok(trusted_report("s1", "Ana")));
    }
    flush(&feed);
    {
        let f = feed.lock().unwrap();
        assert!(f.stopped() && f.warned());
        assert_eq!(f.confirmed(), None);
    }
    let status = stat_tracker::ocr_status::read_status(dir.path()).expect("status written");
    assert!(
        status
            .hud_own_hero_notice
            .starts_with("Hero portrait reader stopped"),
        "{}",
        status.hud_own_hero_notice
    );
    assert!(status.hud_own_hero_notice.ends_with("Games still record."));
    assert_eq!(
        status.health_notice().as_deref(),
        Some(status.hud_own_hero_notice.as_str())
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"not a cache at all");
}

/// FAIL SAFE: a linked `private` folder is refused like a corrupt cache:
/// stopped, one warning, nothing read or written through the link.
#[cfg(unix)]
#[test]
fn a_linked_private_folder_stops_the_reader_and_nothing_goes_through_it() {
    let dir = tempfile::tempdir().unwrap();
    let elsewhere = dir.path().join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir(&data).unwrap();
    std::os::unix::fs::symlink(&elsewhere, data.join("private")).unwrap();
    let feed = on(&data);
    let g = game("s1");
    teach(&feed, &g, 0, "Ana");
    assert!(feed.lock().unwrap().stopped());
    assert!(std::fs::read_dir(&elsewhere).unwrap().next().is_none());
}

/// FAIL SAFE: a save that fails (the cache folder cannot be made) keeps
/// what was learned in memory, warns once, and the reader goes on.
#[test]
fn a_failed_save_warns_once_and_the_reader_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let feed = on(dir.path());
    let g = game("s1");
    // The first frame loads the (missing, so empty) cache on the worker.
    prime(&feed, &g, &hero_frame(1));
    // Then a file lands where the private folder should be: no folder
    // can be made, so every save fails.
    std::fs::write(dir.path().join("private"), b"in the way").unwrap();
    teach(&feed, &g, 3, "Hudson");
    teach(&feed, &g, 5, "Ana");
    {
        let f = feed.lock().unwrap();
        assert!(f.warned() && !f.stopped());
    }
    for _ in 0..STABLE_FRAMES {
        tick(Some(&feed), Some(&g), false, &hero_frame(5));
        flush(&feed);
    }
    assert_eq!(feed.lock().unwrap().confirmed(), Some("ana"));
    let status = stat_tracker::ocr_status::read_status(dir.path()).expect("status");
    assert!(
        status
            .hud_own_hero_notice
            .contains("could not save what it learned"),
        "{}",
        status.hud_own_hero_notice
    );
}

/// The loop's hooks: the tick reads the HUD with the poll's frame, before
/// the analysis takes it, and passes the cheap-tick flag; the capture arm
/// hands the report over before it moves. Both take the feed from the
/// context, which the caller builds from config `hud_own_hero_reader`.
#[test]
fn the_loop_calls_the_reader_where_these_tests_assume() {
    let src: String = include_str!("event_loop.rs").split_whitespace().collect();
    let at = |needle: &str| {
        assert_eq!(src.matches(needle).count(), 1, "{needle} once");
        src.find(needle).expect("counted above")
    };
    let img = at("letimg=captured.image;");
    let read = at(
        "daemon::hud_own_hero::tick(ctx.hud_own_hero.as_ref(),st.active_game.as_ref(),outcome_only||unfocused_pregame,&img);",
    );
    let analyze = at("tokio::task::spawn_blocking(move||{letanalyze_started");
    assert!(img < read && read < analyze);
    let stored = at("letstored_sid=stored_session(&sid,&result);");
    let handed = at("daemon::hud_own_hero::after_capture(ctx.hud_own_hero.as_ref(),&result);");
    let applied = at("apply_capture_report(&mutst,store,data_dir,&sid,result,Instant::now())");
    assert!(stored < handed && handed < applied);
    let lifecycle: String = include_str!("lifecycle.rs").split_whitespace().collect();
    assert_eq!(
        lifecycle
            .matches("HudOwnHeroFeed::for_config(config.hud_own_hero_reader,&config.data_dir,)")
            .count(),
        1
    );
}

fn portrait_from_masked(masked: Vec<f32>) -> Portrait {
    let n = (masked.len() / 3).max(1) as f32;
    let mut chroma = 0f32;
    let mut luma_sum = 0f32;
    let mut luma_sq = 0f32;
    for px in masked.as_chunks::<3>().0 {
        let (r, g, b) = (px[0], px[1], px[2]);
        chroma += r.max(g).max(b) - r.min(g).min(b);
        let l = 0.299 * r + 0.587 * g + 0.114 * b;
        luma_sum += l;
        luma_sq += l * l;
    }
    let mean_luma = luma_sum / n;
    let var = (luma_sq / n - mean_luma * mean_luma).max(0.0);
    Portrait {
        template: vec![0.0; TPL_W * TPL_H * 3],
        masked,
        mean_chroma: chroma / n,
        mean_luma,
        luma_std: var.sqrt(),
    }
}

fn masked_u8(masked: &[f32]) -> Vec<u8> {
    masked
        .iter()
        .map(|&x| x.round().clamp(0.0, 255.0) as u8)
        .collect()
}

/// An edge-accepted glow crop can confirm the hero, and that confirmation
/// does not learn a template. A later trusted Tab still learns only from
/// a baseline-quality pair, never from the fallback crop.
#[test]
fn a_fallback_accept_confirms_without_learning() {
    let dir = tempfile::tempdir().unwrap();
    let feed = on(dir.path());
    let g = game("s1");
    {
        let mut f = feed.lock().unwrap();
        f.follow_game(Some("s1"));
        let clean = parity_masked(0, 0, 0, false);
        f.seed_template("ana", masked_u8(&clean));
    }
    let glow = portrait_from_masked(parity_masked_glow(0, 0, 0, true, 22, 74));
    assert!(
        gate_reason(&glow, &GateConfig::default()).is_none(),
        "glow crop must pass the gate"
    );
    let before = feed.lock().unwrap().template_count();
    for _ in 0..STABLE_FRAMES {
        let mut f = feed.lock().unwrap();
        f.observe(Ok(glow.clone()), Instant::now());
        f.wait_edge();
    }
    {
        let f = feed.lock().unwrap();
        assert_eq!(f.confirmed(), Some("ana"));
        assert_eq!(f.confirmed_source(), Some(MatchSource::Edge));
        assert_eq!(f.template_count(), before, "fallback must not learn");
    }
    // A hero confirmed only by the fallback does not authorise learning:
    // another glow crop with no Tab still leaves the cache unchanged.
    {
        let mut f = feed.lock().unwrap();
        f.observe(Ok(glow.clone()), Instant::now());
        f.wait_edge();
    }
    assert_eq!(feed.lock().unwrap().template_count(), before);

    // Trusted Tab plus the same glow crop still learns nothing.
    {
        let mut f = feed.lock().unwrap();
        f.observe(Ok(glow.clone()), Instant::now());
        f.wait_edge();
        f.trusted_hero("s1", "Ana", Instant::now());
        f.observe(Ok(glow), Instant::now());
        f.wait_edge();
    }
    assert_eq!(
        feed.lock().unwrap().template_count(),
        before,
        "fallback-accepted crop must not create or replace a template"
    );
    let _ = g;
}
