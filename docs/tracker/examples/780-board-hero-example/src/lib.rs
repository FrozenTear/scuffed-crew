//! Standalone harness that compiles the tracker's own portrait matcher
//! (shadow/heroes.rs) and scoreboard geometry (frame/geometry.rs) from a
//! read-only checkout of FrozenTear/scuffed-crew at wip/0.7 62b3ab3b.
//! Research example for issue 780. Not product code.
#![allow(dead_code, unused_imports)]
// The re-exported stat-tracker files carry internal #[cfg(test)] suites that
// depend on stat-tracker-only fixtures and run under `scuffed-stat-tracker`.
// Skip them if Cargo explicitly compiles this library target with `cfg(test)`
// (e.g. `cargo check --all-targets`); binaries and their tests link the normal
// library where `cfg(test)` is false.
#[cfg(not(test))]
#[path = "."]
pub mod frame {
    #[path = "../../../../../crates/stat-tracker/src/frame/geometry.rs"]
    pub mod geometry;
}
#[cfg(not(test))]
pub mod ocr {
    pub mod preprocess {
        pub use crate::frame::geometry::*;
    }
}
pub mod packs {
    pub mod layout {
        pub const TEMPLATE_SUBDIR: &str = "templates/heroes";
        pub const TEMPLATE_SUBDIR_V2: &str = "templates/heroes-v2";
        pub const TEMPLATE_SUBDIR_V2_1080: &str = "templates/heroes-v2-1080";
    }
}
#[cfg(not(test))]
#[path = "."]
pub mod shadow {
    #[path = "../../../../../crates/stat-tracker/src/shadow/heroes.rs"]
    pub mod heroes;
}
