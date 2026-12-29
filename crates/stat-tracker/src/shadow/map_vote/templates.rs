//! The map-vote-v1 template pack: one `templates.json` of `i8` signed-Sobel
//! vectors, the same layout rank-v1 and queue-title-v1 use.
//!
//! The reader loads `<data_dir>/templates/map-vote-v1/templates.json`
//! ([`TEMPLATE_DIR`], [`PACK_FILE`]) when that folder is there. A missing
//! folder uses the seed pack shipped with the binary
//! ([`TemplateSet::embedded`]). Templates are game-derived features, so a
//! later published pack can replace the seed the same way the other
//! `templates.json` packs are replaced: drop a new file in the folder.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::mask::{DIM, HEIGHT, WIDTH, l2_normalize};

/// Folder under the tracker's data dir.
pub const TEMPLATE_DIR: &str = "templates/map-vote-v1";
/// The pack file in that folder.
pub const PACK_FILE: &str = "templates.json";
/// Recognizer id stored in the pack.
pub const RECOGNIZER_ID: &str = "cv-v1";
/// Feature id stored in the pack.
pub const FEATURE_ID: &str = "full_card_masked:32x48:signed_sobel:ms3";
/// Standard maps the seed pack covers.
pub const STANDARD_MAPS: usize = 31;
/// Variants in the shipped seed pack.
pub const SEED_VARIANTS: usize = 77;

/// Seed pack shipped with the binary, same `templates.json` a folder holds.
const EMBEDDED: &str = include_str!("../../../assets/map-vote-v1/templates.json");

/// One card-art variant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Variant {
    /// Map slug (`kings-row`).
    pub slug: String,
    /// Index of this variant within the slug.
    pub variant_idx: u32,
    /// Cards that voted for this cluster when the seed was built.
    pub support: u32,
    /// Seasonal or night tag, when the variant has one.
    #[serde(default)]
    pub tag: Option<String>,
    /// Quantized signed-Sobel feature, length [`DIM`].
    pub i8: Vec<i8>,
}

/// All card-art templates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TemplateSet {
    pub recognizer: String,
    pub feature: String,
    pub width: usize,
    pub height: usize,
    pub dim: usize,
    pub templates: Vec<Variant>,
}

/// A loaded pack: the JSON plus L2-normalized `f32` rows, one per variant.
#[derive(Debug, Clone)]
pub struct Pack {
    pub set: TemplateSet,
    /// `(slug, unit vector)` in pack order.
    pub rows: Vec<(String, Vec<f32>)>,
}

#[derive(Debug)]
pub enum TemplateError {
    /// No pack file.
    Missing(PathBuf),
    /// The file could not be read, is not a pack, or is not this build's
    /// shape ([`TemplateSet::check`]).
    Bad(PathBuf, String),
}

impl std::fmt::Display for TemplateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TemplateError::Missing(p) => {
                write!(f, "map vote template pack missing: {}", p.display())
            }
            TemplateError::Bad(p, e) => {
                write!(f, "map vote template pack {}: {e}", p.display())
            }
        }
    }
}

impl std::error::Error for TemplateError {}

impl TemplateSet {
    /// The seed pack compiled into this build.
    pub fn embedded() -> Result<Self, String> {
        let set: Self = serde_json::from_str(EMBEDDED).map_err(|e| e.to_string())?;
        set.check()?;
        Ok(set)
    }

    /// Load `<data_dir>/templates/map-vote-v1/templates.json`.
    pub fn load(data_dir: &Path) -> Result<Self, TemplateError> {
        Self::load_dir(&data_dir.join(TEMPLATE_DIR))
    }

    /// Load a pack folder and check its shape matches this build.
    pub fn load_dir(dir: &Path) -> Result<Self, TemplateError> {
        let p = dir.join(PACK_FILE);
        let s = match std::fs::read_to_string(&p) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(TemplateError::Missing(p));
            }
            Err(e) => return Err(TemplateError::Bad(p, e.to_string())),
        };
        let set: Self =
            serde_json::from_str(&s).map_err(|e| TemplateError::Bad(p.clone(), e.to_string()))?;
        set.check().map_err(|e| TemplateError::Bad(p, e))?;
        Ok(set)
    }

    /// This build's feature shape, every template finite with a non-zero norm.
    pub fn check(&self) -> Result<(), String> {
        if self.recognizer != RECOGNIZER_ID {
            return Err(format!(
                "recognizer {}, this build reads {RECOGNIZER_ID}",
                self.recognizer
            ));
        }
        if self.feature != FEATURE_ID {
            return Err(format!(
                "feature {}, this build reads {FEATURE_ID}",
                self.feature
            ));
        }
        if self.width != WIDTH || self.height != HEIGHT {
            return Err(format!(
                "template size {}x{}, this build reads {WIDTH}x{HEIGHT}",
                self.width, self.height
            ));
        }
        if self.dim != DIM {
            return Err(format!("dim {}, this build reads {DIM}", self.dim));
        }
        if self.templates.is_empty() {
            return Err("no templates".into());
        }
        if self.slugs().len() < STANDARD_MAPS {
            return Err(format!(
                "pack covers {} maps, this build needs {STANDARD_MAPS}",
                self.slugs().len()
            ));
        }
        for t in &self.templates {
            if t.slug.is_empty() {
                return Err("empty slug".into());
            }
            if t.i8.len() != DIM {
                return Err(format!(
                    "template {}#{} has {} values",
                    t.slug,
                    t.variant_idx,
                    t.i8.len()
                ));
            }
            let mut v: Vec<f32> = t.i8.iter().map(|&q| f32::from(q)).collect();
            if l2_normalize(&mut v).is_none() {
                return Err(format!(
                    "template {}#{} has a zero or non-finite norm",
                    t.slug, t.variant_idx
                ));
            }
        }
        Ok(())
    }

    /// Distinct slugs in pack order.
    pub fn slugs(&self) -> BTreeSet<&str> {
        self.templates.iter().map(|t| t.slug.as_str()).collect()
    }
}

impl Pack {
    /// Normalize every template. Call after [`TemplateSet::check`].
    pub fn from_set(set: TemplateSet) -> Result<Self, String> {
        set.check()?;
        let mut rows = Vec::with_capacity(set.templates.len());
        for t in &set.templates {
            let mut v: Vec<f32> = t.i8.iter().map(|&q| f32::from(q)).collect();
            l2_normalize(&mut v).ok_or_else(|| format!("{} has a zero norm", t.slug))?;
            rows.push((t.slug.clone(), v));
        }
        Ok(Self { set, rows })
    }

    /// On-disk pack when it loads, otherwise the embedded seed.
    pub fn load_or_embedded(data_dir: &Path) -> Self {
        match TemplateSet::load(data_dir) {
            Ok(set) => match Pack::from_set(set) {
                Ok(pack) => return pack,
                Err(e) => {
                    tracing::warn!(error = %e, "map-vote-v1 pack on disk did not load; using the seed pack")
                }
            },
            Err(TemplateError::Missing(_)) => {}
            Err(e) => {
                tracing::warn!(error = %e, "map-vote-v1 pack on disk did not load; using the seed pack")
            }
        }
        Pack::from_set(TemplateSet::embedded().expect("embedded map-vote-v1 seed pack"))
            .expect("embedded map-vote-v1 seed pack normalizes")
    }
}

/// Query string `canonical_map` accepts for a seed slug.
pub fn slug_query(slug: &str) -> String {
    match slug {
        "kings-row" => "king's row".to_string(),
        "lijiang-tower" => "lijiang".to_string(),
        "shambali-monastery" => "shambali".to_string(),
        "watchpoint-gibraltar" => "gibraltar".to_string(),
        other => other.replace('-', " "),
    }
}
