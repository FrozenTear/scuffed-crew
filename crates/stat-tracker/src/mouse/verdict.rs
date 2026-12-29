//! Provisional mouse-stability verdicts.
//!
//! Every threshold lives in [`provisional`]. They are rough values for
//! now and should be retuned once real recorded games exist. Better is
//! always the right-hand side of the range bar: higher SPARC, lower
//! tremor, lower correction share.

/// Rough thresholds. Marked provisional so they are easy to retune.
pub mod provisional {
    /// SPARC absolute delta treated as About usual.
    pub const SPARC_USUAL: f64 = 0.03;
    /// Lateral tremor ratio absolute delta treated as About usual.
    pub const TREMOR_USUAL: f64 = 0.005;
    /// Correction-share absolute delta treated as About usual (0.03 = 3 points).
    pub const CORRECTION_USUAL: f64 = 0.03;
    /// Session tremor percent change treated as about the same.
    pub const DRIFT_TREMOR_PCT: i32 = 10;
    /// Session settle-time change in ms treated as about the same.
    pub const DRIFT_SETTLE_MS: i32 = 15;
    /// Range-bar half-span as a multiple of the usual delta. The usual
    /// band then sits in the middle third of the track.
    pub const BAR_SPAN_MULT: f64 = 3.0;
}

/// Where a value sits against the player's usual.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Better,
    Usual,
    Worse,
}

/// Placement of the usual band and the current point on a 0..1 bar.
/// Better is on the right.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BarPlace {
    pub point: f32,
    pub band_lo: f32,
    pub band_hi: f32,
}

/// Compare `value` with `usual`. `higher_is_better` is true for SPARC.
pub fn compare(value: f64, usual: f64, usual_delta: f64, higher_is_better: bool) -> Verdict {
    if !value.is_finite() || !usual.is_finite() {
        return Verdict::Usual;
    }
    let signed = if higher_is_better {
        value - usual
    } else {
        usual - value
    };
    if signed > usual_delta {
        Verdict::Better
    } else if signed < -usual_delta {
        Verdict::Worse
    } else {
        Verdict::Usual
    }
}

/// Map a value onto the shared range bar. Better is on the right.
pub fn bar_place(value: f64, usual: f64, usual_delta: f64, higher_is_better: bool) -> BarPlace {
    let delta = usual_delta.abs().max(1e-9);
    let signed = if !value.is_finite() || !usual.is_finite() {
        0.0
    } else if higher_is_better {
        value - usual
    } else {
        usual - value
    };
    let span = delta * provisional::BAR_SPAN_MULT;
    let t = (signed / span).clamp(-1.0, 1.0) as f32;
    let half_band = (0.5 / provisional::BAR_SPAN_MULT) as f32;
    BarPlace {
        point: (0.5 + 0.5 * t).clamp(0.0, 1.0),
        band_lo: 0.5 - half_band,
        band_hi: 0.5 + half_band,
    }
}

pub fn smoothness_words(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Better => "Smoother than usual",
        Verdict::Usual => "About usual",
        Verdict::Worse => "Less smooth than usual",
    }
}

pub fn steadiness_words(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Better => "Steadier than usual",
        Verdict::Usual => "About usual",
        Verdict::Worse => "Less steady than usual",
    }
}

pub fn corrections_words(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Better => "Fewer than usual",
        Verdict::Usual => "About usual",
        Verdict::Worse => "More than usual",
    }
}

/// Short Through-tonight steadiness verdict.
pub fn drift_steadiness_words(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Better => "Steadier",
        Verdict::Usual => "About the same",
        Verdict::Worse => "Less steady",
    }
}

/// Short Through-tonight settle-time verdict. Positive ms is slower.
pub fn drift_settle_words(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Better => "Faster",
        Verdict::Usual => "About the same",
        Verdict::Worse => "Slower",
    }
}

/// Latest-3 vs first-3 tremor percent. Positive means more tremor.
pub fn drift_tremor_verdict(pct: i32) -> Verdict {
    if pct > provisional::DRIFT_TREMOR_PCT {
        Verdict::Worse
    } else if pct < -provisional::DRIFT_TREMOR_PCT {
        Verdict::Better
    } else {
        Verdict::Usual
    }
}

/// Latest-3 vs first-3 settle ms. Positive means slower.
pub fn drift_settle_verdict(ms: i32) -> Verdict {
    if ms > provisional::DRIFT_SETTLE_MS {
        Verdict::Worse
    } else if ms < -provisional::DRIFT_SETTLE_MS {
        Verdict::Better
    } else {
        Verdict::Usual
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mockup_deltas_match_the_provisional_bands() {
        assert_eq!(
            compare(-1.41, -1.40, provisional::SPARC_USUAL, true),
            Verdict::Usual
        );
        assert_eq!(
            compare(-1.38, -1.42, provisional::SPARC_USUAL, true),
            Verdict::Better
        );
        assert_eq!(
            compare(0.06, 0.05, provisional::TREMOR_USUAL, false),
            Verdict::Worse
        );
        assert_eq!(
            compare(0.11, 0.10, provisional::CORRECTION_USUAL, false),
            Verdict::Usual
        );
        assert_eq!(drift_tremor_verdict(18), Verdict::Worse);
        assert_eq!(drift_settle_verdict(32), Verdict::Worse);
        assert_eq!(smoothness_words(Verdict::Better), "Smoother than usual");
        assert_eq!(steadiness_words(Verdict::Worse), "Less steady than usual");
        assert_eq!(corrections_words(Verdict::Usual), "About usual");
        assert_eq!(drift_steadiness_words(Verdict::Worse), "Less steady");
        assert_eq!(drift_settle_words(Verdict::Worse), "Slower");
        assert_eq!(drift_steadiness_words(Verdict::Usual), "About the same");
        assert_eq!(drift_settle_words(Verdict::Usual), "About the same");
    }

    #[test]
    fn better_sits_on_the_right_of_the_range_bar() {
        let smoother = bar_place(-1.38, -1.42, provisional::SPARC_USUAL, true);
        let usual = bar_place(-1.41, -1.40, provisional::SPARC_USUAL, true);
        let less_steady = bar_place(0.06, 0.05, provisional::TREMOR_USUAL, false);
        assert!(smoother.point > 0.5);
        assert!((usual.point - 0.5).abs() < 0.12);
        assert!(less_steady.point < 0.5);
        assert!(smoother.band_lo > 0.3 && smoother.band_hi < 0.7);
        let fewer = bar_place(0.08, 0.12, provisional::CORRECTION_USUAL, false);
        assert!(fewer.point > 0.5);
    }

    #[test]
    fn wording_stays_on_movement() {
        for word in [
            smoothness_words(Verdict::Better),
            steadiness_words(Verdict::Worse),
            corrections_words(Verdict::Better),
            drift_steadiness_words(Verdict::Worse),
            drift_settle_words(Verdict::Worse),
        ] {
            let lower = word.to_ascii_lowercase();
            assert!(!lower.contains("fatigue"));
            assert!(!lower.contains("accuracy"));
            assert!(!lower.contains("overshoot"));
            assert!(!word.contains('\u{2014}'));
            assert!(!word.contains('\u{2013}'));
        }
    }
}
