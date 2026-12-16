//! Standalone harness that compiles the tracker's own portrait matcher
//! () and scoreboard geometry () from a
//! read-only checkout of FrozenTear/scuffed-crew at wip/0.7 62b3ab3b.
//! Research example for issue 780. Not product code.
#![allow(dead_code, unused_imports)]
pub mod frame {
    #[path = "../../../../../crates/stat-tracker/src/frame/geometry.rs"]
    pub mod geometry;
}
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
pub mod shadow {
    #[path = "../../../../../crates/stat-tracker/src/shadow/heroes.rs"]
    pub mod heroes;
}
