//! Load checks run on a staged pack before the swap.

use std::path::Path;

use super::layout::{
    BANS_PICKS_PACK_NAME, HEROES_PACK_NAME, HEROES_PORTRAIT_1080_PACK_NAME,
    HEROES_PORTRAIT_PACK_NAME, MAPS_PACK_NAME, NAMES_PACK_NAME, PackSpec, QUEUE_TITLE_PACK_NAME,
    RANK_PACK_NAME, WORDS_PACK_NAME,
};
use crate::shadow::{banner, bans_picks, heroes, queue_title, rank, result};

/// A staged pack must load in its own reader, or it is refused before the
/// swap and the pack in place stays. Hero and bans-picks packs must also
/// hold only pngs that open: their readers skip one that does not. A v2
/// hero pack must also have every class of the installed heroes-v1, or the
/// reader would not use it. bans-v1 has no reader, so it passes.
pub(super) fn check_staged(data_dir: &Path, spec: &PackSpec, staging: &Path) -> Result<(), String> {
    match spec.name {
        RANK_PACK_NAME => rank::templates::TemplateSet::load_dir(staging)
            .map(drop)
            .map_err(|err| err.to_string()),
        QUEUE_TITLE_PACK_NAME => queue_title::templates::TemplateSet::load_dir(staging)
            .map(drop)
            .map_err(|err| err.to_string()),
        HEROES_PACK_NAME | HEROES_PORTRAIT_PACK_NAME | HEROES_PORTRAIT_1080_PACK_NAME => {
            pngs_open(staging)?;
            pngs_open(&staging.join("special"))?;
            let pack = heroes::HeroTemplates::load_dir(staging).ok_or("no hero picture loaded")?;
            let v1 = (spec.name != HEROES_PACK_NAME)
                .then(|| heroes::HeroTemplates::dir_in(data_dir))
                .and_then(|dir| heroes::HeroTemplates::load_dir(&dir));
            if v1.is_some_and(|v1| !pack.covers(&v1)) {
                return Err("a hero or special picture of heroes-v1 is missing".to_string());
            }
            Ok(())
        }
        BANS_PICKS_PACK_NAME => {
            pngs_open(staging)?;
            bans_picks::TemplateSet::load_dir(staging)
                .map(drop)
                .map_err(|err| err.to_string())
        }
        MAPS_PACK_NAME => loaded(
            banner::MapTemplates::load_dir(staging).filter(|maps| maps.template_count() > 0),
            "no map name loaded",
        ),
        WORDS_PACK_NAME => {
            loaded(
                result::ResultTemplates::load_dir(staging),
                "no result words loaded",
            )?;
            // The first words-v1 pack had no phrases, so none is fine.
            if !staging.join(result::phrase::PHRASES_FILE).exists() {
                return Ok(());
            }
            loaded(
                result::phrase::PhraseTemplates::load_dir(staging),
                "no phrase loaded",
            )
        }
        NAMES_PACK_NAME => crate::names::NamePack::load(staging)
            .map(drop)
            .map_err(|err| err.to_string()),
        _ => Ok(()),
    }
}

fn loaded<T>(pack: Option<T>, why: &str) -> Result<(), String> {
    pack.map(drop).ok_or_else(|| why.to_string())
}

/// Every `.png` in `dir` opens as an image. No folder is no fault.
fn pngs_open(dir: &Path) -> Result<(), String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("png") {
            image::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(())
}
