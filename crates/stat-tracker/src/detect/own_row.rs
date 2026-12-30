//! The member's own scoreboard row without name OCR (OCR site T4, alpha.7 O9).
//!
//! ocr-v1 reads every row's name with Tesseract and takes the row whose text
//! matches the configured in-game name, else the highlighted row. Under
//! `reader = "new"` no name is read. The daemon keeps a few crops of the
//! member's own name as it is drawn on the board (the seeds) and compares
//! each row's name area with them. Nothing in this module knows what a name
//! says: a seed is pixels, and a match is a correlation score.
//!
//! * **Geometry.** The name area hangs off the table's measured header bar
//!   and row bands ([`heroes::find_header`], [`heroes::find_rows`]), so it
//!   follows the 5v5 and 6v6 tables through every perk layout. Lengths are
//!   in row pitches from the header's left edge.
//! * **Mask.** Names are white on the team colour. The plane compared is the
//!   whiteness (the lowest channel), stretched between the area's median and
//!   its brightest half percent. A team colour, magenta and yellow included,
//!   has a low channel and stays dark. No luma, no Otsu.
//! * **Seed.** [`SeedStore`] trusts a crop only after three boards from two
//!   games ([`GameTag`]) gave crops that match each other. A crop is offered
//!   only from a board whose highlight is strong, whose career panel shows
//!   the hero read on the highlighted row, and whose row is not under chat
//!   ([`seed_gate`]). Seeds that keep naming another row than the one the
//!   career hero is read on are dropped ([`SeedStore::note`]).
//! * **Match.** A seed slides over each row's name area. A row's score is
//!   the best whole-crop ZNCC, capped by the ZNCC of that window's weakest
//!   glyph-wide chunk, so one changed glyph is enough to fail. The best row
//!   wins when it reaches [`MATCH_FLOOR`] and leads the next row by
//!   [`MATCH_MARGIN`].
//! * **Combine.** [`combine_with_hero`]: seed and highlight on one row is
//!   sure, one of them alone is used and marked, a seed against a strong
//!   highlight is no row.
//! * **Career hero.** A member whose highlight is never found has no seed
//!   and no row from the two above. The Tab's career panel shows the
//!   member's own hero, and a team has one player per hero, so the one row
//!   of the member's team whose icon is read as that hero is the member's
//!   ([`career_hero_row`]). It names the row when seed and highlight name
//!   none, marked ([`Source::CareerHero`]); it confirms a seed that has no
//!   highlight beside it ([`Source::SeedAndHero`]) and a strong highlight
//!   no seed matched ([`Source::HighlightAndHero`]). Its row may seed,
//!   under a stricter rule than a highlighted row ([`Proof::CareerHero`]),
//!   only on a board where no row matches a trusted group.
//!   This module reads no name. When nothing names a row, the daemon may
//!   still ask ocr-v1's name read for that one board
//!   ([`Source::NameFallback`]).
//!
//! The saved review crop of the member's own row ([`own_row_review_image`])
//! is a different cut from the seed. It is the row band, widened left of the
//! name column so the hero portrait is in the file. When the header bar is
//! clipped at the scoreboard crop's left edge, that cut comes from the same
//! widened frame crop the hero reader uses. It is not a seed, and nothing
//! here writes it into the seed file.
//!
//! The trusted seeds live in `<data_dir>/private/own-name/seeds.json` (dir
//! 0700, file 0600, written atomically). Only crops confirmed as the member's
//! own name line are ever written: a crop still waiting for confirmation may
//! be another player's name, so it stays in memory and a restart drops it.
//! The file holds a hash of the configured name, never the name, and is
//! dropped when another name is configured (a name that is merely not known
//! in one run keeps it). No report bundle, upload or log line reads it.

#[cfg(test)]
use std::path::Path;

use crate::report::blank::Chat;
use crate::shadow::TabHeroes;
use crate::shadow::heroes::{self, View};
use image::{DynamicImage, RgbImage};
use serde::{Deserialize, Serialize};

/// Left end of the area a seed is searched in: right of the portrait.
const SEARCH_X0: f64 = 1.45;
/// Left end of the name cell a seed is cut from: right of the ult-charge
/// disc. Measured 2.00 to 2.19 on the 2026-10-13 own-row boards.
const CELL_X0: f64 = 2.07;
/// Right end of both: left of the perk icons, which start at 4.95.
const CELL_X1: f64 = 4.90;
/// Vertical band of a row that can hold the name line. The title under a
/// name starts at 0.72.
const BAND_Y: (f64, f64) = (0.06, 0.74);
/// Row pitches a board can have (1080p 6v6 is 55, 2160p 5v5 is 176).
const ROW_H: (usize, usize) = (36, 220);
/// A seed is compared with boards whose row pitch is within this many px.
const SCALE_TOL: u32 = 2;

/// Whiteness span (brightest half percent minus median) an area needs
/// before it counts as holding text.
const MIN_SPAN: u32 = 40;
/// Normalised whiteness that counts as ink.
const INK: u8 = 128;
/// A column of the name line is solid with this much ink (in row pitches).
const SOLID: f64 = 0.10;
/// Solid columns closer than this are one word.
const WORD_GAP: f64 = 0.35;
/// A word is carried on to the right over thin ink (the foot of an L, the
/// bar of a T) for at most this many row pitches.
const THIN_TAIL: f64 = 0.30;
/// Narrowest and tallest name line a seed may have.
const MIN_NAME_W: f64 = 0.50;
const NAME_H: (f64, f64) = (0.20, 0.50);
/// A row of the name line is dense with this share of the word's width.
const DENSE_ROW: f64 = 0.15;
/// Blank zones a match needs beside the seed: `(width in row pitches, ink
/// share allowed)`. The right one keeps a seed from matching the start of a
/// longer name; the left one applies when the seed's own left side was blank.
const GUARD_RIGHT: (f64, f64) = (0.35, 0.06);
const GUARD_LEFT: (f64, f64) = (0.10, 0.05);
/// Ink share allowed in a new seed's own guards.
const SEED_GUARD_RIGHT: f64 = 0.04;
const SEED_GUARD_LEFT: f64 = 0.02;
/// A window is scored only when its ink count is within this range of the
/// seed's.
const INK_RATIO: (f64, f64) = (0.70, 1.40);
/// Width of the chunks a matched seed is checked in, in row pitches: a
/// little more than one glyph (0.24).
const CHUNK_W: f64 = 0.30;
/// Ink share a chunk of the seed needs to be scored.
const CHUNK_MIN_INK: f64 = 0.10;

/// Score a row needs to be the seed's row: its whole-crop ZNCC and the ZNCC
/// of its weakest glyph-wide chunk both reach this. On the alpha.7 boards
/// (lossless captures) the member's own row scored 0.88 to 1.00, any other
/// row at most 0.43, and the own name with one glyph swapped at most 0.74.
pub const MATCH_FLOOR: f32 = 0.82;
/// Lead over the next best row.
pub const MATCH_MARGIN: f32 = 0.10;
/// ZNCC two crops need, each on the other's row, to count as one name.
pub const AGREE: f32 = 0.85;
/// Boards and games a group of matching crops needs before it is trusted.
pub const SEED_BOARDS: usize = 3;
pub const SEED_GAMES: usize = 2;
/// The highlighted row must be this much brighter than the next brightest
/// row to count as strong: to seed from, to stand unmarked on its own, and
/// to hold a capture against a seed that names another row (two lit rows: a
/// cursor hover, a party tint). On the alpha.7 own-row boards, with the
/// capture path's own team size, the four wrong highlights led by 1.18 to
/// 1.22; 86 of the 97 right ones on lossless captures lead by 1.30 or more.
pub const SEED_HIGHLIGHT_LEAD: f64 = 1.30;
/// Boards, games and different career heroes a group of matching crops
/// needs when its rows were shown by the career hero alone
/// ([`Proof::CareerHero`]): one board and one game more than highlighted
/// rows need, and the crop has to follow the career hero through a hero
/// swap. Another player lands on the career hero's row only when an icon is
/// misread or a mode allows two players on one hero; that the same player
/// does so on four boards, in three games, on two heroes, is not expected.
pub const HERO_SEED_BOARDS: usize = 4;
pub const HERO_SEED_GAMES: usize = 3;
pub const HERO_SEED_HEROES: usize = 2;
/// Two crops this far apart are from two games even on one map, or with no
/// map known: longer than one match runs.
pub const GAME_GAP_SECS: u64 = 40 * 60;
/// Boards in a row on which the seeds of one scale name another row than
/// the one the career hero is read on before those seeds are dropped.
pub const DISAGREE_DROPS: usize = 3;
/// Games without a trusted seed after which the log says so, once per run.
pub const UNSEEDED_NOTICE_GAMES: usize = 5;
pub(crate) const PENDING_MAX: usize = 12;
/// Crops of a newly trusted group that become seeds.
pub(crate) const PROMOTE: usize = 3;
pub(crate) const PRIVATE_DIR: &str = "private";

fn px(v: f64) -> usize {
    v.round().max(0.0) as usize
}

// ------------------------------------------------------------------ planes

/// One row's name area as normalised whiteness, with summed-area tables.
#[derive(Clone)]
struct Plane {
    w: usize,
    h: usize,
    v: Vec<u8>,
    /// `(w + 1) * (h + 1)` summed-area tables of ink, value and value².
    ink: Vec<u32>,
    sum: Vec<u64>,
    sq: Vec<u64>,
}

impl Plane {
    fn new(w: usize, h: usize, v: Vec<u8>) -> Self {
        debug_assert_eq!(v.len(), w * h);
        let stride = w + 1;
        let mut ink = vec![0u32; stride * (h + 1)];
        let mut sum = vec![0u64; stride * (h + 1)];
        let mut sq = vec![0u64; stride * (h + 1)];
        for y in 0..h {
            let (mut ri, mut rs, mut rq) = (0u32, 0u64, 0u64);
            for x in 0..w {
                let p = v[y * w + x];
                ri += u32::from(p >= INK);
                rs += u64::from(p);
                rq += u64::from(p) * u64::from(p);
                let at = (y + 1) * stride + x + 1;
                ink[at] = ink[at - stride] + ri;
                sum[at] = sum[at - stride] + rs;
                sq[at] = sq[at - stride] + rq;
            }
        }
        Self {
            w,
            h,
            v,
            ink,
            sum,
            sq,
        }
    }

    /// The whiteness of `[x0, x1) x [y0, y1)` of `img`, stretched between
    /// its median and its brightest half percent. `None` when the area is
    /// off the image or holds no text.
    fn from_rgb(img: &RgbImage, x0: usize, x1: usize, y0: usize, y1: usize) -> Option<Self> {
        let (iw, ih) = (img.width() as usize, img.height() as usize);
        if x1 > iw || y1 > ih || x1 <= x0 || y1 <= y0 {
            return None;
        }
        let (w, h) = (x1 - x0, y1 - y0);
        let raw = img.as_raw();
        let mut white = Vec::with_capacity(w * h);
        let mut hist = [0u32; 256];
        for y in y0..y1 {
            let row = &raw[(y * iw + x0) * 3..(y * iw + x1) * 3];
            for p in row.as_chunks::<3>().0 {
                let m = p[0].min(p[1]).min(p[2]);
                hist[usize::from(m)] += 1;
                white.push(m);
            }
        }
        let n = (w * h) as u32;
        let level = |want: u32| {
            let mut seen = 0u32;
            for (value, &count) in hist.iter().enumerate() {
                seen += count;
                if seen >= want {
                    return value as u32;
                }
            }
            255
        };
        let bg = level(n.div_ceil(2));
        let peak = level(n - n / 200);
        let span = peak.saturating_sub(bg);
        if span < MIN_SPAN {
            return None;
        }
        let v = white
            .into_iter()
            .map(|m| (u32::from(m).saturating_sub(bg) * 255 / span).min(255) as u8)
            .collect();
        Some(Self::new(w, h, v))
    }

    fn table<T: Copy + std::ops::Add<Output = T> + std::ops::Sub<Output = T>>(
        &self,
        t: &[T],
        x0: usize,
        x1: usize,
        y0: usize,
        y1: usize,
    ) -> T {
        let s = self.w + 1;
        t[y1 * s + x1] + t[y0 * s + x0] - t[y0 * s + x1] - t[y1 * s + x0]
    }

    /// Ink px in `[x0, x1) x [y0, y1)`.
    fn ink_in(&self, x0: usize, x1: usize, y0: usize, y1: usize) -> u32 {
        self.table(&self.ink, x0, x1, y0, y1)
    }

    fn ink_share(&self, x0: usize, x1: usize, y0: usize, y1: usize) -> f64 {
        let area = (x1 - x0) * (y1 - y0);
        if area == 0 {
            return 0.0;
        }
        f64::from(self.ink_in(x0, x1, y0, y1)) / area as f64
    }
}

/// A seed's pixels with the sums a ZNCC needs.
struct Tpl<'a> {
    w: usize,
    h: usize,
    px: &'a [u8],
    left_blank: bool,
    ink: f64,
    sum: f64,
    /// `n * sum(t²) - sum(t)²`.
    var: f64,
}

impl<'a> Tpl<'a> {
    fn of(seed: &'a Seed) -> Option<Self> {
        let (w, h) = (seed.w as usize, seed.h as usize);
        if w == 0 || h == 0 || seed.px.len() != w * h {
            return None;
        }
        let n = (w * h) as f64;
        let (mut ink, mut sum, mut sq) = (0u32, 0u64, 0u64);
        for &p in &seed.px {
            ink += u32::from(p >= INK);
            sum += u64::from(p);
            sq += u64::from(p) * u64::from(p);
        }
        let var = n * sq as f64 - (sum as f64) * (sum as f64);
        (var > 0.0).then_some(Self {
            w,
            h,
            px: &seed.px,
            left_blank: seed.left_blank,
            ink: f64::from(ink),
            sum: sum as f64,
            var,
        })
    }
}

/// ZNCC of two equal-size pixel blocks, `0` when either is flat.
fn zncc(a: impl Iterator<Item = u8>, b: impl Iterator<Item = u8>) -> f64 {
    let (mut n, mut sa, mut sb, mut saa, mut sbb, mut sab) = (0f64, 0f64, 0f64, 0f64, 0f64, 0f64);
    for (x, y) in a.zip(b) {
        let (x, y) = (f64::from(x), f64::from(y));
        n += 1.0;
        sa += x;
        sb += y;
        saa += x * x;
        sbb += y * y;
        sab += x * y;
    }
    let (va, vb) = (n * saa - sa * sa, n * sbb - sb * sb);
    if va <= 0.0 || vb <= 0.0 {
        return 0.0;
    }
    (n * sab - sa * sb) / (va * vb).sqrt()
}

/// The score of `tpl` on `plane`: the best whole-crop ZNCC among the windows
/// whose guards are blank and whose ink count is near the seed's, capped by
/// that window's weakest glyph-wide chunk. `None` when no window qualifies.
///
/// The whole-crop ZNCC alone cannot tell a long name from the same name with
/// one glyph changed (about 0.87 on the alpha.7 boards). The chunk that holds
/// the changed glyph can: its own ZNCC drops to 0.74 or less, while every
/// chunk of the member's own name stays at 0.88 or more.
fn best_match(tpl: &Tpl<'_>, plane: &Plane, row_h: usize) -> Option<f32> {
    if tpl.w > plane.w || tpl.h > plane.h {
        return None;
    }
    let rh = row_h as f64;
    let (gr, gl) = (px(GUARD_RIGHT.0 * rh), px(GUARD_LEFT.0 * rh));
    let n = (tpl.w * tpl.h) as f64;
    let mut best: Option<(f64, usize, usize)> = None;
    for dy in 0..=plane.h - tpl.h {
        let (y0, y1) = (dy, dy + tpl.h);
        for dx in 0..=plane.w - tpl.w {
            let (x0, x1) = (dx, dx + tpl.w);
            let right = (x1 + gr).min(plane.w);
            if right - x1 >= 2 && plane.ink_share(x1, right, y0, y1) > GUARD_RIGHT.1 {
                continue;
            }
            let left = x0.saturating_sub(gl);
            if tpl.left_blank && x0 - left >= 2 && plane.ink_share(left, x0, y0, y1) > GUARD_LEFT.1
            {
                continue;
            }
            let ink = f64::from(plane.ink_in(x0, x1, y0, y1));
            if ink < INK_RATIO.0 * tpl.ink || ink > INK_RATIO.1 * tpl.ink {
                continue;
            }
            let sum = plane.table(&plane.sum, x0, x1, y0, y1) as f64;
            let sq = plane.table(&plane.sq, x0, x1, y0, y1) as f64;
            let var = n * sq - sum * sum;
            if var <= 0.0 {
                continue;
            }
            let mut cross = 0u64;
            for ty in 0..tpl.h {
                let t = &tpl.px[ty * tpl.w..(ty + 1) * tpl.w];
                let p = &plane.v[(y0 + ty) * plane.w + x0..(y0 + ty) * plane.w + x1];
                cross += u64::from(
                    t.iter()
                        .zip(p)
                        .map(|(&a, &b)| u32::from(a) * u32::from(b))
                        .sum::<u32>(),
                );
            }
            let score = (n * cross as f64 - tpl.sum * sum) / (tpl.var * var).sqrt();
            if best.is_none_or(|(b, _, _)| score > b) {
                best = Some((score, dy, dx));
            }
        }
    }
    let (whole, dy, dx) = best?;
    Some(whole.min(weakest_chunk(tpl, plane, row_h, dy, dx)) as f32)
}

/// The lowest ZNCC over the glyph-wide chunks of `tpl` at window `(dy, dx)`
/// of `plane`. Chunks are [`CHUNK_W`] row pitches wide and overlap by half;
/// a chunk of the seed with almost no ink (a gap) is not scored. `1` when
/// the seed is too narrow to cut.
fn weakest_chunk(tpl: &Tpl<'_>, plane: &Plane, row_h: usize, dy: usize, dx: usize) -> f64 {
    let width = px(CHUNK_W * row_h as f64).max(6).min(tpl.w);
    let step = (width / 2).max(1);
    let mut starts: Vec<usize> = (0..=tpl.w - width).step_by(step).collect();
    if starts.last().is_some_and(|&last| last + width < tpl.w) {
        starts.push(tpl.w - width);
    }
    let mut weakest = 1f64;
    for x in starts {
        let seed_px =
            (0..tpl.h).flat_map(|y| tpl.px[y * tpl.w + x..y * tpl.w + x + width].iter().copied());
        let ink = seed_px.clone().filter(|&p| p >= INK).count();
        if (ink as f64) < CHUNK_MIN_INK * (width * tpl.h) as f64 {
            continue;
        }
        let row_px = (0..tpl.h).flat_map(|y| {
            let at = (dy + y) * plane.w + dx + x;
            plane.v[at..at + width].iter().copied()
        });
        weakest = weakest.min(zncc(seed_px, row_px));
    }
    weakest
}

// ------------------------------------------------------------------- seeds

/// One crop of the member's own name line. Pixels only.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Seed {
    /// Row pitch of the board it was cut from (its scale).
    row_h: u32,
    w: u32,
    h: u32,
    #[serde(with = "hex")]
    px: Vec<u8>,
    /// The area left of the crop was blank on its board.
    left_blank: bool,
}

impl std::fmt::Debug for Seed {
    /// Sizes only: a crop is never printed.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Seed({}x{} @{})", self.w, self.h, self.row_h)
    }
}

impl Seed {
    fn same_scale(&self, row_h: u32) -> bool {
        self.row_h.abs_diff(row_h) <= SCALE_TOL
    }
}

/// A crop offered for seeding, with the name area it came from so two
/// candidates can be matched on each other's row.
///
/// A candidate is not yet known to be the member's own name: if the
/// highlight was wrong it is another player's name line. It lives in memory
/// only. The type cannot be serialised, so no code path can write one.
#[derive(Clone, PartialEq)]
pub struct Candidate {
    seed: Seed,
    area_w: u32,
    area_h: u32,
    area: Vec<u8>,
    /// The game it was seen in, set when it is offered.
    game: Option<GameTag>,
    /// What showed its row to be the member's.
    proof: Proof,
    /// The career panel's hero on its board (a hero key, nothing private).
    hero: Option<String>,
}

/// What showed a seeding crop's row to be the member's. The seeding gate
/// ([`seed_gate`]) asks for the career panel's hero on the row either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Proof {
    /// A strong highlight on the row as well.
    Highlight,
    /// The career hero alone: no highlight, or a weak one on that row. The
    /// weaker proof, so its crops wait longer ([`HERO_SEED_BOARDS`]).
    CareerHero,
}

impl Proof {
    pub fn label(self) -> &'static str {
        match self {
            Proof::Highlight => "highlight",
            Proof::CareerHero => "career_hero",
        }
    }
}

impl std::fmt::Debug for Candidate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Candidate({:?})", self.seed)
    }
}

impl Candidate {
    fn plane(&self) -> Option<Plane> {
        let (w, h) = (self.area_w as usize, self.area_h as usize);
        (w > 0 && h > 0 && self.area.len() == w * h).then(|| Plane::new(w, h, self.area.clone()))
    }

    /// The crop that becomes a seed when this candidate is trusted.
    pub fn seed(&self) -> &Seed {
        &self.seed
    }

    /// What showed its row to be the member's.
    pub fn proof(&self) -> Proof {
        self.proof
    }

    /// The same crop with its proof and the career panel's hero set.
    pub fn proved(mut self, proof: Proof, career_hero: Option<&str>) -> Self {
        self.proof = proof;
        self.hero = career_hero.map(str::to_string);
        self
    }
}

/// Score of `seed` on `on`'s row.
fn seed_on(seed: &Seed, on: &Candidate) -> f32 {
    if !seed.same_scale(on.seed.row_h) {
        return -1.0;
    }
    let (Some(tpl), Some(plane)) = (Tpl::of(seed), on.plane()) else {
        return -1.0;
    };
    best_match(&tpl, &plane, on.seed.row_h as usize).unwrap_or(-1.0)
}

/// Two candidates show one name: each crop matches on the other's row.
fn agree(a: &Candidate, b: &Candidate) -> bool {
    seed_on(&a.seed, b) >= AGREE && seed_on(&b.seed, a) >= AGREE
}

mod hex {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let mut out = String::with_capacity(bytes.len() * 2);
        for b in bytes {
            out.push(DIGITS[usize::from(b >> 4)] as char);
            out.push(DIGITS[usize::from(b & 15)] as char);
        }
        s.serialize_str(&out)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(d)?;
        let nibble = |c: u8| match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            _ => None,
        };
        let raw = text.as_bytes();
        if raw.len() % 2 != 0 {
            return Err(serde::de::Error::custom("odd hex length"));
        }
        raw.as_chunks::<2>()
            .0
            .iter()
            .map(|pair| match (nibble(pair[0]), nibble(pair[1])) {
                (Some(hi), Some(lo)) => Ok(hi << 4 | lo),
                _ => Err(serde::de::Error::custom("not hex")),
            })
            .collect()
    }
}

// ------------------------------------------------------------------- board

/// The name areas of one board.
pub struct NameBoard {
    row_h: u32,
    /// Plane x where the name cell starts.
    cell_x0: usize,
    rows: Vec<Option<Plane>>,
    /// Row bands `(top, bottom)` in scoreboard crop rows.
    bands: Vec<(usize, usize)>,
}

fn rgb_of<'a>(img: &'a DynamicImage, owned: &'a mut Option<RgbImage>) -> &'a RgbImage {
    match img {
        DynamicImage::ImageRgb8(rgb) => rgb,
        other => owned.insert(other.to_rgb8()),
    }
}

impl NameBoard {
    /// Measure `scoreboard` (the `crop_scoreboard` cut). With the full
    /// `frame`, a table whose header bar starts at the crop's left edge is
    /// re-cut further left first, as the hero reader does
    /// ([`heroes::clipped_header_pad`]). `None` when no header bar or no row
    /// bands show, or the name cells fall off the image.
    pub fn measure(
        frame: Option<&DynamicImage>,
        scoreboard: &DynamicImage,
        team_size: usize,
    ) -> Option<Self> {
        if !(5..=6).contains(&team_size) {
            return None;
        }
        let mut owned = None;
        let rgb = rgb_of(scoreboard, &mut owned);
        let hdr = heroes::find_header(View::rgb(rgb))?;
        if let Some(frame) = frame
            && let Some(pad) =
                heroes::clipped_header_pad(frame.width(), frame.height(), scoreboard, hdr.0)
        {
            let wide = heroes::hero_crop(frame, pad).to_rgb8();
            let board = heroes::find_header(View::rgb(&wide))
                .and_then(|h| Self::from_layout(&wide, h, team_size));
            if board.is_some() {
                return board;
            }
        }
        Self::from_layout(rgb, hdr, team_size)
    }

    fn from_layout(
        rgb: &RgbImage,
        hdr: (usize, usize, usize, usize),
        team_size: usize,
    ) -> Option<Self> {
        let bands = heroes::find_rows(View::rgb(rgb), hdr, team_size);
        if bands.len() != 2 * team_size {
            return None;
        }
        let row_h = bands[0].1.checked_sub(bands[0].0)? + 2;
        if !(ROW_H.0..=ROW_H.1).contains(&row_h) {
            return None;
        }
        let rh = row_h as f64;
        let (x0, x1) = (hdr.0 + px(SEARCH_X0 * rh), hdr.0 + px(CELL_X1 * rh));
        if x1 > rgb.width() as usize {
            return None;
        }
        let rows = bands
            .iter()
            .map(|&(top, _)| {
                Plane::from_rgb(
                    rgb,
                    x0,
                    x1,
                    top + px(BAND_Y.0 * rh),
                    top + px(BAND_Y.1 * rh),
                )
            })
            .collect();
        Some(Self {
            row_h: row_h as u32,
            cell_x0: px((CELL_X0 - SEARCH_X0) * rh),
            rows,
            bands,
        })
    }

    /// Row pitch in px: the board's scale.
    pub fn row_h(&self) -> u32 {
        self.row_h
    }

    /// Rows on the board, both teams.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Bottom of `row`'s band in scoreboard crop rows.
    pub fn row_bottom(&self, row: usize) -> Option<u32> {
        self.bands.get(row).map(|b| b.1 as u32)
    }

    /// The name line of `row` as a seeding candidate, with the proof of a
    /// highlighted row until [`Candidate::proved`] says otherwise. `None` when the row
    /// has no clean name line: no word in the name cell, a word that
    /// touches the cell's left edge or reaches the perk icons, ink right
    /// after the word, or a line of the wrong height.
    pub fn candidate(&self, row: usize) -> Option<Candidate> {
        let plane = self.rows.get(row)?.as_ref()?;
        let rh = f64::from(self.row_h);
        let solid = (px(SOLID * rh) as u32).max(3);
        let gap = px(WORD_GAP * rh);
        // The widest word (solid columns with small gaps) in the name cell.
        let mut words: Vec<(usize, usize)> = Vec::new();
        for x in self.cell_x0..plane.w {
            if plane.ink_in(x, x + 1, 0, plane.h) < solid {
                continue;
            }
            match words.last_mut() {
                Some(word) if x - word.1 <= gap => word.1 = x + 1,
                _ => words.push((x, x + 1)),
            }
        }
        let &(x0, x1) = words.iter().max_by_key(|w| w.1 - w.0)?;
        // A word at the cell's left edge may have started before it (a name
        // drawn further left, or ink of the ult disc run into it). Such a
        // crop would be the tail of a name and match every name that ends
        // the same way.
        if x0 <= self.cell_x0 {
            return None;
        }
        if ((x1 - x0) as f64) < MIN_NAME_W * rh || x1 + 1 >= plane.w {
            return None;
        }
        // The name line: the tallest run of rows dense across that word.
        let dense = (((x1 - x0) as f64 * DENSE_ROW) as u32).max(2);
        let (mut line, mut run) = ((0, 0), None);
        for y in 0..=plane.h {
            let on = y < plane.h && plane.ink_in(x0, x1, y, y + 1) >= dense;
            match (on, run) {
                (true, None) => run = Some(y),
                (false, Some(start)) => {
                    if y - start > line.1 - line.0 {
                        line = (start, y);
                    }
                    run = None;
                }
                _ => {}
            }
        }
        let height = (line.1 - line.0) as f64;
        if height < NAME_H.0 * rh || height > NAME_H.1 * rh {
            return None;
        }
        let (y0, y1) = (line.0.saturating_sub(1), (line.1 + 1).min(plane.h));
        // The last glyph may end in strokes too thin to be solid columns.
        let tail = (x1 + px(THIN_TAIL * rh)).min(plane.w);
        let mut x1 = x1;
        while x1 < tail && plane.ink_in(x1, x1 + 1, y0, y1) > 0 {
            x1 += 1;
        }
        if x1 + 1 >= plane.w {
            return None;
        }
        let right = (x1 + px(GUARD_RIGHT.0 * rh)).min(plane.w);
        if plane.ink_share(x1, right, y0, y1) > SEED_GUARD_RIGHT {
            return None;
        }
        let left = x0.saturating_sub(px(GUARD_LEFT.0 * rh));
        let left_blank = x0 - left >= 2 && plane.ink_share(left, x0, y0, y1) <= SEED_GUARD_LEFT;
        let mut crop = Vec::with_capacity((x1 - x0) * (y1 - y0));
        for y in y0..y1 {
            crop.extend_from_slice(&plane.v[y * plane.w + x0..y * plane.w + x1]);
        }
        Some(Candidate {
            seed: Seed {
                row_h: self.row_h,
                w: (x1 - x0) as u32,
                h: (y1 - y0) as u32,
                px: crop,
                left_blank,
            },
            area_w: plane.w as u32,
            area_h: plane.h as u32,
            area: plane.v.clone(),
            game: None,
            proof: Proof::Highlight,
            hero: None,
        })
    }

    /// Each row's best score over the seeds of this board's scale. A row
    /// with no name area, or no window a seed may be compared with, scores
    /// `-1`.
    pub fn scores(&self, seeds: &[Seed]) -> Vec<f32> {
        let picked = store::match_seeds(seeds, self.row_h);
        let seeds = if picked.is_empty() { seeds } else { &picked };
        let tpls: Vec<Tpl<'_>> = seeds
            .iter()
            .filter(|s| s.same_scale(self.row_h))
            .filter_map(Tpl::of)
            .collect();
        self.rows
            .iter()
            .map(|plane| {
                let Some(plane) = plane else {
                    return -1.0;
                };
                tpls.iter()
                    .filter_map(|t| best_match(t, plane, self.row_h as usize))
                    .fold(-1.0, f32::max)
            })
            .collect()
    }

    /// A seed of this board's scale exists.
    pub fn seeded(&self, seeds: &[Seed]) -> bool {
        seeds.iter().any(|s| s.same_scale(self.row_h))
    }
}

/// The row a set of scores names: the best one, when it reaches
/// [`MATCH_FLOOR`] and leads every other row by [`MATCH_MARGIN`].
pub fn seed_row(scores: &[f32]) -> Option<usize> {
    let (row, &best) = scores
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))?;
    let next = scores
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != row)
        .map(|(_, &s)| s)
        .fold(-1.0, f32::max);
    (best >= MATCH_FLOOR && best - next >= MATCH_MARGIN).then_some(row)
}

/// The rows that reach [`MATCH_FLOOR`] against the seeds, when there are
/// two or more. The trusted seeds may hold several of the member's own
/// names (one per account), and two of those accounts can be in one lobby
/// (a friend playing one): each row then matches its own seeds, and the
/// seeds alone cannot say which row is the member's.
pub fn seed_rows_matched(scores: &[f32]) -> Option<Vec<usize>> {
    let rows: Vec<usize> = scores
        .iter()
        .enumerate()
        .filter(|(_, s)| **s >= MATCH_FLOOR)
        .map(|(row, _)| row)
        .collect();
    (rows.len() >= 2).then_some(rows)
}

/// [`combine_with_hero`] from a board's seed scores.
///
/// A row [`seed_row`] names is combined as usual, whatever else reaches the
/// floor. Otherwise, when two or more rows match the seeds
/// ([`seed_rows_matched`]), the seeds name no row by themselves. If one of those rows is the strongly
/// highlighted row the career hero is read on, it is the member's, sure
/// ([`Source::HighlightAndHero`]). A weak highlight, a career hero on
/// another row, or a highlighted row that is not one of the matched rows
/// leaves the row marked, as a highlight alone is.
pub fn combine_scores(
    scores: &[f32],
    highlight: Option<Highlight>,
    hero: Option<usize>,
    seeded: bool,
) -> OwnRow {
    let seed = seed_row(scores);
    let own = combine_with_hero(seed, highlight, hero, seeded);
    if seed.is_some() {
        // One row leads by the margin: a normal seed match, even when a
        // lookalike name on another row also reaches the floor.
        return own;
    }
    let matched = seed_rows_matched(scores);
    match (&matched, own.row) {
        (Some(rows), Some(row))
            if own.source == Source::HighlightAndHero && !rows.contains(&row) =>
        {
            OwnRow {
                row: own.row,
                trust: Trust::Suspect,
                source: Source::HighlightOnly,
            }
        }
        _ => own,
    }
}

// ----------------------------------------------------------------- combine

/// How far the own row can be trusted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trust {
    /// Two voices name the same row: the seed and the highlight, or the
    /// seed and the career hero where there is no highlight.
    Sure,
    /// One clear voice with nothing to contradict it: a strong highlight on
    /// a board no seed exists for yet (the row the new reader used before
    /// seeds existed), or the name read of [`Source::NameFallback`]. Stored
    /// unmarked, as main stores such a row.
    Unconfirmed,
    /// One voice where two could have spoken, a weak highlight alone, or
    /// the career hero alone. The row is used, its fields are marked
    /// suspect, and the capture gate takes its counters as not trusted.
    Suspect,
}

/// Which evidence named the row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Both,
    SeedOnly,
    /// Seed and highlight name different rows and the highlight is weak:
    /// the seed's row.
    SeedOverWeakHighlight,
    HighlightOnly,
    /// Seed and a strong highlight name different rows: no row.
    Disagree,
    Neither,
    /// Neither spoke, and the name read (ocr-v1's, still available while
    /// Tesseract is) matched a row.
    NameFallback,
    /// No highlight, and the seed names the row the career hero is read on.
    SeedAndHero,
    /// No seed named a row (none matched, or two rows tied), and a strong
    /// highlight names the row the career hero is read on.
    HighlightAndHero,
    /// Neither seed nor highlight spoke: the row the career hero is read on
    /// ([`career_hero_row`]).
    CareerHero,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Both => "both",
            Source::SeedOnly => "seed",
            Source::SeedOverWeakHighlight => "seed_over_weak_highlight",
            Source::HighlightOnly => "highlight",
            Source::Disagree => "disagree",
            Source::Neither => "none",
            Source::NameFallback => "name",
            Source::SeedAndHero => "seed_and_hero",
            Source::HighlightAndHero => "highlight_and_hero",
            Source::CareerHero => "career_hero",
        }
    }
}

/// The own row of one board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnRow {
    pub row: Option<usize>,
    pub trust: Trust,
    pub source: Source,
}

impl OwnRow {
    /// The row is used, and its fields are marked suspect.
    pub fn suspect(&self) -> bool {
        self.row.is_some() && self.trust == Trust::Suspect
    }

    /// The row a name read matched when nothing else named one. With no
    /// seed for this board it is stored the way main stores a name-matched
    /// row: unmarked. With one (`seeded`) the seed could have spoken and
    /// did not, so the row is marked, as a highlight alone is (F262-18).
    pub fn from_name(row: usize, seeded: bool) -> Self {
        Self {
            row: Some(row),
            trust: if seeded {
                Trust::Suspect
            } else {
                Trust::Unconfirmed
            },
            source: Source::NameFallback,
        }
    }
}

/// The highlighted row, with how far it leads the next brightest row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Highlight {
    pub row: usize,
    /// Brightness of the row over the next brightest row's.
    pub lead: f64,
}

impl Highlight {
    /// Clear enough to stand on its own and to seed from.
    pub fn strong(&self) -> bool {
        self.lead >= SEED_HIGHLIGHT_LEAD
    }
}

/// Combine the seed match with the highlight, on a board whose career hero
/// names no row. See [`combine_with_hero`].
pub fn combine(seed: Option<usize>, highlight: Option<Highlight>, seeded: bool) -> OwnRow {
    combine_with_hero(seed, highlight, None, seeded)
}

/// Combine the seed match with the highlight and the career hero's row
/// ([`career_hero_row`]). `seeded` says a seed that could be compared with
/// this board exists, so the seed had its say.
///
/// * seed and highlight on one row: that row, sure;
/// * different rows, strong highlight: no row (the capture is held);
/// * different rows, weak highlight: the seed's row, suspect;
/// * the seed alone: its row. Sure when the career hero is read on that
///   row, else suspect;
/// * the highlight alone: its row. Sure when it is strong and the career
///   hero is read on that row ([`Source::HighlightAndHero`]); else suspect
///   when a seed exists or the highlight is weak, unconfirmed when it is
///   strong and no seed exists;
/// * neither: the career hero's row, suspect. Without one, no row.
///
/// The career hero never overrules a seed or a highlight: it speaks only
/// where they are silent, and it can only raise a lone seed or a lone
/// strong highlight to sure. No case reads a name.
pub fn combine_with_hero(
    seed: Option<usize>,
    highlight: Option<Highlight>,
    hero: Option<usize>,
    seeded: bool,
) -> OwnRow {
    let (row, trust, source) = match (seed, highlight) {
        (Some(s), Some(h)) if s == h.row => (Some(s), Trust::Sure, Source::Both),
        (Some(_), Some(h)) if h.strong() => (None, Trust::Suspect, Source::Disagree),
        (Some(s), Some(_)) => (Some(s), Trust::Suspect, Source::SeedOverWeakHighlight),
        (Some(s), None) if hero == Some(s) => (Some(s), Trust::Sure, Source::SeedAndHero),
        (Some(s), None) => (Some(s), Trust::Suspect, Source::SeedOnly),
        (None, Some(h)) if h.strong() && hero == Some(h.row) => {
            (Some(h.row), Trust::Sure, Source::HighlightAndHero)
        }
        (None, Some(h)) if seeded || !h.strong() => {
            (Some(h.row), Trust::Suspect, Source::HighlightOnly)
        }
        (None, Some(h)) => (Some(h.row), Trust::Unconfirmed, Source::HighlightOnly),
        (None, None) => match hero {
            Some(row) => (Some(row), Trust::Suspect, Source::CareerHero),
            None => (None, Trust::Suspect, Source::Neither),
        },
    };
    OwnRow { row, trust, source }
}

/// The row the career panel's hero names.
///
/// The career panel is drawn on the member's own live board only, and shows
/// the hero the member plays. On that board the member's team is the upper
/// table (rows `0..team_size`), which is also the only table the highlight
/// is looked for in, and a team has one player per hero. So when the panel's
/// read is accepted ([`TabHeroes::panel_hero`]) and exactly one row of the
/// upper table has an accepted icon read of that hero
/// ([`TabHeroes::own_hero`]), that row is the member's.
///
/// * The other team is not looked at: it may play the same hero (a mirror),
///   and the member is never in the lower table of a board with a career
///   panel.
/// * Two rows of the member's team on that hero (a mode without the hero
///   limit, or a misread) name no row.
/// * An unread icon on the member's own row (an ult ring, a skull) names no
///   row: no other row of the team shows the hero.
///
/// The weak spot is an icon misread while the member's own icon is unread,
/// so the row is always marked ([`Source::CareerHero`]) until a seed agrees.
pub fn career_hero_row(heroes: &TabHeroes) -> Option<usize> {
    let panel = heroes.panel_hero()?;
    let mut rows = (0..heroes.team_size).filter(|&row| heroes.own_hero(row) == Some(panel));
    let row = rows.next()?;
    rows.next().is_none().then_some(row)
}

/// The career panel's hero is read on `row`: the proof a seeding crop needs
/// ([`seed_gate`]), and the proof a strike against trusted seeds needs
/// ([`read_own_row`]).
fn career_hero_on(heroes: Option<&TabHeroes>, row: usize) -> bool {
    heroes.is_some_and(|heroes| match (heroes.panel_hero(), heroes.own_hero(row)) {
        (Some(panel), Some(own)) => panel == own,
        _ => false,
    })
}

/// What one board says about the trusted seeds of its scale, for
/// [`SeedStore::note`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Verdict {
    /// Nothing to learn: no seed fired, the highlight was weak, or the row
    /// the seed contradicts is not shown to be the member's.
    #[default]
    Silent,
    /// A seed and the highlight named one row, or with no highlight a seed
    /// and the career hero did, at this row pitch.
    Agree(u32),
    /// A seed named another row than the one the career hero is read on, at
    /// this row pitch: a strongly highlighted row with the career hero on
    /// it, or with no highlight the career hero's row.
    Disagree(u32),
    /// [`Self::Agree`] with the name group the seeds matched.
    AgreeName { row_h: u32, group: u8 },
    /// [`Self::Disagree`] with the name group the seeds matched, so only
    /// that name is dropped.
    DisagreeName { row_h: u32, group: u8 },
}

/// A row's name line, cut for seeding, and where it was.
#[derive(Debug, Clone)]
pub struct RowCandidate {
    pub candidate: Candidate,
    pub row: usize,
    /// Bottom of the row in scoreboard crop rows.
    pub row_bottom: u32,
}

/// One board's own-row read.
#[derive(Debug, Clone)]
pub struct OwnRowRead {
    pub own: OwnRow,
    /// Best and next best row score against the seeds (`-1` without one).
    pub best: f32,
    pub next: f32,
    /// The name line of a row no seed matched: a strongly highlighted row
    /// with the career hero read on it ([`Source::HighlightAndHero`],
    /// [`Proof::Highlight`]), or, when no row matches a trusted group, the
    /// career hero's row with no highlight or a weak one on that same row
    /// ([`Proof::CareerHero`]). The caller still has to pass [`seed_gate`].
    pub candidate: Option<RowCandidate>,
    pub verdict: Verdict,
    /// A seed that could be compared with this board exists.
    pub seeded: bool,
    /// The row the career hero names ([`career_hero_row`]).
    pub hero_row: Option<usize>,
    /// Name group the seeds matched, for a per-name disagreement drop.
    pub seed_group: Option<usize>,
    /// Trusted only through the continuity or margin rules: do not seed.
    pub new_rule: bool,
    /// Sure only because this row matches the last sure row, and suspect
    /// without that continuity.
    pub continuity_only_sure: bool,
}

impl OwnRowRead {
    /// The seeds could not be consulted (the name areas cannot be measured,
    /// or the read failed): the highlight, else the career hero's row
    /// (`hero_row`). With seeds in hand a highlight is one of two voices
    /// and is marked; with none it is judged on its own.
    pub fn unread(highlight: Option<Highlight>, hero_row: Option<usize>, seeded: bool) -> Self {
        Self {
            own: combine_with_hero(None, highlight, hero_row, seeded),
            best: -1.0,
            next: -1.0,
            candidate: None,
            verdict: Verdict::Silent,
            seeded,
            hero_row,
            seed_group: None,
            new_rule: false,
            continuity_only_sure: false,
        }
    }
}

/// Read the own row of one board: match `seeds` on every row, combine with
/// `highlight` and the career hero's row (from `heroes`, the Tab's icon
/// reads), and cut a seeding candidate from a row no seed matched. `frame`
/// is the full frame when there is one (a saved board crop has none).
///
/// A board counts against the trusted seeds ([`Verdict::Disagree`]) only
/// when it shows the other row to be the member's by the proof a seed
/// itself needs, the career hero read on that row (F262-17): a strong
/// highlight on a replay or a spectated board has no career panel and is
/// no strike.
pub fn read_own_row(
    frame: Option<&DynamicImage>,
    scoreboard: &DynamicImage,
    team_size: usize,
    highlight: Option<Highlight>,
    heroes: Option<&TabHeroes>,
    seeds: &[Seed],
) -> OwnRowRead {
    read_own_row_for(frame, scoreboard, team_size, highlight, heroes, seeds, None)
}

/// [`read_own_row`] with the last confident row of the open game.
pub fn read_own_row_for(
    frame: Option<&DynamicImage>,
    scoreboard: &DynamicImage,
    team_size: usize,
    highlight: Option<Highlight>,
    heroes: Option<&TabHeroes>,
    seeds: &[Seed],
    last_sure_row: Option<usize>,
) -> OwnRowRead {
    let hero_row = heroes.and_then(career_hero_row);
    let Some(board) = NameBoard::measure(frame, scoreboard, team_size) else {
        return OwnRowRead::unread(highlight, hero_row, !seeds.is_empty());
    };
    let scores = board.scores(seeds);
    let mut sorted = scores.clone();
    sorted.sort_by(|a, b| b.total_cmp(a));
    let seeded = board.seeded(seeds);
    let best = sorted.first().copied().unwrap_or(-1.0);
    let next = sorted.get(1).copied().unwrap_or(-1.0);
    let base = combine_scores(&scores, highlight, hero_row, seeded);
    let (own, new_rule) = promote_own_row(base, highlight, hero_row, best, next, last_sure_row);
    let continuity_only_sure =
        sure_only_by_continuity(base, highlight, hero_row, best, next, last_sure_row);
    // A row any trusted group matches is on this board: the board's own row
    // may then be someone else's, so the career hero alone does not seed.
    let any_match = scores.iter().any(|s| *s >= MATCH_FLOOR);
    // A seed is cut from a sure row no seed matched: a strong highlight with
    // the career hero read on it ([`Proof::Highlight`]). The career hero's
    // row with no highlight, or a weak one on that same row, is cut with the
    // stricter [`Proof::CareerHero`] only when no row matches a trusted
    // group. A highlight alone is never cut. A row trusted only through the
    // continuity or margin rules is not cut.
    let cut = if new_rule {
        None
    } else {
        match (own.source, highlight) {
            (Source::HighlightAndHero, _) => own.row.map(|row| (row, Proof::Highlight)),
            (Source::HighlightOnly, Some(h)) if !any_match && hero_row == Some(h.row) => {
                Some((h.row, Proof::CareerHero))
            }
            (Source::CareerHero, _) if !any_match => own.row.map(|row| (row, Proof::CareerHero)),
            _ => None,
        }
    };
    let panel = heroes.and_then(|heroes| heroes.panel_hero());
    let candidate = cut.and_then(|(row, proof)| {
        Some(RowCandidate {
            candidate: board.candidate(row)?.proved(proof, panel),
            row,
            row_bottom: board.row_bottom(row)?,
        })
    });
    let seed_group = seed_group_of(&board, seeds);
    let group_u8 = seed_group.and_then(|g| u8::try_from(g).ok());
    let verdict = match (own.source, highlight) {
        (Source::Both | Source::SeedAndHero, _) => match group_u8 {
            Some(group) => Verdict::AgreeName {
                row_h: board.row_h(),
                group,
            },
            None => Verdict::Agree(board.row_h()),
        },
        (Source::Disagree, Some(h)) if career_hero_on(heroes, h.row) => match group_u8 {
            Some(group) => Verdict::DisagreeName {
                row_h: board.row_h(),
                group,
            },
            None => Verdict::Disagree(board.row_h()),
        },
        // No highlight, and the seed names another row than the career
        // hero's: the seed's row is used, and the board counts against it.
        (Source::SeedOnly, None) if hero_row.is_some() => match group_u8 {
            Some(group) => Verdict::DisagreeName {
                row_h: board.row_h(),
                group,
            },
            None => Verdict::Disagree(board.row_h()),
        },
        _ => Verdict::Silent,
    };
    OwnRowRead {
        own,
        best,
        next,
        candidate,
        verdict,
        seeded,
        hero_row,
        seed_group,
        new_rule,
        continuity_only_sure,
    }
}

/// The name group of the seed that best matches this board, if any.
fn seed_group_of(board: &NameBoard, seeds: &[Seed]) -> Option<usize> {
    let row = seed_row(&board.scores(seeds))?;
    let mut best = (-1.0f32, None);
    for seed in seeds {
        let scored = board.scores(std::slice::from_ref(seed));
        if scored.get(row).copied().unwrap_or(-1.0) > best.0 {
            best = (scored[row], Some(seed));
        }
    }
    store::match_group(seeds, board.row_h(), best.1)
}

/// Whether a board may offer the crop of `row` (the highlighted row, or the
/// career hero's) as a seed.
///
/// * `chat`: what the full frame says about chat over the board. A row the
///   chat stack reaches, or an unknown chat state, refuses.
/// * `heroes`: the hero icons of the Tab. The career panel must show a hero
///   (it is drawn only on the member's own live board), and the row's icon
///   must be read and show that same hero. An unread icon (an ult ring, a
///   skull) refuses: the row is then not shown to be the member's.
pub fn seed_gate(
    row: usize,
    row_bottom: u32,
    crop_h: u32,
    chat: Chat,
    heroes: Option<&TabHeroes>,
) -> bool {
    if chat == Chat::Unknown || chat.covers(row_bottom, crop_h) {
        return false;
    }
    career_hero_on(heroes, row)
}

// ------------------------------------------------------------- review crop

/// Rectangle of the saved own-row review crop, in scoreboard pixels.
///
/// One row band of the member's own row. The left edge is the name area,
/// moved left by [`own_row_review_pad`] and clamped to the image, so the
/// hero portrait is inside the crop. The name-line seed
/// ([`NameBoard::candidate`]) is a different, tighter cut and does not use
/// this rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnRowReview {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// How far left of the name column the board-height pad reaches.
///
/// [`heroes::CLIPPED_HEADER_PAD_1440`] scaled by this board's height over
/// [`crate::ocr::preprocess::SCOREBOARD_CROP_H_1440`] (the 1440p
/// `crop_scoreboard` height). A 1440p board widens by 120 px and a 1080p
/// board (756 px) by 90. The portrait's left edge follows row pitch, about
/// one row height left of the name column, not this board height.
/// [`review_reach`] keeps whichever of the two is wider.
pub fn own_row_review_pad(board_h: u32) -> u32 {
    let reference = f64::from(crate::ocr::preprocess::SCOREBOARD_CROP_H_1440);
    (heroes::CLIPPED_HEADER_PAD_1440 as f64 * f64::from(board_h) / reference).round() as u32
}

/// Left inset of the saved crop, in px.
///
/// The portrait sits about `1.0 * row_h` left of the name column. The
/// board-height pad ([`own_row_review_pad`]) is wider than that on the
/// 1080p and 1440p crops, and that extra is the margin. A row taller than
/// the pad still reaches its portrait.
fn review_reach(board_h: u32, row_h: u32) -> u32 {
    own_row_review_pad(board_h).max(row_h)
}

/// Name-area left and row bands. `None` on a board the name reader would
/// not measure.
fn review_layout(rgb: &RgbImage, team_size: usize) -> Option<(usize, Vec<(usize, usize)>)> {
    if !(5..=6).contains(&team_size) {
        return None;
    }
    let hdr = heroes::find_header(View::rgb(rgb))?;
    let bands = heroes::find_rows(View::rgb(rgb), hdr, team_size);
    if bands.len() != 2 * team_size {
        return None;
    }
    let row_h = bands[0].1.checked_sub(bands[0].0)? + 2;
    if !(ROW_H.0..=ROW_H.1).contains(&row_h) {
        return None;
    }
    let rh = row_h as f64;
    // Same horizontal gate as [`NameBoard::from_layout`]: the name cell has
    // to sit on the image.
    if hdr.0 + px(CELL_X1 * rh) > rgb.width() as usize {
        return None;
    }
    let name_x = hdr.0 + px(SEARCH_X0 * rh);
    Some((name_x, bands))
}

/// The saved debug/review crop of `row` on a scoreboard image.
///
/// The left edge is the name column ([`SEARCH_X0`]), shifted left by
/// [`review_reach`] and clamped to x = 0. The right edge stays the right
/// edge of the image. The vertical span is that row's band, so the crop is
/// the member's row and not the rest of the Tab. `None` when the row is
/// missing or the board has no measurable name area.
pub fn own_row_review_rect(
    scoreboard: &DynamicImage,
    team_size: usize,
    row: usize,
) -> Option<OwnRowReview> {
    let mut owned = None;
    let rgb = rgb_of(scoreboard, &mut owned);
    review_rect_on(rgb, team_size, row)
}

fn review_rect_on(rgb: &RgbImage, team_size: usize, row: usize) -> Option<OwnRowReview> {
    let (name_x, bands) = review_layout(rgb, team_size)?;
    let &(top, bot) = bands.get(row)?;
    let (width, height) = (rgb.width(), rgb.height());
    let y = (top as u32).min(height);
    let y1 = (bot as u32).min(height);
    let h = y1.saturating_sub(y);
    let row_h = bands[0].1.saturating_sub(bands[0].0) as u32 + 2;
    let x = (name_x as u32).saturating_sub(review_reach(height, row_h));
    let w = width.saturating_sub(x);
    if h == 0 || w == 0 {
        return None;
    }
    Some(OwnRowReview { x, y, w, h })
}

/// [`own_row_review_rect`] cut out of `scoreboard`.
pub fn own_row_review_image(
    scoreboard: &DynamicImage,
    team_size: usize,
    row: usize,
) -> Option<DynamicImage> {
    own_row_review_image_from(None, scoreboard, team_size, row)
}

/// [`own_row_review_image`] with the capture frame.
///
/// When [`heroes::clipped_header_pad`] is `Some`, the crop is cut from
/// [`heroes::hero_crop`] and the name column is measured on that wider
/// image, which shifts it by the pad. Otherwise this is
/// [`own_row_review_image`].
pub fn own_row_review_image_from(
    frame: Option<&DynamicImage>,
    scoreboard: &DynamicImage,
    team_size: usize,
    row: usize,
) -> Option<DynamicImage> {
    own_row_review_cut(frame, scoreboard, team_size, row).map(|cut| cut.image)
}

/// The saved own-row crop, and the rectangle it was cut from.
///
/// `widened` means `rect` is in [`heroes::hero_crop`] of the frame (the
/// same widened cut the hero reader uses), not in the scoreboard crop.
/// That crop prepends [`heroes::clipped_header_pad`] px, so a column that
/// sat at `x` on the scoreboard sits at `x + pad` there. The name column
/// is measured on the wide image, which applies that shift, including the
/// part of the header the scoreboard crop had cut off. `image` is `rect`'s
/// pixels. When the header is not clipped, `rect` is in the scoreboard and
/// a 6v6 board is unchanged.
pub(crate) struct OwnRowReviewCut {
    /// Read by the review-crop tests. The saved file is `image`.
    #[allow(dead_code)]
    pub rect: OwnRowReview,
    pub image: DynamicImage,
    /// Pixels [`heroes::hero_crop`] added on the left. `0` when `widened`
    /// is false. Read by the review-crop tests.
    #[allow(dead_code)]
    pub pad: u32,
    /// Read by the review-crop tests.
    #[allow(dead_code)]
    pub widened: bool,
}

pub(crate) fn own_row_review_cut(
    frame: Option<&DynamicImage>,
    scoreboard: &DynamicImage,
    team_size: usize,
    row: usize,
) -> Option<OwnRowReviewCut> {
    let mut owned = None;
    let rgb = rgb_of(scoreboard, &mut owned);
    let hdr = heroes::find_header(View::rgb(rgb))?;
    if let Some(frame) = frame
        && let Some(pad) =
            heroes::clipped_header_pad(frame.width(), frame.height(), scoreboard, hdr.0)
    {
        let wide = heroes::hero_crop(frame, pad);
        let wide_rgb = wide.to_rgb8();
        if let Some(rect) = review_rect_on(&wide_rgb, team_size, row) {
            let image = wide.crop_imm(rect.x, rect.y, rect.w, rect.h);
            return Some(OwnRowReviewCut {
                rect,
                image,
                pad,
                widened: true,
            });
        }
    }
    let rect = review_rect_on(rgb, team_size, row)?;
    let image = scoreboard.crop_imm(rect.x, rect.y, rect.w, rect.h);
    Some(OwnRowReviewCut {
        rect,
        image,
        pad: 0,
        widened: false,
    })
}

#[path = "own_row_store.rs"]
mod store;
pub use store::{GameTag, Noted, Offer, SeedStore, game_key, name_hash, seed_dir};
#[cfg(test)]
pub(super) use store::{
    MAX_SEED_FILE, NAME_CEILING, SCALE_CEILING, SEED_FILE, SEED_FILE_VERSION, SEED_TMP,
    SEEDS_PER_NAME, spans_games,
};
#[path = "own_row_trust.rs"]
mod trust;
pub use trust::{
    LastConfidentRow, SEED_ONLY_SURE_BEST, SEED_ONLY_SURE_MARGIN, promote_own_row,
    sure_only_by_continuity,
};

#[cfg(test)]
#[path = "own_row_retention_tests.rs"]
mod retention_tests;
#[cfg(test)]
#[path = "own_row_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "own_row_trust_tests.rs"]
mod trust_tests;
