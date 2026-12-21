//! The learned templates: per hero up to [`MAX_VARIANTS_PER_HERO`] masked
//! portrait vectors, matched by NCC, and their JSON file.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use image::RgbImage;
use serde::{Deserialize, Serialize};

use super::{
    HudMatch, MAX_VARIANTS_PER_HERO, MatchConfig, Portrait, RejectReason, TPL_H, TPL_W, dot,
    extract, gate_reason, hex_mask, normalize,
};

/// File format version. Any other version is refused on load.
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

/// Highest template value accepted. Templates are area averages of 0..=255
/// bytes; float rounding may put one a hair over 255, never near 256.
pub const MAX_TEMPLATE_VALUE: f32 = 256.0;

/// A cache file larger than this is not one this module wrote.
///
/// A variant holds 5,054 masked pixels x 3 = 15,162 values, each in
/// 0.0..=256.0. serde_json writes an f32 with ryu in its shortest form. For
/// such values the longest form is a small fraction such as
/// `0.00000123456789` with 9 significant digits: 16 characters, 17 with its
/// comma (an integer part is at most 3 digits, and an exponent form such as
/// `1.2345678e-7` is shorter). So a variant takes at most
/// 15,162 x 17 = 257,754 bytes plus 16 for its brackets and key. A full
/// cache is [`MAX_HEROES`] x [`MAX_VARIANTS_PER_HERO`]
/// = 384 variants: at most 98,983,680 bytes. Labels add at most
/// 64 x (64 x 6 escaped bytes + 6) = 24,960 bytes and the header under 100.
/// That is under 99.1 MB, about 94.5 MiB. The cap is 128 MiB, so a full
/// cache always fits with room to spare. A real file is far smaller: real
/// values print in about 10 characters, about 145 KB per variant.
pub const MAX_CACHE_FILE: u64 = 128 << 20;

/// A leftover temp file older than this is removed by
/// [`HudPortraitCache::load_from_data_dir`]. A save takes well under a second.
const STALE_TEMP_AGE: std::time::Duration = std::time::Duration::from_secs(600);

const PRIVATE_DIR: &str = "private";
const CACHE_DIR: &str = "hud-own-hero";
const CACHE_FILE: &str = "cache.json";

/// `<data_dir>/private/hud-own-hero/cache.json`, where the daemon keeps
/// the cache (`daemon::hud_own_hero`). The uninstallers remove its folder.
pub fn cache_path(data_dir: &Path) -> PathBuf {
    cache_dir(data_dir).join(CACHE_FILE)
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

#[derive(Clone)]
struct Variant {
    masked: Arc<[f32]>,
    /// [`normalize`] of `masked`, recomputed on load.
    norm: Arc<[f32]>,
}

impl Variant {
    fn new(masked: Vec<f32>) -> Self {
        let norm = normalize(&masked).into();
        Self {
            masked: masked.into(),
            norm,
        }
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

#[derive(Serialize)]
struct FileVariantRef<'a> {
    masked: &'a [f32],
}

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

/// The checks a cache file must pass, shared by save and load so the
/// writer never writes what the reader refuses. `mp` is the mask pixel
/// count.
///
/// With `strict_known_heroes` true (save), every label must be a canonical
/// hero key this build knows. With it false (load), a non-canonical
/// spelling of a known hero (such as `D.Va` instead of `dva`) is still
/// refused so one hero cannot split in two, while a hero key this build
/// does not know at all is allowed here and dropped by the loader (so a
/// rollback does not stop the reader).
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
        let variants = match self.heroes.entry(hero_id.to_string()) {
            Entry::Vacant(_) if cap == 0 => {
                return LearnResult::VariantCapReached;
            }
            Entry::Vacant(_) if hero_count >= MAX_HEROES => {
                return LearnResult::HeroCapReached;
            }
            Entry::Vacant(v) => {
                v.insert(vec![Variant {
                    masked: p.masked.as_slice().into(),
                    norm: z.into(),
                }]);
                return LearnResult::AddedFirstVariant;
            }
            Entry::Occupied(o) => o.into_mut(),
        };
        let best = variants
            .iter()
            .map(|v| dot(&v.norm, &z))
            .fold(f32::MIN, f32::max);
        if best >= self.config.same_variant_score {
            return LearnResult::KeptExistingVariant;
        }
        if variants.len() >= cap {
            return LearnResult::VariantCapReached;
        }
        variants.push(Variant {
            masked: p.masked.as_slice().into(),
            norm: z.into(),
        });
        LearnResult::AddedNewVariant {
            variants: variants.len(),
        }
    }

    /// Store a template with no same-variant check and no cap (tests and
    /// the latency bench only).
    #[cfg(test)]
    pub(super) fn insert_template_unchecked(&mut self, hero_id: &str, masked: Vec<f32>) {
        self.heroes
            .entry(hero_id.to_string())
            .or_default()
            .push(Variant::new(masked));
    }

    /// Best score per hero, highest first.
    fn rank(&self, z: &[f32]) -> Vec<(String, f32)> {
        let mut r: Vec<(String, f32)> = self
            .heroes
            .iter()
            .map(|(h, vs)| {
                let best = vs.iter().map(|v| dot(&v.norm, z)).fold(f32::MIN, f32::max);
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

    /// Write the templates to [`cache_path`] inside `data_dir` as JSON: a
    /// 0600 temp file next to it with a name of its own
    /// (`.<name>.<pid>.<n>.tmp`), synced, then renamed over `cache.json`.
    /// The config is not written.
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
    /// too many variants, a bad template) or whose JSON is over
    /// [`MAX_CACHE_FILE`] bytes. The old file then stays.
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
        check_heroes(
            self.heroes
                .iter()
                .map(|(h, vs)| (h.as_str(), vs.iter().map(|v| v.masked.as_ref()).collect())),
            mp,
            true,
        )
        .map_err(bad_input)?;
        let file = CacheFileRef {
            version: CACHE_FILE_VERSION,
            tpl_w: TPL_W,
            tpl_h: TPL_H,
            mask_pixels: mp,
            heroes: self
                .heroes
                .iter()
                .map(|(h, vs)| {
                    let vs = vs
                        .iter()
                        .map(|v| FileVariantRef {
                            masked: v.masked.as_ref(),
                        })
                        .collect();
                    (h.as_str(), vs)
                })
                .collect(),
        };
        let body = serde_json::to_vec(&file).map_err(std::io::Error::other)?;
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

    /// Read a cache written by [`Self::save_to_data_dir`] inside `data_dir`,
    /// with [`MatchConfig::default`]. Leftover temp files older than ten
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
    /// [`MAX_CACHE_FILE`] bytes, text that does not parse, another
    /// [`CACHE_FILE_VERSION`], another template geometry, more than
    /// [`MAX_HEROES`] heroes, a label over [`MAX_LABEL_BYTES`] bytes, a
    /// non-canonical spelling of a known hero, a hero with no variant or
    /// more than [`MAX_VARIANTS_PER_HERO`] variants, and a template that is
    /// not mask pixels x 3 values in 0.0..=[`MAX_TEMPLATE_VALUE`]. Heroes
    /// this build does not know are dropped with one log line (so rolling
    /// back after a newer hero does not stop the reader). A missing file is
    /// `NotFound`.
    pub fn load_from_data_dir(data_dir: &Path) -> std::io::Result<Self> {
        cache_folders_are_plain_in(data_dir)?;
        let path = cache_path(data_dir);
        remove_stale_temps(&path);
        let meta = std::fs::symlink_metadata(&path)?;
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
        let file = options.open(&path).map_err(|e| {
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
        let file: CacheFile =
            serde_json::from_slice(&bytes).map_err(|_| invalid("not a cache file"))?;
        if file.version != CACHE_FILE_VERSION {
            return Err(invalid("another file version"));
        }
        let mask = hex_mask();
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
        let mut dropped = 0usize;
        let heroes = file
            .heroes
            .into_iter()
            .filter_map(|(hero, vs)| {
                if hero_label(&hero).is_none() {
                    dropped += 1;
                    return None;
                }
                Some((
                    hero,
                    vs.into_iter().map(|v| Variant::new(v.masked)).collect(),
                ))
            })
            .collect();
        if dropped > 0 {
            tracing::warn!(
                target: "scuffed_stat_tracker",
                dropped,
                "HUD hero cache: dropped heroes this build does not know"
            );
        }
        Ok(Self {
            config: MatchConfig::default(),
            mask,
            heroes,
        })
    }
}
