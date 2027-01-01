//! Which Tesseract model a read uses: the game-font one when it is
//! installed and loads, else `eng`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use leptess::tesseract::TessInitError;

const GAME_FONT: &str = "koverwatch";
const ENGLISH: &str = "eng";

/// The installed game-font model did not load in this process.
static GAME_FONT_BROKEN: AtomicBool = AtomicBool::new(false);

/// `lang`, or `eng` once the game-font model failed to load, so a broken
/// file is not opened again on every read.
pub(super) fn loadable(lang: &'static str) -> &'static str {
    if lang == GAME_FONT && GAME_FONT_BROKEN.load(Ordering::Relaxed) {
        ENGLISH
    } else {
        lang
    }
}

/// The model to try after `lang` did not load: `eng` for the game font, so
/// a damaged file does not turn off every scoreboard read. `eng` itself
/// has no stand-in. Logged once per process.
pub(super) fn after_failed_load(
    lang: &'static str,
    error: TessInitError,
) -> Result<&'static str, TessInitError> {
    if lang != GAME_FONT {
        return Err(error);
    }
    if !GAME_FONT_BROKEN.swap(true, Ordering::Relaxed) {
        tracing::warn!(
            error = %error,
            "the game-font reading model did not load; reading with eng. \
             Install or Rebuild reading model in Settings, then restart the tracker"
        );
    }
    Ok(ENGLISH)
}

/// Folder with the `lang` model: the tracker's own, else the system one.
pub(super) fn tessdata_path_for_lang(lang: &str) -> Option<PathBuf> {
    let custom = dirs::data_dir().map(|d| d.join("scuffed-stat-tracker").join("tessdata"));
    if let Some(ref custom_dir) = custom
        && custom_dir.join(format!("{lang}.traineddata")).exists()
    {
        return Some(custom_dir.clone());
    }
    crate::setup::find_system_traineddata(lang)
}

/// The game-font model when the tracker's own folder has it, else `eng`.
pub(super) fn installed() -> &'static str {
    let has_game_font = dirs::data_dir().is_some_and(|d| {
        d.join("scuffed-stat-tracker/tessdata/koverwatch.traineddata")
            .exists()
    });
    if has_game_font { GAME_FONT } else { ENGLISH }
}
