//! The locked-map-v1 template pack: one `templates.json` of quantized
//! signed 3x3 Sobel glyph gradients (`i8`), the same one-file layout
//! map-vote-v1, rank-v1 and queue-title-v1 use.
//!
//! The reader loads `<data_dir>/templates/locked-map-v1/templates.json`
//! ([`TEMPLATE_DIR`], [`PACK_FILE`]) when that file is there. A missing
//! file uses the seed pack shipped with the binary
//! ([`TemplateSet::embedded`]). The seed holds Sobel features only: no
//! raw pixels.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Folder under the tracker's data dir.
pub const TEMPLATE_DIR: &str = "templates/locked-map-v1";
/// The pack file in that folder.
pub const PACK_FILE: &str = "templates.json";
/// Recognizer id stored in the pack.
pub const RECOGNIZER_ID: &str = "locked-map-v1";
/// Feature id stored in the pack.
pub const FEATURE_ID: &str = "glyph_deslanted_shear0.18:h27:signed_sobel:pad1:i8";
/// Glyphs in the shipped seed pack.
pub const SEED_GLYPHS: usize = 33;
/// Inner glyph height, before pad.
pub const H_TPL: usize = 27;
/// Pad around each glyph and around the scored strip.
pub const PAD: usize = 1;
/// Glyph canvas height: [`H_TPL`] + 2*[`PAD`].
pub const HP: usize = H_TPL + 2 * PAD;
/// Horizontal shear that de-slants the title face.
pub const SHEAR: f32 = 0.18;
/// Gap added between two non-space glyphs.
pub const GAP: f32 = 1.02;
/// Advance of a space.
pub const SPACE: f32 = 5.23;

/// Seed pack shipped with the binary, same `templates.json` a folder holds.
const EMBEDDED: &str = include_str!("../../../assets/locked-map-v1/templates.json");

/// Expected seed characters, in pack order.
pub const SEED_CHARS: &[char] = &[
    '\'', '(', ')', '6', ':', 'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J', 'K', 'L', 'M', 'N',
    'O', 'P', 'Q', 'R', 'S', 'T', 'U', 'V', 'W', 'Y', 'Z', 'Ç', 'Í', 'Ö',
];

/// One glyph: signed Sobel `gx` then `gy`, row-major, length [`Glyph::dim`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Glyph {
    /// The character this cut spells.
    #[serde(rename = "char")]
    pub ch: char,
    /// Canvas width, including [`PAD`] on both sides.
    pub width: usize,
    /// Canvas height, [`HP`].
    pub height: usize,
    /// `2 * width * height`.
    pub dim: usize,
    /// Quantized signed Sobel, `gx` then `gy`.
    pub i8: Vec<i8>,
}

impl Glyph {
    /// Inner width without pad.
    pub fn gw(&self) -> usize {
        self.width.saturating_sub(2 * PAD)
    }

    /// `gx` plane, row-major, `height * width`. Empty when `i8` is short.
    pub fn gx(&self) -> &[i8] {
        let n = self.height.saturating_mul(self.width);
        self.i8.get(..n).unwrap_or(&[])
    }

    /// `gy` plane, row-major, `height * width`. Empty when `i8` is short.
    pub fn gy(&self) -> &[i8] {
        let n = self.height.saturating_mul(self.width);
        self.i8.get(n..).unwrap_or(&[])
    }
}

/// All glyph templates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TemplateSet {
    pub recognizer: String,
    pub feature: String,
    pub height: usize,
    pub shear: f32,
    pub pad: usize,
    pub gap: f32,
    pub space: f32,
    #[serde(default)]
    pub quant_scale: f32,
    pub glyphs: Vec<Glyph>,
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
                write!(f, "locked map template pack missing: {}", p.display())
            }
            TemplateError::Bad(p, e) => {
                write!(f, "locked map template pack {}: {e}", p.display())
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

    /// Parse a pack from JSON text and check its shape.
    pub fn from_json_str(s: &str) -> Result<Self, String> {
        let set: Self = serde_json::from_str(s).map_err(|e| e.to_string())?;
        set.check()?;
        Ok(set)
    }

    /// Load `<data_dir>/templates/locked-map-v1/templates.json`.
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

    /// On-disk pack when it loads, otherwise the embedded seed.
    pub fn load_or_embedded(data_dir: &Path) -> Self {
        match TemplateSet::load(data_dir) {
            Ok(set) => return set,
            Err(TemplateError::Missing(_)) => {}
            Err(e) => {
                tracing::warn!(error = %e, "locked-map-v1 pack on disk did not load; using the seed pack")
            }
        }
        TemplateSet::embedded().expect("embedded locked-map-v1 seed pack")
    }

    /// This build's feature shape, every glyph finite with a non-zero norm.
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
        if self.height != H_TPL {
            return Err(format!("height {}, this build reads {H_TPL}", self.height));
        }
        if (self.shear - SHEAR).abs() > 1e-6 {
            return Err(format!("shear {}, this build reads {SHEAR}", self.shear));
        }
        if self.pad != PAD {
            return Err(format!("pad {}, this build reads {PAD}", self.pad));
        }
        if (self.gap - GAP).abs() > 1e-4 {
            return Err(format!("gap {}, this build reads {GAP}", self.gap));
        }
        if (self.space - SPACE).abs() > 1e-4 {
            return Err(format!("space {}, this build reads {SPACE}", self.space));
        }
        if self.glyphs.len() < SEED_GLYPHS {
            return Err(format!(
                "pack has {} glyphs, this build needs {SEED_GLYPHS}",
                self.glyphs.len()
            ));
        }
        let mut seen = BTreeSet::new();
        for g in &self.glyphs {
            if !seen.insert(g.ch) {
                return Err(format!("duplicate glyph {}", g.ch));
            }
            if g.height != HP {
                return Err(format!(
                    "glyph {} height {}, this build reads {HP}",
                    g.ch, g.height
                ));
            }
            if g.width <= 2 * PAD {
                return Err(format!("glyph {} width {}", g.ch, g.width));
            }
            let want = 2 * g.height * g.width;
            if g.dim != want || g.i8.len() != want {
                return Err(format!(
                    "glyph {} dim {} i8 {}, expected {want}",
                    g.ch,
                    g.dim,
                    g.i8.len()
                ));
            }
            let mut sum = 0.0f32;
            let mut sq = 0.0f32;
            for &q in &g.i8 {
                let v = f32::from(q);
                if !v.is_finite() {
                    return Err(format!("glyph {} has a non-finite value", g.ch));
                }
                sum += v;
                sq += v * v;
            }
            let n = g.i8.len() as f32;
            let mean = sum / n;
            let var = (sq / n) - mean * mean;
            if !var.is_finite() || sq <= 0.0 {
                return Err(format!("glyph {} has a zero or non-finite norm", g.ch));
            }
        }
        for &ch in SEED_CHARS {
            if !seen.contains(&ch) {
                return Err(format!("pack is missing glyph {ch}"));
            }
        }
        Ok(())
    }

    /// Glyph lookup by character.
    pub fn atlas(&self) -> HashMap<char, &Glyph> {
        self.glyphs.iter().map(|g| (g.ch, g)).collect()
    }

    /// Distinct characters in pack order.
    pub fn chars(&self) -> Vec<char> {
        self.glyphs.iter().map(|g| g.ch).collect()
    }
}
