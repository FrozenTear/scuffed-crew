//! Match-start phase screens: map vote, preferred hero, hero ban, hero select (OCR site P7).
//!
//! Each screen has a pixel gate (no OCR) and then a title or layout check:
//!
//! | phase | pixel gate | ocr-v1 title check (Tesseract, top-centre h/4 crop) | `reader = "new"` |
//! |---|---|---|---|
//! | [`GamePhase::MapVote`] | navy ≥ 0.40 in the top quarter | `VOTE` and `MAP`; map names from the same text | words-v1 `vote_for_a_map` or `selecting_map`; map names from card art (`cv-v1`), OCR text when a card is low-margin |
//! | [`GamePhase::HeroBan`] | red ≥ 0.003 and dark ≥ 0.30 in the top sixth | `BAN HERO`, `TEAM BAN SCORE` or `VOTE TO BAN` | words-v1 `ban_heroes` |
//! | [`GamePhase::PreferredHero`] | navy chrome (with dimmed-overlay fallback), center-only ban-red veto, 3 role-icon NCC, Row-0 gutters and nameplate contrast ([`super::preferred_hero`]); or select gate | `PREFERRED HERO`, or `SELECT` and `HERO` on dark navy chrome | layout check (language-independent) or words-v1 `select_a_preferred_hero` |
//! | [`GamePhase::HeroSelect`] | dark ≥ 0.50 in the top eighth and grid variance ≥ 2000 | `ASSEMBLE`, or `SELECT` and `HERO` without dark navy chrome | OCR fallback when `select_a_preferred_hero` mask is unloaded |
//!
//! The ratios are measured on the centred 16:9 play area, so side or top bars
//! do not count. The order is vote, ban, preferred, select; the first confirmed
//! detector wins.
//! `reader = "new"` confirms a loaded mask and runs no OCR for the title.
//! Map names on a confirmed vote use card art first; OCR text is asked only
//! when a card is low-margin. A detector with no mask keeps its OCR phrases.
//! Pixel gates and the stability deferral are the same for both readers.

use image::{DynamicImage, RgbImage};

use super::GamePhase;
use super::preferred_hero;
use super::stability::FrameStability;
use crate::frame::geometry::game_rect_16_9;
use crate::shadow::result::phrase::{Phrase, PhraseRead};

/// Detect map-vote / preferred-hero / hero-ban / hero-select phase (ocr-v1).
///
/// Converts the frame to RGB once; detectors share that buffer (P6).
pub fn detect_phase(img: &DynamicImage) -> GamePhase {
    let rgb = img.to_rgb8();
    detect_phase_with_rgb(img, &rgb)
}

/// Same as [`detect_phase`] when the caller already holds an RGB conversion
/// (e.g. poll tick that also runs the outcome detectors on the same frame).
pub fn detect_phase_with_rgb(img: &DynamicImage, rgb: &RgbImage) -> GamePhase {
    if let Some(phase) = detect_map_vote(img, rgb) {
        return phase;
    }
    if detect_hero_ban(img, rgb) {
        return GamePhase::HeroBan;
    }
    if preferred_hero::is_preferred_hero(rgb) {
        tracing::info!("preferred hero screen detected (layout)");
        return GamePhase::PreferredHero;
    }
    if let Some(phase) = detect_select_or_preferred(img, rgb) {
        return phase;
    }
    GamePhase::Unknown
}

/// Who confirms a phase screen once its pixel gate passed (P7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PhaseSource {
    /// Tesseract over the top-centre crop (`reader = "ocr-v1"`).
    #[default]
    Ocr,
    /// The words-v1 phrase masks (`reader = "new"`). Only a sure read is a
    /// signal; a suspect or absent read is not, and no OCR runs. A detector
    /// with none of its masks loaded keeps the OCR check.
    Words,
}

impl PhaseSource {
    /// The source for this reader setting (`reader = "new"` or not).
    pub fn for_reader(use_new_reader: bool) -> Self {
        if use_new_reader {
            PhaseSource::Words
        } else {
            PhaseSource::Ocr
        }
    }
}

/// Poll-tick phase detection (PR-A). Two differences from the one-shot path,
/// neither changing what a phase screen ultimately detects as:
///
/// 1. All three detectors confirm with OCR of the *identical* top-center crop
///    — the one-shot path can run that same Tesseract call up to three times
///    on a tick where several pixel gates pass (dark combat scenes routinely
///    pass the ban/select gates). Here the crop is recognized once and each
///    gate-passing detector checks its phrases against the shared text.
/// 2. The confirm is gated on temporal stability ([`FrameStability`]): phase
///    screens hold still for 10s+, combat frames never do, so the confirm
///    stops burning a Tesseract call on every dark mid-fight tick. First
///    sighting of a screen defers one tick — well inside every phase screen's
///    lifetime.
///
/// Pixel gates, thresholds, phrase checks, and priority order are shared with
/// the one-shot detectors — fixture parity holds by construction. `source`
/// says who confirms ([`PhaseSource`]); under [`PhaseSource::Words`] the
/// crop is recognized only for a gate-passing detector without a mask.
pub fn detect_phase_polled(
    img: &DynamicImage,
    rgb: &RgbImage,
    stability: &mut FrameStability,
    source: PhaseSource,
) -> GamePhase {
    detect_phase_polled_with(
        img,
        rgb,
        stability,
        source,
        false,
        crate::shadow::read_phrase,
        // A screen without a mask keeps the OCR check, while OCR is on.
        // With OCR off there is no check to fall back to: that screen is
        // not confirmed, and the read is not asked for. The missing mask is
        // what the switch reports (`ocr_switch::PackGroup::PhaseTitles`).
        |crop: &DynamicImage| {
            if crate::ocr::gate::is_off() {
                None
            } else {
                crate::ocr::recognize_sparse_region(crop).ok()
            }
        },
    )
}

/// [`detect_phase_polled`] with the phrase read and the OCR as arguments
/// (tests). `words` is called only under [`PhaseSource::Words`], for a
/// gate-passing screen; `None` from it (no mask) leaves that screen to the
/// OCR. `ocr` runs at most once per tick, and only when a gate-passing
/// screen needs it. `quiet` leaves the miss lines without the OCR text.
pub fn detect_phase_polled_with(
    img: &DynamicImage,
    rgb: &RgbImage,
    stability: &mut FrameStability,
    source: PhaseSource,
    quiet: bool,
    words: impl Fn(Phrase, &RgbImage) -> Option<PhraseRead>,
    ocr: impl FnOnce(&DynamicImage) -> Option<String>,
) -> GamePhase {
    let (w, h) = rgb.dimensions();

    let navy = navy_ratio(rgb);
    let vote_gate = navy >= 0.40;
    let (red_ratio, dark_ratio) = ban_ratios(rgb);
    let ban_gate = red_ratio >= BAN_RED_MIN && dark_ratio >= BAN_DARK_MIN;
    let preferred_layout = preferred_hero::is_preferred_hero(rgb);
    let select_dark = select_header_dark_ratio(rgb);
    // The grid-variance scan only matters when the header gate passed.
    let select_variance = if select_dark >= 0.50 {
        select_grid_variance(rgb)
    } else {
        0.0
    };
    let select_gate = select_dark >= 0.50 && select_variance >= 2000.0;

    if !vote_gate && !ban_gate && !preferred_layout && !select_gate {
        tracing::debug!(navy, red_ratio, dark_ratio, select_dark, "phase gates fail");
        return GamePhase::Unknown;
    }

    let top_region = img.crop_imm(w / 4, 0, w / 2, h / 4);
    if !stability.check("phase_top", &top_region) {
        tracing::debug!(
            navy,
            red_ratio,
            dark_ratio,
            preferred_layout,
            select_dark,
            select_variance,
            "phase pixel gate passed but top region not stable: deferring confirm"
        );
        return GamePhase::Unknown;
    }

    // The words-v1 read of one gate-passing screen: `Some(confirmed)` when
    // its mask is loaded, `None` to leave it to the OCR.
    let read = |phrase: Phrase| {
        if source != PhaseSource::Words {
            return None;
        }
        let read = words(phrase, rgb)?;
        if !quiet {
            tracing::debug!(phrase = phrase.id(), ?read, "phase title (words-v1)");
        }
        Some(read.is_signal())
    };
    // The crop's OCR text, recognized on first use only.
    let mut ocr = Some(ocr);
    let mut text: Option<Option<String>> = None;
    let mut upper = || -> Option<String> {
        text.get_or_insert_with(|| {
            ocr.take()
                .and_then(|f| f(&top_region))
                .map(|t| t.to_uppercase())
        })
        .clone()
    };

    if vote_gate {
        // Two titles of one screen: VOTE FOR A MAP while the vote is open,
        // SELECTING MAP once the map is drawn. A sure read of either is the
        // vote. The second is read only when the first is not sure, and the
        // OCR only when neither mask is loaded (a version 1 pack has the
        // first alone, and then decides alone).
        let vote = read(Phrase::VoteForAMap);
        let selecting = if vote == Some(true) {
            None
        } else {
            read(Phrase::SelectingMap)
        };
        match (vote, selecting) {
            (Some(true), _) | (_, Some(true)) => {
                tracing::info!(navy_ratio = navy, "map vote screen detected (words-v1)");
                let maps = vote_maps_cv(rgb, &mut upper);
                return GamePhase::MapVote { maps };
            }
            (Some(false), _) | (_, Some(false)) => {}
            (None, None) => {
                if let Some(text) = upper() {
                    let phase = confirm_map_vote(&text, navy, quiet);
                    if let Some(phase) = phase {
                        return phase;
                    }
                }
            }
        }
    }
    if ban_gate {
        let confirmed = match read(Phrase::BanHeroes) {
            Some(sure) => {
                if sure {
                    tracing::info!(red_ratio, "hero ban screen detected (words-v1)");
                }
                sure
            }
            None => upper().is_some_and(|t| confirm_hero_ban(&t, red_ratio, dark_ratio, quiet)),
        };
        if confirmed {
            return GamePhase::HeroBan;
        }
    }
    if preferred_layout {
        tracing::info!("preferred hero screen detected (layout)");
        return GamePhase::PreferredHero;
    }
    if select_gate {
        let phase = match read(Phrase::SelectAPreferredHero) {
            Some(true) => {
                tracing::info!(
                    variance = select_variance,
                    "preferred hero screen detected (words-v1)"
                );
                Some(GamePhase::PreferredHero)
            }
            Some(false) => None,
            None => upper().and_then(|t| {
                confirm_select_or_preferred(&t, rgb, select_dark, select_variance, quiet)
            }),
        };
        if let Some(phase) = phase {
            return phase;
        }
    }
    GamePhase::Unknown
}

/// Pixel-scan stride: ratio tests tolerate 1-in-2 sampling and cut CPU ~4×.
const SCAN_STRIDE: u32 = 2;

/// The raw pixel-gate measurements every phase detector thresholds on.
/// Exposed so `examples/phaseprobe.rs` (and fixture tests) can show HOW FAR
/// a frame is from each gate — the 2026-07-14 session-merge went undiagnosed
/// for a full evening because a failed gate produced no signal at all.
#[derive(Debug, Clone, Copy)]
pub struct GateMetrics {
    /// Dark-navy ratio in the top quarter (map-vote gate, needs ≥0.40).
    pub navy_ratio: f32,
    /// Red-accent ratio in the top sixth (hero-ban gate, needs ≥0.003 — only
    /// the "TEAM BAN SCORE" text is bright red on the 2026-07 screen).
    pub ban_red_ratio: f32,
    /// Dark ratio in the top sixth (hero-ban gate, needs ≥0.30).
    pub ban_dark_ratio: f32,
    /// Dark ratio in the top eighth (hero-select gate, needs ≥0.50).
    pub select_dark_header_ratio: f32,
    /// Color variance across the lower-half sample grid (hero-select gate,
    /// needs ≥2000).
    pub select_grid_variance: f64,
    /// Layout/chrome scores for the pre-ban Preferred Hero screen.
    pub preferred_hero: preferred_hero::PreferredHeroScores,
}

/// Measure every phase pixel gate on a frame without running any OCR.
pub fn gate_metrics(rgb: &RgbImage) -> GateMetrics {
    let (red, dark) = ban_ratios(rgb);
    GateMetrics {
        navy_ratio: navy_ratio(rgb),
        ban_red_ratio: red,
        ban_dark_ratio: dark,
        select_dark_header_ratio: select_header_dark_ratio(rgb),
        select_grid_variance: select_grid_variance(rgb),
        preferred_hero: preferred_hero::scores(rgb),
    }
}

/// Dark-navy background ratio in the top quarter of the play area (map-vote gate).
fn navy_ratio(rgb: &RgbImage) -> f32 {
    let (gx, gy, w, h) = game_rect_16_9(rgb.width(), rgb.height());
    let mut navy_count = 0u32;
    let mut total = 0u32;

    // Sample the top quarter and side margins (avoiding the map cards in center)
    for y in (gy..gy + h / 4).step_by(SCAN_STRIDE as usize) {
        for x in (gx..gx + w).step_by(SCAN_STRIDE as usize) {
            let pixel = rgb.get_pixel(x, y);
            let [r, g, b] = pixel.0;
            total += 1;
            // The 2026-07 vote screen background sits around (16,25,41)-(16,25,58):
            // far darker than the pre-patch navy (b never reaches 70). Blue only
            // needs to dominate red, not be bright.
            if r < 50 && g < 50 && b > 30 && (b as i32 - r as i32) > 12 {
                navy_count += 1;
            }
        }
    }

    if total == 0 {
        return 0.0;
    }
    navy_count as f32 / total as f32
}

fn detect_map_vote(img: &DynamicImage, rgb: &RgbImage) -> Option<GamePhase> {
    let (w, h) = rgb.dimensions();

    // Map vote screen in OW2 has a dark blue/navy background with slight gradient.
    // The center third of the screen contains 3 map preview cards.
    // Characteristic: dark navy pixels dominate the background.
    let navy_ratio = navy_ratio(rgb);
    if navy_ratio < 0.40 {
        return None;
    }

    // Confirm with OCR on the top portion. The "VOTE FOR A MAP" header bottoms
    // out around 0.17h, so crop h/4 to include it whole.
    let top_region = img.crop_imm(w / 4, 0, w / 2, h / 4);
    match crate::ocr::recognize_sparse_region(&top_region) {
        Ok(text) => confirm_map_vote(&text.to_uppercase(), navy_ratio, false),
        Err(_) => None,
    }
}

/// A phase miss. `quiet` drops the OCR text and keeps the same message.
macro_rules! phase_miss {
    ($quiet:expr, $text:expr, $msg:literal, $($field:tt)*) => {
        if $quiet {
            tracing::debug!($($field)* $msg);
        } else {
            let text = $text.chars().take(80).collect::<String>();
            tracing::debug!($($field)* text = %text, $msg);
        }
    };
}

/// Vote-screen phrase: both `VOTE` and `MAP`. One word can be chat.
fn confirm_map_vote(upper: &str, navy_ratio: f32, quiet: bool) -> Option<GamePhase> {
    if upper.contains("VOTE") && upper.contains("MAP") {
        let maps = extract_map_names(upper);
        tracing::info!(navy_ratio, maps = ?maps, "map vote screen detected");
        Some(GamePhase::MapVote { maps })
    } else {
        phase_miss!(
            quiet,
            upper,
            "map-vote pixel gate passed but OCR did not confirm",
            navy_ratio = navy_ratio,
        );
        None
    }
}

/// Hero-ban pixel gate: red-accent and dark ratios in the top sixth.
const BAN_RED_MIN: f32 = 0.003;
const BAN_DARK_MIN: f32 = 0.30;

/// Whether `rgb` passes the hero-ban pixel gate (no OCR, no stability).
pub fn passes_ban_gate(rgb: &RgbImage) -> bool {
    let (red, dark) = ban_ratios(rgb);
    red >= BAN_RED_MIN && dark >= BAN_DARK_MIN
}

/// (red-accent, dark) ratios in the top sixth of the play area (hero-ban gates).
fn ban_ratios(rgb: &RgbImage) -> (f32, f32) {
    let (gx, gy, w, h) = game_rect_16_9(rgb.width(), rgb.height());
    let header_h = h / 6;
    let mut red_accent = 0u32;
    let mut dark_count = 0u32;
    let mut total = 0u32;

    for y in (gy..gy + header_h).step_by(SCAN_STRIDE as usize) {
        for x in (gx..gx + w).step_by(SCAN_STRIDE as usize) {
            let pixel = rgb.get_pixel(x, y);
            let [r, g, b] = pixel.0;
            total += 1;
            if r > 150 && g < 80 && b < 80 {
                red_accent += 1;
            }
            if r < 50 && g < 50 && b < 70 {
                dark_count += 1;
            }
        }
    }

    if total == 0 {
        return (0.0, 0.0);
    }
    (
        red_accent as f32 / total as f32,
        dark_count as f32 / total as f32,
    )
}

fn detect_hero_ban(img: &DynamicImage, rgb: &RgbImage) -> bool {
    let (w, h) = rgb.dimensions();

    // Hero ban screen shows red "TEAM BAN SCORE" text and a "BAN HEROES n"
    // header over a dark background. The bright-red pixels are ONLY that text
    // (~0.5% of the top sixth on the 2026-07 screen), so the red gate is a
    // low bar — the OCR phrase check is what carries specificity.
    let (red_ratio, dark_ratio) = ban_ratios(rgb);
    if red_ratio < BAN_RED_MIN || dark_ratio < BAN_DARK_MIN {
        return false;
    }

    // Confirm with OCR. Crop h/4: "TEAM BAN SCORE" sits near the top edge and
    // "BAN HEROES n" bottoms out around 0.20h.
    let top_region = img.crop_imm(w / 4, 0, w / 2, h / 4);
    match crate::ocr::recognize_sparse_region(&top_region) {
        Ok(text) => confirm_hero_ban(&text.to_uppercase(), red_ratio, dark_ratio, false),
        Err(_) => false,
    }
}

/// Hero-ban phrase, not bare `BAN`. The crop can catch names and chat.
fn confirm_hero_ban(upper: &str, red_ratio: f32, dark_ratio: f32, quiet: bool) -> bool {
    if hero_ban_phrase(upper) {
        tracing::info!(red_ratio, "hero ban screen detected");
        true
    } else {
        phase_miss!(
            quiet,
            upper,
            "hero-ban pixel gate passed but OCR did not confirm",
            red_ratio = red_ratio,
            dark_ratio = dark_ratio,
        );
        false
    }
}

pub(crate) fn hero_ban_phrase(upper: &str) -> bool {
    upper.contains("BAN HERO") || upper.contains("TEAM BAN SCORE") || upper.contains("VOTE TO BAN")
}

fn confirm_select_or_preferred(
    upper: &str,
    rgb: &RgbImage,
    dark_ratio: f32,
    variance: f64,
    quiet: bool,
) -> Option<GamePhase> {
    if upper.contains("PREFERRED HERO") {
        tracing::info!(variance, "preferred hero screen detected (ocr)");
        return Some(GamePhase::PreferredHero);
    }
    if upper.contains("SELECT") && upper.contains("HERO") {
        if preferred_hero::has_dark_navy_chrome(rgb) {
            tracing::info!(
                variance,
                "preferred hero screen detected (ocr + navy chrome)"
            );
            return Some(GamePhase::PreferredHero);
        }
        tracing::info!(variance, "hero select screen detected");
        return Some(GamePhase::HeroSelect);
    }
    if upper.contains("ASSEMBLE") {
        tracing::info!(variance, "hero select screen detected");
        return Some(GamePhase::HeroSelect);
    }
    phase_miss!(
        quiet,
        upper,
        "hero-select pixel gates passed but OCR did not confirm",
        dark_ratio = dark_ratio,
        variance = variance,
    );
    None
}

/// Ban Heroes layout, not an end-reel wake. No Tesseract.
pub fn detect_ban_screen(_img: &DynamicImage, rgb: &RgbImage) -> bool {
    ban_screen_layout(rgb)
}

/// Pixel-only Ban Heroes gate used to veto letterbox end-reel wakes.
pub(crate) fn ban_screen_layout(rgb: &RgbImage) -> bool {
    let (red, dark) = ban_ratios(rgb);
    let banner = center_red_banner_ratio(rgb);
    // A full-width vote bar is enough. A red title alone is not.
    banner >= 0.10 || (red >= 0.003 && dark >= 0.30 && banner >= 0.04)
}

/// Red-accent fraction in a thin mid-frame band (the `VOTE TO BAN HEROES`
/// bar sits around y 44–56% and spans the playfield).
fn center_red_banner_ratio(rgb: &RgbImage) -> f32 {
    let (gx, gy, w, h) = game_rect_16_9(rgb.width(), rgb.height());
    let y0 = gy + h * 440 / 1000;
    let y1 = (gy + h * 560 / 1000).max(y0 + 1);
    let mut red = 0u32;
    let mut total = 0u32;
    for y in (y0..y1.min(gy + h)).step_by(SCAN_STRIDE as usize) {
        for x in (gx..gx + w).step_by(SCAN_STRIDE as usize) {
            let [r, g, b] = rgb.get_pixel(x, y).0;
            total += 1;
            if r > 140 && (i16::from(r) - i16::from(g)) > 50 && (i16::from(r) - i16::from(b)) > 50 {
                red += 1;
            }
        }
    }
    if total == 0 {
        0.0
    } else {
        red as f32 / total as f32
    }
}

/// Dark ratio in the top eighth of the play area (hero-select header gate).
fn select_header_dark_ratio(rgb: &RgbImage) -> f32 {
    let (gx, gy, w, h) = game_rect_16_9(rgb.width(), rgb.height());
    let header_h = h / 8;
    let mut dark_header = 0u32;
    let mut header_total = 0u32;

    for y in (gy..gy + header_h).step_by(SCAN_STRIDE as usize) {
        for x in (gx..gx + w).step_by(SCAN_STRIDE as usize) {
            let pixel = rgb.get_pixel(x, y);
            let [r, g, b] = pixel.0;
            header_total += 1;
            if r < 80 && g < 80 && b < 100 {
                dark_header += 1;
            }
        }
    }

    if header_total == 0 {
        return 0.0;
    }
    dark_header as f32 / header_total as f32
}

/// Color variance across a sample grid of the lower half (hero-grid gate).
fn select_grid_variance(rgb: &RgbImage) -> f64 {
    let (gx, gy, w, h) = game_rect_16_9(rgb.width(), rgb.height());
    let bottom_start = h / 2;
    let step_x = (w / 50).max(1);
    let step_y = ((h - bottom_start) / 20).max(1);
    let mut colors: Vec<[u8; 3]> = Vec::new();

    for sy in 0..20 {
        for sx in 0..50 {
            let x = sx * step_x;
            let y = bottom_start + sy * step_y;
            if x < w && y < h {
                let pixel = rgb.get_pixel(gx + x, gy + y);
                colors.push(pixel.0);
            }
        }
    }

    if colors.len() < 100 {
        return 0.0;
    }

    // Hero grid should be colorful — high variance across the samples.
    let avg_r = colors.iter().map(|c| c[0] as f64).sum::<f64>() / colors.len() as f64;
    let avg_g = colors.iter().map(|c| c[1] as f64).sum::<f64>() / colors.len() as f64;
    let avg_b = colors.iter().map(|c| c[2] as f64).sum::<f64>() / colors.len() as f64;

    colors
        .iter()
        .map(|c| {
            let dr = c[0] as f64 - avg_r;
            let dg = c[1] as f64 - avg_g;
            let db = c[2] as f64 - avg_b;
            dr * dr + dg * dg + db * db
        })
        .sum::<f64>()
        / colors.len() as f64
}

fn detect_select_or_preferred(img: &DynamicImage, rgb: &RgbImage) -> Option<GamePhase> {
    let (w, h) = rgb.dimensions();

    // Hero select / preferred hero fallback characteristics:
    // - Header shows "SELECT A PREFERRED HERO" before the ban vote, and
    //   "ASSEMBLE YOUR TEAM" on the post-ban hero select
    // - Has a bright, colorful hero grid in the lower 2/3
    // - Top banner area is relatively dark with text
    // - Bottom area has high color variance from hero portraits

    let dark_ratio = select_header_dark_ratio(rgb);
    if dark_ratio < 0.50 {
        return None;
    }

    let variance = select_grid_variance(rgb);
    if variance < 2000.0 {
        return None;
    }

    // Confirm with OCR. The title bottoms out around 0.20h — well below the
    // h/8 dark-header band — so crop h/4.
    let top_region = img.crop_imm(w / 4, 0, w / 2, h / 4);
    match crate::ocr::recognize_sparse_region(&top_region) {
        Ok(text) => {
            confirm_select_or_preferred(&text.to_uppercase(), rgb, dark_ratio, variance, false)
        }
        Err(_) => None,
    }
}

const MAP_NAMES: &[&str] = &[
    "CIRCUIT ROYAL",
    "DORADO",
    "HAVANA",
    "JUNKERTOWN",
    "RIALTO",
    "ROUTE 66",
    "SHAMBALI",
    // Bare "WATCHPOINT" is a prefix token, not a map. A second occurrence
    // beside a Grímsvötn card is a Gibraltar card (see below). "GRIMSVOTN"
    // is its own key.
    "WATCHPOINT",
    "GIBRALTAR",
    "GRIMSVOTN",
    "BLIZZARD WORLD",
    "EICHENWALDE",
    "ADLERSBRUNN",
    "HOLLYWOOD",
    // Not bare "KING"/"ROW" — they substring-match unrelated text
    // ("WRECKING", "BROWN"); apostrophe loss in OCR is covered by both forms.
    "KING'S ROW",
    "KINGS ROW",
    "MIDTOWN",
    "NUMBANI",
    "PARAISO",
    "PARAÍSO",
    "NEON JUNCTION",
    "ANTARCTIC",
    "BUSAN",
    "ILIOS",
    "LIJIANG",
    "NEPAL",
    "OASIS",
    "SAMOA",
    "COLOSSEO",
    "ESPERANCA",
    "ESPERANÇA",
    "NEW QUEEN",
    "RUNASAPI",
    "NEW JUNK",
    "SURAVASA",
    "HANAOKA",
    "THRONE",
    "ANUBIS",
    "AATLIS",
    "GUILLARD",
];

/// True when `raw` names three distinct canonical maps.
fn three_canonical_vote_maps(raw: &[String]) -> bool {
    let mut names = Vec::new();
    for m in raw {
        let Some(name) = crate::parse::canonical_map(m) else {
            continue;
        };
        if !names.iter().any(|n| n == &name) {
            names.push(name);
        }
    }
    names.len() == 3
}

/// Publish vote maps only when three distinct canonical names are known.
/// A partial list would arm the candidate veto and hide a correct top-bar
/// read of a winning map that was never named.
fn publish_complete_vote_maps(raw: Vec<String>) -> Vec<String> {
    if three_canonical_vote_maps(&raw) {
        raw
    } else {
        Vec::new()
    }
}

/// Map names for a vote the new reader already confirmed.
///
/// Card art (`cv-v1`) is tried first. When all three cards are sure and
/// name three distinct canonical maps, those names are returned and OCR is
/// not asked. A low-margin card falls back to the existing text matcher on
/// the same top-centre h/4 crop ocr-v1 uses (best-effort, not the card name
/// band). OCR names replace the sure card names. Maps are published only
/// when that OCR list still names three distinct canonical maps. A partial
/// list is withheld (`Vec::new()`), so session `map_candidates` stays empty
/// and the candidate veto stays inactive.
fn vote_maps_cv(rgb: &RgbImage, ocr_upper: impl FnOnce() -> Option<String>) -> Vec<String> {
    vote_maps_cv_from_sure(crate::shadow::map_vote::sure_map_queries(rgb), ocr_upper)
}

/// [`vote_maps_cv`] with the sure card names already in hand (tests).
fn vote_maps_cv_from_sure(
    sure: Vec<String>,
    ocr_upper: impl FnOnce() -> Option<String>,
) -> Vec<String> {
    if three_canonical_vote_maps(&sure) {
        tracing::info!(maps = ?sure, "map vote cards read (cv-v1)");
        return sure;
    }
    if let Some(text) = ocr_upper() {
        let maps = extract_map_names(&text);
        if !maps.is_empty() {
            let published = publish_complete_vote_maps(maps);
            if !published.is_empty() {
                tracing::info!(maps = ?published, "map vote names from OCR fallback");
            }
            return published;
        }
    }
    Vec::new()
}

/// Text matcher used by ocr-v1 and by the cv-v1 low-margin fallback.
#[cfg(test)]
pub(crate) fn vote_maps_from_text(text: &str) -> Vec<String> {
    extract_map_names(&text.to_uppercase())
}

/// Pull map names off the vote screen's OCR text. `text` is the uppercased OCR
/// dump. Exact `contains` alone went 0-for-2 in the field (07-18) — even a clean
/// "ROUTE 66" missed — so this glyph-normalizes both sides (`1`/`|`/`l`→`i`,
/// `0`→`o`; shared with the scoreboard reader) and falls back to a per-length
/// fuzzy match. Returns the raw MAP_NAMES entries; the caller canonicalizes them
/// through the MAPS table (`parse::canonical_map`).
fn extract_map_names(text: &str) -> Vec<String> {
    let norm = crate::parse::normalize_ocr_glyphs(&text.to_lowercase());
    let words: Vec<&str> = norm.split_whitespace().collect();

    let mut found = Vec::new();
    for &name in MAP_NAMES {
        let name_norm = crate::parse::normalize_ocr_glyphs(&name.to_lowercase());

        // Exact (normalized) substring first.
        if norm.contains(&name_norm) {
            found.push(name.to_string());
            continue;
        }

        // Fuzzy per word / window, looser threshold for short names.
        let parts: Vec<&str> = name_norm.split_whitespace().collect();
        let threshold = crate::parse::map_fuzzy_threshold(
            name_norm.chars().filter(|c| !c.is_whitespace()).count(),
        );
        let matched = if parts.len() == 1 {
            words
                .iter()
                .any(|w| strsim::normalized_levenshtein(w, &name_norm) >= threshold)
        } else {
            words
                .windows(parts.len())
                .any(|win| strsim::normalized_levenshtein(&win.join(" "), &name_norm) >= threshold)
        };
        if matched {
            found.push(name.to_string());
        }
    }
    // One "WATCHPOINT" next to a Grímsvötn key is that card's prefix, so the
    // token is dropped. Two or more means the extra card is Gibraltar: emit
    // GIBRALTAR (canonical_map no longer trusts a bare WATCHPOINT) and drop
    // the raw prefix. A lone WATCHPOINT stays in the list; canonical_map
    // turns it into no candidate.
    reconcile_watchpoint_votes(&norm, &mut found);
    found
}

fn reconcile_watchpoint_votes(norm: &str, found: &mut Vec<String>) {
    let folded = |name: &str| crate::parse::normalize_ocr_glyphs(&name.to_lowercase());
    let grimsvotn_present = found.iter().any(|name| folded(name).contains("grimsvotn"));
    if !grimsvotn_present {
        return;
    }
    // A watchpoint token whose next word is Grímsvötn is that card's prefix.
    // Counting every token treated the same Grímsvötn card, read twice, as
    // a second map and added a phantom Gibraltar.
    let words: Vec<&str> = norm
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let mut leftover_watchpoint = 0usize;
    for (i, word) in words.iter().enumerate() {
        if *word != "watchpoint" {
            continue;
        }
        let next = words.get(i + 1).copied().unwrap_or("");
        let next_folded = folded(next).replace('6', "o");
        if !next_folded.contains("grimsvotn") {
            leftover_watchpoint += 1;
        }
    }
    found.retain(|name| folded(name) != "watchpoint");
    // Glyph fold turns `l` into `i`, so compare the folded token, not the
    // raw spelling. Otherwise a Gibraltar card already in the list is added
    // again.
    let gibraltar = folded("gibraltar");
    if leftover_watchpoint >= 1 && !found.iter().any(|name| folded(name) == gibraltar) {
        found.push("GIBRALTAR".to_string());
    }
}

#[cfg(test)]
#[path = "tests_match_start.rs"]
mod tests;
