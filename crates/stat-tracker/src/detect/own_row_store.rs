//! Trusted own-name seed store: clustering, retention, and the private file.
//!
//! Seeds are pixels only. Names are never stored. A learned name is kept
//! when another name is learned: trusted crops are grouped by visual
//! agreement, each name keeps a small sample, and a disagreement drops
//! only the name that disagreed.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::*;

/// Samples kept for one visually agreeing name, at one board scale.
pub const SEEDS_PER_NAME: usize = PROMOTE;
/// Safety ceiling on distinct names kept at one board scale. Ten or more
/// names are required; this is far above that. A new name is not taken in
/// once the ceiling is reached. Existing names are never evicted to make
/// room.
pub const NAME_CEILING: usize = 32;
/// Safety ceiling on distinct board scales kept. 1080p, 1440p and 4K of
/// both tables fit, with room for a custom UI scale. A new scale is not
/// taken in once the ceiling is reached. Existing scales are never evicted
/// to make room.
pub const SCALE_CEILING: usize = 8;
/// Largest seed file this module reads or writes. Sized for 32 names on
/// the two or three scales a player really uses, with room above a
/// typical 12-glyph name. Older trackers wrote at most 1 MiB, and those
/// files still load. A file larger than this is not one this module
/// wrote. Such a file is left on disk: it is not deleted, and it is not
/// overwritten.
pub const MAX_SEED_FILE: u64 = 8 << 20;
/// 2: the file holds trusted seeds only. A version 1 file could hold
/// waiting crops as well; it is deleted on open like any other version.
pub const SEED_FILE_VERSION: u32 = 2;
const OWN_NAME_DIR: &str = "own-name";
pub const SEED_FILE: &str = "seeds.json";
pub const SEED_TMP: &str = "seeds.json.tmp";

// ------------------------------------------------------------------- store

/// What [`SeedStore::offer`] did with a candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    /// A trusted seed already matches it.
    Known,
    /// Kept in memory, waiting for more boards or another game.
    Pending,
    /// It completed a group of matching crops that may be trusted
    /// ([`SeedStore::offer`]): the group is trusted now.
    Promoted,
}

/// The game a crop was seen in.
///
/// A session id alone is not a game: a stat split inside one match opens a
/// new session. Two crops are from two games only when their sessions
/// differ and either both maps are known and differ, or they were captured
/// at least [`GAME_GAP_SECS`] apart (longer than one match).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameTag {
    /// Opaque session key ([`game_key`]).
    pub session: String,
    /// The game's map as capture policy knows it, empty when unknown.
    pub map: String,
    /// Capture time, unix seconds.
    pub at: u64,
}

impl GameTag {
    pub(super) fn other_game(&self, other: &Self) -> bool {
        if self.session == other.session {
            return false;
        }
        let maps_differ = !self.map.trim().is_empty()
            && !other.map.trim().is_empty()
            && self.map.trim() != other.map.trim();
        maps_differ || self.at.abs_diff(other.at) >= GAME_GAP_SECS
    }
}

/// Whether `want` of `tags` are from `want` different games: each of them
/// another game than each other one ([`GameTag::other_game`]).
pub fn spans_games(tags: &[&GameTag], want: usize) -> bool {
    fn grow(tags: &[&GameTag], chosen: &mut Vec<usize>, from: usize, want: usize) -> bool {
        if chosen.len() >= want {
            return true;
        }
        for i in from..tags.len() {
            if chosen.iter().all(|&c| tags[c].other_game(tags[i])) {
                chosen.push(i);
                if grow(tags, chosen, i + 1, want) {
                    return true;
                }
                chosen.pop();
            }
        }
        false
    }
    grow(tags, &mut Vec::new(), 0, want)
}

/// Whether a group of crops that match each other may be trusted.
///
/// * Crops of strongly highlighted rows ([`Proof::Highlight`]): [`SEED_BOARDS`]
///   of them from [`SEED_GAMES`] games.
/// * Else the whole group, whatever showed each row: [`HERO_SEED_BOARDS`]
///   crops from [`HERO_SEED_GAMES`] games with [`HERO_SEED_HEROES`] different
///   career heroes among them. A crop that stays on the career hero's row
///   through a hero swap is the member's own name line.
fn group_trusted(group: &[&Candidate]) -> bool {
    let lit: Vec<&GameTag> = group
        .iter()
        .filter(|c| c.proof == Proof::Highlight)
        .filter_map(|c| c.game.as_ref())
        .collect();
    if lit.len() >= SEED_BOARDS && spans_games(&lit, SEED_GAMES) {
        return true;
    }
    let all: Vec<&GameTag> = group.iter().filter_map(|c| c.game.as_ref()).collect();
    let mut heroes: Vec<&str> = group.iter().filter_map(|c| c.hero.as_deref()).collect();
    heroes.sort_unstable();
    heroes.dedup();
    all.len() >= HERO_SEED_BOARDS
        && heroes.len() >= HERO_SEED_HEROES
        && spans_games(&all, HERO_SEED_GAMES)
}

/// What is on disk: the trusted seeds, and nothing else. A file with any
/// other key (the waiting crops an earlier draft of this file held) does not
/// parse, and a file that does not parse is deleted on open.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SeedFile {
    version: u32,
    /// SHA-256 of the configured in-game name the seeds were learned
    /// under, never the name. Empty when no name was known.
    name_hash: String,
    trusted: Vec<Seed>,
}

/// The member's own-name seeds.
///
/// * `trusted`: crops confirmed as the member's own name line (three
///   matching crops of highlighted rows from two games, or four matching
///   crops from three games on two career heroes). In memory and in
///   `<data_dir>/private/own-name/seeds.json`.
/// * `pending`: crops still waiting for that confirmation. In memory only,
///   never written: an unconfirmed crop may be another player's name. A
///   restart of the tracker drops them, so the three crops from two games
///   have to come within one run.
pub struct SeedStore {
    /// `None` keeps the trusted seeds in memory only too.
    dir: Option<PathBuf>,
    name_hash: String,
    trusted: Vec<Seed>,
    pending: Vec<Candidate>,
    /// Strong disagreements in a row, per name group at a row pitch
    /// ([`SeedStore::note`]).
    strikes: Vec<(u32, usize, usize)>,
    /// The oversized or otherwise frozen file must not be written.
    persist_blocked: bool,
    /// Last [`Trust::Sure`] row of the open game, for continuity and for
    /// the later suspect-row fallback.
    last_confident: LastConfidentRow,
    /// Sessions seen while no seed is trusted, and whether the notice for
    /// [`UNSEEDED_NOTICE_GAMES`] was given.
    unseeded_games: Vec<String>,
    noticed: bool,
}

/// What [`SeedStore::note`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Noted {
    /// Trusted seeds dropped for contradicting the career hero's row
    /// [`DISAGREE_DROPS`] times in a row.
    pub dropped: usize,
    /// [`UNSEEDED_NOTICE_GAMES`] games have gone by without a trusted seed
    /// (reported once per run).
    pub unseeded_notice: bool,
}

/// Hash of a configured in-game name, as stored next to the seeds. Empty for
/// a name that is not known (not set, not fetched, blank).
pub fn name_hash(configured_name: Option<&str>) -> String {
    let name = configured_name.unwrap_or("").trim().to_lowercase();
    if name.is_empty() {
        return String::new();
    }
    let mut hasher = Sha256::new();
    hasher.update(b"scuffed-own-name-v1\0");
    hasher.update(name.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Opaque key for one session, from its id.
pub fn game_key(session_id: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"scuffed-own-name-game\0");
    hasher.update(session_id.as_bytes());
    hasher.finalize()[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// `<data_dir>/private/own-name`.
pub fn seed_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(PRIVATE_DIR).join(OWN_NAME_DIR)
}

fn is_real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
}

fn is_real_dir_or_absent(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_err() || is_real_dir(path)
}

/// Create `path` as a real directory with mode 0700. `false` when it is, or
/// sits behind, something else (a symlink, a file).
fn private_dir(path: &Path) -> bool {
    if std::fs::symlink_metadata(path).is_err() {
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        if builder.create(path).is_err() {
            return false;
        }
    }
    if !is_real_dir(path) {
        return false;
    }
    crate::fs_mode::tighten_private_dir(path);
    true
}

/// A seed a file may hold: sizes that fit its pixels and a board.
fn seed_is_sane(seed: &Seed) -> bool {
    let (w, h) = (seed.w as usize, seed.h as usize);
    (ROW_H.0..=ROW_H.1).contains(&(seed.row_h as usize))
        && (1..=4 * ROW_H.1).contains(&w)
        && (1..=ROW_H.1).contains(&h)
        && seed.px.len() == w * h
}

impl SeedStore {
    /// Seeds kept in memory only (tests, and a data dir that cannot hold
    /// the private folder).
    pub fn in_memory(configured_name: Option<&str>) -> Self {
        Self {
            dir: None,
            name_hash: name_hash(configured_name),
            trusted: Vec::new(),
            pending: Vec::new(),
            strikes: Vec::new(),
            unseeded_games: Vec::new(),
            noticed: false,
            persist_blocked: false,
            last_confident: LastConfidentRow::default(),
        }
    }

    /// Open the trusted seeds under `data_dir`. Nothing is created until a
    /// group of crops is trusted, and the waiting list always starts empty.
    ///
    /// The configured name decides whether a stored file is the member's:
    /// * no name known (not set, the fetch failed, blank): the file is kept
    ///   and used. An unknown name is not a changed name;
    /// * the name the file was learned under: kept;
    /// * a name, and the file was learned with no name known: kept, and
    ///   bound to that name from now on;
    /// * another name: the file is deleted, once.
    ///
    /// A file that is not a plain file of a sane size, another file version,
    /// or content that does not parse (which includes a file with waiting
    /// crops in it) is deleted and the store starts empty. A link is never
    /// followed.
    ///
    /// A file that is there but cannot be read right now (an I/O or a
    /// permission error) says nothing about its content: it is left in
    /// place, not overwritten, and this run's seeds stay in memory.
    pub fn open(data_dir: &Path, configured_name: Option<&str>) -> Self {
        Self::open_with(data_dir, configured_name, |file| {
            std::fs::read_to_string(file)
        })
    }

    /// [`Self::open`] with the file read as an argument (tests).
    pub(super) fn open_with(
        data_dir: &Path,
        configured_name: Option<&str>,
        read: impl FnOnce(&Path) -> std::io::Result<String>,
    ) -> Self {
        let dir = seed_dir(data_dir);
        let mut store = Self::in_memory(configured_name);
        let private = data_dir.join(PRIVATE_DIR);
        let exists = std::fs::symlink_metadata(&private).is_ok();
        if exists && (!is_real_dir(&private) || !is_real_dir_or_absent(&dir)) {
            tracing::warn!("own-row seed folder is not a plain folder; seeds stay in memory");
            return store;
        }
        store.dir = Some(dir.clone());
        let file = dir.join(SEED_FILE);
        let _ = std::fs::remove_file(dir.join(SEED_TMP));
        let Ok(meta) = std::fs::symlink_metadata(&file) else {
            return store;
        };
        let drop_file = |why: &'static str| {
            tracing::warn!(why, "own-row seed file cleared");
            let _ = std::fs::remove_file(&file);
        };
        if !meta.is_file() {
            drop_file("not a plain file");
            return store;
        }
        if meta.len() > MAX_SEED_FILE {
            tracing::warn!(
                "own-row seed file is larger than this module writes; left in place, seeds stay in memory"
            );
            store.persist_blocked = true;
            store.dir = None;
            return store;
        }
        let text = match read(&file) {
            Ok(text) => text,
            // Not UTF-8: this module never wrote it.
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                drop_file("not text");
                return store;
            }
            Err(e) => {
                tracing::warn!(
                    kind = ?e.kind(),
                    "own-row seed file could not be read; left in place, seeds stay in memory"
                );
                store.persist_blocked = true;
                store.dir = None;
                return store;
            }
        };
        let Ok(saved) = serde_json::from_str::<SeedFile>(&text) else {
            drop_file("not a seed file");
            return store;
        };
        if saved.version != SEED_FILE_VERSION {
            drop_file("another file version");
            return store;
        }
        let known = store.name_hash.clone();
        if !known.is_empty() && !saved.name_hash.is_empty() && known != saved.name_hash {
            tracing::info!("configured in-game name changed: own-row seeds cleared");
            let _ = std::fs::remove_file(&file);
            return store;
        }
        store.trusted = saved.trusted.into_iter().filter(seed_is_sane).collect();
        store.trim_trusted();
        if known.is_empty() {
            // The name is not known in this run: the file's binding stays.
            store.name_hash = saved.name_hash;
        } else if saved.name_hash.is_empty() {
            // Learned with no name known, and now there is one: bind it.
            store.save();
        }
        store
    }

    /// The trusted seeds.
    pub fn trusted(&self) -> &[Seed] {
        &self.trusted
    }

    /// Bytes a save of the current trusted seeds would write.
    #[cfg(test)]
    pub(crate) fn trusted_bytes(&self) -> u64 {
        serde_json::to_vec(&SeedFile {
            version: SEED_FILE_VERSION,
            name_hash: self.name_hash.clone(),
            trusted: self.trusted.clone(),
        })
        .map(|body| body.len() as u64)
        .unwrap_or(0)
    }

    /// Test-only: keep a seed without the promotion gate, to fill the
    /// byte budget.
    #[cfg(test)]
    pub(crate) fn push_trusted_for_test(&mut self, seed: Seed) {
        self.trusted.push(seed);
    }

    /// Crops waiting (in memory) for more boards or another game.
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    /// Cap samples per visually agreeing name. A learned name is not
    /// dropped because another name was learned. [`NAME_CEILING`] only
    /// refuses a further new name.
    fn trim_trusted(&mut self) {
        self.trusted = trim_name_groups(&self.trusted);
    }

    /// How many visually distinct names are trusted at `row_h`.
    pub fn name_count(&self, row_h: u32) -> usize {
        cluster_indices(&self.trusted, row_h).len()
    }

    /// Last confident row of `session`, if that game is still open.
    pub fn last_confident_row(&self, session: &str) -> Option<usize> {
        self.last_confident.row_for(session)
    }

    /// Remember a sure row of `session`. PR 2 reads this through
    /// [`Self::last_confident_row`].
    pub fn note_confident_row(&mut self, session: &str, row: usize) {
        self.last_confident.observe(session, row);
    }

    /// Drop the last confident row: a new game or a split.
    pub fn clear_confident_row(&mut self) {
        self.last_confident.clear();
    }

    /// Start `session`. A different session is a new game, so the last
    /// confident row is cleared.
    pub fn open_confident_session(&mut self, session: &str) {
        self.last_confident.open_session(session);
    }

    fn would_exceed_name_ceiling(&self, seeds: &[Seed]) -> bool {
        let Some(first) = seeds.first() else {
            return false;
        };
        if self.trusted.iter().any(|held| seeds_agree(held, first)) {
            return false;
        }
        if self.name_count(first.row_h) >= NAME_CEILING {
            return true;
        }
        !self.has_scale(first.row_h) && self.scale_count() >= SCALE_CEILING
    }

    fn would_exceed_byte_budget(&self, seeds: &[Seed]) -> bool {
        let mut trusted = self.trusted.clone();
        trusted.extend(seeds.iter().cloned());
        trusted = trim_name_groups(&trusted);
        serde_json::to_vec(&SeedFile {
            version: SEED_FILE_VERSION,
            name_hash: self.name_hash.clone(),
            trusted,
        })
        .map(|body| body.len() as u64 > MAX_SEED_FILE)
        .unwrap_or(true)
    }

    fn has_scale(&self, row_h: u32) -> bool {
        self.trusted.iter().any(|seed| seed.same_scale(row_h))
    }

    fn scale_count(&self) -> usize {
        let mut scales: Vec<u32> = Vec::new();
        for seed in &self.trusted {
            if !scales.iter().any(|&h| seed.same_scale(h)) {
                scales.push(seed.row_h);
            }
        }
        scales.len()
    }

    fn sole_group_at(&self, row_h: u32) -> Option<usize> {
        let groups = cluster_indices(&self.trusted, row_h);
        (groups.len() == 1).then_some(0)
    }

    fn drop_group(&mut self, row_h: u32, group: usize) -> usize {
        let groups = cluster_indices(&self.trusted, row_h);
        let Some(members) = groups.get(group) else {
            return 0;
        };
        let drop: Vec<Seed> = members.iter().map(|&i| self.trusted[i].clone()).collect();
        let before = self.trusted.len();
        self.trusted
            .retain(|seed| !drop.iter().any(|gone| gone == seed));
        before - self.trusted.len()
    }

    /// Take a crop from a board that passed [`seed_gate`], seen in `game`.
    ///
    /// A crop a trusted seed already matches changes nothing. Any other is
    /// kept in memory, and once the kept crops that match it are enough
    /// ([`SEED_BOARDS`] crops of highlighted rows from [`SEED_GAMES`] games,
    /// or [`HERO_SEED_BOARDS`] crops from [`HERO_SEED_GAMES`] games on
    /// [`HERO_SEED_HEROES`] career heroes; games as [`GameTag`] counts them),
    /// that group is trusted and the trusted seeds are written. A waiting
    /// crop is never written.
    pub fn offer(&mut self, mut candidate: Candidate, game: &GameTag) -> Offer {
        if self
            .trusted
            .iter()
            .any(|seed| seed_on(seed, &candidate) >= AGREE)
        {
            return Offer::Known;
        }
        candidate.game = Some(game.clone());
        let mut group: Vec<usize> = (0..self.pending.len())
            .filter(|&i| agree(&self.pending[i], &candidate))
            .collect();
        self.pending.push(candidate);
        group.push(self.pending.len() - 1);
        let members: Vec<&Candidate> = group.iter().map(|&i| &self.pending[i]).collect();
        if group_trusted(&members) {
            // The newest crops of the group become seeds; the whole group
            // leaves the waiting list.
            let first = group.len().saturating_sub(PROMOTE);
            let seeds: Vec<Seed> = group[first..]
                .iter()
                .map(|&i| self.pending[i].seed.clone())
                .collect();
            if self.would_exceed_name_ceiling(&seeds) || self.would_exceed_byte_budget(&seeds) {
                // Keep the waiting crops: a ceiling or a full byte budget
                // refuses a new name or scale, and never evicts a learned one.
                return Offer::Pending;
            }
            let mut index = 0;
            self.pending.retain(|_| {
                index += 1;
                !group.contains(&(index - 1))
            });
            self.trusted.extend(seeds);
            self.trim_trusted();
            self.unseeded_games.clear();
            self.save();
            return Offer::Promoted;
        }
        if self.pending.len() > PENDING_MAX {
            let extra = self.pending.len() - PENDING_MAX;
            self.pending.drain(..extra);
        }
        Offer::Pending
    }

    /// Take one accepted board's [`Verdict`], seen in the session `session`.
    ///
    /// * A trusted seed must not be able to hide the member's real row for
    ///   good. When the seeds of one row pitch name another row than the
    ///   one the career hero is read on ([`Verdict::Disagree`])
    ///   [`DISAGREE_DROPS`] boards in a row, with no board in between on
    ///   which a seed was confirmed ([`Verdict::Agree`]), those seeds are
    ///   dropped. The member's name is then learned again.
    /// * While no seed is trusted, the sessions are counted, and the
    ///   [`UNSEEDED_NOTICE_GAMES`]th is reported once.
    pub fn note(&mut self, verdict: Verdict, session: &str) -> Noted {
        self.note_group(verdict, session, None)
    }

    /// [`Self::note`] with the name group the seeds matched, so a
    /// disagreement drops only that name.
    pub fn note_group(&mut self, verdict: Verdict, session: &str, group: Option<usize>) -> Noted {
        let mut noted = Noted::default();
        match verdict {
            Verdict::Silent => {}
            Verdict::Agree(row_h) | Verdict::AgreeName { row_h, .. } => {
                let group = match verdict {
                    Verdict::AgreeName { group, .. } => Some(group as usize),
                    _ => group,
                };
                if let Some(group) = group {
                    self.strikes
                        .retain(|(h, g, _)| h.abs_diff(row_h) > SCALE_TOL || *g != group);
                } else {
                    self.strikes
                        .retain(|(h, _, _)| h.abs_diff(row_h) > SCALE_TOL);
                }
            }
            Verdict::Disagree(row_h) | Verdict::DisagreeName { row_h, .. } => {
                let group = match verdict {
                    Verdict::DisagreeName { group, .. } => group as usize,
                    _ => group.unwrap_or_else(|| self.sole_group_at(row_h).unwrap_or(0)),
                };
                let at = match self
                    .strikes
                    .iter()
                    .position(|(h, g, _)| h.abs_diff(row_h) <= SCALE_TOL && *g == group)
                {
                    Some(at) => at,
                    None => {
                        self.strikes.push((row_h, group, 0));
                        self.strikes.len() - 1
                    }
                };
                self.strikes[at].2 += 1;
                if self.strikes[at].2 >= DISAGREE_DROPS {
                    self.strikes.remove(at);
                    noted.dropped = self.drop_group(row_h, group);
                    if noted.dropped > 0 {
                        self.save();
                    }
                }
            }
        }
        if self.trusted.is_empty() {
            if !self.unseeded_games.iter().any(|s| s == session)
                && self.unseeded_games.len() < UNSEEDED_NOTICE_GAMES
            {
                self.unseeded_games.push(session.to_string());
            }
            if self.unseeded_games.len() >= UNSEEDED_NOTICE_GAMES && !self.noticed {
                self.noticed = true;
                noted.unseeded_notice = true;
            }
        }
        noted
    }

    /// Write the trusted seeds, and only those: a 0600 temp file in the 0700
    /// folder, then a rename. With no trusted seed the file is removed
    /// instead. A failure keeps the seeds in memory and logs no path and no
    /// content.
    fn save(&self) {
        if self.persist_blocked {
            return;
        }
        let Some(dir) = &self.dir else {
            return;
        };
        if self.trusted.is_empty() {
            let file = dir.join(SEED_FILE);
            if std::fs::symlink_metadata(&file).is_ok_and(|m| m.len() > MAX_SEED_FILE) {
                return;
            }
            let _ = std::fs::remove_file(dir.join(SEED_TMP));
            let _ = std::fs::remove_file(&file);
            return;
        }
        if std::fs::symlink_metadata(dir.join(SEED_FILE)).is_ok_and(|m| m.len() > MAX_SEED_FILE) {
            return;
        }
        let written = (|| -> std::io::Result<()> {
            let private = dir
                .parent()
                .ok_or_else(|| std::io::Error::other("no parent"))?;
            if !private_dir(private) || !private_dir(dir) {
                return Err(std::io::Error::other("not a plain folder"));
            }
            let body = serde_json::to_vec(&SeedFile {
                version: SEED_FILE_VERSION,
                name_hash: self.name_hash.clone(),
                trusted: self.trusted.clone(),
            })
            .map_err(std::io::Error::other)?;
            if body.len() as u64 > MAX_SEED_FILE {
                return Err(std::io::Error::other("seed file over the read limit"));
            }
            let tmp = dir.join(SEED_TMP);
            let _ = std::fs::remove_file(&tmp);
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            {
                use std::io::Write as _;
                let mut file = options.open(&tmp)?;
                file.write_all(&body)?;
                file.sync_all()?;
            }
            crate::fs_mode::tighten_private_file(&tmp);
            std::fs::rename(&tmp, dir.join(SEED_FILE))
        })();
        if let Err(error) = written {
            tracing::warn!(kind = ?error.kind(), "own-row seeds not saved");
        }
    }
}

/// Two trusted crops show one name: each matches the other at [`AGREE`].
fn seeds_agree(a: &Seed, b: &Seed) -> bool {
    seed_zncc(a, b) >= AGREE && seed_zncc(b, a) >= AGREE
}

/// Best ZNCC of `seed` slid over `on`'s crop. Same-scale only.
fn seed_zncc(seed: &Seed, on: &Seed) -> f32 {
    if !seed.same_scale(on.row_h) {
        return -1.0;
    }
    let (sw, sh) = (seed.w as usize, seed.h as usize);
    let (ow, oh) = (on.w as usize, on.h as usize);
    if sw == 0
        || sh == 0
        || ow == 0
        || oh == 0
        || seed.px.len() != sw * sh
        || on.px.len() != ow * oh
    {
        return -1.0;
    }
    if sw == ow && sh == oh {
        return zncc(seed.px.iter().copied(), on.px.iter().copied()) as f32;
    }
    // Different names often differ in width. Only slide when the crops
    // are close in size, as two cuts of one name are.
    if sw.abs_diff(ow) > 4 || sh.abs_diff(oh) > 2 || sw > ow || sh > oh {
        return -1.0;
    }
    let mut best = -1.0f32;
    for dy in 0..=oh - sh {
        for dx in 0..=ow - sw {
            let mut other = Vec::with_capacity(sw * sh);
            for y in 0..sh {
                let at = (dy + y) * ow + dx;
                other.extend_from_slice(&on.px[at..at + sw]);
            }
            let score = zncc(seed.px.iter().copied(), other.iter().copied()) as f32;
            if score > best {
                best = score;
            }
        }
    }
    best
}

/// Cluster indices of trusted seeds at `row_h` by visual agreement.
pub(super) fn cluster_indices(seeds: &[Seed], row_h: u32) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (i, seed) in seeds.iter().enumerate() {
        if !seed.same_scale(row_h) {
            continue;
        }
        if let Some(group) = groups
            .iter_mut()
            .find(|g| g.iter().any(|&j| seeds_agree(&seeds[j], seed)))
        {
            group.push(i);
        } else {
            groups.push(vec![i]);
        }
    }
    groups
}

/// Newest sample of each name, so a board is not scored against every crop.
pub(super) fn match_seeds(seeds: &[Seed], row_h: u32) -> Vec<Seed> {
    cluster_indices(seeds, row_h)
        .into_iter()
        .filter_map(|group| group.last().map(|&i| seeds[i].clone()))
        .collect()
}

/// Which name group a seed match on this board belongs to.
pub(super) fn match_group(
    seeds: &[Seed],
    row_h: u32,
    scores_best_seed: Option<&Seed>,
) -> Option<usize> {
    let seed = scores_best_seed?;
    let groups = cluster_indices(seeds, row_h);
    groups.iter().position(|g| {
        g.iter()
            .any(|&i| seeds_agree(&seeds[i], seed) || seeds[i] == *seed)
    })
}

/// Cap each name at [`SEEDS_PER_NAME`] samples, newest kept. Names stay.
fn trim_name_groups(seeds: &[Seed]) -> Vec<Seed> {
    let mut keep = vec![true; seeds.len()];
    let scales: Vec<u32> = seeds.iter().map(|s| s.row_h).collect();
    for row_h in scales {
        for group in cluster_indices(seeds, row_h) {
            if group.len() <= SEEDS_PER_NAME {
                continue;
            }
            let extra = group.len() - SEEDS_PER_NAME;
            for &i in group.iter().take(extra) {
                keep[i] = false;
            }
        }
    }
    seeds
        .iter()
        .enumerate()
        .filter(|(i, _)| keep[*i])
        .map(|(_, s)| s.clone())
        .collect()
}
