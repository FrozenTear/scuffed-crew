//! Load checks run on a staged pack before the swap.

use std::path::Path;

use super::layout::{
    BANS_PICKS_PACK_NAME, HEROES_PACK_NAME, HEROES_PORTRAIT_1080_PACK_NAME,
    HEROES_PORTRAIT_PACK_NAME, PackSpec, QUEUE_TITLE_PACK_NAME, RANK_PACK_NAME,
};

/// A staged pack its reader must load, or it is refused before the swap.
/// Rank and queue-title load `templates.json`. Hero and bans-picks packs
/// must hold pngs that open. Other packs pass.
pub(super) fn check_staged(spec: &PackSpec, staging: &Path) -> Result<(), String> {
    match spec.name {
        RANK_PACK_NAME => crate::shadow::rank::templates::TemplateSet::load_dir(staging)
            .map(drop)
            .map_err(|err| err.to_string()),
        QUEUE_TITLE_PACK_NAME => {
            crate::shadow::queue_title::templates::TemplateSet::load_dir(staging)
                .map(drop)
                .map_err(|err| err.to_string())
        }
        HEROES_PACK_NAME | HEROES_PORTRAIT_PACK_NAME | HEROES_PORTRAIT_1080_PACK_NAME => {
            pngs_open(staging, true)
        }
        BANS_PICKS_PACK_NAME => pngs_open(staging, false),
        _ => Ok(()),
    }
}

/// Every `.png` in `dir` (and `special/` when `special`) opens as an image,
/// and at least one opened.
fn pngs_open(dir: &Path, special: bool) -> Result<(), String> {
    let mut opened = 0usize;
    opened += open_pngs_in(dir)?;
    if special {
        opened += open_pngs_in(&dir.join("special"))?;
    }
    if opened == 0 {
        return Err("no png in the pack opened".to_string());
    }
    Ok(())
}

fn open_pngs_in(dir: &Path) -> Result<usize, String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(0);
    };
    let mut opened = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("png") {
            continue;
        }
        image::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        opened += 1;
    }
    Ok(opened)
}
