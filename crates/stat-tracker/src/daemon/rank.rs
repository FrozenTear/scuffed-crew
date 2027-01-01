//! The wiring for Scuffed Vision's rank update reader (`rank-v1`,
//! [`stat_tracker::shadow::rank`]): which post-game frames it reads, how the
//! reads of one rank screen are combined, and what the game record gets.
//!
//! Off by default: [`RankFeed::for_config`] is `None` unless config
//! `rank_reader` is on (or [`stat_tracker::shadow::rank::ENV`] overrides it
//! to on) and the pack loads. With no feed nothing here runs: no rank
//! screen is read, saved or uploaded, and no game changes. The app shows
//! [`stat_tracker::shadow::rank::pack_warning`] for a pack that is missing
//! or does not load.
//!
//! With it on, every poll frame the end detector reads as the rank screen
//! (its result word, `OutcomeSource::RankScreen`) is read once, inside the
//! tick's analysis, by [`stat_tracker::shadow::rank::game::read_for_game`]:
//! 16:9 frames at 1080p or 1440p, never the placement screen. Ultrawide,
//! 16:10, 4K and other sizes give no rank, with one warning per run. The
//! reads are held for the open game while the screen lasts
//! ([`RankFeed::observe`]). One
//! analyzed tick that misses the screen does not end it: it is held as a
//! break between reads. A tick whose rank-screen word crop the stability
//! gate held back on a first sighting (the history was dropped: by a focus
//! pause, so the first tick after an alt-tab, or by a tick whose analysis
//! failed) is not a miss by itself: a crop that only moved still is. While
//! a screen is held, rank-v1 reads that frame, and only a frame it does not
//! read counts as a miss ([`read_rank_screen`]). Such a frame never starts
//! a screen, not even when the tick ends a held screen because the open
//! game changed ([`RankFeed::observe_tick`]). Focus-paused ticks read nothing
//! and reach none of this. The screen is gone after [`RANK_SETTLE_MISSES`]
//! analyzed ticks in a row miss it and [`RANK_SETTLE_GAP`] has passed since
//! its newest read (the ticks alone would mean a shorter wait when the poll
//! is faster, [`super::rank_fast`]), when another game's screen starts or
//! the open game changes or closes, when the game process stops
//! ([`close`]), or when the tracker shuts down ([`finish_on_shutdown`]).
//! Then [`settle_held`] keeps each field when the newest read that has it
//! agrees with the read right before it ([`settle`]), so a value caught
//! while it still counts up, or one the screen has since replaced, is not
//! kept. When no such pair exists, a field still comes from a lone read
//! whose poll tick came at least [`RANK_LONE_READ_MIN_AGE`] after the
//! tick of the screen's first read (the first frame rank-v1 read, so one
//! that showed its "RANK PROGRESS:" label), at a confidence of at least
//! [`RANK_LONE_READ_MIN_CONFIDENCE`], when no other read of the screen
//! has a different value for it: every read since the screen came up
//! counts (`Held::screen`), not only the newest [`RANK_HELD_READS`]
//! ticks the pair rule sees. The first read on or after a held-back tick (a
//! focus pause or a failed analysis) restarts that clock, since the frames that
//! set the bound were all taken with the game in focus, and every read
//! from before the pause then has age zero. So a screen read only once, or
//! only once since a pause, gets nothing from a lone read (the pair rule
//! can still keep a pair that spans the pause). Of alt-tabs, only one the
//! focus gate sees restarts it: an alt-tab the gate does not see (GNOME Wayland,
//! or the gate off) drops no history, so its time away counts. The lone
//! read is only the fallback inside that settle: it never makes the screen
//! settle sooner, so the misses and the gap above still decide when. Its
//! clock is the monotonic clock, not the wall clock the gap rule uses, so
//! a wall clock that steps (an NTP step) or a suspend with the screen held
//! does not count toward the age. A fallback frame the poll skips while another window has
//! focus (`daemon::focus::skip_fallback`) is a focus pause like any other.
//! The result is stored on that game once
//! (`LocalStore::attach_rank_update`), which queues it for upload when the
//! upload changes. The mode banner word goes on to the queue title wiring
//! as the pending next mode hint
//! ([`super::pregame_dump::PregameDump::set_next_mode_hint`]).
//!
//! Nothing here can stop, fail or drop a game, or change any other field:
//! a reader that panics or reads nothing is no rank, a store error is
//! tried again on later ticks, on at most [`RANK_STORE_TRIES`] ticks in
//! all, and then dropped with a log line, and the stats sync runs on its
//! own task as before.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use image::RgbImage;
use stat_tracker::detect::match_end::OutcomeSource;
use stat_tracker::model::{RankNumber, RankTags, RankText, RankUpdate};
use stat_tracker::shadow::rank::RankSetting;
use stat_tracker::shadow::rank::game::{load_for_game, reads_frame_size};

use super::pregame_dump::PregameDump;

/// One frame read, as the reader does it. A function so a test can inject
/// reads.
pub(crate) type RankReadFn = Arc<dyn Fn(&RgbImage) -> Option<RankUpdate> + Send + Sync>;

/// The most ticks held for one rank screen for the pair rule (the newest
/// are kept). The lone read's check that no other read disagrees sees
/// every read of the screen, not only these (`Held::screen`).
pub(crate) const RANK_HELD_READS: usize = 16;

/// How many analyzed ticks in a row must miss the rank screen before its
/// held reads settle. One miss (a misread word, a header change during a
/// rank-up) is a break between reads, not the end of the screen.
pub(crate) const RANK_SETTLE_MISSES: u8 = 2;

/// How long after the newest read of a rank screen the misses may settle
/// its held reads: the wall time the miss count alone meant at the regular
/// 1.5 s poll, where the second miss comes 3 s after the last read, less a
/// margin for the jitter of tick times. A faster poll (the post-accolade
/// window, [`super::rank_fast`]) gets its second miss after 1 s, which would
/// settle the reads from before a dark or misread gap of 0.5 to 2 s inside
/// one screen, and the store keeps the first rank of a game, so the reads
/// after the gap would be refused. Both must hold: at a poll of 1.25 s or
/// slower the count is mostly the later one, so the screen settles on the
/// same tick as before. The clock is read after the tick's read and frame
/// saves, so a long tick can still settle one regular tick later.
pub(crate) const RANK_SETTLE_GAP: Duration = Duration::from_millis(2_500);

/// A field no pair of reads agrees on may come from a lone read whose
/// poll tick came at least this long after the tick of the screen's first
/// read ([`settle_held`]), on the monotonic time each tick passes to
/// [`RankFeed::observe`]. That time is taken after the tick's analysis,
/// so it can trail the frame's grab by that analysis time; both reads
/// trail by about the same, and the margin below covers far more than
/// that. The values on the rank screen count up after it appears, so
/// an early read can be caught mid-animation. Measured on 54
/// local games with 2 or more captured rank screen frames (1440p, 389
/// frames, 1 to 6 s apart): counted from the first frame with the "RANK
/// PROGRESS:" label, which always read at least one field, the latest
/// read that still differed from the screen's final value came at 3 s (a
/// rank down where the bar wraps), and the frame after it read the final
/// values. Counted from the first captured rank screen frame, which in 29
/// games did not show the label yet, it came at 6 s. 12 s is kept with a
/// wide margin. The capture frames are 1 to 6 s apart, so the true end of
/// the count up is only known to within that step. All of those frames
/// were taken with the game in focus: no frame shows whether the count up
/// runs while Overwatch is in the background, so the first read after a
/// pause the focus gate sees (or a failed analysis) starts the clock again
/// ([`RankFeed::observe_tick`]); an alt-tab the gate does not see still
/// counts toward the bound.
pub(crate) const RANK_LONE_READ_MIN_AGE: Duration = Duration::from_secs(12);

/// The lowest confidence a field from a lone read may have to be kept
/// ([`settle_held`]). On the labelled 1440p rank screens a single read was
/// never wrong on any field at any confidence, and count up reads were
/// wrong at confidences up to 1.0, so the age gate does the real work.
/// 0.7 keeps most good digit reads (the lowest correct one was 0.64) and
/// leaves out the Open role, which is fixed at 0.5
/// ([`stat_tracker::shadow::rank::OPEN_CONFIDENCE`]) and only means no role
/// icon was seen, which a frame mid-transition can also give. A floor
/// chosen by judgement, not measured against wrong reads.
pub(crate) const RANK_LONE_READ_MIN_CONFIDENCE: f32 = 0.7;

/// On how many ticks in all a settled update the store refused is tried:
/// the tick it settled on and the ticks after it.
pub(crate) const RANK_STORE_TRIES: u8 = 3;

/// A caught reader panic is logged once per run, not once per frame.
static PANIC_LOGGED: AtomicBool = AtomicBool::new(false);

type StoreResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// What the wiring needs from the store ([`crate::storage::LocalStore`]); a
/// trait so a test can make the write fail.
pub(crate) trait RankStore {
    async fn attach_rank_update(&self, session_id: &str, rank: &RankUpdate) -> StoreResult<bool>;
}

impl RankStore for crate::storage::LocalStore {
    async fn attach_rank_update(&self, session_id: &str, rank: &RankUpdate) -> StoreResult<bool> {
        crate::storage::LocalStore::attach_rank_update(self, session_id, rank).await
    }
}

/// The reads of the rank screen on screen now.
struct Held {
    session: String,
    /// The monotonic time of the screen's first read, or of the first read
    /// after the newest pause: the lone-read clock starts here
    /// ([`settle_held`]). `None` until rank-v1 reads a
    /// frame. A frame the end detector took for the rank screen that
    /// rank-v1 did not read (a false fire on another screen, a fade-in, a
    /// frame size it does not take) never starts it. The first read after
    /// a pause starts it again ([`Self::paused`]).
    first_read: Option<Instant>,
    /// A held-back tick came since the newest read: the stability history
    /// was dropped, by a focus pause (an alt-tab the focus gate sees) or a
    /// failed analysis. No data shows whether the count up runs while
    /// Overwatch is in the background, so the next read restarts the clock
    /// at its own tick's time: the time away does not count, and every read
    /// from before the pause then has age zero. An alt-tab the gate does
    /// not see (GNOME Wayland, or the gate off) drops no history, so it
    /// sets nothing here and its time away counts.
    paused: bool,
    /// When the newest read was taken.
    at: DateTime<Utc>,
    /// One per rank screen tick, oldest first, each with the monotonic time
    /// of its tick (the `mono` of [`RankFeed::observe`]); `None` for a frame
    /// read as the rank screen that gave no read, and for a break (a tick
    /// that missed the screen between two that showed it).
    reads: VecDeque<(Option<RankUpdate>, Instant)>,
    /// Every value each field was read as on this screen, from all its
    /// reads, also those [`RANK_HELD_READS`] pushed out of `reads`: the
    /// lone read's check that no other read disagrees ([`settle_held`]).
    screen: ScreenReads,
    /// Analyzed ticks in a row that missed the screen since the newest read.
    missed: u8,
}

impl Held {
    /// The screen has been gone for [`RANK_SETTLE_MISSES`] ticks and
    /// [`RANK_SETTLE_GAP`]. A clock that went back settles by the count
    /// alone, as before the gap existed.
    fn gone(&self, now: DateTime<Utc>) -> bool {
        if self.missed < RANK_SETTLE_MISSES {
            return false;
        }
        match now.signed_duration_since(self.at).to_std() {
            Ok(quiet) => quiet >= RANK_SETTLE_GAP,
            Err(_) => true,
        }
    }

    fn push(&mut self, read: Option<RankUpdate>, mono: Instant) {
        if let Some(r) = &read {
            self.screen.add(r);
        }
        while self.reads.len() >= RANK_HELD_READS {
            self.reads.pop_front();
        }
        self.reads.push_back((read, mono));
    }
}

/// A settled rank update for its game.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Settled {
    pub(crate) session: String,
    pub(crate) rank: RankUpdate,
    /// When the rank screen was last read.
    pub(crate) at: DateTime<Utc>,
}

/// Why a frame size gives no rank, or `None` when rank-v1 wiring reads it.
/// Ultrawide and 16:10 get their own line: the rank UI on those aspects is
/// not verified, so the reader does not crop a guessed 16:9 playfield.
pub(crate) fn unsupported_size_warning(width: u32, height: u32) -> Option<&'static str> {
    if reads_frame_size(width, height) {
        return None;
    }
    if height == 0 {
        return Some(
            "rank update: this frame size gives no rank. Rank-v1 reads 16:9 frames at 1080p or 1440p (logged once per run)",
        );
    }
    let aspect = width as f32 / height as f32;
    let aspect_delta = (aspect - 16.0 / 9.0).abs();
    let near_known_height = (height as i32 - 1080).unsigned_abs() * 50 <= 1080
        || (height as i32 - 1440).unsigned_abs() * 50 <= 1440;
    // A 16:9 client a few rows short stays near 16:9. Ultrawide does not.
    if aspect_delta > 0.02 && aspect_delta <= 0.05 && near_known_height {
        Some(
            "rank update: this frame is a non-16:9 client size near 1080p or 1440p, so the rank screen is not read (logged once per run)",
        )
    } else if (aspect - 16.0 / 9.0).abs() > 0.02 {
        Some(
            "rank update: this frame is not 16:9, so the rank screen is not read. Ultrawide and 16:10 stay unread until the rank UI layout on those screens is verified (logged once per run)",
        )
    } else {
        Some(
            "rank update: rank-v1 reads 16:9 frames at 1080p or 1440p only, this frame size gives no rank (logged once per run)",
        )
    }
}

/// The pack in `data_dir` as the feed's read function: 16:9 frames at
/// 1080p or 1440p, with one warning per run for another size.
pub(crate) fn load_read(
    data_dir: &Path,
) -> Result<RankReadFn, stat_tracker::shadow::rank::TemplateError> {
    // One flag for every pack loaded this run, so a newer pack does not
    // log the size again.
    static SIZE_LOGGED: AtomicBool = AtomicBool::new(false);
    let read = load_for_game(data_dir)?;
    Ok(Arc::new(move |img| {
        let (width, height) = img.dimensions();
        if let Some(msg) = unsupported_size_warning(width, height)
            && !SIZE_LOGGED.swap(true, Ordering::Relaxed)
        {
            tracing::warn!(target: "scuffed_stat_tracker", width, height, "{}", msg);
        }
        read(img)
    }))
}

pub(crate) struct RankFeed {
    read: RankReadFn,
    held: Option<Held>,
    /// A settled update the store did not take, and the tries left.
    pub(crate) unsaved: Option<(Settled, u8)>,
    /// Updates the store has taken since the feed was made.
    stored: u32,
    /// The last update the store had no use for, and its game.
    refused: Option<(String, RankUpdate)>,
}

impl RankFeed {
    /// The live feed: `None`, nothing read, unless config `rank_reader` or
    /// the env override ([`RankSetting::for_config`]) is on and the pack
    /// loads. A config change applies after a restart; a newer pack the
    /// keeper installs is taken between games ([`super::pack_reload`]).
    pub(crate) fn for_config(rank_reader: bool, data_dir: &Path) -> Option<Self> {
        let env = RankSetting::env_override();
        let setting = RankSetting::for_config(rank_reader, env);
        if !setting.is_on() {
            tracing::info!(target: "scuffed_stat_tracker", config = rank_reader, env = ?env, "rank update: reader off");
        }
        Self::for_setting(setting, data_dir)
    }

    pub(crate) fn for_setting(setting: RankSetting, data_dir: &Path) -> Option<Self> {
        if !setting.is_on() {
            return None;
        }
        match load_read(data_dir) {
            Ok(read) => {
                tracing::info!(target: "scuffed_stat_tracker", "rank update: reader on");
                Some(Self::with_read(read))
            }
            Err(e) => {
                tracing::warn!(target: "scuffed_stat_tracker", "rank update reader on but not loaded, games record without a rank: {e}");
                None
            }
        }
    }

    /// Take a newer pack's read function: the held screen, the unsaved
    /// update and the stored count stay ([`super::pack_reload`]).
    pub(crate) fn set_read(&mut self, read: RankReadFn) {
        self.read = read;
    }

    pub(crate) fn with_read(read: RankReadFn) -> Self {
        Self {
            read,
            held: None,
            unsaved: None,
            stored: 0,
            refused: None,
        }
    }

    /// The update the store did not put on its game: the game has no stored
    /// row yet, or has a rank already ([`crate::keep_unstored_rank`]).
    pub(crate) fn take_refused(&mut self) -> Option<(String, RankUpdate)> {
        self.refused.take()
    }

    /// How many rank updates the store has taken so far: a change between
    /// two ticks is a rank stored on one of them.
    pub(crate) fn stored_count(&self) -> u32 {
        self.stored
    }

    /// The read function, for the poll's analysis thread.
    pub(crate) fn reader(&self) -> RankReadFn {
        Arc::clone(&self.read)
    }

    /// A rank screen's reads are held, not settled yet: a tick whose word
    /// crop the stability gate held back is read by rank-v1 itself
    /// ([`read_rank_screen`]).
    pub(crate) fn holds_screen(&self) -> bool {
        self.held.is_some()
    }

    /// One analyzed poll tick. `seen` is the tick's rank screen read
    /// ([`read_rank_screen`]): `None` when the frame was not the rank
    /// screen, `Some(None)` for a rank screen frame rank-v1 did not read,
    /// `Some(Some(read))` for a read. `game` is the game the rank screen
    /// belongs to (the open game, when it was active recently). A read is
    /// held for `game`. A tick that misses the screen is a break between
    /// reads; the held reads settle ([`settle_held`]) after
    /// [`RANK_SETTLE_MISSES`] such ticks in a row that span
    /// [`RANK_SETTLE_GAP`] since the newest read, or at once when `game` is
    /// `None` or another game. The result is returned when it holds any
    /// field. `now` is the tick's poll time: the gap rule
    /// ([`RANK_SETTLE_GAP`]) counts from it, and a settled update carries
    /// the newest read's. `mono` is the tick's time on the monotonic
    /// clock: the lone-read age ([`settle_held`]) counts from it, so a
    /// wall clock step or a suspend is no age.
    pub(crate) fn observe(
        &mut self,
        seen: Option<Option<RankUpdate>>,
        game: Option<&str>,
        now: DateTime<Utc>,
        mono: Instant,
    ) -> Option<Settled> {
        let Some(game) = game else {
            return self.finish();
        };
        let done = match &self.held {
            Some(h) if h.session != game => self.finish(),
            _ => None,
        };
        let Some(read) = seen else {
            if let Some(h) = self.held.as_mut() {
                h.missed = h.missed.saturating_add(1);
                if h.gone(now) {
                    return self.finish();
                }
            }
            return done;
        };
        let held = self.held.get_or_insert_with(|| Held {
            session: game.to_string(),
            first_read: None,
            paused: false,
            at: now,
            reads: VecDeque::new(),
            screen: ScreenReads::default(),
            missed: 0,
        });
        if held.missed > 0 {
            // the screen came back after a missed tick: a break, so the
            // reads on either side of it never count as a pair
            held.push(None, mono);
            held.missed = 0;
        }
        if read.is_some() {
            if std::mem::take(&mut held.paused) {
                held.first_read = Some(mono);
            } else {
                held.first_read.get_or_insert(mono);
            }
        }
        held.push(read, mono);
        held.at = now;
        done
    }

    /// [`Self::observe`] for one tick of the poll loop, with the tick's
    /// held-back flag ([`rank_held_back`]). A held-back frame is read only
    /// because a screen was held before the tick, and the end detector never
    /// classified it. So when that screen is for another game than `game`
    /// (or `game` is `None`), the tick finishes it, and the frame starts no
    /// screen for the new game: it counts as no read. A held-back tick on
    /// the held screen's own game marks a pause: the first read on or after
    /// it restarts the lone-read clock ([`Held::paused`]). A fallback frame
    /// the poll skipped while another window had focus
    /// (`daemon::focus::skip_fallback`) is such a pause too: its
    /// `daemon::focus::poll_pause` drops the stability history, so the next
    /// analyzed tick on the held screen is held back here.
    pub(crate) fn observe_tick(
        &mut self,
        seen: Option<Option<RankUpdate>>,
        held_back: bool,
        game: Option<&str>,
        now: DateTime<Utc>,
        mono: Instant,
    ) -> Option<Settled> {
        let other_game = self
            .held
            .as_ref()
            .is_some_and(|h| game != Some(h.session.as_str()));
        let seen = if held_back && other_game { None } else { seen };
        if held_back && let Some(h) = self.held.as_mut().filter(|_| !other_game) {
            h.paused = true;
        }
        self.observe(seen, game, now, mono)
    }

    /// Settle the held reads now, whatever the misses: the game process
    /// stopped.
    pub(crate) fn close(&mut self) -> Option<Settled> {
        self.finish()
    }

    /// Settle the held reads, if any.
    fn finish(&mut self) -> Option<Settled> {
        let held = self.held.take()?;
        // an entry before the clock's start (before the screen's first read,
        // or a read from before the newest pause) is 0: no lone read
        let age = |at: Instant| {
            held.first_read
                .map_or(Duration::ZERO, |f| at.saturating_duration_since(f))
        };
        let (reads, ages): (Vec<Option<RankUpdate>>, Vec<Duration>) = held
            .reads
            .into_iter()
            .map(|(read, at)| (read, age(at)))
            .unzip();
        let (rank, lone) = settle_held(&reads, &ages, &held.screen);
        if !lone.is_empty() {
            let fields: Vec<String> = lone
                .iter()
                .map(|l| {
                    format!(
                        "{} ({:.1} s after the lone-read clock started, confidence {:.3})",
                        l.field,
                        l.age.as_secs_f32(),
                        l.confidence
                    )
                })
                .collect();
            tracing::info!(target: "scuffed_stat_tracker", session = %held.session, entries = reads.len(), fields = %fields.join(", "), "rank update: kept fields from one late confident read that no other read disagrees with (no pair of reads agreed on them)");
        }
        if rank.is_empty() {
            let read = reads.iter().filter(|r| r.is_some()).count();
            if read == 0 {
                tracing::info!(target: "scuffed_stat_tracker", session = %held.session, entries = reads.len(), "rank update: the reader read none of the rank screen frames (a frame size other than 16:9 at 1080p or 1440p, not a rank update screen, or unreadable), no rank for the game");
            } else {
                tracing::info!(target: "scuffed_stat_tracker", session = %held.session, entries = reads.len(), read, lone_read = "none qualified", "rank update: no field read the same on its newest two reads in a row, no rank for the game");
            }
            return None;
        }
        Some(Settled {
            session: held.session,
            rank,
            at: held.at,
        })
    }
}

impl Drop for RankFeed {
    /// The feed goes away: held reads and an unsaved update still here are
    /// dropped, and the log says so. A clean shutdown settles and stores
    /// the held reads first ([`finish_on_shutdown`]), so this is a feed
    /// dropped without it, or an update the store refused even then.
    fn drop(&mut self) {
        if let Some(h) = &self.held {
            tracing::info!(target: "scuffed_stat_tracker", session = %h.session, entries = h.reads.len(), "rank update: shutting down with a rank screen held, dropped");
        }
        if let Some((s, _)) = &self.unsaved {
            tracing::info!(target: "scuffed_stat_tracker", session = %s.session, "rank update: shutting down with an update the store has not taken, dropped");
        }
    }
}

/// The held-back gate, the `held_back` flag of [`read_rank_screen`]: true
/// only when a rank screen is held (`holds_screen`, taken before this
/// tick's outcome detector runs) and the stability gate held this tick's
/// rank-screen word crop back on a first sighting (`first_seen`, asked
/// after it). Either alone is false: with no screen held before the tick a
/// held-back frame is not read, and a held screen with a crop the gate
/// looked at reads only what the end detector classified. A held-back frame
/// read while the held screen is another game's starts nothing: the tick
/// finishes that screen ([`RankFeed::observe_tick`]).
pub(crate) fn rank_held_back(holds_screen: bool, first_seen: bool) -> bool {
    holds_screen && first_seen
}

/// The rank screen read of one poll frame: `None` when the reader is off
/// (`read` is `None`) or the end detector did not read the frame as the
/// rank screen; else the frame's read, where a reader that panics or reads
/// nothing is `Some(None)`. A caught panic is logged once per run.
///
/// `held_back` is true when the stability gate held this tick's rank-screen
/// word crop back on a first sighting (no history) while a screen is held
/// ([`RankFeed::holds_screen`], the gate is [`rank_held_back`]). The
/// detector then never looked at the word, so the frame is no miss by
/// itself: rank-v1, whose own gate needs the RANK PROGRESS label, reads it.
/// A read is `Some(read)`; a frame it does not read is `None`, a miss. Any
/// tick after the stability history was dropped can be such a tick: the
/// first one after a focus pause, or the one after a tick whose analysis
/// failed (its join error leaves a fresh history).
pub(crate) fn read_rank_screen(
    read: Option<&RankReadFn>,
    source: Option<OutcomeSource>,
    held_back: bool,
    img: &RgbImage,
) -> Option<Option<RankUpdate>> {
    let classified = source == Some(OutcomeSource::RankScreen);
    let read = read.filter(|_| classified || held_back)?;
    let read = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read(img))) {
        Ok(r) => r,
        Err(payload) => {
            if !PANIC_LOGGED.swap(true, Ordering::Relaxed) {
                let why = payload
                    .downcast_ref::<&str>()
                    .map(|s| s.to_string())
                    .or_else(|| payload.downcast_ref::<String>().cloned())
                    .unwrap_or_default();
                tracing::warn!(target: "scuffed_stat_tracker", panic = %why, "rank update: the reader panicked on a frame, read as no read (logged once per run)");
            }
            None
        }
    };
    if !classified {
        tracing::info!(target: "scuffed_stat_tracker", read = read.is_some(), "rank update: read a frame whose rank word was held back on a first sighting (the stability history was reset, as by a focus pause or a failed analysis)");
    }
    if classified {
        Some(read)
    } else {
        read.map(Some)
    }
}

/// The held reads (oldest first) as one update. Per field: the newest read
/// that has the field is kept only when the read right before it has the
/// same value, at the lower of the two confidences; otherwise the field is
/// `None`. So a single read, a value still counting up, and a value the
/// screen has replaced on its newest read (`[A, A, B]`) keep nothing
/// here. This is the pair rule alone; the feed stores [`settle_held`],
/// which falls back to a late confident lone read only for a field this
/// rule leaves `None`.
///
/// A read with no value for the field (a frame with no read, a read that
/// lacks the field, or a break for a missed tick) is not a value that
/// disagrees: after the newest pair it changes nothing, so a screen that
/// fades to nothing keeps its last agreed pair (`[A, A, no read]` keeps
/// `A`). Before the newest read that has the field it breaks the pair
/// (`[A, no read, A]` keeps nothing). Each field settles on its own, so a
/// field that stops reading while others go on keeps its older pair and
/// the record can mix moments the screen never showed together.
pub(crate) fn settle(reads: &[Option<RankUpdate>]) -> RankUpdate {
    RankUpdate {
        role: agreed(reads, |r| &r.role),
        role_rank: agreed(reads, |r| &r.role_rank),
        division: agreed(reads, |r| &r.division),
        progress_pct: agreed(reads, |r| &r.progress_pct),
        progress_change: agreed(reads, |r| &r.progress_change),
        change_tags: agreed(reads, |r| &r.change_tags),
        higher_than_pct: agreed(reads, |r| &r.higher_than_pct),
        hero_sr: agreed(reads, |r| &r.hero_sr),
        hero_sr_change: agreed(reads, |r| &r.hero_sr_change),
        next_mode_hint: agreed(reads, |r| &r.next_mode_hint),
    }
}

/// The held reads (oldest first) as one update, as the feed stores it.
/// `ages` are the entries' tick times after the lone-read clock started:
/// the screen's first read, or the first read after the newest pause (zero
/// for an entry before it, so for every read from before the pause).
/// Per field the pair rule ([`settle`]) goes first, unchanged. When it
/// keeps nothing, the field comes from a lone read only when all of these
/// hold:
/// - the newest read that has the field was taken at least
///   [`RANK_LONE_READ_MIN_AGE`] after the clock started (the
///   screen's first read, or the first read after the newest pause);
/// - every other read of the screen that has the field has the same
///   value (`screen`: every read since the screen came up, also those
///   pushed out of `reads`, not only the one next to it);
/// - the lowest confidence among all those reads is at least
///   [`RANK_LONE_READ_MIN_CONFIDENCE`], and that lowest confidence is the
///   one kept.
///
/// So a field read on two frames at least that far apart, with nothing
/// read in between, or read once that long after another read that lacked
/// it, is kept, while two reads that disagree, an early read alone, a
/// screen read only once, and a weak read keep nothing. Also returned: the
/// fields a lone read gave.
pub(crate) fn settle_held(
    reads: &[Option<RankUpdate>],
    ages: &[Duration],
    screen: &ScreenReads,
) -> (RankUpdate, Vec<LoneField>) {
    let pair = settle(reads);
    let mut lone = Vec::new();
    // the pair rule's field, else the lone read's (named in `lone`)
    macro_rules! or_lone {
        ($f:ident) => {
            pair.$f.or_else(|| {
                let seen = screen.agreed_on(stringify!($f), &screen.values.$f);
                let (kept, age) = lone_read(reads, ages, |r| &r.$f, seen)?;
                lone.push(LoneField {
                    field: stringify!($f),
                    age,
                    confidence: kept.confidence(),
                });
                Some(kept)
            })
        };
    }
    let rank = RankUpdate {
        role: or_lone!(role),
        role_rank: or_lone!(role_rank),
        division: or_lone!(division),
        progress_pct: or_lone!(progress_pct),
        progress_change: or_lone!(progress_change),
        change_tags: or_lone!(change_tags),
        higher_than_pct: or_lone!(higher_than_pct),
        hero_sr: or_lone!(hero_sr),
        hero_sr_change: or_lone!(hero_sr_change),
        next_mode_hint: or_lone!(next_mode_hint),
    };
    (rank, lone)
}

/// A field [`settle_held`] kept from a lone read: its name, the age of the
/// read and the confidence kept.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LoneField {
    pub(crate) field: &'static str,
    pub(crate) age: Duration,
    pub(crate) confidence: f32,
}

fn lone_read<X: Agree>(
    reads: &[Option<RankUpdate>],
    ages: &[Duration],
    get: impl Fn(&RankUpdate) -> &Option<X>,
    seen: Option<&X>,
) -> Option<(X, Duration)> {
    let field = |i: usize| reads.get(i)?.as_ref().and_then(|r| get(r).as_ref());
    let newest = (0..reads.len()).rev().find(|&i| field(i).is_some())?;
    let age = *ages.get(newest)?;
    if age < RANK_LONE_READ_MIN_AGE {
        return None;
    }
    // every read of the screen has this value (`seen` is `None` when two
    // disagree), at the lowest confidence any of them gave it
    let newest = field(newest)?;
    let seen = seen.filter(|s| s.same(newest))?;
    let kept = newest.lower(seen);
    (kept.confidence() >= RANK_LONE_READ_MIN_CONFIDENCE).then_some((kept, age))
}

/// Every value each field of one rank screen was read as, over all its
/// reads, where the feed holds only the newest [`RANK_HELD_READS`] ticks:
/// per field the value at the lowest confidence any read gave it, and the
/// fields two reads gave different values. The lone read's check that no
/// other read of the screen disagrees ([`settle_held`]).
#[derive(Debug, Default)]
pub(crate) struct ScreenReads {
    values: RankUpdate,
    split: Vec<&'static str>,
}

impl ScreenReads {
    /// The record of `reads` alone, as if they were every read of the
    /// screen.
    #[cfg(test)]
    pub(crate) fn of(reads: &[Option<RankUpdate>]) -> Self {
        let mut screen = Self::default();
        for read in reads.iter().flatten() {
            screen.add(read);
        }
        screen
    }

    fn add(&mut self, read: &RankUpdate) {
        let (values, split) = (&mut self.values, &mut self.split);
        macro_rules! add {
            ($($f:ident),*) => {
                $(fold(&mut values.$f, &read.$f, stringify!($f), split);)*
            };
        }
        add!(
            role,
            role_rank,
            division,
            progress_pct,
            progress_change,
            change_tags,
            higher_than_pct,
            hero_sr,
            hero_sr_change,
            next_mode_hint
        );
    }

    /// The field's value when every read of the screen that has it
    /// agrees, else `None`.
    fn agreed_on<'a, X>(&self, field: &str, value: &'a Option<X>) -> Option<&'a X> {
        if self.split.contains(&field) {
            None
        } else {
            value.as_ref()
        }
    }
}

/// One read's value of a field into its [`ScreenReads`] record.
fn fold<X: Agree>(
    seen: &mut Option<X>,
    read: &Option<X>,
    field: &'static str,
    split: &mut Vec<&'static str>,
) {
    let Some(read) = read else {
        return;
    };
    match seen {
        None => *seen = Some(read.clone()),
        Some(s) if s.same(read) => *s = s.lower(read),
        Some(_) if !split.contains(&field) => split.push(field),
        Some(_) => {}
    }
}

/// A rank field: whether two reads hold the same value, the field at the
/// lower of two confidences, and its confidence.
trait Agree: Clone {
    fn same(&self, other: &Self) -> bool;
    fn lower(&self, other: &Self) -> Self;
    fn confidence(&self) -> f32;
}

macro_rules! agree {
    ($t:ty) => {
        impl Agree for $t {
            fn same(&self, other: &Self) -> bool {
                self.value == other.value
            }
            fn lower(&self, other: &Self) -> Self {
                Self {
                    confidence: self.confidence.min(other.confidence),
                    ..self.clone()
                }
            }
            fn confidence(&self) -> f32 {
                self.confidence
            }
        }
    };
}

agree!(RankText);
agree!(RankNumber);
agree!(RankTags);

fn agreed<X: Agree>(
    reads: &[Option<RankUpdate>],
    get: impl Fn(&RankUpdate) -> &Option<X>,
) -> Option<X> {
    let field = |i: usize| reads.get(i)?.as_ref().and_then(|r| get(r).as_ref());
    let newest = (0..reads.len()).rev().find(|&i| field(i).is_some())?;
    let b = field(newest)?;
    let a = field(newest.checked_sub(1)?)?;
    a.same(b).then(|| b.lower(a))
}

/// The game a rank screen read now belongs to: the open game, when it was
/// active within the idle limit (the same rule as the report kit's outcome
/// crop). The rank screen follows the accolade screen, whose confirmed word
/// is activity, so this is the game that just ended.
pub(crate) fn rank_game(game: Option<&crate::ActiveGame>) -> Option<&str> {
    game.filter(|g| g.last_activity.elapsed() <= super::debug_dumps::RANK_OUTCOME_MAX_IDLE)
        .map(|g| g.session_id.as_str())
}

/// One analyzed poll tick of the wiring: hold the rank screen read or
/// settle the held ones ([`RankFeed::observe_tick`], with the tick's
/// `held_back` flag), store a settled update on its game and hand its mode
/// banner word to the queue title wiring, and try an update the store
/// refused again. `true` when an update was stored on its game (the live
/// snapshot is then out of date).
pub(crate) async fn tick(
    feed: &mut RankFeed,
    seen: Option<Option<RankUpdate>>,
    held_back: bool,
    game: Option<&str>,
    store: &impl RankStore,
    dump: Option<&mut PregameDump>,
) -> bool {
    let (now, mono) = (Utc::now(), Instant::now());
    tick_at(feed, seen, held_back, game, store, dump, now, mono).await
}

/// [`tick`] at this tick's poll time (`now`, the wall clock) and
/// monotonic time (`mono`), which a test sets.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn tick_at(
    feed: &mut RankFeed,
    seen: Option<Option<RankUpdate>>,
    held_back: bool,
    game: Option<&str>,
    store: &impl RankStore,
    dump: Option<&mut PregameDump>,
    now: DateTime<Utc>,
    mono: Instant,
) -> bool {
    let settled = feed.observe_tick(seen, held_back, game, now, mono);
    apply(feed, settled, store, dump).await
}

/// The game process stopped: settle a rank screen still held now, and
/// store it ([`tick`]).
pub(crate) async fn close(
    feed: &mut RankFeed,
    store: &impl RankStore,
    dump: Option<&mut PregameDump>,
) -> bool {
    let settled = feed.close();
    apply(feed, settled, store, dump).await
}

/// Shutdown, after the loop: a rank screen still held (the tracker stopped
/// while it showed) settles and is stored on its game, as when the game
/// process stops ([`close`]), and an update the store refused gets this
/// last try. It uploads with the next sync. `true` when an update was
/// stored.
pub(crate) async fn finish_on_shutdown(
    feed: &mut RankFeed,
    store: &impl RankStore,
    dump: Option<&mut PregameDump>,
) -> bool {
    if let Some(h) = &feed.held {
        tracing::info!(target: "scuffed_stat_tracker", session = %h.session, entries = h.reads.len(), "rank update: shutting down with a rank screen held, settled now");
    }
    // No tick comes after this one: what the store refused stays unsaved,
    // and the drop logs it.
    close(feed, store, dump).await
}

async fn apply(
    feed: &mut RankFeed,
    settled: Option<Settled>,
    store: &impl RankStore,
    dump: Option<&mut PregameDump>,
) -> bool {
    let mut stored = false;
    // an update still waiting for the store goes first, so a newer one
    // cannot push it out unless both fail
    if let Some((s, tries)) = feed.unsaved.take() {
        stored |= store_rank(feed, store, s, tries).await;
    }
    if let Some(s) = settled {
        if let Some(dump) = dump {
            // A newer rank screen means a game came after the source of any
            // pending hint: a screen with no banner clears that hint, as it
            // no longer names the next game's queue. A second settle of the
            // hint's own game leaves it (`set_next_mode_hint` checks).
            let hint = s.rank.next_mode_hint.as_ref().map(|h| queue_hint(&h.value));
            dump.set_next_mode_hint(hint, &s.session, s.at);
        }
        stored |= store_rank(feed, store, s, RANK_STORE_TRIES).await;
    }
    stored
}

/// The banner word spelled as the queue title pack spells the queue. The
/// rank-v1 pack names its banner classes as the screen writes them
/// (`COMPETITIVE: 6V6 OPEN QUEUE`, `COMPETITIVE: ROLE QUEUE`), and the next
/// game's pre-game title reads `OPEN QUEUE` or `ROLE QUEUE`. So a leading
/// `COMPETITIVE` word is dropped, then a team size word right after it
/// (`5V5`, or `6V6` before an open queue), before the hint is handed on
/// ([`super::queue_title::hint_agrees`], which compares the same words in
/// any order). A `6V6` before a role queue is kept (#654): Role Queue 6v6
/// is its own queue, so `COMPETITIVE: 6V6 ROLE QUEUE` hands on
/// `6V6 ROLE QUEUE`, which never agrees with the 5v5 `ROLE QUEUE` title.
/// With today's pack (a bare `ROLE QUEUE` class only) every 6v6 role queue
/// hint is therefore dropped, not confirmed: local only, and by design.
/// Words are split as [`stat_tracker::model::queue_key`] splits them, so a
/// colon, dash or underscore between them works the same. What is left is
/// the rest of the banner from its first word, as read. With no leading
/// `COMPETITIVE` word, or nothing after the dropped words, the banner is
/// kept as read, trimmed. The upload and the game record still keep the
/// banner word as read.
pub(crate) fn queue_hint(banner: &str) -> &str {
    let text = banner.trim();
    let mut words = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| (word.as_ptr() as usize - text.as_ptr() as usize, word));
    if !words
        .next()
        .is_some_and(|(_, word)| word.eq_ignore_ascii_case("COMPETITIVE"))
    {
        return text;
    }
    let mut next = words.next();
    if let Some((at, word)) = next {
        let six = word.eq_ignore_ascii_case("6V6");
        let rest = &text[at + word.len()..];
        if six && stat_tracker::rank_queue::title_is_role(rest) {
            return &text[at..];
        }
        if six || word.eq_ignore_ascii_case("5V5") {
            next = words.next();
        }
    }
    match next {
        Some((at, _)) => &text[at..],
        None => text,
    }
}

async fn store_rank(feed: &mut RankFeed, store: &impl RankStore, s: Settled, tries: u8) -> bool {
    match store.attach_rank_update(&s.session, &s.rank).await {
        Ok(true) => {
            tracing::info!(target: "scuffed_stat_tracker", session = %s.session, "rank update stored");
            feed.stored = feed.stored.wrapping_add(1);
            true
        }
        Ok(false) => {
            tracing::info!(target: "scuffed_stat_tracker", session = %s.session, "rank update not stored: the game is not recorded or has one already");
            feed.refused = Some((s.session, s.rank));
            false
        }
        Err(e) if tries > 1 => {
            tracing::warn!(target: "scuffed_stat_tracker", error = %e, "rank update not stored, tried again on the next tick");
            let session = s.session.clone();
            if let Some((old, _)) = feed.unsaved.replace((s, tries - 1)) {
                tracing::warn!(target: "scuffed_stat_tracker", session = %old.session, newer = %session, "rank update not stored, dropped: a newer one waits for the store");
            }
            false
        }
        Err(e) => {
            tracing::warn!(target: "scuffed_stat_tracker", error = %e, session = %s.session, "rank update not stored, dropped");
            false
        }
    }
}

#[cfg(test)]
#[path = "tests_rank.rs"]
mod tests;

#[cfg(test)]
#[path = "tests_rank_wiring.rs"]
mod tests_wiring;

#[cfg(test)]
#[path = "tests_rank_role.rs"]
mod tests_role;

#[cfg(test)]
#[path = "tests_rank_lone.rs"]
mod tests_lone;

#[cfg(test)]
#[path = "tests_rank_size.rs"]
mod tests_size;
