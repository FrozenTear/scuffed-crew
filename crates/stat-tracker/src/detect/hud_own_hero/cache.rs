//! The learned templates: per hero up to [`MAX_VARIANTS_PER_HERO`] masked
//! portrait vectors, matched by NCC, and their files.
//!
//! New saves write [`cache_path`] (`cache.bin`): raw u8 per channel at the
//! current 96 x 112 geometry. Version 1 [`legacy_cache_path`] (`cache.json`)
//! still loads. A save never deletes or overwrites that JSON, so an older
//! build can still read the portraits it last wrote.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use image::RgbImage;
use serde::Deserialize;
#[cfg(test)]
use serde::Serialize;

use super::cache_bin;
use super::{
    HudMatch, MAX_VARIANTS_PER_HERO, MatchConfig, Portrait, RejectReason, TPL_H, TPL_W, extract,
    gate_reason, hex_mask, normalize,
};

/// Version 1 JSON file format. Any other JSON version is refused on load.
///
/// The geometry check on load compares `tpl_w`, `tpl_h` and `mask_pixels`
/// only, not `REF_HEIGHT`, `REF_CROP` or `REF_HEX`. Bump this version
/// whenever `REF_HEIGHT`, `REF_CROP` or `REF_HEX` changes so old caches
/// with shifted crops or masks are not loaded silently.
pub const CACHE_FILE_VERSION: u32 = 1;

/// Most heroes one cache holds. `scuffed_types::HEROES` lists 55 Overwatch
/// heroes today, so 64 leaves 9 slots to spare for future roster additions.
/// Stored labels are canonical hero keys (`scuffed_types::hero_key`).
pub const MAX_HEROES: usize = 64;

/// Longest hero label in bytes.
pub const MAX_LABEL_BYTES: usize = 64;

/// Highest template value accepted in a version 1 JSON cache. Templates
/// are area averages of 0..=255 bytes; float rounding may put one a hair
/// over 255, never near 256. Compact files store u8, so every byte is in
/// range.
pub const MAX_TEMPLATE_VALUE: f32 = 256.0;

/// A cache file larger than this is not one this module wrote.
///
/// A compact variant holds 5,054 masked pixels x 3 = 15,162 bytes. A full
/// cache is [`MAX_HEROES`] x [`MAX_VARIANTS_PER_HERO`] = 2,560 variants:
/// 38,814,720 bytes of payload. Headers, labels and the SHA-256 digest add
/// under 5 KB, so a full compact cache is under 39 MB. Version 1 JSON of
/// the old 6-variant cap stays under the previous 99.1 MB worst case. The
/// cap is 128 MiB, so a full compact cache and every existing version 1
/// file fit with room to spare.
pub const MAX_CACHE_FILE: u64 = 128 << 20;

/// A leftover temp file older than this is removed by
/// [`HudPortraitCache::load_from_data_dir`]. A save takes well under a second.
const STALE_TEMP_AGE: std::time::Duration = std::time::Duration::from_secs(600);

const PRIVATE_DIR: &str = "private";
const CACHE_DIR: &str = "hud-own-hero";
const CACHE_FILE: &str = "cache.bin";
const LEGACY_CACHE_FILE: &str = "cache.json";

/// `<data_dir>/private/hud-own-hero/cache.bin`, where the daemon keeps
/// the cache (`daemon::hud_own_hero`). The uninstallers remove its folder.
pub fn cache_path(data_dir: &Path) -> PathBuf {
    cache_dir(data_dir).join(CACHE_FILE)
}

/// `<data_dir>/private/hud-own-hero/cache.json`, the version 1 file.
/// Load reads it only when [`cache_path`] is missing. Save never writes it.
pub fn legacy_cache_path(data_dir: &Path) -> PathBuf {
    cache_dir(data_dir).join(LEGACY_CACHE_FILE)
}

/// `<data_dir>/private/hud-own-hero`, the folder of [`cache_path`] (the
/// uninstallers remove it whole).
pub fn cache_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(PRIVATE_DIR).join(CACHE_DIR)
}

/// Result of [`HudPortraitCache::learn`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LearnResult {
    /// First template of this hero.
    AddedFirstVariant,
    /// A new look of a known hero; `variants` is its count now.
    AddedNewVariant { variants: usize },
    /// A variant of this hero already scores at least
    /// [`MatchConfig::same_variant_score`]; nothing stored.
    KeptExistingVariant,
    /// The frame failed the gate; nothing stored.
    RejectedByGate(RejectReason),
    /// A new look, but the hero already holds the most variants allowed.
    VariantCapReached,
    /// A new hero, but the cache already holds [`MAX_HEROES`]; nothing
    /// stored.
    HeroCapReached,
    /// The label is longer than [`MAX_LABEL_BYTES`]; nothing stored.
    LabelTooLong,
    /// The label names no known hero (`scuffed_types::hero_key` has no key
    /// for it); nothing stored.
    UnknownHero,
}

/// The hero key `label` names (`D.Va`, `dva` and `DVA` are all `dva`), or
/// `None` when it names no known hero. Every label the cache stores or
/// looks up goes through this.
pub fn hero_label(label: &str) -> Option<&'static str> {
    scuffed_types::hero_key(label)
}

/// Round a template value to the nearest u8, clamping a hair over 255.
pub(super) fn quantize_value(x: f32) -> u8 {
    x.round().clamp(0.0, 255.0) as u8
}

fn quantize(masked: &[f32]) -> Vec<u8> {
    masked.iter().copied().map(quantize_value).collect()
}

#[derive(Clone)]
struct Variant {
    masked: Arc<[u8]>,
    /// Mean of `masked` as f32, for NCC against a zero-mean query.
    mean: f32,
    /// Reciprocal of the L2 norm of the mean-centered template, or 0 when
    /// the template is constant.
    inv_norm: f32,
}

impl Variant {
    fn from_u8(masked: Vec<u8>) -> Self {
        let (mean, inv_norm) = template_scale(&masked);
        Self {
            masked: masked.into(),
            mean,
            inv_norm,
        }
    }

    fn from_f32(masked: &[f32]) -> Self {
        Self::from_u8(quantize(masked))
    }

    /// NCC of a zero-mean, unit-norm query against this template.
    fn score(&self, z: &[f32]) -> f32 {
        if self.inv_norm == 0.0 || z.len() != self.masked.len() {
            return 0.0;
        }
        let mut dot = 0f64;
        let mut z_sum = 0f64;
        for (&q, &t) in z.iter().zip(self.masked.iter()) {
            let q = f64::from(q);
            dot += q * f64::from(t);
            z_sum += q;
        }
        ((dot - f64::from(self.mean) * z_sum) * f64::from(self.inv_norm)) as f32
    }
}

fn template_scale(masked: &[u8]) -> (f32, f32) {
    if masked.is_empty() {
        return (0.0, 0.0);
    }
    let n = masked.len() as f64;
    let mean = masked.iter().map(|&x| f64::from(x)).sum::<f64>() / n;
    let norm = masked
        .iter()
        .map(|&x| {
            let d = f64::from(x) - mean;
            d * d
        })
        .sum::<f64>()
        .sqrt();
    if norm > 1e-6 {
        (mean as f32, (1.0 / norm) as f32)
    } else {
        (mean as f32, 0.0)
    }
}

#[derive(Deserialize)]
struct FileVariant {
    masked: Vec<f32>,
}

#[derive(Deserialize)]
struct CacheFile {
    version: u32,
    tpl_w: usize,
    tpl_h: usize,
    mask_pixels: usize,
    heroes: BTreeMap<String, Vec<FileVariant>>,
}

#[cfg(test)]
#[derive(Serialize)]
struct FileVariantRef<'a> {
    masked: &'a [f32],
}

#[cfg(test)]
#[derive(Serialize)]
struct CacheFileRef<'a> {
    version: u32,
    tpl_w: usize,
    tpl_h: usize,
    mask_pixels: usize,
    heroes: BTreeMap<&'a str, Vec<FileVariantRef<'a>>>,
}

fn invalid(why: &'static str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, why)
}

fn bad_input(why: &'static str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, why)
}

/// Label and count checks shared by compact save and load.
fn check_hero_counts<'a>(
    mut heroes: impl ExactSizeIterator<Item = (&'a str, usize)>,
    strict_known_heroes: bool,
) -> Result<(), &'static str> {
    if heroes.len() > MAX_HEROES {
        return Err("too many heroes");
    }
    heroes.try_for_each(|(hero, variants)| {
        if hero.len() > MAX_LABEL_BYTES {
            return Err("hero label too long");
        }
        match hero_label(hero) {
            Some(key) if key == hero => {}
            Some(_) => return Err("hero label is not a hero key"),
            None if strict_known_heroes => return Err("hero label is not a hero key"),
            None => {}
        }
        if variants == 0 || variants > MAX_VARIANTS_PER_HERO {
            return Err("variant count out of range");
        }
        Ok(())
    })
}

/// The checks a version 1 JSON cache must pass. `mp` is the mask pixel
/// count. Compact files check labels and counts here and lengths in the
/// decoder; every u8 value is in range.
fn check_heroes<'a>(
    mut heroes: impl ExactSizeIterator<Item = (&'a str, Vec<&'a [f32]>)>,
    mp: usize,
    strict_known_heroes: bool,
) -> Result<(), &'static str> {
    if heroes.len() > MAX_HEROES {
        return Err("too many heroes");
    }
    heroes.try_for_each(|(hero, variants)| {
        if hero.len() > MAX_LABEL_BYTES {
            return Err("hero label too long");
        }
        match hero_label(hero) {
            Some(key) if key == hero => {}
            Some(_) => return Err("hero label is not a hero key"),
            None if strict_known_heroes => return Err("hero label is not a hero key"),
            None => {}
        }
        if variants.is_empty() || variants.len() > MAX_VARIANTS_PER_HERO {
            return Err("variant count out of range");
        }
        for masked in variants {
            if masked.len() != mp * 3 {
                return Err("template length mismatch");
            }
            if !masked
                .iter()
                .all(|x| (0.0..=MAX_TEMPLATE_VALUE).contains(x))
            {
                return Err("template value out of range");
            }
        }
        Ok(())
    })
}

fn is_real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
}

/// `<data_dir>/private` and `<data_dir>/private/hud-own-hero`: each must
/// be a real folder or not there at all, the rule of
/// `own_row::SeedStore::open` (`data_dir` itself may be a symlinked
/// saved-games folder). A link or a file under `private` is refused before
/// anything is read or swept.
fn cache_folders_are_plain_in(data_dir: &Path) -> std::io::Result<()> {
    if data_dir.as_os_str().is_empty() {
        return Err(bad_input("data folder is empty"));
    }
    let private = data_dir.join(PRIVATE_DIR);
    let cache = cache_dir(data_dir);
    for dir in [private.as_path(), cache.as_path()] {
        if std::fs::symlink_metadata(dir).is_ok() && !is_real_dir(dir) {
            return Err(bad_input("cache folder is not a plain folder"));
        }
    }
    Ok(())
}

/// Create `dir` (one level, mode 0700) when it is missing, require a real
/// folder (not a link or a file), and tighten an existing loose folder to
/// mode 0700 (matching `own_row::private_dir`).
fn private_folder(dir: &Path) -> std::io::Result<()> {
    if std::fs::symlink_metadata(dir).is_err() {
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        if let Err(e) = builder.create(dir)
            && e.kind() != std::io::ErrorKind::AlreadyExists
        {
            return Err(e);
        }
    }
    if !is_real_dir(dir) {
        return Err(bad_input("cache folder is not a plain folder"));
    }
    crate::fs_mode::tighten_private_dir(dir);
    Ok(())
}

/// `.<name>.` : the prefix of this cache file's temp files.
fn temp_prefix(name: &std::ffi::OsStr) -> String {
    format!(".{}.", name.to_string_lossy())
}

/// Best effort: remove temp files of `path` left by a save that died
/// before its rename, once they are older than [`STALE_TEMP_AGE`]. A
/// younger one may belong to a save still running.
fn remove_stale_temps(path: &Path) {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return;
    };
    let prefix = temp_prefix(name);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let n = file_name.to_string_lossy();
        if !n.starts_with(&prefix) || !n.ends_with(".tmp") {
            continue;
        }
        // DirEntry::metadata does not follow a link, so a link under a
        // temp name is never a plain file and is skipped.
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let stale = meta
            .modified()
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age >= STALE_TEMP_AGE);
        if meta.is_file() && stale {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Read a plain cache file, refusing a link, a non-file, or a file over
/// [`MAX_CACHE_FILE`].
fn read_plain_file(path: &Path) -> std::io::Result<Vec<u8>> {
    let meta = std::fs::symlink_metadata(path)?;
    if !meta.is_file() {
        return Err(invalid("not a plain file"));
    }
    if meta.len() > MAX_CACHE_FILE {
        return Err(invalid("file too large"));
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // No link, and no wait on a FIFO swapped in after the check.
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path).map_err(|e| {
        // ELOOP: the path became a link after the check.
        #[cfg(unix)]
        {
            if e.raw_os_error() == Some(libc::ELOOP) {
                return invalid("not a plain file");
            }
        }
        e
    })?;
    // fstat of the opened handle: what is read is what was checked.
    let opened = file.metadata()?;
    if !opened.is_file() {
        return Err(invalid("not a plain file"));
    }
    if opened.len() > MAX_CACHE_FILE {
        return Err(invalid("file too large"));
    }
    let mut bytes = Vec::new();
    file.take(MAX_CACHE_FILE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_CACHE_FILE {
        return Err(invalid("file too large"));
    }
    Ok(bytes)
}

fn heroes_from_u8(file_heroes: BTreeMap<String, Vec<Vec<u8>>>) -> BTreeMap<String, Vec<Variant>> {
    let mut dropped = 0usize;
    let heroes = file_heroes
        .into_iter()
        .filter_map(|(hero, vs)| {
            if hero_label(&hero).is_none() {
                dropped += 1;
                return None;
            }
            Some((hero, vs.into_iter().map(Variant::from_u8).collect()))
        })
        .collect();
    if dropped > 0 {
        tracing::warn!(
            target: "scuffed_stat_tracker",
            dropped,
            "HUD hero cache: dropped heroes this build does not know"
        );
    }
    heroes
}

fn load_v1_json(bytes: &[u8], mask: Vec<bool>) -> std::io::Result<HudPortraitCache> {
    let file: CacheFile = serde_json::from_slice(bytes).map_err(|_| invalid("not a cache file"))?;
    if file.version != CACHE_FILE_VERSION {
        return Err(invalid("another file version"));
    }
    let mp = mask.iter().filter(|&&b| b).count();
    // `REF_HEIGHT`, `REF_CROP` and `REF_HEX` changes must bump
    // `CACHE_FILE_VERSION` rather than relying on these counts alone.
    if file.tpl_w != TPL_W || file.tpl_h != TPL_H || file.mask_pixels != mp {
        return Err(invalid("another template geometry"));
    }
    check_heroes(
        file.heroes
            .iter()
            .map(|(h, vs)| (h.as_str(), vs.iter().map(|v| v.masked.as_slice()).collect())),
        mp,
        false,
    )
    .map_err(invalid)?;
    let file_heroes = file
        .heroes
        .into_iter()
        .map(|(hero, vs)| (hero, vs.into_iter().map(|v| quantize(&v.masked)).collect()))
        .collect();
    Ok(HudPortraitCache {
        config: MatchConfig::default(),
        mask,
        heroes: heroes_from_u8(file_heroes),
    })
}

/// Self-labelling portrait cache: learn frames under a hero label, match
/// frames against what was learned.
#[derive(Clone)]
pub struct HudPortraitCache {
    pub config: MatchConfig,
    mask: Vec<bool>,
    heroes: BTreeMap<String, Vec<Variant>>,
}

/// Labels and variant counts only, never template values.
impl std::fmt::Debug for HudPortraitCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let counts: BTreeMap<&str, usize> = self
            .heroes
            .iter()
            .map(|(h, vs)| (h.as_str(), vs.len()))
            .collect();
        f.debug_struct("HudPortraitCache")
            .field("config", &self.config)
            .field("variants_per_hero", &counts)
            .finish_non_exhaustive()
    }
}

impl Default for HudPortraitCache {
    fn default() -> Self {
        Self::new(MatchConfig::default())
    }
}

impl HudPortraitCache {
    /// An empty cache.
    pub fn new(config: MatchConfig) -> Self {
        Self {
            config,
            mask: hex_mask(),
            heroes: BTreeMap::new(),
        }
    }

    /// The hexagon mask ([`hex_mask`]).
    pub fn mask(&self) -> &[bool] {
        &self.mask
    }

    /// [`extract`] with this cache's mask.
    pub fn portrait(&self, img: &RgbImage) -> Portrait {
        extract(img, &self.mask)
    }

    /// Templates over all heroes.
    pub fn template_count(&self) -> usize {
        self.heroes.values().map(|v| v.len()).sum()
    }

    /// Heroes with at least one template.
    pub fn hero_count(&self) -> usize {
        self.heroes.len()
    }

    /// Templates of the hero `hero_id` names, in any spelling
    /// ([`hero_label`]). 0 for a label that names no known hero.
    pub fn variant_count(&self, hero_id: &str) -> usize {
        hero_label(hero_id)
            .and_then(|key| self.heroes.get(key))
            .map_or(0, |v| v.len())
    }

    /// Hero labels, sorted.
    pub fn heroes(&self) -> Vec<String> {
        self.heroes.keys().cloned().collect()
    }

    /// Each stored template: hero key, variant index, masked u8 RGB.
    /// Used by the edge fallback to score without changing the cache file.
    pub(super) fn each_template(&self) -> impl Iterator<Item = (&str, usize, &Arc<[u8]>)> {
        self.heroes.iter().flat_map(|(hero, variants)| {
            variants
                .iter()
                .enumerate()
                .map(move |(i, v)| (hero.as_str(), i, &v.masked))
        })
    }

    /// The portrait of `img` and the gate's reject reason, if any.
    pub fn gate(&self, img: &RgbImage) -> (Portrait, Option<RejectReason>) {
        let p = self.portrait(img);
        let reason = gate_reason(&p, &self.config.gate);
        (p, reason)
    }

    /// Learn the portrait of `img` under `hero_id`, a hero the caller
    /// knows from elsewhere, in any spelling: it is stored under its hero
    /// key ([`hero_label`]), and a label that names no known hero is
    /// refused. Gated frames are not learned. A hero holds at
    /// most [`MatchConfig::max_variants_per_hero`] variants, and never more
    /// than [`MAX_VARIANTS_PER_HERO`] even when the config asks for more,
    /// so the cache can always be saved and loaded again.
    pub fn learn(&mut self, img: &RgbImage, hero_id: &str) -> LearnResult {
        let p = self.portrait(img);
        self.learn_read(&p, hero_id)
    }

    /// [`Self::learn`] of a portrait already read ([`super::HudReader`],
    /// which uses the same mask).
    pub fn learn_read(&mut self, p: &Portrait, hero_id: &str) -> LearnResult {
        if let Some(r) = gate_reason(p, &self.config.gate) {
            return LearnResult::RejectedByGate(r);
        }
        if hero_id.len() > MAX_LABEL_BYTES {
            return LearnResult::LabelTooLong;
        }
        let Some(key) = hero_label(hero_id) else {
            return LearnResult::UnknownHero;
        };
        self.learn_portrait(p, key)
    }

    /// [`Self::learn`] of a portrait [`extract`]ed with this cache's mask,
    /// without the gate and with `hero_id` stored as it is (the caps tests
    /// fill the cache past the roster with it).
    pub(super) fn learn_portrait(&mut self, p: &Portrait, hero_id: &str) -> LearnResult {
        if hero_id.len() > MAX_LABEL_BYTES {
            return LearnResult::LabelTooLong;
        }
        let cap = self.config.max_variants_per_hero.min(MAX_VARIANTS_PER_HERO);
        let hero_count = self.heroes.len();
        let z = normalize(&p.masked);
        let stored = Variant::from_f32(&p.masked);
        let variants = match self.heroes.entry(hero_id.to_string()) {
            Entry::Vacant(_) if cap == 0 => {
                return LearnResult::VariantCapReached;
            }
            Entry::Vacant(_) if hero_count >= MAX_HEROES => {
                return LearnResult::HeroCapReached;
            }
            Entry::Vacant(v) => {
                v.insert(vec![stored]);
                return LearnResult::AddedFirstVariant;
            }
            Entry::Occupied(o) => o.into_mut(),
        };
        let best = variants
            .iter()
            .map(|v| v.score(&z))
            .fold(f32::MIN, f32::max);
        if best >= self.config.same_variant_score {
            return LearnResult::KeptExistingVariant;
        }
        if variants.len() >= cap {
            return LearnResult::VariantCapReached;
        }
        variants.push(stored);
        LearnResult::AddedNewVariant {
            variants: variants.len(),
        }
    }

    /// Drop the templates of `hero_id` that name it for the portrait `p`
    /// (at least [`MatchConfig::min_score`]), and say how many went. Its
    /// other looks stay. A hero left with none leaves the cache.
    pub fn forget_look(&mut self, p: &Portrait, hero_id: &str) -> usize {
        let min_score = self.config.min_score;
        let Some(variants) = hero_label(hero_id).and_then(|key| self.heroes.get_mut(key)) else {
            return 0;
        };
        let z = normalize(&p.masked);
        let before = variants.len();
        variants.retain(|v| v.score(&z) < min_score);
        let dropped = before - variants.len();
        self.heroes.retain(|_, variants| !variants.is_empty());
        dropped
    }

    /// Store a template with no same-variant check and no cap (tests and
    /// the latency bench only).
    /// Visible to this package's tests, including the daemon binary tests.
    /// Production matching never calls it.
    #[allow(dead_code)]
    pub fn insert_template_unchecked(&mut self, hero_id: &str, masked: Vec<f32>) {
        self.heroes
            .entry(hero_id.to_string())
            .or_default()
            .push(Variant::from_f32(&masked));
    }

    /// Version 1 JSON of this cache, for tests that still exercise the
    /// fallback loader. Values are the stored u8 templates as f32.
    #[cfg(test)]
    pub(super) fn to_v1_json(&self) -> Vec<u8> {
        let mp = self.mask.iter().filter(|&&b| b).count();
        let owned: BTreeMap<String, Vec<Vec<f32>>> = self
            .heroes
            .iter()
            .map(|(h, vs)| {
                (
                    h.clone(),
                    vs.iter()
                        .map(|v| v.masked.iter().map(|&b| f32::from(b)).collect())
                        .collect(),
                )
            })
            .collect();
        let file = CacheFileRef {
            version: CACHE_FILE_VERSION,
            tpl_w: TPL_W,
            tpl_h: TPL_H,
            mask_pixels: mp,
            heroes: owned
                .iter()
                .map(|(h, vs)| {
                    (
                        h.as_str(),
                        vs.iter()
                            .map(|m| FileVariantRef {
                                masked: m.as_slice(),
                            })
                            .collect(),
                    )
                })
                .collect(),
        };
        serde_json::to_vec(&file).expect("v1 json")
    }

    /// Best score per hero, highest first.
    fn rank(&self, z: &[f32]) -> Vec<(String, f32)> {
        let mut r: Vec<(String, f32)> = self
            .heroes
            .iter()
            .map(|(h, vs)| {
                let best = vs.iter().map(|v| v.score(z)).fold(f32::MIN, f32::max);
                (h.clone(), best)
            })
            .collect();
        r.sort_by(|a, b| b.1.total_cmp(&a.1));
        r
    }

    /// Best score per hero for `img`, highest first, with no gate and no
    /// thresholds (for reports and benches).
    pub fn scores(&self, img: &RgbImage) -> Vec<(String, f32)> {
        let p = self.portrait(img);
        self.rank(&normalize(&p.masked))
    }

    /// The verdict for `img`: the gate, then score and margin.
    pub fn match_frame(&self, img: &RgbImage) -> HudMatch {
        self.match_portrait(&self.portrait(img))
    }

    /// [`Self::match_frame`] of a portrait already read
    /// ([`super::HudReader`], which uses the same mask).
    pub fn match_portrait(&self, p: &Portrait) -> HudMatch {
        if let Some(r) = gate_reason(p, &self.config.gate) {
            return HudMatch::Rejected {
                reason: r,
                best_score: None,
                best_hero: None,
            };
        }
        if self.heroes.is_empty() {
            return HudMatch::Rejected {
                reason: RejectReason::EmptyCache,
                best_score: None,
                best_hero: None,
            };
        }
        let ranked = self.rank(&normalize(&p.masked));
        let (best_hero, best) = ranked[0].clone();
        let runner_up = ranked.get(1).cloned();
        let margin = best - runner_up.as_ref().map_or(-1.0, |r| r.1);
        if best < self.config.min_score {
            return HudMatch::Rejected {
                reason: RejectReason::LowConfidence,
                best_score: Some(best),
                best_hero: Some(best_hero),
            };
        }
        if runner_up.is_some() && margin < self.config.min_margin {
            return HudMatch::Rejected {
                reason: RejectReason::LowMargin,
                best_score: Some(best),
                best_hero: Some(best_hero),
            };
        }
        HudMatch::Matched {
            hero_id: best_hero,
            score: best,
            margin,
            runner_up,
        }
    }

    /// Write the templates to [`cache_path`] inside `data_dir` as a compact
    /// u8 file: a 0600 temp file next to it with a name of its own
    /// (`.<name>.<pid>.<n>.tmp`), synced, then renamed over `cache.bin`.
    /// The config is not written. [`legacy_cache_path`] is left as it is.
    ///
    /// `data_dir` must already exist as a folder (a symlinked saved-games
    /// folder is allowed) and its mode is never changed.
    /// `<data_dir>/private` and `<data_dir>/private/hud-own-hero` are each
    /// created (one level, mode 0700) when missing, tightened to 0700 when
    /// already present, and refused with `InvalidInput` when either is a
    /// link or not a folder.
    ///
    /// Also refused with `InvalidInput`, before anything is written: a
    /// cache that [`Self::load_from_data_dir`] would refuse (too many
    /// heroes, a label too long or not a canonical hero key, a hero with
    /// too many variants, a bad template) or whose bytes are over
    /// [`MAX_CACHE_FILE`]. The old file then stays.
    ///
    /// Concurrent saves do not corrupt the file (each writes its own temp
    /// file), and the daemon's feed (`daemon::hud_own_hero`) serializes
    /// saves through one background worker so an older save cannot overwrite
    /// a newer one.
    pub fn save_to_data_dir(&self, data_dir: &Path) -> std::io::Result<()> {
        if data_dir.as_os_str().is_empty() || !data_dir.is_dir() {
            return Err(bad_input("data folder is not a folder"));
        }
        let private = data_dir.join(PRIVATE_DIR);
        let parent = cache_dir(data_dir);
        let path = cache_path(data_dir);
        let name = path.file_name().ok_or_else(|| bad_input("no file name"))?;
        let mp = self.mask.iter().filter(|&&b| b).count();
        check_hero_counts(
            self.heroes.iter().map(|(h, vs)| (h.as_str(), vs.len())),
            true,
        )
        .map_err(bad_input)?;
        for vs in self.heroes.values() {
            for v in vs {
                if v.masked.len() != mp * 3 {
                    return Err(bad_input("template length mismatch"));
                }
            }
        }
        let encoded: BTreeMap<String, Vec<Vec<u8>>> = self
            .heroes
            .iter()
            .map(|(h, vs)| {
                (
                    h.clone(),
                    vs.iter().map(|v| v.masked.as_ref().to_vec()).collect(),
                )
            })
            .collect();
        let body = cache_bin::encode(&encoded, mp)?;
        if body.len() as u64 > MAX_CACHE_FILE {
            return Err(bad_input("cache too large to save"));
        }
        private_folder(&private)?;
        private_folder(&parent)?;

        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        static NEXT_TEMP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let prefix = temp_prefix(name);
        let (tmp, mut out) = {
            let mut attempt = 0;
            loop {
                let n = NEXT_TEMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let tmp = parent.join(format!("{prefix}{}.{n}.tmp", std::process::id()));
                match options.open(&tmp) {
                    Ok(out) => break (tmp, out),
                    // A leftover of an earlier process with the same pid.
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && attempt < 8 => {
                        attempt += 1;
                    }
                    Err(e) => return Err(e),
                }
            }
        };
        let written = (|| -> std::io::Result<()> {
            use std::io::Write as _;
            out.write_all(&body)?;
            out.sync_all()
        })();
        drop(out);
        if let Err(error) = written {
            let _ = std::fs::remove_file(&tmp);
            return Err(error);
        }
        crate::fs_mode::tighten_private_file(&tmp);
        std::fs::rename(&tmp, &path).inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })?;
        // Best effort: make the rename itself durable.
        #[cfg(unix)]
        {
            if let Ok(dir) = std::fs::File::open(&parent) {
                let _ = dir.sync_all();
            }
        }
        Ok(())
    }

    /// Read a cache inside `data_dir`, with [`MatchConfig::default`].
    /// Prefers [`cache_path`] when that file exists. Falls back to
    /// [`legacy_cache_path`] only when the compact file is missing. A
    /// compact file that is present and corrupt is refused; the JSON is
    /// not used as a silent fallback. Leftover temp files older than ten
    /// minutes are removed first (best effort).
    ///
    /// Refused with `InvalidInput` before anything is read or swept:
    /// `private` or `private/hud-own-hero` being a link or not a folder
    /// (the rule of `own_row::SeedStore::open`; `data_dir` itself may be a
    /// symlinked saved-games folder), so nothing behind a link under
    /// `private` is read or deleted.
    ///
    /// Refused with `InvalidData`: a link or anything but a plain file
    /// (also when swapped in after the check: on unix the open does not
    /// follow a link and the opened handle is checked again), a file over
    /// [`MAX_CACHE_FILE`] bytes, bytes that do not parse, another
    /// [`CACHE_FILE_VERSION`] or [`CACHE_BIN_VERSION`], another template
    /// geometry, more than [`MAX_HEROES`] heroes, a label over
    /// [`MAX_LABEL_BYTES`] bytes, a non-canonical spelling of a known hero,
    /// a hero with no variant or more than [`MAX_VARIANTS_PER_HERO`]
    /// variants, a compact checksum mismatch, and a version 1 template
    /// that is not mask pixels x 3 values in 0.0..=[`MAX_TEMPLATE_VALUE`].
    /// Heroes this build does not know are dropped with one log line (so
    /// rolling back after a newer hero does not stop the reader). A missing
    /// compact file and a missing JSON file is `NotFound`.
    pub fn load_from_data_dir(data_dir: &Path) -> std::io::Result<Self> {
        cache_folders_are_plain_in(data_dir)?;
        let compact = cache_path(data_dir);
        let legacy = legacy_cache_path(data_dir);
        remove_stale_temps(&compact);
        remove_stale_temps(&legacy);
        let mask = hex_mask();
        let mp = mask.iter().filter(|&&b| b).count();
        match std::fs::symlink_metadata(&compact) {
            Ok(_) => {
                let bytes = read_plain_file(&compact)?;
                let file_heroes = cache_bin::decode(&bytes, mp, false)?;
                check_hero_counts(
                    file_heroes.iter().map(|(h, vs)| (h.as_str(), vs.len())),
                    false,
                )
                .map_err(invalid)?;
                Ok(Self {
                    config: MatchConfig::default(),
                    mask,
                    heroes: heroes_from_u8(file_heroes),
                })
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let bytes = read_plain_file(&legacy)?;
                load_v1_json(&bytes, mask)
            }
            Err(e) => Err(e),
        }
    }
}
