//! Rank-v1 wiring frame sizes: 16:9 at 1080p or 1440p are read, and every
//! other size gets a warning that names why.

use super::unsupported_size_warning;
use stat_tracker::shadow::rank::game::reads_frame_size;

#[test]
fn supported_16_9_sizes_have_no_size_warning() {
    for (w, h) in [(1920, 1080), (2560, 1440), (1884, 1060), (2524, 1420)] {
        assert!(reads_frame_size(w, h), "{w}x{h}");
        assert_eq!(unsupported_size_warning(w, h), None, "{w}x{h}");
    }
}

#[test]
fn ultrawide_and_16_10_warn_that_the_rank_ui_is_unverified() {
    for (w, h) in [(2560, 1080), (3440, 1440), (2560, 1600), (1920, 1200)] {
        assert!(!reads_frame_size(w, h), "{w}x{h}");
        let msg = unsupported_size_warning(w, h).expect("a warning");
        assert!(msg.contains("not 16:9"), "{w}x{h}: {msg}");
        assert!(msg.contains("Ultrawide and 16:10"), "{w}x{h}: {msg}");
        assert!(msg.contains("logged once per run"), "{w}x{h}: {msg}");
    }
}

#[test]
fn a_few_rows_short_of_16_9_warns_as_a_non_16_9_client_frame() {
    for (w, h) in [(1920, 1060), (2560, 1420)] {
        assert!(!reads_frame_size(w, h), "{w}x{h}");
        let msg = unsupported_size_warning(w, h).expect("a warning");
        assert!(msg.contains("non-16:9 client"), "{w}x{h}: {msg}");
        assert!(msg.contains("logged once per run"), "{w}x{h}: {msg}");
        assert!(!msg.contains("Ultrawide and 16:10"), "{w}x{h}: {msg}");
    }
}

#[test]
fn other_16_9_heights_warn_that_only_1080p_and_1440p_are_read() {
    for (w, h) in [(1280, 720), (3840, 2160), (1600, 900)] {
        assert!(!reads_frame_size(w, h), "{w}x{h}");
        let msg = unsupported_size_warning(w, h).expect("a warning");
        assert!(msg.contains("1080p or 1440p"), "{w}x{h}: {msg}");
        assert!(msg.contains("logged once per run"), "{w}x{h}: {msg}");
    }
    let zero = unsupported_size_warning(0, 0).expect("a warning");
    assert!(zero.contains("1080p or 1440p"), "{zero}");
}
