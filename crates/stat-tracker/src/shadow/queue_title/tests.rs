//! Unit tests on synthetic frames (no game pixels in the repo), and the
//! ignored bench over local labelled frames.

use image::imageops::{self, FilterType};
use image::{Rgb, RgbImage};

use super::*;

/// Dark red backdrop, like the pregame screens.
const BG: [u8; 3] = [40, 14, 20];
/// Pink voice chat indicator.
const PINK: [u8; 3] = [230, 40, 200];

/// Rectangles `[x, y, w, h]` relative to the title's top left at the
/// 2560x1440 reference, one set per synthetic first word.
fn word(kind: u8) -> Vec<[u32; 4]> {
    match kind {
        // vertical bars
        0 => (0..6).map(|i| [10 + i * 38, 0, 16, 98]).collect(),
        // horizontal bars
        1 => (0..4).map(|i| [6, i * 26, 220, 14]).collect(),
        // a checker
        _ => (0..4)
            .flat_map(|r| (0..4).map(move |c| [6 + c * 56 + (r % 2) * 28, r * 25, 26, 22]))
            .collect(),
    }
}

/// The shared second word: blocks of mixed width.
fn second_word() -> Vec<[u32; 4]> {
    vec![
        [250, 0, 30, 98],
        [290, 20, 60, 20],
        [290, 70, 60, 28],
        [360, 0, 18, 98],
        [390, 40, 50, 18],
        [410, 0, 22, 60],
    ]
}

/// A 2560x1440 frame with `rects` on `screen`, ink at `level`
/// (255 = full), with the pink indicator over the lower left.
/// Same paint as [`frame`].
fn paint(rects: impl IntoIterator<Item = [u32; 4]>, screen: Screen, level: u8) -> RgbImage {
    let mut img = RgbImage::from_pixel(2560, 1440, Rgb(BG));
    let (tx, ty) = (TITLE_OX, screen.ref_y() + 8);
    let ink = Rgb([level, level, level.saturating_sub(4)]);
    for [x, y, w, h] in rects {
        for yy in ty + y..ty + y + h {
            for xx in tx + x..tx + x + w {
                img.put_pixel(xx, yy, ink);
            }
        }
    }
    for yy in ty + 50..ty + 80 {
        for xx in tx..tx + 160 {
            img.put_pixel(xx, yy, Rgb(PINK));
        }
    }
    img
}

/// A 2560x1440 frame with title `kind` on `screen`, ink at `level`
/// (255 = full), with the pink indicator over the lower left.
fn frame(kind: u8, screen: Screen, level: u8) -> RgbImage {
    paint(word(kind).into_iter().chain(second_word()), screen, level)
}

/// Right edge of the painted title, in pixels from the title origin.
fn ink_right(rects: impl IntoIterator<Item = [u32; 4]>) -> u32 {
    rects.into_iter().map(|r| r[0] + r[2]).max().unwrap_or(0)
}

/// Title ink origin used by [`paint`]. The title crop starts to its left.
const TITLE_OX: u32 = 46;

/// Leading "6V6 " marks. Three blocks, then a gap for the space.
/// [`wide_6v6_prefix_width`] is their right edge, including that gap.
fn wide_6v6_prefix() -> Vec<[u32; 4]> {
    vec![[0, 0, 18, 98], [26, 18, 16, 62], [50, 0, 18, 98]]
}

fn wide_6v6_prefix_width() -> u32 {
    ink_right(wide_6v6_prefix()) + 12
}

/// "6V6 ROLE QUEUE": the prefix, then the same `word(0)` (ROLE) and
/// `second_word` (QUEUE) rects as the known ROLE QUEUE title, both shifted
/// right by the prefix width. That shift runs the line past the title crop.
fn wide_6v6_role_rects() -> Vec<[u32; 4]> {
    let shift = wide_6v6_prefix_width();
    let mut rects = wide_6v6_prefix();
    for [x, y, w, h] in word(0).into_iter().chain(second_word()) {
        rects.push([x + shift, y, w, h]);
    }
    rects
}

fn wide_6v6_role_frame(screen: Screen, level: u8) -> RgbImage {
    paint(wide_6v6_role_rects(), screen, level)
}

const NAMES: [&str; 3] = ["ALPHA QUEUE", "BRAVO QUEUE", "CHECK QUEUE"];

fn pack_named(kinds: &[u8], names: &[&str]) -> TemplateSet {
    let mut l = Learner::new();
    for &k in kinds {
        for s in [Screen::MapVote, Screen::HeroBan] {
            assert!(l.add_frame(&frame(k, s, 230), s, names[k as usize]));
        }
    }
    l.build()
}

fn pack(kinds: &[u8]) -> TemplateSet {
    pack_named(kinds, &NAMES)
}

#[test]
fn merging_two_learners_is_one_learner_fed_both_frames() {
    let shots = [
        (frame(0, Screen::HeroBan, 230), NAMES[0]),
        (frame(0, Screen::MapVote, 200), NAMES[0]),
        (frame(1, Screen::HeroBan, 230), NAMES[1]),
    ];
    let screens = [Screen::HeroBan, Screen::MapVote, Screen::HeroBan];
    let mut one = Learner::new();
    let mut left = Learner::new();
    let mut right = Learner::new();
    for (i, ((img, name), screen)) in shots.iter().zip(screens).enumerate() {
        assert!(one.add_frame(img, screen, name));
        let part = if i == 0 { &mut left } else { &mut right };
        assert!(part.add_frame(img, screen, name));
    }
    left.merge(&right);
    // the sums and counts are the learner's whole state
    assert_eq!(format!("{left:?}"), format!("{one:?}"));
    let (merged, fed) = (left.build(), one.build());
    assert_eq!(merged, fed);
    assert_eq!(
        merged.classes.iter().map(|c| c.n).collect::<Vec<_>>(),
        vec![2, 1]
    );
}

#[test]
fn reads_each_known_title() {
    let r = Reader::new(pack(&[0, 1]));
    for k in [0u8, 1] {
        for s in [Screen::MapVote, Screen::HeroSelect, Screen::HeroBan] {
            let f = r.read_field(&frame(k, s, 230), s);
            assert_eq!(f.value.as_deref(), Some(NAMES[k as usize]), "{k} {s:?}");
            assert!(f.confidence >= MIN_SCORE);
            let [x0, y0, x1, y1] = f.bbox.unwrap();
            assert!(x0 <= 48 && x1 >= 500, "{x0} {x1}");
            assert!(y0 <= s.ref_y() + 8 && y1 >= s.ref_y() + 130, "{y0} {y1}");
        }
    }
    let read = r.read(&frame(0, Screen::HeroBan, 230), Screen::HeroBan);
    assert_eq!(read.queue_title_recognizer, RECOGNIZER_ID);

    // The same two glyphs, named the way the live pack spells them. The
    // 2560x1440 reads re-read the pixels the pack was trained on (hero select
    // is the hero ban frame: same title row); the 1920x1080 resize is new.
    let named = Reader::new(pack_named(&[0, 1], &["ROLE QUEUE", "OPEN QUEUE"]));
    for (k, name) in [(0u8, "ROLE QUEUE"), (1u8, "OPEN QUEUE")] {
        for s in [Screen::MapVote, Screen::HeroSelect] {
            let native = frame(k, s, 230);
            let f = named.read_field(&native, s);
            assert_eq!(f.value.as_deref(), Some(name), "{name} {s:?} 2560x1440");
            assert!(f.confidence >= MIN_SCORE, "{name} {s:?} 2560x1440");
            let small = imageops::resize(&native, 1920, 1080, FilterType::Lanczos3);
            let f = named.read_field(&small, s);
            assert_eq!(f.value.as_deref(), Some(name), "{name} {s:?} 1920x1080");
            assert!(f.confidence >= MIN_SCORE, "{name} {s:?} 1920x1080");
        }
    }
}

/// The reader has no class-name allowlist: a pack that names Quick Play,
/// Unranked, Stadium, Arcade or Custom titles is loaded and the matched
/// class is passed through as the pack spells it. Live reads of those
/// titles still need Vision templates cut from real pre-game crops.
#[test]
fn pack_class_names_are_passed_through_without_an_allowlist() {
    let labels = [
        "QUICK PLAY: ROLE QUEUE",
        "UNRANKED: OPEN QUEUE",
        "STADIUM COMPETITIVE",
        "STADIUM QUICK PLAY",
        "COMPETITIVE STADIUM",
        "QUICK PLAY STADIUM",
        "ARCADE",
        "CUSTOM GAME",
    ];
    for name in labels {
        let set = pack_named(&[0], &[name]);
        set.check().unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(set.classes[0].class, name);
        let r = Reader::new(set);
        let f = r.read_field(&frame(0, Screen::HeroBan, 230), Screen::HeroBan);
        assert_eq!(f.value.as_deref(), Some(name), "{name}");
        assert!(f.confidence >= MIN_SCORE, "{name}");
    }
}

#[test]
fn unknown_title_is_none() {
    let r = Reader::new(pack(&[0, 1]));
    let f = r.read_field(&frame(2, Screen::HeroBan, 230), Screen::HeroBan);
    assert_eq!(f, Field::none());

    // "6V6 ROLE QUEUE": prefix blocks, then the ROLE QUEUE ink (`word(0)`
    // and `second_word`) shifted right by the prefix width, so the line ends
    // at 520 px from the title origin, past the crop (482), where the known
    // titles end at 440, inside it. Value is None and confidence is 0. A
    // suffix title ("ROLE QUEUE 6V6") still reads as ROLE QUEUE: its first
    // two words sit where the known title's do, and no test claims otherwise.
    let role = ink_right(word(0).into_iter().chain(second_word()));
    let open = ink_right(word(1).into_iter().chain(second_word()));
    let shift = wide_6v6_prefix_width();
    let wide = wide_6v6_role_rects();
    let wide_right = ink_right(wide.iter().copied());
    for rect in word(0).into_iter().chain(second_word()) {
        let shifted = [rect[0] + shift, rect[1], rect[2], rect[3]];
        assert!(
            wide.contains(&shifted),
            "ROLE QUEUE ink missing at {shifted:?}"
        );
    }
    let (cx, _, cw, _) = title_crop(2560, 1440, Screen::MapVote).unwrap();
    let crop_right = cx + cw as u32 - TITLE_OX;
    assert!(
        wide_right > crop_right,
        "wide {wide_right} does not pass the crop at {crop_right}"
    );
    assert!(
        role <= crop_right && open <= crop_right,
        "the known titles {role} {open} fit the crop at {crop_right}"
    );

    // `frame(2)` above already fails first when the accept gates loosen; this
    // None is the only check in the file that fails for a reader that
    // tolerates the shift. Hero ban has hero select's title row, so its
    // frame is the same pixels and is not read again.
    assert_eq!(Screen::HeroBan.ref_y(), Screen::HeroSelect.ref_y());
    let named = Reader::new(pack_named(&[0, 1], &["ROLE QUEUE", "OPEN QUEUE"]));
    for s in [Screen::MapVote, Screen::HeroSelect] {
        let native = wide_6v6_role_frame(s, 230);
        let small = imageops::resize(&native, 1920, 1080, FilterType::Lanczos3);
        for (label, img) in [("2560x1440", &native), ("1920x1080", &small)] {
            let f = named.read_field(img, s);
            let scores = plane(img, s).map(|(g, _)| {
                rank(&named.templates, &g)
                    .into_iter()
                    .map(|c| format!("{} whole {:.3} strip {:.3}", c.class, c.score, c.strip))
                    .collect::<Vec<_>>()
            });
            // the frame was read and refused, not turned away before the read
            assert!(scores.is_some(), "{s:?} {label}: no title plane");
            assert_eq!(
                f,
                Field::none(),
                "{s:?} {label} read {:?} conf {} scores {scores:?}",
                f.value,
                f.confidence
            );
        }
    }
}

#[test]
fn title_left_out_of_a_one_class_pack_is_none() {
    // only the second word is shared: the whole score may pass, the strips
    // over the first word must not
    let r = Reader::new(pack(&[0]));
    let g = plane(&frame(1, Screen::HeroBan, 230), Screen::HeroBan)
        .unwrap()
        .0;
    let ranked = rank(&r.templates, &g);
    assert!(ranked[0].strip < MIN_STRIP, "{ranked:?}");
    assert!(accept(&ranked).is_none());
    assert!(
        r.read_field(&frame(0, Screen::HeroBan, 230), Screen::HeroBan)
            .value
            .is_some()
    );
}

#[test]
fn dimmed_frame_reads_the_same() {
    let r = Reader::new(pack(&[0, 1]));
    let f = r.read_field(&frame(1, Screen::HeroSelect, 110), Screen::HeroSelect);
    assert_eq!(f.value.as_deref(), Some(NAMES[1]));
}

#[test]
fn pink_overlay_does_not_count_as_ink() {
    let mut img = RgbImage::from_pixel(2560, 1440, Rgb(BG));
    for y in 100..200 {
        for x in 50..300 {
            img.put_pixel(x, y, Rgb(PINK));
        }
    }
    let (g, _) = plane(&img, Screen::HeroBan).unwrap();
    assert!(g.px.iter().all(|&v| v < 0.2), "pink leaked into the ink");
}

#[test]
fn reads_1080p_with_a_1440p_pack() {
    let r = Reader::new(pack(&[0, 1]));
    for k in [0u8, 1] {
        let img = imageops::resize(
            &frame(k, Screen::HeroBan, 230),
            1920,
            1080,
            FilterType::Lanczos3,
        );
        let f = r.read_field(&img, Screen::HeroBan);
        assert_eq!(f.value.as_deref(), Some(NAMES[k as usize]));
        assert!(f.bbox.unwrap()[2] <= 400);
    }
}

#[test]
fn blank_or_tiny_frame_is_none() {
    let r = Reader::new(pack(&[0, 1]));
    let blank = RgbImage::from_pixel(2560, 1440, Rgb(BG));
    assert_eq!(r.read_field(&blank, Screen::HeroBan), Field::none());
}

#[test]
fn frame_too_narrow_for_the_title_is_none() {
    // A real title frame cut to 400 px wide: its 16:9 game rect is only
    // 400x225, so the region crops to 78x25, under the 124x39 floor, and
    // plane() refuses it even though the pixels it would read hold a title.
    let r = Reader::new(pack(&[0, 1]));
    let full = frame(0, Screen::HeroBan, 230);
    assert_eq!(
        r.read_field(&full, Screen::HeroBan).value.as_deref(),
        Some(NAMES[0])
    );
    let narrow = imageops::crop_imm(&full, 0, 0, 400, 1440).to_image();
    assert!(plane(&narrow, Screen::HeroBan).is_none());
    assert_eq!(r.read_field(&narrow, Screen::HeroBan), Field::none());
}

/// `inner` (a 16:9 frame) centred on a `w` x `h` black canvas: the bars
/// an ultrawide or 16:10 capture has around the game.
fn boxed(inner: &RgbImage, w: u32, h: u32) -> RgbImage {
    let mut img = RgbImage::from_pixel(w, h, Rgb([0, 0, 0]));
    imageops::replace(
        &mut img,
        inner,
        i64::from((w - inner.width()) / 2),
        i64::from((h - inner.height()) / 2),
    );
    img
}

#[test]
fn ultrawide_frame_reads_the_title_from_its_16_9_game_rect() {
    let r = Reader::new(pack(&[0, 1]));
    let inner = frame(1, Screen::HeroBan, 230);
    let wide = boxed(&inner, 3440, 1440);
    // The game rect is the centred 2560 px, 440 px in from the left.
    let (want, [x, y, w, h]) = plane(&inner, Screen::HeroBan).unwrap();
    let (got, rect) = plane(&wide, Screen::HeroBan).unwrap();
    assert_eq!(rect, [x + 440, y, w, h]);
    assert_eq!(got.px, want.px, "the same pixels as the 16:9 playfield");
    let f = r.read_field(&wide, Screen::HeroBan);
    assert_eq!(f.value.as_deref(), Some(NAMES[1]));
    let [x0, _, x1, _] = f.bbox.unwrap();
    assert!(x0 >= 440 && x1 <= 440 + 2560, "{x0} {x1}");
    assert_eq!(f.value, r.read_field(&inner, Screen::HeroBan).value);
}

#[test]
fn letterboxed_16_10_frame_reads_the_title_from_its_game_rect() {
    let r = Reader::new(pack(&[0, 1]));
    let inner = frame(0, Screen::MapVote, 230);
    let tall = boxed(&inner, 2560, 1600);
    let (_, [x, y, ..]) = plane(&inner, Screen::MapVote).unwrap();
    assert_eq!(plane(&tall, Screen::MapVote).unwrap().1[..2], [x, y + 80]);
    let f = r.read_field(&tall, Screen::MapVote);
    assert_eq!(f.value.as_deref(), Some(NAMES[0]));
}

#[test]
fn exact_16_9_frames_cut_the_same_rect_as_before() {
    // The full frame is its own game rect: the rect is the one the reader
    // cut before the game rect existed, at 1440p and at 1080p.
    let big = frame(0, Screen::HeroBan, 230);
    assert_eq!(plane(&big, Screen::HeroBan).unwrap().1, [32, 79, 496, 156]);
    assert_eq!(plane(&big, Screen::MapVote).unwrap().1, [32, 52, 496, 156]);
    let small = imageops::resize(&big, 1920, 1080, FilterType::Lanczos3);
    assert_eq!(
        plane(&small, Screen::HeroBan).unwrap().1,
        [24, 59, 372, 117]
    );
    // 359 px tall is the smallest game rect read without scaling up: the
    // crop is then exactly the 124x39 padded template.
    let tiny = |w, h| imageops::resize(&big, w, h, FilterType::Triangle);
    assert!(plane(&tiny(640, 360), Screen::HeroBan).is_some());
    assert!(plane(&tiny(320, 180), Screen::HeroBan).is_none());
    assert_eq!(hero_ban_rect(638, 359), Some([8, 20, 124, 39]));
    assert_eq!(hero_ban_rect(636, 358), None);
}

/// The HeroBan rect plane() cuts from a blank `w` x `h` frame.
fn hero_ban_rect(w: u32, h: u32) -> Option<[u32; 4]> {
    plane(&RgbImage::new(w, h), Screen::HeroBan).map(|(_, rect)| rect)
}

#[test]
fn non_16_9_frames_scale_the_offset_and_the_region_by_the_game_rect() {
    // The game rect's offset is added after scaling, and only the region
    // scales: a scale above 1 (3840x1600) pins that too.
    for (w, h, want) in [
        (2560, 1080, [344, 59, 372, 117]),
        (1920, 1200, [24, 119, 372, 117]),
        (3840, 1600, [534, 88, 551, 173]),
        (3440, 1440, [472, 79, 496, 156]),
        (2560, 1600, [32, 159, 496, 156]),
        (5120, 1440, [1312, 79, 496, 156]),
        (3840, 2160, [48, 119, 744, 234]),
    ] {
        assert_eq!(hero_ban_rect(w, h), Some(want), "{w}x{h}");
    }
}

#[test]
fn degenerate_frames_are_none_and_never_panic() {
    for (w, h) in [
        (0, 1440),
        (2560, 0),
        (1, 1),
        (100, 2000),
        (8000, 100),
        (320, 180),
    ] {
        for screen in [Screen::MapVote, Screen::HeroSelect, Screen::HeroBan] {
            assert!(
                plane(&RgbImage::new(w, h), screen).is_none(),
                "{w}x{h} {screen:?}"
            );
        }
    }
}

fn cs(class: &str, score: f32, strip: f32) -> ClassScore {
    ClassScore {
        class: class.to_string(),
        score,
        strip,
        dx: 0,
        dy: 0,
    }
}

#[test]
fn accept_rules_table() {
    let a = |r: &[ClassScore]| accept(r).map(|c| c.class.clone());
    // all three rules pass
    assert_eq!(
        a(&[cs("A", 0.95, 0.90), cs("B", 0.50, 0.40)]),
        Some("A".into())
    );
    // whole score below MIN_SCORE
    assert_eq!(
        a(&[cs("A", MIN_SCORE - 0.01, 0.90), cs("B", 0.30, 0.30)]),
        None
    );
    // weakest strip below MIN_STRIP
    assert_eq!(
        a(&[cs("A", 0.95, MIN_STRIP - 0.01), cs("B", 0.30, 0.30)]),
        None
    );
    // lead over the runner-up below MIN_MARGIN
    assert_eq!(
        a(&[cs("A", 0.95, 0.90), cs("B", 0.95 - MIN_MARGIN + 0.01, 0.85)]),
        None
    );
    // lead just over MIN_MARGIN passes
    assert_eq!(
        a(&[cs("A", 0.95, 0.90), cs("B", 0.95 - MIN_MARGIN - 0.01, 0.85)]),
        Some("A".into())
    );
    // one class pack: no runner-up, the lead is over 0
    assert_eq!(a(&[cs("A", 0.85, 0.75)]), Some("A".into()));
    // a negative runner-up counts as 0, so it cannot widen the lead
    assert_eq!(
        a(&[cs("A", 0.81, 0.75), cs("B", -0.50, -0.50)]),
        Some("A".into())
    );
    // empty ranking
    assert_eq!(a(&[]), None);
}

#[test]
fn setting_parse_and_gate() {
    for on in ["on", "ON", " 1 ", "true", "yes", "rank-v1"] {
        assert!(QueueTitleSetting::parse(on).is_on(), "{on}");
    }
    for off in ["", "off", "0", "no", "cv-v1"] {
        assert!(!QueueTitleSetting::parse(off).is_on(), "{off}");
    }
    assert!(!QueueTitleSetting::default().is_on());

    let dir = tempfile::tempdir().unwrap();
    // on without a pack: no reader
    assert!(Reader::for_setting(QueueTitleSetting::On, dir.path()).is_none());
    pack(&[0]).save_dir(&dir.path().join(TEMPLATE_DIR)).unwrap();
    // off with a pack: still no reader
    assert!(Reader::for_setting(QueueTitleSetting::Off, dir.path()).is_none());
    let r = Reader::for_setting(QueueTitleSetting::On, dir.path()).unwrap();
    assert_eq!(r.templates, pack(&[0]));
}

#[test]
fn pack_with_wrong_size_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = pack(&[0]);
    p.width = TW + 1;
    p.save_dir(dir.path()).unwrap();
    assert!(matches!(
        TemplateSet::load_dir(dir.path()),
        Err(TemplateError::Bad(..))
    ));
    assert!(matches!(
        TemplateSet::load_dir(&dir.path().join("nope")),
        Err(TemplateError::Missing(..))
    ));
}

/// A pack file that is there but cannot be read did not load; only a file
/// that is not there is missing.
#[test]
fn an_unreadable_pack_file_is_bad_not_missing() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(PACK_FILE)).unwrap();
    assert!(matches!(
        TemplateSet::load_dir(dir.path()),
        Err(TemplateError::Bad(..))
    ));
}

#[test]
fn pick_follows_the_policy() {
    let v = |s: &str| Field {
        value: Some(s.to_string()),
        confidence: 0.9,
        bbox: None,
    };
    let reads = vec![
        (Screen::MapVote, "last", v("M")),
        (Screen::HeroSelect, "last", v("S")),
        (Screen::HeroBan, "first", v("B1")),
        (Screen::HeroBan, "last", Field::none()),
    ];
    assert_eq!(pick(&reads).unwrap().value.as_deref(), Some("B1"));
    assert_eq!(pick(&reads[..2]).unwrap().value.as_deref(), Some("S"));
    assert!(pick(&reads[..1]).is_none());
}

#[test]
fn read_dump_dir_uses_the_policy() {
    let r = Reader::new(pack(&[0, 1]));
    let dir = tempfile::tempdir().unwrap();
    frame(1, Screen::HeroSelect, 230)
        .save(dir.path().join("heroselect_last.png"))
        .unwrap();
    // a mapvote frame alone is not part of the policy
    frame(0, Screen::MapVote, 230)
        .save(dir.path().join("mapvote_last.png"))
        .unwrap();
    let read = r.read_dump_dir(dir.path());
    assert_eq!(read.queue_title.value.as_deref(), Some(NAMES[1]));
    frame(0, Screen::HeroBan, 230)
        .save(dir.path().join("heroban_first.png"))
        .unwrap();
    let read = r.read_dump_dir(dir.path());
    assert_eq!(read.queue_title.value.as_deref(), Some(NAMES[0]));
}

/// Leave-one-session-out bench over local labelled pregame frames.
///
/// `SCUFFED_QUEUE_TITLE_BENCH` is the labels JSONL (path, screen, frame,
/// title_text per line); `SCUFFED_QUEUE_TITLE_OUT` is a folder for
/// `RESULT.md` and a pack learned from every frame (`pack/`). Both stay
/// outside the repo. 1080p is SYNTHETIC: the same frames, Lanczos3 downscaled.
#[test]
#[ignore = "needs local labelled pregame frames"]
fn bench_labelled_queue_titles() {
    use std::collections::{BTreeMap, BTreeSet};
    use std::fmt::Write as _;

    let (Ok(jsonl), Ok(out)) = (
        std::env::var("SCUFFED_QUEUE_TITLE_BENCH"),
        std::env::var("SCUFFED_QUEUE_TITLE_OUT"),
    ) else {
        eprintln!("set SCUFFED_QUEUE_TITLE_BENCH and SCUFFED_QUEUE_TITLE_OUT");
        return;
    };
    let out = std::path::PathBuf::from(out);

    #[derive(serde::Deserialize)]
    struct Row {
        path: String,
        screen: String,
        frame: String,
        title_text: String,
    }
    fn pl(i: &Item, small: bool) -> &Gray {
        if small { &i.p1080 } else { &i.p1440 }
    }
    struct Item {
        session: String,
        screen: Screen,
        frame: String,
        title: String,
        /// Planes at 1440p and at synthetic 1080p.
        p1440: Gray,
        p1080: Gray,
    }

    let mut items = Vec::new();
    for line in std::fs::read_to_string(&jsonl).unwrap().lines() {
        if line.trim().is_empty() {
            continue;
        }
        let r: Row = serde_json::from_str(line).unwrap();
        let screen = Screen::parse(&r.screen).unwrap();
        let p = std::path::Path::new(&r.path);
        let session = p
            .parent()
            .and_then(|d| d.file_name())
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let img = image::open(p).unwrap().to_rgb8();
        let small = imageops::resize(&img, 1920, 1080, FilterType::Lanczos3);
        items.push(Item {
            session,
            screen,
            frame: r.frame,
            title: r.title_text,
            p1440: plane(&img, screen).unwrap().0,
            p1080: plane(&small, screen).unwrap().0,
        });
    }
    let sessions: BTreeSet<&str> = items.iter().map(|i| i.session.as_str()).collect();
    let titles: BTreeSet<&str> = items.iter().map(|i| i.title.as_str()).collect();

    #[derive(Clone, Copy, PartialEq)]
    enum Res {
        Bad,
        Ok,
        None,
    }
    fn learn<'a>(it: impl Iterator<Item = (&'a Gray, &'a str)>) -> TemplateSet {
        let mut l = Learner::new();
        for (g, t) in it {
            l.add_plane(g, t);
        }
        l.build()
    }
    fn read(t: &TemplateSet, g: &Gray) -> (Option<String>, Vec<ClassScore>) {
        let ranked = rank(t, g);
        (accept(&ranked).map(|c| c.class.clone()), ranked)
    }

    let mut md = String::new();
    let _ = writeln!(
        md,
        "# Queue title reader bench (queue-title, recognizer `{RECOGNIZER_ID}`)\n"
    );
    let _ = writeln!(
        md,
        "{} frames, {} sessions, titles: {}. Thresholds: MIN_SCORE {MIN_SCORE}, MIN_STRIP {MIN_STRIP}, MIN_MARGIN {MIN_MARGIN}.\n",
        items.len(),
        sessions.len(),
        titles.iter().copied().collect::<Vec<_>>().join(", ")
    );

    // (name, train at 1080?, test at 1080?)
    let configs = [
        ("1440p (train 1440p, test 1440p)", false, false),
        (
            "SYNTHETIC 1080p, realistic (train 1440p, test Lanczos3 1080p)",
            false,
            true,
        ),
        (
            "SYNTHETIC 1080p (train Lanczos3 1080p, test Lanczos3 1080p)",
            true,
            true,
        ),
    ];
    let mut total_wrong = 0;
    for (name, tr, te) in configs {
        let mut res: Vec<Res> = vec![Res::None; items.len()];
        let mut got: Vec<Option<String>> = vec![None; items.len()];
        let (mut min_ok, mut min_ok_strip) = (f32::MAX, f32::MAX);
        let (mut max_other, mut max_other_strip, mut min_lead) = (f32::MIN, f32::MIN, f32::MAX);
        for s in &sessions {
            let t = learn(
                items
                    .iter()
                    .filter(|i| i.session != *s)
                    .map(|i| (pl(i, tr), i.title.as_str())),
            );
            for (k, i) in items.iter().enumerate().filter(|(_, i)| i.session == *s) {
                let (v, ranked) = read(&t, pl(i, te));
                for c in &ranked {
                    if c.class == i.title {
                        min_ok = min_ok.min(c.score);
                        min_ok_strip = min_ok_strip.min(c.strip);
                    } else {
                        max_other = max_other.max(c.score);
                        max_other_strip = max_other_strip.max(c.strip);
                    }
                }
                if ranked.len() > 1 {
                    min_lead = min_lead.min(ranked[0].score - ranked[1].score);
                }
                res[k] = match &v {
                    None => Res::None,
                    Some(c) if *c == i.title => Res::Ok,
                    Some(_) => Res::Bad,
                };
                got[k] = v;
            }
        }
        total_wrong += res.iter().filter(|r| **r == Res::Bad).count();
        let _ = writeln!(md, "## Leave-one-session-out: {name}\n");
        let _ = writeln!(
            md,
            "| group | frames | correct | wrong | None |\n|---|---|---|---|---|"
        );
        let mut groups: BTreeMap<String, [usize; 3]> = BTreeMap::new();
        for (i, r) in items.iter().zip(&res) {
            let slot = match r {
                Res::Ok => 0,
                Res::Bad => 1,
                Res::None => 2,
            };
            for g in [
                format!("screen {}", i.screen.as_str()),
                format!("screen {} {}", i.screen.as_str(), i.frame),
                format!("title {}", i.title),
                "all".to_string(),
            ] {
                groups.entry(g).or_default()[slot] += 1;
            }
        }
        for (g, [ok, bad, none]) in &groups {
            let _ = writeln!(md, "| {g} | {} | {ok} | {bad} | {none} |", ok + bad + none);
        }
        let _ = writeln!(
            md,
            "\nScores: correct class whole >= {min_ok:.3}, strip >= {min_ok_strip:.3}; other class whole <= {max_other:.3}, strip <= {max_other_strip:.3}; lead >= {min_lead:.3}.\n"
        );

        // one value per session by the policy
        let _ = writeln!(
            md,
            "Per-session policy (heroban last, heroban first, heroselect last):\n"
        );
        let _ = writeln!(md, "| session | truth | read | from |\n|---|---|---|---|");
        let (mut p_ok, mut p_bad, mut p_none) = (0, 0, 0);
        for s in &sessions {
            let truth = items
                .iter()
                .find(|i| i.session == *s)
                .unwrap()
                .title
                .clone();
            let mut pickd: Option<(String, String)> = None;
            for (sc, fr) in POLICY {
                if let Some((k, _)) = items.iter().enumerate().find(|(k, i)| {
                    i.session == *s && i.screen == sc && i.frame == fr && got[*k].is_some()
                }) {
                    pickd = Some((got[k].clone().unwrap(), format!("{}_{fr}", sc.as_str())));
                    break;
                }
            }
            let (read, from) = match &pickd {
                Some((v, f)) => {
                    if *v == truth {
                        p_ok += 1
                    } else {
                        p_bad += 1
                    }
                    (v.as_str(), f.as_str())
                }
                None => {
                    p_none += 1;
                    ("None", "-")
                }
            };
            let _ = writeln!(md, "| {s} | {truth} | {read} | {from} |");
        }
        total_wrong += p_bad;
        let _ = writeln!(
            md,
            "\nPolicy: {p_ok} correct, {p_bad} wrong, {p_none} None of {} sessions.\n",
            sessions.len()
        );
    }

    // held out class: the pack never saw it, so every frame must be None
    let _ = writeln!(md, "## Held-out title (pack learned without it)\n");
    let _ = writeln!(
        md,
        "| left out | test size | frames | None | read as other | max whole | max strip |\n|---|---|---|---|---|---|---|"
    );
    for held in &titles {
        let t = learn(
            items
                .iter()
                .filter(|i| i.title != *held)
                .map(|i| (&i.p1440, i.title.as_str())),
        );
        for (label, small) in [("1440p", false), ("SYNTHETIC 1080p", true)] {
            let (mut none, mut other, mut mw, mut ms) = (0, 0, f32::MIN, f32::MIN);
            let held_items: Vec<&Item> = items.iter().filter(|i| i.title == *held).collect();
            for i in &held_items {
                let (v, ranked) = read(&t, pl(i, small));
                mw = mw.max(ranked[0].score);
                ms = ms.max(ranked[0].strip);
                if v.is_none() { none += 1 } else { other += 1 }
            }
            total_wrong += other;
            let _ = writeln!(
                md,
                "| {held} | {label} | {} | {none} | {other} | {mw:.3} | {ms:.3} |",
                held_items.len()
            );
        }
    }

    // a pack from every frame, for local use
    let all = learn(items.iter().map(|i| (&i.p1440, i.title.as_str())));
    all.save_dir(&out.join("pack")).unwrap();
    let _ = writeln!(
        md,
        "\nPack from all {} frames (1440p) written to `pack/{PACK_FILE}`; install under `<data_dir>/{TEMPLATE_DIR}/`. The pack can also arrive there through the tracker's pack download, which moves a folder whose `{PACK_FILE}` is not the one it installed (or that holds other files) to `<data_dir>/templates-kept/` first.",
        items.len()
    );
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("RESULT.md"), &md).unwrap();
    println!("{md}");
    assert_eq!(total_wrong, 0, "wrong reads in the bench");
}
