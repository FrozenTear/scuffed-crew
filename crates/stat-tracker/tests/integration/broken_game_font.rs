//! A damaged game-font model must not turn off every read: `eng` reads.

use crate::common;

#[test]
fn a_damaged_game_font_model_falls_back_to_eng() {
    // Alone: it points the data folder of the whole process elsewhere.
    if !common::own_process(
        module_path!(),
        "a_damaged_game_font_model_falls_back_to_eng",
    ) {
        return;
    }
    let cell = image::open(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("test-data/real-cells/dorado_purple_elims_white13.png"),
    )
    .expect("cell fixture");
    let data = tempfile::tempdir().expect("tempdir");
    let models = data.path().join("scuffed-stat-tracker/tessdata");
    std::fs::create_dir_all(&models).expect("models folder");
    std::fs::write(
        models.join("koverwatch.traineddata"),
        b"<html>not a model</html>",
    )
    .expect("damaged model");
    // SAFETY: this process runs this one test, and no read has started.
    unsafe { std::env::set_var("XDG_DATA_HOME", data.path()) };

    for _ in 0..2 {
        let read = stat_tracker::ocr::recognize_region(&cell).expect("eng reads the cell");
        assert_eq!(read.trim(), "13");
    }
}
