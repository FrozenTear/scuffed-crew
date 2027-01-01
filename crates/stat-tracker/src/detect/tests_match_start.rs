use super::*;

#[test]
fn vote_reader_recovers_mangled_names() {
    // The vote screen OCR text is uppercased before extract_map_names.
    // Glyph-mangled ILIOS variants and a clean ROUTE 66 must all resolve.
    // (Mutation check: revert extract_map_names to `text.contains(name)`
    // and every ILIOS assertion here fails — plus the field-observed clean
    // "ROUTE 66" that the old exact path also missed.)
    assert!(extract_map_names("1LIOS").contains(&"ILIOS".to_string()));
    assert!(extract_map_names("IL10S").contains(&"ILIOS".to_string()));
    assert!(extract_map_names("|LIOS").contains(&"ILIOS".to_string()));
    assert!(extract_map_names("ROUTE 66").contains(&"ROUTE 66".to_string()));
    // A realistic multi-option vote line.
    let maps = extract_map_names("VOTE FOR A MAP  1LIOS   NEPAL   0ASIS");
    assert!(maps.contains(&"ILIOS".to_string()));
    assert!(maps.contains(&"NEPAL".to_string()));
    assert!(maps.contains(&"OASIS".to_string()));
}

#[test]
fn vote_reader_splits_the_two_watchpoint_maps() {
    let gibraltar = extract_map_names("WATCHPOINT: GIBRALTAR");
    assert!(gibraltar.contains(&"GIBRALTAR".to_string()));
    assert!(!gibraltar.iter().any(|name| name == "GRIMSVOTN"));
    assert_eq!(
        crate::parse::canonical_map("GIBRALTAR").as_deref(),
        Some("Watchpoint: Gibraltar")
    );

    let grimsvotn = extract_map_names("WATCHPOINT: GRÍMSVÖTN");
    assert!(grimsvotn.contains(&"GRIMSVOTN".to_string()));
    assert!(!grimsvotn.iter().any(|name| name == "GIBRALTAR"));
    assert_eq!(
        crate::parse::canonical_map("GRIMSVOTN").as_deref(),
        Some("Watchpoint: Grímsvötn")
    );

    let bare = extract_map_names("WATCHPOINT");
    assert!(bare.contains(&"WATCHPOINT".to_string()));
    assert_eq!(
        crate::parse::canonical_map("WATCHPOINT").as_deref(),
        None,
        "a lone watchpoint token is not a Gibraltar candidate"
    );
    let prefixed = extract_map_names("WATCHPOINT: GRIMSVOTN");
    assert!(prefixed.contains(&"GRIMSVOTN".to_string()));
    assert!(
        !prefixed.iter().any(|name| name == "WATCHPOINT"),
        "one prefix beside Grímsvötn is that card: {prefixed:?}"
    );

    let both = extract_map_names("WATCHPOINT   WATCHPOINT: GRÍMSVÖTN");
    assert!(
        both.contains(&"GIBRALTAR".to_string()),
        "a second watchpoint card is Gibraltar: {both:?}"
    );
    assert!(both.contains(&"GRIMSVOTN".to_string()));
    assert!(!both.iter().any(|name| name == "WATCHPOINT"));
    assert_eq!(
        crate::parse::canonical_map("GIBRALTAR").as_deref(),
        Some("Watchpoint: Gibraltar")
    );

    let labeled = extract_map_names("WATCHPOINT: GIBRALTAR WATCHPOINT: GRIMSVOTN");
    assert!(labeled.contains(&"GIBRALTAR".to_string()));
    assert!(labeled.contains(&"GRIMSVOTN".to_string()));
    assert_eq!(
        labeled.iter().filter(|name| *name == "GIBRALTAR").count(),
        1,
        "an existing Gibraltar token is not added twice: {labeled:?}"
    );

    let twice = extract_map_names("WATCHPOINT: GRIMSVOTN WATCHPOINT: GRIMSVOTN");
    assert!(
        !twice.iter().any(|name| name == "GIBRALTAR"),
        "the same Grímsvötn card read twice is not a second map: {twice:?}"
    );
    assert!(twice.iter().any(|name| name == "GRIMSVOTN"));
}

#[test]
fn vote_reader_keeps_halloween_aliases() {
    let adlers = extract_map_names("ADLERSBRUNN");
    assert!(adlers.contains(&"ADLERSBRUNN".to_string()));
    assert_eq!(
        crate::parse::canonical_map("ADLERSBRUNN").as_deref(),
        Some("Eichenwalde")
    );
    let hollywood = extract_map_names("HALLOWEEN HOLLYWOOD");
    assert!(hollywood.contains(&"HOLLYWOOD".to_string()));
    let lijiang = extract_map_names("HALLOWEEN LIJIANG");
    assert!(lijiang.contains(&"LIJIANG".to_string()));
    let guillard = extract_map_names("CHATEAU GUILLARD");
    assert!(guillard.contains(&"GUILLARD".to_string()));
    assert_eq!(
        crate::parse::canonical_map("GUILLARD").as_deref(),
        Some("Château Guillard")
    );
}

#[test]
fn vote_reader_ignores_non_map_text() {
    // Header words and hero names on the vote screen must not read as maps.
    let maps = extract_map_names("VOTE FOR A MAP  REAPER  SOMBRA  DOCTRINE");
    assert!(maps.is_empty(), "unexpected maps: {maps:?}");
}

// ------------------------------------------------ polled path (P7)

/// Top quarter navy: passes the map-vote gate only.
fn vote_frame() -> RgbImage {
    let mut img = RgbImage::from_pixel(1280, 720, image::Rgb([90, 90, 90]));
    for y in 0..180 {
        for x in 0..1280 {
            img.put_pixel(x, y, image::Rgb([16, 25, 58]));
        }
    }
    img
}

/// Dark top sixth with a red title strip: passes the ban gate only.
fn ban_frame() -> RgbImage {
    let mut img = RgbImage::from_pixel(1280, 720, image::Rgb([120, 120, 120]));
    for y in 0..120 {
        for x in 0..1280 {
            img.put_pixel(x, y, image::Rgb([10, 10, 20]));
        }
    }
    for y in 20..30 {
        for x in 560..720 {
            img.put_pixel(x, y, image::Rgb([200, 24, 24]));
        }
    }
    img
}

/// Colourful lower half under `top`: passes the select gate (and with a
/// navy top, the vote gate too).
fn select_frame(top: [u8; 3]) -> RgbImage {
    let mut img = RgbImage::from_pixel(1280, 720, image::Rgb(top));
    for y in 360..720u32 {
        for x in 0..1280u32 {
            let c = [
                (x * 7 % 256) as u8,
                (y * 13 % 256) as u8,
                ((x + y) * 5 % 256) as u8,
            ];
            img.put_pixel(x, y, image::Rgb(c));
        }
    }
    img
}

/// Navy top with a red strip over a hero grid: passes all three gates.
fn all_gates_frame() -> RgbImage {
    let mut img = select_frame([16, 25, 58]);
    for y in 20..30 {
        for x in 560..720 {
            img.put_pixel(x, y, image::Rgb([200, 24, 24]));
        }
    }
    img
}

/// Two polled ticks of one frame (the first only primes stability).
fn polled(
    rgb: &RgbImage,
    source: PhaseSource,
    words: impl Fn(Phrase, &RgbImage) -> Option<PhraseRead>,
    ocr: impl Fn(&DynamicImage) -> Option<String>,
) -> GamePhase {
    let img = DynamicImage::ImageRgb8(rgb.clone());
    let mut stab = FrameStability::default();
    let first = detect_phase_polled_with(&img, rgb, &mut stab, source, false, &words, &ocr);
    assert_eq!(first, GamePhase::Unknown, "first sighting defers");
    detect_phase_polled_with(&img, rgb, &mut stab, source, false, &words, &ocr)
}

fn no_ocr(_: &DynamicImage) -> Option<String> {
    panic!("OCR ran although the phrase mask is loaded")
}

/// Vote name fallback may ask OCR when card art is low-margin. Title
/// confirm still does not need it.
fn silent_ocr(_: &DynamicImage) -> Option<String> {
    None
}

fn no_words(_: Phrase, _: &RgbImage) -> Option<PhraseRead> {
    panic!("the words-v1 masks were read under ocr-v1")
}

fn sure_for(want: Phrase) -> impl Fn(Phrase, &RgbImage) -> Option<PhraseRead> {
    move |p, _| {
        Some(if p == want {
            PhraseRead::Sure(0.95)
        } else {
            PhraseRead::Absent(0.3)
        })
    }
}

#[test]
fn the_test_frames_pass_only_their_gates() {
    let m = gate_metrics(&vote_frame());
    assert!(m.navy_ratio >= 0.40 && m.ban_red_ratio < 0.003);
    assert!(m.select_grid_variance < 2000.0);
    assert!(!m.preferred_hero.is_preferred_hero());
    let m = gate_metrics(&ban_frame());
    assert!(m.navy_ratio < 0.40 && m.ban_red_ratio >= 0.003 && m.ban_dark_ratio >= 0.30);
    assert!(m.select_grid_variance < 2000.0);
    assert!(!m.preferred_hero.is_preferred_hero());
    let m = gate_metrics(&select_frame([10, 10, 10]));
    assert!(m.navy_ratio < 0.40 && m.ban_red_ratio < 0.003);
    assert!(m.select_dark_header_ratio >= 0.50 && m.select_grid_variance >= 2000.0);
    assert!(!m.preferred_hero.is_preferred_hero());
    let m = gate_metrics(&select_frame([16, 25, 58]));
    assert!(m.navy_ratio >= 0.40 && m.select_grid_variance >= 2000.0);
    assert!(!m.preferred_hero.is_preferred_hero());
}

#[test]
fn under_words_a_sure_phrase_is_the_phase_and_no_ocr_runs() {
    let w = PhaseSource::Words;
    assert_eq!(
        polled(&vote_frame(), w, sure_for(Phrase::VoteForAMap), silent_ocr),
        GamePhase::MapVote { maps: Vec::new() }
    );
    assert_eq!(
        polled(&ban_frame(), w, sure_for(Phrase::BanHeroes), no_ocr),
        GamePhase::HeroBan
    );
    assert_eq!(
        polled(
            &select_frame([10, 10, 10]),
            w,
            sure_for(Phrase::SelectAPreferredHero),
            no_ocr
        ),
        GamePhase::PreferredHero
    );
}

#[test]
fn under_words_a_suspect_or_absent_phrase_is_no_phase_and_no_ocr_runs() {
    for read in [PhraseRead::Suspect(0.69), PhraseRead::Absent(0.2)] {
        let words = move |_: Phrase, _: &RgbImage| Some(read);
        for frame in [vote_frame(), ban_frame(), select_frame([10, 10, 10])] {
            assert_eq!(
                polled(&frame, PhaseSource::Words, words, no_ocr),
                GamePhase::Unknown,
                "{read:?}"
            );
        }
    }
}

#[test]
fn under_words_a_screen_without_a_mask_keeps_the_ocr_check() {
    // No mask for this screen's title: the OCR confirms it, as today.
    let unloaded = |missing: Phrase| {
        move |p: Phrase, _: &RgbImage| {
            let vote = |p| matches!(p, Phrase::VoteForAMap | Phrase::SelectingMap);
            // the vote detector has two masks: both are missing
            (p != missing && !(vote(p) && vote(missing))).then_some(PhraseRead::Absent(0.2))
        }
    };
    let text = |t: &'static str| move |_: &DynamicImage| Some(t.to_string());
    let w = PhaseSource::Words;
    assert_eq!(
        polled(
            &vote_frame(),
            w,
            unloaded(Phrase::VoteForAMap),
            text("vote for a map  ilios")
        ),
        GamePhase::MapVote {
            maps: vec!["ILIOS".to_string()]
        }
    );
    assert_eq!(
        polled(
            &ban_frame(),
            w,
            unloaded(Phrase::BanHeroes),
            text("BAN HEROES 20")
        ),
        GamePhase::HeroBan
    );
    assert_eq!(
        polled(
            &select_frame([10, 10, 10]),
            w,
            unloaded(Phrase::SelectAPreferredHero),
            text("ASSEMBLE YOUR TEAM")
        ),
        GamePhase::HeroSelect
    );
    assert_eq!(
        polled(
            &select_frame([10, 10, 10]),
            w,
            unloaded(Phrase::SelectAPreferredHero),
            text("SELECT A PREFERRED HERO")
        ),
        GamePhase::PreferredHero
    );
    // A loaded mask is never overruled by the OCR, sure or not.
    let absent = |_: Phrase, _: &RgbImage| Some(PhraseRead::Absent(0.2));
    assert_eq!(
        polled(
            &select_frame([10, 10, 10]),
            w,
            absent,
            text("SELECT A PREFERRED HERO")
        ),
        GamePhase::Unknown
    );
}

#[test]
fn ocr_v1_never_reads_the_masks() {
    let o = PhaseSource::Ocr;
    let text = |t: &'static str| move |_: &DynamicImage| Some(t.to_string());
    assert_eq!(
        polled(&vote_frame(), o, no_words, text("VOTE FOR A MAP")),
        GamePhase::MapVote { maps: Vec::new() }
    );
    assert_eq!(
        polled(&ban_frame(), o, no_words, text("TEAM BAN SCORE")),
        GamePhase::HeroBan
    );
    assert_eq!(
        polled(
            &select_frame([10, 10, 10]),
            o,
            no_words,
            text("ASSEMBLE YOUR TEAM")
        ),
        GamePhase::HeroSelect
    );
    assert_eq!(
        polled(
            &select_frame([10, 10, 10]),
            o,
            no_words,
            text("SELECT A PREFERRED HERO")
        ),
        GamePhase::PreferredHero
    );
    assert_eq!(
        polled(&vote_frame(), o, no_words, |_: &DynamicImage| None),
        GamePhase::Unknown
    );
    assert_eq!(PhaseSource::for_reader(false), PhaseSource::Ocr);
    assert_eq!(PhaseSource::for_reader(true), PhaseSource::Words);
    assert_eq!(PhaseSource::default(), PhaseSource::Ocr);
}

#[test]
fn the_pixel_gates_still_gate_the_phrase_read() {
    let black = RgbImage::from_pixel(1280, 720, image::Rgb([0, 0, 0]));
    let sky = RgbImage::from_pixel(1280, 720, image::Rgb([150, 190, 230]));
    let read_any = |_: Phrase, _: &RgbImage| -> Option<PhraseRead> {
        panic!("a phrase was read with every gate shut")
    };
    for frame in [black, sky] {
        let img = DynamicImage::ImageRgb8(frame.clone());
        let mut stab = FrameStability::default();
        for _ in 0..2 {
            assert_eq!(
                detect_phase_polled_with(
                    &img,
                    &frame,
                    &mut stab,
                    PhaseSource::Words,
                    false,
                    read_any,
                    no_ocr
                ),
                GamePhase::Unknown
            );
        }
    }
    // Only the gate-passing screen's phrases are read.
    for (frame, open) in [
        (
            vote_frame(),
            vec![Phrase::VoteForAMap, Phrase::SelectingMap],
        ),
        (ban_frame(), vec![Phrase::BanHeroes]),
        (
            select_frame([10, 10, 10]),
            vec![Phrase::SelectAPreferredHero],
        ),
    ] {
        let only_open = move |p: Phrase, _: &RgbImage| {
            assert!(open.contains(&p), "a shut gate's phrase was read: {p:?}");
            Some(PhraseRead::Absent(0.2))
        };
        assert_eq!(
            polled(&frame, PhaseSource::Words, only_open, no_ocr),
            GamePhase::Unknown
        );
    }
}

#[test]
fn under_words_the_order_is_vote_then_ban_then_preferred() {
    // Navy top over a hero grid passes the vote and the select gates.
    let both = select_frame([16, 25, 58]);
    let all_sure = |_: Phrase, _: &RgbImage| Some(PhraseRead::Sure(0.95));
    assert_eq!(
        polled(&both, PhaseSource::Words, all_sure, silent_ocr),
        GamePhase::MapVote { maps: Vec::new() }
    );
    // The preferred-hero pick sits on the vote screen's navy: the vote
    // title is absent, so the preferred-hero title decides.
    assert_eq!(
        polled(
            &both,
            PhaseSource::Words,
            sure_for(Phrase::SelectAPreferredHero),
            no_ocr
        ),
        GamePhase::PreferredHero
    );
}

/// F260-6: every position in the order, on one frame that passes all
/// three gates.
#[test]
fn under_words_the_order_holds_with_every_gate_open() {
    let all = all_gates_frame();
    let m = gate_metrics(&all);
    assert!(m.navy_ratio >= 0.40);
    assert!(m.ban_red_ratio >= 0.003 && m.ban_dark_ratio >= 0.30);
    assert!(m.select_dark_header_ratio >= 0.50 && m.select_grid_variance >= 2000.0);
    let sure = |these: &'static [Phrase]| {
        move |p: Phrase, _: &RgbImage| {
            Some(if these.contains(&p) {
                PhraseRead::Sure(0.95)
            } else {
                PhraseRead::Absent(0.3)
            })
        }
    };
    let w = PhaseSource::Words;
    let vote = GamePhase::MapVote { maps: Vec::new() };
    use Phrase::{BanHeroes, SelectAPreferredHero, SelectingMap, VoteForAMap};
    // vote before ban and preferred
    assert_eq!(
        polled(
            &all,
            w,
            sure(&[VoteForAMap, BanHeroes, SelectAPreferredHero]),
            silent_ocr
        ),
        vote
    );
    assert_eq!(
        polled(
            &all,
            w,
            sure(&[SelectingMap, BanHeroes, SelectAPreferredHero]),
            silent_ocr
        ),
        vote
    );
    assert_eq!(
        polled(&all, w, sure(&[VoteForAMap, BanHeroes]), silent_ocr),
        vote
    );
    assert_eq!(
        polled(
            &all,
            w,
            sure(&[VoteForAMap, SelectAPreferredHero]),
            silent_ocr
        ),
        vote
    );
    // ban before preferred
    assert_eq!(
        polled(&all, w, sure(&[BanHeroes, SelectAPreferredHero]), no_ocr),
        GamePhase::HeroBan
    );
    assert_eq!(
        polled(&all, w, sure(&[BanHeroes]), no_ocr),
        GamePhase::HeroBan
    );
    // preferred last
    assert_eq!(
        polled(&all, w, sure(&[SelectAPreferredHero]), no_ocr),
        GamePhase::PreferredHero
    );
    assert_eq!(polled(&all, w, sure(&[]), no_ocr), GamePhase::Unknown);
    // The same order under ocr-v1, from one text.
    let text = |t: &'static str| move |_: &DynamicImage| Some(t.to_string());
    let o = PhaseSource::Ocr;
    assert_eq!(
        polled(
            &all,
            o,
            no_words,
            text("VOTE FOR A MAP  BAN HEROES  ASSEMBLE")
        ),
        vote
    );
    assert_eq!(
        polled(&all, o, no_words, text("BAN HEROES  ASSEMBLE")),
        GamePhase::HeroBan
    );
    assert_eq!(
        polled(&all, o, no_words, text("SELECT A PREFERRED HERO")),
        GamePhase::PreferredHero
    );
    assert_eq!(
        polled(&all, o, no_words, text("ASSEMBLE")),
        GamePhase::HeroSelect
    );
}

/// F260-6: the OCR text is recognized once per tick and every detector
/// that needs it gets the same text.
#[test]
fn two_detectors_share_one_ocr_text_on_a_tick() {
    use std::cell::Cell;
    let all = all_gates_frame();
    // The vote detector takes the text first and rejects it; the ban
    // and select detectors then check the same text.
    for (said, want) in [
        ("TEAM BAN SCORE", GamePhase::HeroBan),
        ("SELECT A PREFERRED HERO", GamePhase::PreferredHero),
        ("ASSEMBLE YOUR TEAM", GamePhase::HeroSelect),
        ("NOTHING HERE", GamePhase::Unknown),
    ] {
        let calls = Cell::new(0);
        let once = |_: &DynamicImage| {
            calls.set(calls.get() + 1);
            Some(said.to_string())
        };
        assert_eq!(
            polled(&all, PhaseSource::Ocr, no_words, once),
            want,
            "{said}"
        );
        // two ticks; the first defers before any OCR
        assert_eq!(calls.get(), 1, "{said}");
        // Under words with no mask at all: the same, shared the same way.
        let calls = Cell::new(0);
        let once = |_: &DynamicImage| {
            calls.set(calls.get() + 1);
            Some(said.to_string())
        };
        let none = |_: Phrase, _: &RgbImage| None;
        assert_eq!(polled(&all, PhaseSource::Words, none, once), want, "{said}");
        assert_eq!(calls.get(), 1, "{said}");
    }
    // No text (OCR failed): asked once, no phase for any detector.
    let calls = Cell::new(0);
    let fails = |_: &DynamicImage| {
        calls.set(calls.get() + 1);
        None
    };
    assert_eq!(
        polled(&all, PhaseSource::Ocr, no_words, fails),
        GamePhase::Unknown
    );
    assert_eq!(calls.get(), 1);
}

// ------------------------------------------- SELECTING MAP (O7b)

/// A read per phrase; a phrase not listed has no mask.
fn reads(list: &[(Phrase, PhraseRead)]) -> impl Fn(Phrase, &RgbImage) -> Option<PhraseRead> {
    let list = list.to_vec();
    move |p, _| list.iter().find(|(q, _)| *q == p).map(|(_, r)| *r)
}

#[test]
fn under_words_a_sure_selecting_map_is_the_map_vote() {
    let w = PhaseSource::Words;
    let vote = GamePhase::MapVote { maps: Vec::new() };
    let (sure, suspect, absent) = (
        PhraseRead::Sure(0.95),
        PhraseRead::Suspect(0.5),
        PhraseRead::Absent(0.2),
    );
    const V: Phrase = Phrase::VoteForAMap;
    const S: Phrase = Phrase::SelectingMap;
    // SELECTING MAP on screen: the vote title half-matches (suspect).
    assert_eq!(
        polled(
            &vote_frame(),
            w,
            reads(&[(V, suspect), (S, sure)]),
            silent_ocr
        ),
        vote
    );
    assert_eq!(
        polled(
            &vote_frame(),
            w,
            reads(&[(V, absent), (S, sure)]),
            silent_ocr
        ),
        vote
    );
    // A pack with the selecting mask alone still confirms by it.
    assert_eq!(
        polled(&vote_frame(), w, reads(&[(S, sure)]), silent_ocr),
        vote
    );
    // VOTE FOR A MAP on screen: sure by the first title, as before.
    assert_eq!(
        polled(
            &vote_frame(),
            w,
            reads(&[(V, sure), (S, absent)]),
            silent_ocr
        ),
        vote
    );
}

#[test]
fn under_words_a_suspect_or_absent_selecting_map_is_no_phase_and_no_ocr_runs() {
    let w = PhaseSource::Words;
    const V: Phrase = Phrase::VoteForAMap;
    const S: Phrase = Phrase::SelectingMap;
    const SUSPECT: PhraseRead = PhraseRead::Suspect(0.69);
    const ABSENT: PhraseRead = PhraseRead::Absent(0.2);
    for list in [
        &[(V, ABSENT), (S, SUSPECT)][..],
        &[(V, ABSENT), (S, ABSENT)],
        &[(V, SUSPECT), (S, SUSPECT)],
        // one mask loaded and not sure: the detector is loaded, no OCR
        &[(S, SUSPECT)],
        &[(S, ABSENT)],
        &[(V, SUSPECT)],
    ] {
        assert_eq!(
            polled(&vote_frame(), w, reads(list), no_ocr),
            GamePhase::Unknown,
            "{list:?}"
        );
    }
}

#[test]
fn selecting_map_confirms_only_the_map_vote() {
    let w = PhaseSource::Words;
    // Sure on the ban and the select screens (their own titles absent):
    // not a ban, not a select, and the vote gate is shut so not a vote.
    let sel_only = sure_for(Phrase::SelectingMap);
    assert_eq!(
        polled(&ban_frame(), w, &sel_only, no_ocr),
        GamePhase::Unknown
    );
    assert_eq!(
        polled(&select_frame([10, 10, 10]), w, &sel_only, no_ocr),
        GamePhase::Unknown
    );
    // With every gate open it is the vote, never the ban or the select.
    assert_eq!(
        polled(&all_gates_frame(), w, &sel_only, silent_ocr),
        GamePhase::MapVote { maps: Vec::new() }
    );
}

/// A words-v1 version 1 pack has no `selecting_map` mask: the vote
/// detector behaves exactly as before (#260).
#[test]
fn a_pack_without_selecting_map_reads_the_vote_as_before() {
    use std::cell::RefCell;
    let w = PhaseSource::Words;
    const V: Phrase = Phrase::VoteForAMap;
    let asked = RefCell::new(Vec::new());
    let v1 = |read: PhraseRead| {
        let asked = &asked;
        move |p: Phrase, _: &RgbImage| {
            asked.borrow_mut().push(p);
            (p == V).then_some(read)
        }
    };
    // sure: the vote, and the missing mask is not even asked for
    assert_eq!(
        polled(&vote_frame(), w, v1(PhraseRead::Sure(0.95)), silent_ocr),
        GamePhase::MapVote { maps: Vec::new() }
    );
    assert_eq!(*asked.borrow(), vec![V]);
    // not sure (SELECTING MAP reads 0.50 on the vote mask): no phase,
    // and no OCR although the selecting mask is missing
    for read in [PhraseRead::Suspect(0.5), PhraseRead::Absent(0.2)] {
        assert_eq!(
            polled(&vote_frame(), w, v1(read), no_ocr),
            GamePhase::Unknown
        );
    }
    // neither mask: the OCR check, with SELECTING MAP through "VOTES"
    let text = |t: &'static str| move |_: &DynamicImage| Some(t.to_string());
    let none = |_: Phrase, _: &RgbImage| None;
    assert_eq!(
        polled(&vote_frame(), w, none, text("SELECTING MAP  2 VOTES")),
        GamePhase::MapVote { maps: Vec::new() }
    );
}

#[test]
fn under_words_the_first_sighting_still_defers() {
    let img = DynamicImage::ImageRgb8(vote_frame());
    let rgb = vote_frame();
    let mut stab = FrameStability::default();
    let never = |_: Phrase, _: &RgbImage| -> Option<PhraseRead> {
        panic!("the phrase was read before the screen held still")
    };
    assert_eq!(
        detect_phase_polled_with(
            &img,
            &rgb,
            &mut stab,
            PhaseSource::Words,
            false,
            never,
            no_ocr
        ),
        GamePhase::Unknown
    );
}

#[test]
fn hero_select_ocr_no_longer_takes_a_bare_choose() {
    let dark = select_frame([10, 10, 10]);
    assert_eq!(
        confirm_select_or_preferred("CHOOSE YOUR HERO", &dark, 0.9, 5000.0, false),
        None
    );
    assert_eq!(
        confirm_select_or_preferred("CHOOSE", &dark, 0.9, 5000.0, false),
        None
    );
    assert_eq!(
        confirm_select_or_preferred("ASSEMBLE YOUR TEAM", &dark, 0.9, 5000.0, false),
        Some(GamePhase::HeroSelect)
    );
    assert_eq!(
        confirm_select_or_preferred("SELECT A PREFERRED HERO", &dark, 0.9, 5000.0, false),
        Some(GamePhase::PreferredHero)
    );
}

#[test]
fn hero_ban_phrase_accepts_vote_to_ban() {
    assert!(hero_ban_phrase("BAN HEROES 20"));
    assert!(hero_ban_phrase("TEAM BAN SCORE"));
    assert!(hero_ban_phrase("VOTE TO BAN HEROES"));
    assert!(!hero_ban_phrase("BAN"));
    assert!(!hero_ban_phrase("READY"));
    assert!(!hero_ban_phrase("ENTERING GAME"));
}

fn ban_heroes_layout_frame() -> RgbImage {
    use image::Rgb;
    let mut img = RgbImage::from_pixel(640, 360, Rgb([12, 16, 28]));
    for y in 0..40 {
        for x in 0..640 {
            img.put_pixel(x, y, Rgb([8, 8, 12]));
            img.put_pixel(x, 359 - y, Rgb([8, 8, 12]));
        }
    }
    // Colorful hero-grid tiles in the mid band.
    for row in 0..3 {
        for col in 0..8 {
            let x0 = 40 + col * 72;
            let y0 = 70 + row * 70;
            let color = Rgb([
                40 + (col as u8) * 24,
                80 + (row as u8) * 40,
                160u8.saturating_sub(col as u8 * 12),
            ]);
            for y in y0..y0 + 50 {
                for x in x0..x0 + 60 {
                    if x < 640 && y < 360 {
                        img.put_pixel(x, y, color);
                    }
                }
            }
        }
    }
    // Full-width VOTE TO BAN bar (y ~46–54%).
    for y in 166..196 {
        for x in 0..640 {
            img.put_pixel(x, y, Rgb([180, 28, 32]));
        }
    }
    // Header red accent ("BAN HEROES 20").
    for y in 8..22 {
        for x in 250..390 {
            img.put_pixel(x, y, Rgb([200, 24, 24]));
        }
    }
    img
}

#[test]
fn detect_ban_screen_fires_on_vote_bar_layout() {
    let rgb = ban_heroes_layout_frame();
    let img = DynamicImage::ImageRgb8(rgb.clone());
    assert!(
        ban_screen_layout(&rgb),
        "Ban Heroes chrome + red vote bar must open the hook"
    );
    assert!(
        detect_ban_screen(&img, &rgb),
        "public hook is the layout gate (OCR not required this PR)"
    );
}

#[test]
fn under_words_low_margin_cards_fall_back_to_ocr_map_names() {
    let w = PhaseSource::Words;
    let text = |_: &DynamicImage| Some("VOTE FOR A MAP  ILIOS  NEPAL  OASIS".to_string());
    assert_eq!(
        polled(&vote_frame(), w, sure_for(Phrase::VoteForAMap), text),
        GamePhase::MapVote {
            maps: vec![
                "ILIOS".to_string(),
                "NEPAL".to_string(),
                "OASIS".to_string()
            ]
        }
    );
}

#[test]
fn cv_v1_publishes_maps_only_when_all_three_cards_are_sure() {
    let sure = vec![
        "ilios".to_string(),
        "nepal".to_string(),
        "oasis".to_string(),
    ];
    let maps = vote_maps_cv_from_sure(sure.clone(), || {
        panic!("OCR ran although all three cards were sure")
    });
    assert_eq!(maps, sure);
}

#[test]
fn cv_v1_withholds_a_partial_vote_list_when_ocr_is_off_or_short() {
    let one = vec!["ilios".to_string()];
    assert!(
        vote_maps_cv_from_sure(one.clone(), || None).is_empty(),
        "one sure card with OCR off must not publish maps"
    );
    let two = vec!["ilios".to_string(), "nepal".to_string()];
    assert!(
        vote_maps_cv_from_sure(two.clone(), || None).is_empty(),
        "two sure cards with OCR off must not publish maps"
    );
    assert!(
        vote_maps_cv_from_sure(two, || Some("VOTE FOR A MAP  ILIOS".to_string())).is_empty(),
        "OCR with fewer than three canonical names must not publish maps"
    );
    // A blank vote frame names no sure cards. OCR off withholds maps.
    let rgb = vote_frame();
    assert!(vote_maps_cv(&rgb, || None).is_empty());
}

#[test]
fn under_words_a_partial_ocr_fallback_withholds_vote_maps() {
    let w = PhaseSource::Words;
    let text = |_: &DynamicImage| Some("VOTE FOR A MAP  ILIOS".to_string());
    assert_eq!(
        polled(&vote_frame(), w, sure_for(Phrase::VoteForAMap), text),
        GamePhase::MapVote { maps: Vec::new() }
    );
}

#[test]
fn ocr_v1_vote_names_still_come_from_the_text_matcher() {
    let o = PhaseSource::Ocr;
    let text = |_: &DynamicImage| Some("VOTE FOR A MAP  ILIOS".to_string());
    assert_eq!(
        polled(&vote_frame(), o, no_words, text),
        GamePhase::MapVote {
            maps: vec!["ILIOS".to_string()]
        }
    );
}

#[test]
fn detect_ban_screen_rejects_flat_loading_and_combat() {
    use image::Rgb;
    let black = RgbImage::from_pixel(640, 360, Rgb([0, 0, 0]));
    assert!(!ban_screen_layout(&black));
    let sky = RgbImage::from_pixel(640, 360, Rgb([180, 200, 220]));
    assert!(!ban_screen_layout(&sky));
    // ENTERING GAME: dark bars + flat navy mid, no red vote bar.
    let mut entering = RgbImage::from_pixel(640, 360, Rgb([0, 0, 0]));
    for y in 140..220 {
        for x in 0..640 {
            entering.put_pixel(x, y, Rgb([18, 24, 38]));
        }
    }
    assert!(!ban_screen_layout(&entering));
}

#[test]
fn duplicate_sure_card_names_withhold_maps() {
    let dup = vec![
        "ilios".to_string(),
        "ilios".to_string(),
        "oasis".to_string(),
    ];
    assert!(
        vote_maps_cv_from_sure(dup, || None).is_empty(),
        "duplicate canonical names among sure cards must withhold maps"
    );
}

/// `frame` in the middle of a black frame of `w` x `h`.
fn with_bars(frame: &RgbImage, w: u32, h: u32) -> RgbImage {
    let mut out = RgbImage::new(w, h);
    let (x, y) = ((w - frame.width()) / 2, (h - frame.height()) / 2);
    image::imageops::replace(&mut out, frame, i64::from(x), i64::from(y));
    out
}

#[test]
fn bars_around_the_play_area_do_not_change_the_gates() {
    // About 0.5% red in the top sixth, as on the real ban screen.
    let mut thin_ban = ban_frame();
    for y in 25..30 {
        for x in 560..720 {
            thin_ban.put_pixel(x, y, image::Rgb([10, 10, 20]));
        }
    }
    let frames = [
        vote_frame(),
        thin_ban.clone(),
        select_frame([10, 10, 10]),
        all_gates_frame(),
    ];
    // 32:9 with side bars, and 16:10 with bars above and below.
    for (w, h) in [(2560, 720), (1280, 800)] {
        for frame in &frames {
            let (plain, barred) = (gate_metrics(frame), gate_metrics(&with_bars(frame, w, h)));
            assert_eq!(plain.navy_ratio, barred.navy_ratio, "{w}x{h}");
            assert_eq!(plain.ban_red_ratio, barred.ban_red_ratio, "{w}x{h}");
            assert_eq!(plain.ban_dark_ratio, barred.ban_dark_ratio, "{w}x{h}");
            assert_eq!(
                plain.select_dark_header_ratio, barred.select_dark_header_ratio,
                "{w}x{h}"
            );
            assert_eq!(
                plain.select_grid_variance, barred.select_grid_variance,
                "{w}x{h}"
            );
        }
        let vote_bar = ban_heroes_layout_frame();
        let plain = center_red_banner_ratio(&vote_bar);
        let (bw, bh) = (w / 2, h / 2);
        assert_eq!(
            plain,
            center_red_banner_ratio(&with_bars(&vote_bar, bw, bh))
        );
    }
    let barred = with_bars(&thin_ban, 2560, 720);
    assert_eq!(
        polled(
            &barred,
            PhaseSource::Words,
            sure_for(Phrase::BanHeroes),
            no_ocr
        ),
        GamePhase::HeroBan
    );
}
