//! The crop and resize of a portal screenshot run off the runtime and give
//! the same picture as before.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use image::{DynamicImage, Rgb, RgbImage};

use super::super::geom::OutputRect;
use super::{crop_off_the_runtime, crop_to_output};

/// A 1.25 scale laptop left of a 1.0 scale monitor, at a tenth of the real
/// sizes: the portal draws both at 1.25, so DP-1 is resized back.
fn outputs() -> Vec<OutputRect> {
    let output = |name: &str, x, size: (u32, u32), real: (u32, u32)| OutputRect {
        name: name.to_string(),
        x,
        y: 0,
        width: size.0,
        height: size.1,
        real_width: real.0,
        real_height: real.1,
    };
    vec![
        output("eDP-1", 0, (160, 100), (200, 125)),
        output("DP-1", 160, (192, 108), (192, 108)),
    ]
}

fn desktop() -> DynamicImage {
    DynamicImage::ImageRgb8(RgbImage::from_fn(440, 135, |x, y| {
        Rgb([(x * 7) as u8, (y * 5) as u8, (x ^ y) as u8])
    }))
}

#[tokio::test]
async fn the_crop_is_the_same_picture_as_on_the_runtime_thread() {
    for name in [Some("DP-1"), Some("eDP-1"), None] {
        let old = crop_to_output(desktop(), &outputs(), name).unwrap();
        let (new, _, _) = crop_off_the_runtime(desktop(), outputs(), name)
            .await
            .unwrap();
        assert!(old == new.unwrap(), "{name:?}");
    }
    let resized = crop_to_output(desktop(), &outputs(), Some("DP-1")).unwrap();
    assert_eq!((resized.width(), resized.height()), (192, 108));
}

/// One runtime thread: the other task gets a turn during the crop only when
/// the crop is not done on that thread.
#[tokio::test]
async fn other_tasks_run_during_the_crop() {
    let ran = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&ran);
    tokio::spawn(async move { seen.store(true, Ordering::SeqCst) });
    let _ = crop_off_the_runtime(desktop(), outputs(), Some("DP-1"))
        .await
        .unwrap();
    assert!(ran.load(Ordering::SeqCst), "the crop held the runtime");
}
