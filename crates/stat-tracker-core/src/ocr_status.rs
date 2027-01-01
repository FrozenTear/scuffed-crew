//! What the OCR switch decided, as data: the reads a tracked game needs,
//! the reader packs OCR-off needs, the decision and its refusal, and the
//! status file (`ocr_switch.json`) the daemon writes and the app reads.
//!
//! None of it loads a pack or touches the OCR gate. The daemon's side of
//! the switch (`ocr_switch::Switch`: loading the packs, setting the gate,
//! the watch) stays in `ocr_switch`, which re-exports everything here at
//! its old path (`ocr_switch::Status`, `ocr_switch::decide`, ...). Capture
//! and problem reports read and write the status file through this module
//! alone.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::{Config, OcrSetting, ReaderSetting};

mod hud;
pub use hud::{hud_own_hero_notice, publish_hud_own_hero_notice};

/// File name of [`Status`] in the data dir.
pub const STATUS_FILE: &str = "ocr_switch.json";
/// The temp file [`write_status`] renames into place.
pub const STATUS_TMP_FILE: &str = "ocr_switch.json.tmp";

// ------------------------------------------------------------------ reads

/// A read a tracked game depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Read {
    /// The six stat numbers of every row, and the "is this a scoreboard"
    /// check that rides on them (OCR sites T2, T3, T7).
    StatCells,
    /// Which row is the member's own (T4, the name cells).
    OwnRow,
    /// The member's hero (T5).
    Hero,
    /// The map on the Tab top bar (T6).
    TopBarMap,
    /// VICTORY / DEFEAT on the accolade screen and the rank screen, as the
    /// end-of-game signal (P1, P2).
    ResultWord,
    /// The centred end title, and the end-of-match wake (P3, P5).
    EndTitle,
    /// The FINAL SCORE line under a faint end title (P4). It opens the gate
    /// of the end title's OCR read. With OCR off the end title is the
    /// words-v1 read, which has no gate, so the line is not read at all.
    FinalScore,
    /// Map vote, hero ban and hero select (P7).
    MatchStart,
    /// The map beside the accolade screen's result word (P6).
    AccoladeMap,
    /// The check that drops a co-op event board (Junkenstein's Revenge on
    /// Adlersbrunn, stats on one team only) instead of storing it as an
    /// Eichenwalde game. It has no OCR call of its own. It needs two inputs:
    /// the word "Adlersbrunn", which a sure banner read supplies without
    /// OCR (#271), and "both teams have stats", which the new reader counts
    /// on its own board (#266).
    PveBoard,
}

impl Read {
    pub const ALL: [Read; 10] = [
        Read::StatCells,
        Read::OwnRow,
        Read::Hero,
        Read::TopBarMap,
        Read::ResultWord,
        Read::EndTitle,
        Read::FinalScore,
        Read::MatchStart,
        Read::AccoladeMap,
        Read::PveBoard,
    ];

    /// True when the code in this build reads it without Tesseract.
    ///
    /// The lane that replaces an OCR site turns its line to `true` when it
    /// merges, and the OCR-off bench has to show 0 blocked calls for it.
    /// `false` here refuses `ocr = "off"` at start ([`decide`]).
    pub const fn without_ocr(self) -> bool {
        match self {
            // #256: the heroes-v2 icon reads.
            Read::Hero => true,
            // #251: the map pack's banner read. The OCR label was its
            // fallback and is not asked for with OCR off.
            Read::TopBarMap => true,
            // #257 reads it from a words-v1 template, and since #263 it is
            // read only on the way to the end title's OCR. With OCR off
            // that way is shut and nothing asks for the line.
            Read::FinalScore => true,
            // #260: the words-v1 phrase masks.
            Read::MatchStart => true,
            // #266 (O10): under the new reader the digit reader's board is
            // the trust gate and the six stats. The per-cell OCR and the
            // full-board text are never run, and a board the reader refuses
            // is not handed to OCR.
            Read::StatCells => true,
            // #262 (O9) and #273 (O9b): the row comes from the highlight,
            // the own-name seeds and, where both are silent, the row the
            // career panel's hero is read on. The name read was the last
            // fallback and is not asked for with OCR off.
            //
            // The condition: the career hero's row exists only with a hero
            // pack that reads the board. Off is refused without one
            // ([`PackGroup::HeroIcons`], a set for boards of every size), so
            // OCR and its name read stay in that case.
            //
            // The limit, written where the member decides: a Tab is held
            // when the member has never had the highlight, the own hero
            // icon is dead or covered, and no seed is trusted yet. With OCR
            // on, the name read finds that row.
            //
            // To take this back: this line, and the list in the test
            // `this_build_reads_everything_without_ocr`.
            Read::OwnRow => true,
            // #270 (O11): the words-v1 result templates name the word on
            // the accolade screen and the rank screen, for the poll tick's
            // signal and for the Tab frame's outcome. Without them and with
            // OCR off the word is held (`read_outcome_word`), and the pack
            // check asks for both screens ([`PackGroup::ResultWords`]).
            Read::ResultWord => true,
            // #263 (O2): the words-v1 end-title templates read the end
            // title and stand in for the end-reel title card. Without them
            // loaded both are held with OCR off (`Titles::Held`), and the
            // pack check asks for them ([`PackGroup::EndTitles`]).
            Read::EndTitle => true,
            // #265 (O5): the map pack reads the accolade map line. Without
            // a map pack and with OCR off there is no map and no OCR call
            // (`choose_accolade_map` in the daemon), and the pack check
            // asks for the map pack ([`PackGroup::MapNames`]).
            Read::AccoladeMap => true,
            // Both halves are in: ADLERSBRUNN from a sure banner read
            // (#271), and both teams counted on the new reader's board
            // (#266). One limit stays, and is written where the member
            // decides: the word exists only on a sure banner read. A co-op
            // board whose banner is not read sure is not dropped (with OCR
            // on, the label OCR is a second chance to read the word).
            Read::PveBoard => true,
        }
    }

    /// The read in a member's words, as it goes into a sentence.
    pub const fn plain(self) -> &'static str {
        match self {
            Read::StatCells => "the scoreboard numbers",
            Read::OwnRow => "which row is yours",
            Read::Hero => "your hero",
            Read::TopBarMap => "the map on the scoreboard",
            Read::ResultWord => "the result on the end screens",
            Read::EndTitle => "the end-of-match title",
            Read::FinalScore => "the final score line",
            Read::MatchStart => "the match-start screens",
            Read::AccoladeMap => "the map on the end screen",
            Read::PveBoard => "whether a scoreboard is a co-op event board",
        }
    }

    /// The reads this build still needs Tesseract for.
    pub fn needing_ocr() -> Vec<Read> {
        Read::ALL
            .into_iter()
            .filter(|read| !read.without_ocr())
            .collect()
    }
}

// ------------------------------------------------------------------ packs

/// One thing a reader without an OCR fallback needs loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackGroup {
    /// A hero pack for boards of every size: heroes-v2 or heroes-v1.
    /// heroes-v2-1080 alone reads no 1440p board. Two reads stand on it:
    /// the hero ([`Read::Hero`]) and, on a board with no highlight and no
    /// seed match, the own row ([`Read::OwnRow`]: the row the career
    /// panel's hero is read on).
    HeroIcons,
    /// maps-v1 (the hand-installed `templates/maps` folder does not count).
    MapNames,
    /// words-v1: VICTORY and DEFEAT for the accolade screen and for the
    /// rank screen.
    ResultWords,
    /// words-v1: every match-start title the phase detector reads.
    PhaseTitles,
    /// words-v1: the centred end title, a VICTORY and a DEFEAT template
    /// (`end_title_*`). The end-of-match wake reads the same templates.
    EndTitles,
}

/// Every process-wide read of the new reader (`shadow::read_*`) and the
/// groups it cannot work without. A read that is missing here has no place
/// in [`PackReadiness`], so a test compares this list with the functions in
/// `shadow/reader.rs`.
pub const READER_ENTRIES: &[(&str, &[PackGroup])] = &[
    ("read_board", &[PackGroup::HeroIcons, PackGroup::MapNames]),
    (
        "read_board_with",
        &[PackGroup::HeroIcons, PackGroup::MapNames],
    ),
    (
        "read_board_with_banner",
        &[PackGroup::HeroIcons, PackGroup::MapNames],
    ),
    ("read_top_bar", &[PackGroup::MapNames]),
    ("read_banner", &[PackGroup::MapNames]),
    ("read_accolade_map", &[PackGroup::MapNames]),
    ("read_heroes", &[PackGroup::HeroIcons]),
    ("read_result", &[PackGroup::ResultWords]),
    ("read_result_screens", &[PackGroup::ResultWords]),
    // The FINAL SCORE line only opens the gate of the end title's OCR
    // read (#263). With OCR off nothing asks for it, so it needs no group.
    ("read_final_score", &[]),
    ("read_end_title", &[PackGroup::EndTitles]),
    ("read_phrase", &[PackGroup::PhaseTitles]),
];

/// What the readers without an OCR fallback have loaded, as one reader sees
/// it (`shadow::Reader::pack_readiness`, or `ocr_switch::pack_readiness_on_disk`
/// for the packs on disk).
///
/// It is part of the status file, which the app and the tracker may read and
/// write at different versions (an update without a restart): a field that
/// is missing reads as `false`, and an unknown field is ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PackReadiness {
    /// [`PackGroup::HeroIcons`].
    pub heroes: bool,
    /// [`PackGroup::MapNames`].
    pub maps: bool,
    /// words-v1 loads at all.
    pub words: bool,
    /// [`PackGroup::ResultWords`].
    pub result_words: bool,
    /// [`PackGroup::PhaseTitles`].
    pub phase_titles: bool,
    /// [`PackGroup::EndTitles`].
    pub end_titles: bool,
}

/// One pack OCR-off cannot run without, and what is wrong with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackProblem {
    HeroesMissing,
    MapsMissing,
    WordsMissing,
    /// words-v1 is there, without the accolade or rank screen result words.
    WordsLackResultWords,
    /// words-v1 is there, without a match-start title.
    WordsLackPhaseTitles,
    /// words-v1 is there, without the end-title templates.
    WordsLackEndTitles,
}

impl PackProblem {
    /// The pack file on the pack list (for logs, not for members).
    pub const fn pack(self) -> &'static str {
        match self {
            Self::HeroesMissing => "heroes-v2 or heroes-v1",
            Self::MapsMissing => "maps-v1",
            _ => "words-v1",
        }
    }

    /// "the map pack is not installed", in a member's words.
    pub const fn sentence(self) -> &'static str {
        match self {
            Self::HeroesMissing => "the hero pack is not installed",
            Self::MapsMissing => "the map pack is not installed",
            Self::WordsMissing => "the word pack is not installed",
            Self::WordsLackResultWords => {
                "the word pack is out of date (it has no result words for the end screens)"
            }
            Self::WordsLackPhaseTitles => {
                "the word pack is out of date (it has no match-start titles)"
            }
            Self::WordsLackEndTitles => {
                "the word pack is out of date (it has no end-of-match titles)"
            }
        }
    }

    /// What stays unread while this pack is the problem.
    pub const fn held(self) -> &'static str {
        match self {
            Self::HeroesMissing => "heroes",
            Self::MapsMissing => "the map",
            Self::WordsMissing => "results and match starts",
            Self::WordsLackResultWords => "results",
            Self::WordsLackPhaseTitles => "match starts",
            Self::WordsLackEndTitles => "the end-of-match title",
        }
    }
}

impl PackReadiness {
    /// Whether `group` is loaded.
    pub const fn has(&self, group: PackGroup) -> bool {
        match group {
            PackGroup::HeroIcons => self.heroes,
            PackGroup::MapNames => self.maps,
            PackGroup::ResultWords => self.result_words,
            PackGroup::PhaseTitles => self.phase_titles,
            PackGroup::EndTitles => self.end_titles,
        }
    }

    /// Every pack problem, in pack-list order. Empty when the packs are
    /// what OCR-off needs.
    pub fn problems(&self) -> Vec<PackProblem> {
        let mut out = Vec::new();
        if !self.heroes {
            out.push(PackProblem::HeroesMissing);
        }
        if !self.maps {
            out.push(PackProblem::MapsMissing);
        }
        if !self.words {
            out.push(PackProblem::WordsMissing);
        } else {
            if !self.result_words {
                out.push(PackProblem::WordsLackResultWords);
            }
            if !self.phase_titles {
                out.push(PackProblem::WordsLackPhaseTitles);
            }
            if !self.end_titles {
                out.push(PackProblem::WordsLackEndTitles);
            }
        }
        out
    }

    pub fn ready(&self) -> bool {
        self.problems().is_empty()
    }

    /// `(ready, needed)` over the three packs. An out-of-date word pack is
    /// not ready.
    pub fn counts(&self) -> (usize, usize) {
        let words = self.words && self.result_words && self.phase_titles && self.end_titles;
        let ready = [self.heroes, self.maps, words]
            .into_iter()
            .filter(|ok| *ok)
            .count();
        (ready, 3)
    }

    /// "Reader packs ready: 2 of 3".
    pub fn status_line(&self) -> String {
        let (ready, needed) = self.counts();
        format!("Reader packs ready: {ready} of {needed}")
    }

    /// The line the app shows while the daemon runs with OCR off and a pack
    /// is gone or out of date, or `None` when the packs are fine.
    pub fn hold_banner(&self) -> Option<String> {
        let problems = self.problems();
        if problems.is_empty() {
            return None;
        }
        let held = dedup(problems.iter().map(|p| p.held()));
        let verb = if held == ["the map"] { "is" } else { "are" };
        Some(format!(
            "Reading on hold: {}, so {} {verb} not read. Classic OCR stays off. {HOLD_FIX}",
            join_list(problems.iter().map(|p| p.sentence())),
            join_list(held.into_iter()),
        ))
    }
}

/// How a member gets the packs after a refused click.
pub const CLICK_FIX: &str = "Sign in and download the reader packs (Settings, Open setup guide), then turn classic OCR off again.";
/// How a member gets the packs after the tracker refused at start.
pub const DAEMON_FIX: &str =
    "Sign in and download the reader packs (Settings, Open setup guide), then restart the tracker.";
/// Said when this build is what stands in the way.
pub const LATER_VERSION: &str = "A later version can turn it off.";
/// After [`LATER_VERSION`] when the tracker refused at start: the switch is
/// off in the file, and this is how the member clears the message.
pub const TURN_BACK_ON: &str =
    "To clear this message, turn Use classic OCR (Tesseract) on in Settings and save.";
/// What a member can do while a pack is gone with OCR off.
pub const HOLD_FIX: &str =
    "Download the reader packs again (Settings, Open setup guide), or turn classic OCR on.";
/// Shown when the packs came back after the daemon refused for them.
pub const RESTART_TO_APPLY: &str =
    "The reader packs are ready now. Restart the tracker to turn classic OCR off.";

fn dedup<'a>(parts: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut seen: Vec<&str> = Vec::new();
    for part in parts {
        if !seen.contains(&part) {
            seen.push(part);
        }
    }
    seen
}

fn join_list<'a>(parts: impl Iterator<Item = &'a str>) -> String {
    let parts: Vec<&str> = parts.collect();
    match parts.as_slice() {
        [] => String::new(),
        [one] => (*one).to_string(),
        [head @ .., last] => format!("{} and {last}", head.join(", ")),
    }
}

fn capitalised(sentence: &str) -> String {
    let mut chars = sentence.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

// --------------------------------------------------------------- decision

/// Why `ocr = "off"` is not granted.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Refusal {
    /// Reads this build still needs Tesseract for. No pack fixes these.
    #[serde(deserialize_with = "known_only")]
    pub reads: Vec<Read>,
    /// Packs that are missing or out of date.
    #[serde(deserialize_with = "known_only")]
    pub packs: Vec<PackProblem>,
}

/// A list from the status file, without the entries this version does not
/// know (a read or a pack problem a later tracker added). One unknown word
/// must not make the whole file unreadable.
fn known_only<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let raw = Vec::<serde_json::Value>::deserialize(deserializer)?;
    Ok(raw
        .into_iter()
        .filter_map(|value| serde_json::from_value(value).ok())
        .collect())
}

/// Who a refusal is worded for: the next step differs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Audience {
    /// The member just clicked the switch in Settings.
    Click,
    /// The tracker refused at start: the switch is already off in the file.
    Daemon,
}

impl Refusal {
    pub fn is_empty(&self) -> bool {
        self.reads.is_empty() && self.packs.is_empty()
    }

    /// The reason, with what to do next.
    pub fn text(&self, audience: Audience) -> String {
        let mut out = String::from("Classic OCR stays on:");
        if !self.reads.is_empty() {
            out.push_str(&format!(
                " this tracker version cannot read {} without it yet.",
                join_list(self.reads.iter().map(|r| r.plain()))
            ));
        }
        if !self.packs.is_empty() {
            let sentence = join_list(self.packs.iter().map(|p| p.sentence()));
            if self.reads.is_empty() {
                out.push_str(&format!(" {sentence}."));
            } else {
                out.push_str(&format!(" {}.", capitalised(&sentence)));
            }
        }
        // While this build stands in the way no pack turns it off, so no
        // pack is asked for.
        let next = match (self.reads.is_empty(), audience) {
            (false, Audience::Click) => LATER_VERSION.to_string(),
            (false, Audience::Daemon) => format!("{LATER_VERSION} {TURN_BACK_ON}"),
            (true, Audience::Click) => CLICK_FIX.to_string(),
            (true, Audience::Daemon) => DAEMON_FIX.to_string(),
        };
        out.push(' ');
        out.push_str(&next);
        out
    }
}

/// What the daemon runs with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    /// What config (or the env override) asked for.
    pub requested: OcrSetting,
    /// What runs. On when off was refused.
    pub effective: OcrSetting,
    /// Why `effective` is on although `requested` is off.
    pub refusal: Option<Refusal>,
}

impl Decision {
    /// The reader that supplies saved stats: `ocr = "off"` implies the new
    /// reader, otherwise `reader` decides. The daemon, the shadow log and
    /// the problem report all take it from [`effective_reader`].
    pub fn reader(&self, config: &Config) -> ReaderSetting {
        effective_reader(self.effective, config.reader)
    }
}

/// The reader in use for an effective OCR setting and the `reader` key.
pub const fn effective_reader(effective: OcrSetting, reader: ReaderSetting) -> ReaderSetting {
    match effective {
        OcrSetting::Off => ReaderSetting::New,
        OcrSetting::On => reader,
    }
}

/// `requested` checked against this build and the packs. On is always
/// granted. Off is granted only when `needing_ocr` is empty (this build
/// reads everything without Tesseract) and every pack is ready; otherwise
/// OCR stays on and the reasons come back.
pub fn decide(requested: OcrSetting, packs: &PackReadiness, needing_ocr: &[Read]) -> Decision {
    decide_with(requested, packs.problems(), needing_ocr)
}

/// [`decide`] when the packs were not looked at because this build refuses
/// anyway: the refusal names the reads and no pack.
pub fn decide_for_build(requested: OcrSetting, needing_ocr: &[Read]) -> Decision {
    decide_with(requested, Vec::new(), needing_ocr)
}

fn decide_with(requested: OcrSetting, packs: Vec<PackProblem>, needing_ocr: &[Read]) -> Decision {
    let refusal = match requested {
        OcrSetting::On => None,
        OcrSetting::Off => {
            let refusal = Refusal {
                reads: needing_ocr.to_vec(),
                packs,
            };
            (!refusal.is_empty()).then_some(refusal)
        }
    };
    Decision {
        requested,
        effective: if refusal.is_some() {
            OcrSetting::On
        } else {
            requested
        },
        refusal,
    }
}

// ----------------------------------------------------------------- status

/// What the daemon last wrote about the switch. Values only: settings, pack
/// flags, counts and source locations.
///
/// Read across versions: a missing field takes its default and an unknown
/// one is ignored, so a field added or dropped later does not make the file
/// unreadable to the other side.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    /// The daemon that wrote this.
    pub pid: u32,
    pub requested: OcrSetting,
    pub effective: OcrSetting,
    /// Why the daemon kept OCR on at startup.
    pub refusal: Option<Refusal>,
    /// The packs as the daemon's reader last saw them. Not checked while
    /// `requested` is on.
    pub packs: Option<PackReadiness>,
    /// OCR calls the gate blocked in this daemon run.
    pub blocked_total: u64,
    /// The same, per call site (`ocr::gate::Site::key`).
    pub blocked: Vec<StatusSite>,
    /// Tesseract instances this daemon run created.
    pub leptess_created: u64,
    /// The daemon's screen share is open. Capture now reads this so it does
    /// not take a portal screenshot beside that share on KDE.
    pub share_open: bool,
    /// Why captures are stopped after a declined screen share. Empty when
    /// the share was not declined. The app shows this in Tracker health.
    pub share_notice: String,
    /// Why the capture route asked for is not the one in use, or that grabs
    /// or Tabs keep failing (`capture::capture_notice`). Empty otherwise. Shown
    /// under the capture method in Settings and in Tracker health.
    pub capture_notice: String,
    /// Why the bans and picks reader (`cv-v1`) read nothing for the last game:
    /// no pack, a pack that did not load, a read that failed, or a frame of
    /// a size it does not take (and the picks left out of a 1920x1080
    /// game). The game is recorded all the same. Empty when the last read
    /// worked or the reader is off. The app shows it in Tracker health,
    /// next to the OCR line, whatever OCR is set to.
    pub bans_picks_notice: String,
    /// Why the opt-in HUD hero portrait reader stopped or could not save
    /// what it learned. Games record all the same. Empty otherwise. Shown
    /// in Tracker health after the bans and picks line.
    pub hud_own_hero_notice: String,
    /// What the focus gate (`capture_only_on_screen`) last saw. The app
    /// shows it in its top bar while a game runs.
    pub focus_gate: FocusGateStatus,
    /// Why Tab presses cannot reach the tracker: no keyboard could be opened
    /// (most often no `input` group), none is left, or another program grabbed
    /// them all. Recording goes on. Empty while a keyboard is read. Shown in
    /// Tracker health, first among the tracker's own notices (a sync
    /// problem the app finds itself still comes before it).
    pub input_notice: String,
    /// A game capture size no installed hero icon pack declares, seen in
    /// this run with no no on file. The app shows an ask on Overview, or a
    /// warning when `unreadable`. Games record all the same. `None` otherwise.
    pub vision_size: Option<VisionSizeStatus>,
    /// The pre-game stage the daemon last saw, for the companion's pages
    /// (`companion_stage`). `None` in a file from an older build, or when
    /// the value is a shape this build cannot parse (the rest of the file
    /// still loads).
    #[serde(
        default,
        deserialize_with = "crate::companion_stage::deserialize_lenient"
    )]
    pub companion_stage: Option<crate::companion_stage::CompanionStage>,
}

/// The capture size in [`Status::vision_size`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct VisionSizeStatus {
    pub width: u32,
    pub height: u32,
    /// The tracker could not tell whether a pack declares this size (the
    /// pack record or the answers file did not read). Nothing is asked.
    pub unreadable: bool,
}

/// The focus gate's state in [`Status`]: whether reads go on because
/// Overwatch is the focused window. Written in snake case; a name a newer
/// daemon adds reads as `unknown`, so the rest of the file still loads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FocusGateStatus {
    /// `capture_only_on_screen = false`: no focus check, reads always go on.
    Off,
    /// Overwatch is the focused window: reads go on.
    Focused,
    /// Another window is focused: reads pause until Overwatch is again.
    NotFocused,
    /// The focused window cannot be read on this desktop (no source, an
    /// error or a timeout). Reads go on: a warning state, not a pause.
    Unreadable,
    /// No focus read yet, or a name this build does not know.
    #[default]
    #[serde(other)]
    Unknown,
}

/// One blocked call site in [`Status`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StatusSite {
    /// `file:line function`, a place in the tracker's source.
    pub site: String,
    pub count: u64,
}

impl Status {
    /// The line for the app's health panel and Settings, or `None` when
    /// there is nothing to say (OCR on as asked, or off with every pack and
    /// no read stopped at the gate).
    pub fn notice(&self) -> Option<String> {
        if self.requested.is_on() {
            return None;
        }
        match (&self.refusal, &self.packs) {
            (Some(refusal), Some(packs)) if refusal.reads.is_empty() && packs.ready() => {
                Some(RESTART_TO_APPLY.to_string())
            }
            (Some(refusal), _) => Some(refusal.text(Audience::Daemon)),
            (None, Some(packs)) if !packs.ready() => packs.hold_banner(),
            (None, _) if self.blocked_total > 0 => Some(format!(
                "Classic OCR is off, and {} read{} still asked for it and got nothing. \
                 What they feed is not saved. Please send a problem report.",
                self.blocked_total,
                if self.blocked_total == 1 { "" } else { "s" }
            )),
            (None, _) => None,
        }
    }

    /// The keyboard line ([`Self::input_notice`]) first, then the OCR-off part
    /// of [`Self::notice`] (a pack on hold, a stopped read), then the bans and
    /// picks line ([`Self::bans_picks_notice`]) and the HUD hero reader line
    /// ([`Self::hud_own_hero_notice`]), whatever OCR is set to. The keyboard
    /// line ends with a shell command, so a line break, not a space, comes
    /// after it. A refused `off` is not a health problem: the tracker runs
    /// classic OCR and reads everything, so health stays as it is and the
    /// reason is shown in Settings.
    pub fn health_notice(&self) -> Option<String> {
        let ocr = self.effective.is_off().then(|| self.notice()).flatten();
        // The bans and picks line, then the HUD hero reader's.
        let bans = [&self.bans_picks_notice, &self.hud_own_hero_notice]
            .into_iter()
            .filter(|n| !n.is_empty())
            .cloned()
            .reduce(|a, b| format!("{a} {b}"));
        let rest = match (ocr, bans) {
            (Some(ocr), Some(bans)) => Some(format!("{ocr} {bans}")),
            (ocr, bans) => ocr.or(bans),
        };
        match (self.input_notice.is_empty(), rest) {
            (true, rest) => rest,
            (false, None) => Some(self.input_notice.clone()),
            (false, Some(rest)) => Some(format!("{}\n{rest}", self.input_notice)),
        }
    }
}

pub fn status_path(data_dir: &Path) -> PathBuf {
    data_dir.join(STATUS_FILE)
}

/// The status the daemon last wrote, or `None` when there is none or it
/// does not parse.
pub fn read_status(data_dir: &Path) -> Option<Status> {
    let bytes = std::fs::read(status_path(data_dir)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

static DAEMON_SHARE_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static SHARE_NOTICE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
static CAPTURE_NOTICE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
static BANS_PICKS_NOTICE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
static INPUT_NOTICE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
static VISION_SIZE: std::sync::Mutex<Option<VisionSizeStatus>> = std::sync::Mutex::new(None);
static FOCUS_GATE: std::sync::Mutex<FocusGateStatus> =
    std::sync::Mutex::new(FocusGateStatus::Unknown);
static STATUS_WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Held around every read-modify-write of the status file, so the switch's
/// own writes (`ocr_switch::Switch`) and the share and capture notices do
/// not overwrite each other.
pub fn status_write_lock() -> std::sync::MutexGuard<'static, ()> {
    STATUS_WRITE.lock().unwrap_or_else(|err| err.into_inner())
}

pub fn daemon_share_open() -> bool {
    DAEMON_SHARE_OPEN.load(std::sync::atomic::Ordering::Acquire)
}

pub fn share_notice() -> String {
    SHARE_NOTICE
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .clone()
}

pub fn capture_notice() -> String {
    CAPTURE_NOTICE
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .clone()
}

/// Write the capture-route sentence into the status file (empty clears
/// it), keeping everything else there. Later status writes keep it too.
pub fn publish_capture_notice(data_dir: &Path, notice: &str) {
    let _guard = STATUS_WRITE.lock().unwrap_or_else(|err| err.into_inner());
    *CAPTURE_NOTICE.lock().unwrap_or_else(|err| err.into_inner()) = notice.to_string();
    let mut status = read_status(data_dir).unwrap_or_default();
    if status.capture_notice == notice {
        return;
    }
    status.capture_notice = notice.to_string();
    let _ = write_status(data_dir, &status);
}

pub fn bans_picks_notice() -> String {
    BANS_PICKS_NOTICE
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .clone()
}

/// Write the bans and picks reader's sentence into the status file (empty
/// clears it), keeping everything else there. Later status writes keep it
/// too.
pub fn publish_bans_picks_notice(data_dir: &Path, notice: &str) {
    let _guard = STATUS_WRITE.lock().unwrap_or_else(|err| err.into_inner());
    *BANS_PICKS_NOTICE
        .lock()
        .unwrap_or_else(|err| err.into_inner()) = notice.to_string();
    let mut status = read_status(data_dir).unwrap_or_default();
    if status.bans_picks_notice == notice {
        return;
    }
    status.bans_picks_notice = notice.to_string();
    let _ = write_status(data_dir, &status);
}

pub fn input_notice() -> String {
    INPUT_NOTICE
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .clone()
}

/// Write the keyboard input sentence into the status file (empty clears
/// it), keeping everything else there. Later status writes keep it too.
pub fn publish_input_notice(data_dir: &Path, notice: &str) {
    let _guard = STATUS_WRITE.lock().unwrap_or_else(|err| err.into_inner());
    *INPUT_NOTICE.lock().unwrap_or_else(|err| err.into_inner()) = notice.to_string();
    let mut status = read_status(data_dir).unwrap_or_default();
    if status.input_notice == notice {
        return;
    }
    status.input_notice = notice.to_string();
    let _ = write_status(data_dir, &status);
}

pub fn vision_size() -> Option<VisionSizeStatus> {
    *VISION_SIZE.lock().unwrap_or_else(|err| err.into_inner())
}

/// Write the capture size ask or warning into the status file (`None`
/// clears it), keeping everything else there. Later status writes keep it
/// too.
pub fn publish_vision_size(data_dir: &Path, size: Option<VisionSizeStatus>) {
    let _guard = STATUS_WRITE.lock().unwrap_or_else(|err| err.into_inner());
    *VISION_SIZE.lock().unwrap_or_else(|err| err.into_inner()) = size;
    let mut status = read_status(data_dir).unwrap_or_default();
    if status.vision_size == size {
        return;
    }
    status.vision_size = size;
    let _ = write_status(data_dir, &status);
}

pub fn focus_gate() -> FocusGateStatus {
    *FOCUS_GATE.lock().unwrap_or_else(|err| err.into_inner())
}

/// Write the focus gate's state into the status file, keeping everything
/// else there. Later status writes keep it too.
pub fn publish_focus_gate(data_dir: &Path, gate: FocusGateStatus) {
    let _guard = STATUS_WRITE.lock().unwrap_or_else(|err| err.into_inner());
    *FOCUS_GATE.lock().unwrap_or_else(|err| err.into_inner()) = gate;
    let mut status = read_status(data_dir).unwrap_or_default();
    if status.focus_gate == gate {
        return;
    }
    status.focus_gate = gate;
    let _ = write_status(data_dir, &status);
}

/// The in-memory notice. The status file is updated by
/// [`publish_share_notice`].
pub fn set_share_notice(notice: &str) {
    *SHARE_NOTICE.lock().unwrap_or_else(|err| err.into_inner()) = notice.to_string();
}

/// Remember whether the daemon's share is open and write it into the status
/// file now, so the app does not wait for the next OCR watch. The decline
/// sentence is kept.
pub fn publish_share_open(data_dir: &Path, open: bool) {
    DAEMON_SHARE_OPEN.store(open, std::sync::atomic::Ordering::Release);
    let _guard = STATUS_WRITE.lock().unwrap_or_else(|err| err.into_inner());
    let notice = share_notice();
    let mut status = read_status(data_dir).unwrap_or_default();
    status.share_open = daemon_share_open();
    status.share_notice = notice;
    let _ = write_status(data_dir, &status);
}

/// Write the decline sentence into the status file. An empty notice clears
/// it. OCR republish reads the same memory, so it does not wipe the line.
pub fn publish_share_notice(data_dir: &Path, notice: &str) {
    let _guard = STATUS_WRITE.lock().unwrap_or_else(|err| err.into_inner());
    let notice = {
        let mut slot = SHARE_NOTICE.lock().unwrap_or_else(|err| err.into_inner());
        *slot = notice.to_string();
        slot.clone()
    };
    let mut status = read_status(data_dir).unwrap_or_default();
    status.share_open = daemon_share_open();
    status.share_notice = notice;
    let _ = write_status(data_dir, &status);
}

/// Write `status` next to the other daemon files (temp file, then rename).
pub fn write_status(data_dir: &Path, status: &Status) -> std::io::Result<()> {
    let path = status_path(data_dir);
    let tmp = data_dir.join(STATUS_TMP_FILE);
    let bytes = serde_json::to_vec_pretty(status).map_err(std::io::Error::other)?;
    let written = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, &path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    const READY: PackReadiness = PackReadiness {
        heroes: true,
        maps: true,
        words: true,
        result_words: true,
        phase_titles: true,
        end_titles: true,
    };

    #[test]
    fn off_is_granted_only_with_every_pack_and_every_read() {
        let granted = decide(OcrSetting::Off, &READY, &[]);
        assert_eq!(granted.effective, OcrSetting::Off);
        assert_eq!(granted.refusal, None);
        assert_eq!(READY.counts(), (3, 3));
        assert_eq!(READY.status_line(), "Reader packs ready: 3 of 3");

        let cases = [
            (
                PackReadiness {
                    heroes: false,
                    ..READY
                },
                PackProblem::HeroesMissing,
                PackGroup::HeroIcons,
                "the hero pack is not installed",
            ),
            (
                PackReadiness {
                    maps: false,
                    ..READY
                },
                PackProblem::MapsMissing,
                PackGroup::MapNames,
                "the map pack is not installed",
            ),
            (
                PackReadiness {
                    words: false,
                    result_words: false,
                    phase_titles: false,
                    end_titles: false,
                    ..READY
                },
                PackProblem::WordsMissing,
                PackGroup::ResultWords,
                "the word pack is not installed",
            ),
            (
                PackReadiness {
                    result_words: false,
                    ..READY
                },
                PackProblem::WordsLackResultWords,
                PackGroup::ResultWords,
                "no result words",
            ),
            (
                PackReadiness {
                    phase_titles: false,
                    ..READY
                },
                PackProblem::WordsLackPhaseTitles,
                PackGroup::PhaseTitles,
                "no match-start titles",
            ),
            (
                PackReadiness {
                    end_titles: false,
                    ..READY
                },
                PackProblem::WordsLackEndTitles,
                PackGroup::EndTitles,
                "no end-of-match titles",
            ),
        ];
        for (packs, problem, group, named) in cases {
            let refused = decide(OcrSetting::Off, &packs, &[]);
            assert_eq!(refused.requested, OcrSetting::Off);
            assert_eq!(refused.effective, OcrSetting::On, "{packs:?} keeps OCR on");
            let refusal = refused.refusal.expect("a refusal carries its reasons");
            assert_eq!(refusal.packs, [problem]);
            assert!(refusal.reads.is_empty());
            let click = refusal.text(Audience::Click);
            assert!(click.starts_with("Classic OCR stays on: "), "{click}");
            assert!(click.contains(named), "{click}");
            assert!(click.ends_with(CLICK_FIX), "{click}");
            let daemon = refusal.text(Audience::Daemon);
            assert!(daemon.ends_with(DAEMON_FIX), "{daemon}");
            assert!(!daemon.contains("turn classic OCR off again"), "{daemon}");
            assert_eq!(packs.counts(), (2, 3), "{packs:?}");
            assert!(!packs.has(group), "{packs:?}");
        }
    }

    #[test]
    fn off_is_refused_while_this_build_needs_ocr_for_a_read() {
        // Every pack is there. One read without a replacement is enough.
        for read in Read::ALL {
            let refused = decide(OcrSetting::Off, &READY, &[read]);
            assert_eq!(refused.effective, OcrSetting::On, "{read:?}");
            let refusal = refused.refusal.expect("the reason");
            assert_eq!(refusal.reads, [read]);
            assert!(refusal.packs.is_empty());
            let reason = format!(
                "Classic OCR stays on: this tracker version cannot read {} without it yet. {LATER_VERSION}",
                read.plain()
            );
            assert_eq!(refusal.text(Audience::Click), reason);
            // At start the switch is already off in the file: the member is
            // told how to clear the message.
            assert_eq!(
                refusal.text(Audience::Daemon),
                format!("{reason} {TURN_BACK_ON}")
            );
        }
        // Reads and packs together: both are named, and the member is not
        // sent to download packs that would not turn it off.
        let both = decide(
            OcrSetting::Off,
            &PackReadiness {
                maps: false,
                ..READY
            },
            &[Read::StatCells, Read::ResultWord],
        )
        .refusal
        .unwrap();
        assert_eq!(
            both.text(Audience::Daemon),
            format!(
                "Classic OCR stays on: this tracker version cannot read the scoreboard numbers \
                 and the result on the end screens without it yet. The map pack is not installed. \
                 {LATER_VERSION} {TURN_BACK_ON}"
            )
        );
        // A build that refuses does not look at the packs, and names none.
        let for_build = decide_for_build(OcrSetting::Off, &[Read::PveBoard]);
        assert_eq!(for_build.effective, OcrSetting::On);
        let refusal = for_build.refusal.expect("the reason");
        assert!(refusal.packs.is_empty());
        assert_eq!(
            refusal.text(Audience::Click),
            format!(
                "Classic OCR stays on: this tracker version cannot read whether a scoreboard \
                 is a co-op event board without it yet. {LATER_VERSION}"
            )
        );
        assert_eq!(
            decide_for_build(OcrSetting::On, &[Read::PveBoard]).refusal,
            None
        );
    }

    /// What this build can do, and the one place that pins it. Each line
    /// of [`Read::without_ocr`] moved when its lane merged; the decision
    /// follows from the list. Taking a read back is its line there and its
    /// name in `STILL_NEEDS_OCR` here: every other test follows the flags.
    #[test]
    fn this_build_reads_everything_without_ocr() {
        const STILL_NEEDS_OCR: &[Read] = &[];
        assert_eq!(Read::needing_ocr(), STILL_NEEDS_OCR);
        let decision = decide(OcrSetting::Off, &READY, &Read::needing_ocr());
        if STILL_NEEDS_OCR.is_empty() {
            assert_eq!(
                decision.effective,
                OcrSetting::Off,
                "with every pack installed, this build turns OCR off"
            );
            assert_eq!(decision.refusal, None);
        } else {
            assert_eq!(decision.effective, OcrSetting::On);
            assert_eq!(
                decision.refusal.unwrap().reads,
                Read::needing_ocr(),
                "with every pack installed, off is still refused on this build"
            );
        }
        for read in Read::ALL {
            assert!(!read.plain().is_empty());
        }
    }

    /// The condition of [`Read::OwnRow`]. Without OCR the own row of a
    /// board with no highlight and no seed match is the row the career
    /// panel's hero is read on, and that needs a hero pack that reads the
    /// board. Without one, off is refused whatever the build can do, so OCR
    /// stays on and the name read is still there for that board.
    #[test]
    fn without_a_hero_pack_off_is_refused_so_the_own_row_keeps_its_name_read() {
        let no_heroes = PackReadiness {
            heroes: false,
            ..READY
        };
        // even for a build with no read left on OCR
        for needing in [&[][..], &Read::needing_ocr()[..]] {
            let refused = decide(OcrSetting::Off, &no_heroes, needing);
            assert_eq!(refused.effective, OcrSetting::On);
            let refusal = refused.refusal.expect("the reason");
            assert_eq!(refusal.packs, [PackProblem::HeroesMissing]);
        }
        assert!(!no_heroes.has(PackGroup::HeroIcons));
        // with the pack, the own row is no reason to keep OCR on
        let with_heroes = decide(OcrSetting::Off, &READY, &[]);
        assert_eq!(with_heroes.effective, OcrSetting::Off);
        assert!(READY.has(PackGroup::HeroIcons));
    }

    #[test]
    fn on_is_always_granted_and_never_looks_at_the_packs_or_the_build() {
        let none = PackReadiness::default();
        let on = decide(OcrSetting::On, &none, &Read::ALL);
        assert_eq!(on.effective, OcrSetting::On);
        assert_eq!(on.refusal, None);
        assert_eq!(none.counts(), (0, 3));
    }

    #[test]
    fn off_implies_the_new_reader_and_on_leaves_the_reader_key() {
        use ReaderSetting::{New, OcrV1};
        assert_eq!(effective_reader(OcrSetting::Off, OcrV1), New);
        assert_eq!(effective_reader(OcrSetting::Off, New), New);
        assert_eq!(effective_reader(OcrSetting::On, OcrV1), OcrV1);
        assert_eq!(effective_reader(OcrSetting::On, New), New);
        // a file that chose ocr-v1 (missing `reader` is the new reader)
        let config = Config {
            reader: OcrV1,
            ..Config::default()
        };
        assert_eq!(decide(OcrSetting::Off, &READY, &[]).reader(&config), New);
        // a refused off runs with the file's reader
        assert_eq!(
            decide(OcrSetting::Off, &READY, &[Read::StatCells]).reader(&config),
            OcrV1
        );
    }

    #[test]
    fn the_refusal_names_every_missing_pack_once() {
        let none = PackReadiness::default();
        let refusal = decide(OcrSetting::Off, &none, &[]).refusal.unwrap();
        assert_eq!(
            refusal.text(Audience::Click),
            format!(
                "Classic OCR stays on: the hero pack is not installed, the map pack is not \
                 installed and the word pack is not installed. {CLICK_FIX}"
            )
        );
        // a missing word pack is not also reported as out of date
        assert_eq!(
            none.problems(),
            [
                PackProblem::HeroesMissing,
                PackProblem::MapsMissing,
                PackProblem::WordsMissing
            ]
        );
        // an old word pack lists each thing it lacks
        let old = PackReadiness {
            result_words: false,
            phase_titles: false,
            end_titles: false,
            ..READY
        };
        assert_eq!(
            old.problems(),
            [
                PackProblem::WordsLackResultWords,
                PackProblem::WordsLackPhaseTitles,
                PackProblem::WordsLackEndTitles
            ]
        );
        assert_eq!(old.counts(), (2, 3));
    }

    #[test]
    fn member_text_uses_plain_pack_names() {
        let texts = [
            PackReadiness::default()
                .hold_banner()
                .expect("nothing loaded"),
            decide(OcrSetting::Off, &PackReadiness::default(), &Read::ALL)
                .refusal
                .unwrap()
                .text(Audience::Daemon),
            decide(OcrSetting::Off, &PackReadiness::default(), &[])
                .refusal
                .unwrap()
                .text(Audience::Click),
        ];
        for text in texts {
            for id in ["maps-v1", "words-v1", "heroes-v", "FINAL SCORE", "p4_"] {
                assert!(!text.contains(id), "{id} in member text: {text}");
            }
            assert!(!text.contains('—') && !text.contains('–'), "{text}");
        }
        // the log still gets the pack ids
        assert_eq!(PackProblem::MapsMissing.pack(), "maps-v1");
        assert_eq!(PackProblem::WordsLackPhaseTitles.pack(), "words-v1");
    }

    #[test]
    fn the_hold_banner_says_what_is_not_read_and_never_offers_ocr_by_itself() {
        assert_eq!(READY.hold_banner(), None);
        let no_maps = PackReadiness {
            maps: false,
            ..READY
        };
        assert_eq!(
            no_maps.hold_banner().unwrap(),
            format!(
                "Reading on hold: the map pack is not installed, so the map is not read. \
                 Classic OCR stays off. {HOLD_FIX}"
            )
        );
        let two = PackReadiness {
            heroes: false,
            end_titles: false,
            ..READY
        };
        let banner = two.hold_banner().unwrap();
        assert!(
            banner.contains("so heroes and the end-of-match title are not read"),
            "{banner}"
        );
        // two problems that hold the same thing say it once
        let gone = PackReadiness {
            maps: false,
            words: false,
            result_words: false,
            phase_titles: false,
            end_titles: false,
            ..READY
        };
        assert!(
            gone.hold_banner()
                .unwrap()
                .contains("so the map and results and match starts are not read")
        );
        assert_eq!(dedup(["a", "b", "a"].into_iter()), ["a", "b"]);
    }

    fn status(
        requested: OcrSetting,
        refusal: Option<Refusal>,
        packs: Option<PackReadiness>,
    ) -> Status {
        Status {
            pid: 7,
            requested,
            effective: if refusal.is_some() {
                OcrSetting::On
            } else {
                requested
            },
            refusal,
            packs,
            blocked_total: 0,
            blocked: Vec::new(),
            leptess_created: 0,
            share_open: false,
            share_notice: String::new(),
            capture_notice: String::new(),
            bans_picks_notice: String::new(),
            hud_own_hero_notice: String::new(),
            focus_gate: FocusGateStatus::Unknown,
            input_notice: String::new(),
            vision_size: None,
            companion_stage: None,
        }
    }

    #[test]
    fn an_old_status_file_has_no_vision_size_and_a_new_one_round_trips() {
        let old: Status = serde_json::from_str("{\"pid\": 3}").unwrap();
        assert_eq!(old.vision_size, None);
        let mut new = status(OcrSetting::On, None, None);
        new.vision_size = Some(VisionSizeStatus {
            width: 3440,
            height: 1440,
            unreadable: false,
        });
        let text = serde_json::to_string(&new).unwrap();
        assert_eq!(serde_json::from_str::<Status>(&text).unwrap(), new);
        // It is no health line: the app draws it on Overview.
        assert_eq!(new.health_notice(), None);
    }

    #[test]
    fn the_bans_picks_line_joins_tracker_health_whatever_ocr_is() {
        let line = "Bans and picks were not read.";
        let mut on = status(OcrSetting::On, None, None);
        assert_eq!(on.health_notice(), None);
        on.bans_picks_notice = line.into();
        assert_eq!(on.health_notice().as_deref(), Some(line));
        // It is no OCR notice: Settings' own line stays empty.
        assert_eq!(on.notice(), None);
        // With OCR off and a pack on hold both are told, the OCR line first.
        let held = PackReadiness {
            maps: false,
            ..READY
        };
        let mut off = status(OcrSetting::Off, None, Some(held));
        let ocr = off.health_notice().expect("a hold line");
        off.bans_picks_notice = line.into();
        assert_eq!(off.health_notice(), Some(format!("{ocr} {line}")));
        // An old status file has no such field and reads as empty.
        let old: Status = serde_json::from_str("{\"pid\": 3}").unwrap();
        assert_eq!(old.bans_picks_notice, "");
        assert_eq!(old.health_notice(), None);
    }

    #[test]
    fn the_input_line_leads_tracker_health_whatever_ocr_is() {
        // Like the daemon's notice, it ends with a shell command.
        let input = "Tab detection is off. Run: sudo usermod -aG input \"$USER\"";
        let mut on = status(OcrSetting::On, None, None);
        on.input_notice = input.into();
        assert_eq!(on.health_notice().as_deref(), Some(input));
        assert_eq!(on.notice(), None, "it is no OCR notice");
        on.bans_picks_notice = "Bans and picks were not read.".into();
        // A line break ends the command: no run-on into the next notice.
        assert_eq!(
            on.health_notice().as_deref(),
            Some(
                "Tab detection is off. Run: sudo usermod -aG input \"$USER\"\nBans and picks were not read."
            )
        );
        // An old status file has no such field and reads as empty.
        let old: Status = serde_json::from_str("{\"pid\": 3}").unwrap();
        assert_eq!(old.input_notice, "");
    }

    #[test]
    fn the_notice_follows_the_daemon_state() {
        // OCR on as asked: nothing to say, whatever the packs are.
        assert_eq!(status(OcrSetting::On, None, None).notice(), None);
        // Off and every pack loaded: nothing to say.
        assert_eq!(status(OcrSetting::Off, None, Some(READY)).notice(), None);
        // Refused at startup for a pack: the reason, in the daemon's words.
        let missing = PackReadiness {
            maps: false,
            ..READY
        };
        let for_pack = decide(OcrSetting::Off, &missing, &[]).refusal.unwrap();
        assert_eq!(
            status(OcrSetting::Off, Some(for_pack.clone()), Some(missing)).notice(),
            Some(for_pack.text(Audience::Daemon))
        );
        // Refused for a pack, and the packs arrived since: a restart applies it.
        assert_eq!(
            status(OcrSetting::Off, Some(for_pack), Some(READY)).notice(),
            Some(RESTART_TO_APPLY.to_string())
        );
        // Refused because this build needs OCR: a restart changes nothing,
        // so the reason stays even with every pack.
        let for_build = decide(OcrSetting::Off, &READY, &[Read::StatCells])
            .refusal
            .unwrap();
        assert_eq!(
            status(OcrSetting::Off, Some(for_build.clone()), Some(READY)).notice(),
            Some(for_build.text(Audience::Daemon))
        );
        // Running with OCR off and a pack went away: the hold banner.
        assert_eq!(
            status(OcrSetting::Off, None, Some(missing)).notice(),
            missing.hold_banner()
        );
        // Running with OCR off and a read still went to the gate: say so.
        let mut blocked = status(OcrSetting::Off, None, Some(READY));
        blocked.blocked_total = 3;
        let notice = blocked.notice().expect("blocked reads are not silent");
        assert!(notice.contains("3 reads still asked for it"), "{notice}");
        assert!(notice.contains("not saved"), "{notice}");
        blocked.blocked_total = 1;
        assert!(blocked.notice().unwrap().contains("1 read still asked"));
    }

    /// Tracker health takes only what is wrong while OCR is off. A refused
    /// off runs classic OCR and reads everything: health stays "Ready".
    #[test]
    fn a_refused_off_is_not_a_health_problem() {
        let missing = PackReadiness {
            maps: false,
            ..READY
        };
        let for_pack = decide(OcrSetting::Off, &missing, &[]).refusal;
        let for_build = decide_for_build(OcrSetting::Off, &[Read::StatCells]).refusal;
        for refused in [
            status(OcrSetting::Off, for_pack.clone(), Some(missing)),
            status(OcrSetting::Off, for_pack, Some(READY)),
            status(OcrSetting::Off, for_build, None),
        ] {
            assert!(refused.notice().is_some(), "Settings says why");
            assert_eq!(refused.health_notice(), None, "{refused:?}");
        }
        assert_eq!(status(OcrSetting::On, None, None).health_notice(), None);
        assert_eq!(
            status(OcrSetting::Off, None, Some(READY)).health_notice(),
            None
        );
        let held = status(OcrSetting::Off, None, Some(missing));
        assert_eq!(held.health_notice(), missing.hold_banner());
        let mut blocked = status(OcrSetting::Off, None, Some(READY));
        blocked.blocked_total = 2;
        assert_eq!(blocked.health_notice(), blocked.notice());
        assert!(blocked.health_notice().is_some());
    }

    /// The app and the tracker can be of different versions (an update
    /// without a restart). A status file with a field missing, a field this
    /// version does not know, or a read or pack problem it does not know,
    /// still reads.
    #[test]
    fn a_status_file_from_another_version_still_reads() {
        let dir = tempfile::tempdir().unwrap();
        let write = |text: &str| std::fs::write(status_path(dir.path()), text).unwrap();
        // fields missing, one unknown
        write(r#"{"pid": 9, "requested": "off", "effective": "on", "a_later_field": [1, 2]}"#);
        let old = read_status(dir.path()).expect("a file with fields missing");
        assert_eq!(
            (old.pid, old.requested, old.effective),
            (9, OcrSetting::Off, OcrSetting::On)
        );
        assert_eq!(
            (old.refusal.clone(), old.packs, old.blocked_total),
            (None, None, 0)
        );
        assert!(!old.share_open);
        assert!(old.share_notice.is_empty());
        // a pack flag this version does not have, and one it has is missing
        write(
            r#"{"pid": 9, "requested": "off", "effective": "off",
                "packs": {"heroes": true, "maps": true, "end_titles": true}}"#,
        );
        let packs = read_status(dir.path()).unwrap().packs.unwrap();
        assert!(packs.heroes && packs.maps && !packs.words, "{packs:?}");
        // a read and a pack problem a later tracker added
        write(
            r#"{"pid": 9, "requested": "off", "effective": "on",
                "refusal": {"reads": ["stat_cells", "a_later_read"],
                            "packs": ["maps_missing", "a_later_problem"]}}"#,
        );
        let refusal = read_status(dir.path()).unwrap().refusal.unwrap();
        assert_eq!(refusal.reads, [Read::StatCells]);
        assert_eq!(refusal.packs, [PackProblem::MapsMissing]);
        // every read and pack problem of this version survives the trip
        let all = Refusal {
            reads: Read::ALL.to_vec(),
            packs: vec![
                PackProblem::HeroesMissing,
                PackProblem::MapsMissing,
                PackProblem::WordsMissing,
                PackProblem::WordsLackResultWords,
                PackProblem::WordsLackPhaseTitles,
                PackProblem::WordsLackEndTitles,
            ],
        };
        let text = serde_json::to_string(&all).unwrap();
        assert_eq!(serde_json::from_str::<Refusal>(&text).unwrap(), all);
        // not JSON at all: none
        write("not json");
        assert_eq!(read_status(dir.path()), None);
    }

    #[test]
    fn the_status_file_round_trips_and_a_broken_one_reads_as_none() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_status(dir.path()), None, "no file yet");
        let refusal = decide(OcrSetting::Off, &READY, &[Read::OwnRow]).refusal;
        let mut written = status(OcrSetting::Off, refusal, Some(READY));
        written.blocked_total = 3;
        written.blocked = vec![StatusSite {
            site: "main.rs:1 recognize".into(),
            count: 3,
        }];
        write_status(dir.path(), &written).unwrap();
        assert_eq!(read_status(dir.path()), Some(written));
        let text = std::fs::read_to_string(status_path(dir.path())).unwrap();
        assert!(text.contains("\"requested\": \"off\""), "{text}");
        assert!(text.contains("\"effective\": \"on\""), "{text}");
        assert!(text.contains("\"own_row\""), "{text}");
        // no temp file is left behind
        let left: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, [std::ffi::OsString::from(STATUS_FILE)]);
        std::fs::write(status_path(dir.path()), b"{ not json").unwrap();
        assert_eq!(read_status(dir.path()), None);
    }
}
