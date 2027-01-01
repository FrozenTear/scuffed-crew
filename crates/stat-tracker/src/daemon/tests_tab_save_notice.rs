//! The app is told when Tabs are read but cannot be saved.

/// `apply_capture_report` is where every Tab ends, and it counts the Tab
/// before anything else can return. Checked in the source: the count is
/// process-wide, and other tests here save Tabs at the same time. What the
/// count does is in `capture/tests_health.rs`.
#[test]
fn every_tab_report_is_counted_first() {
    let body: String = crate::main_tests::source_text::fn_source("apply_capture_report")
        .split_whitespace()
        .collect();
    let count = body
        .find(
            "match&result{Err(e)=>capture::note_tab_failed(e,now),\
             Ok(report)ifreport.recorded=>capture::note_tab_saved(),Ok(_)=>{}}",
        )
        .expect("the Tab is counted");
    assert!(count < body.find("matchresult{").expect("the report is applied"));
    assert!(!body[..count].contains("return"), "{}", &body[..count]);
    // The grab's own error is told apart by how it starts.
    let grab: String = crate::main_tests::source_text::fn_source("handle_capture")
        .split_whitespace()
        .collect();
    assert!(grab.contains(".context(capture::GRAB_FAILED)"));
}
