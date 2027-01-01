//! What the daemon keeps out of its log: the board's text, which is mostly
//! other players' names, and a login in the website URL.

use std::sync::{Arc, Mutex};

use crate::{main_tests::*, *};

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Log {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Log {
    /// This thread's info lines go here while the guard lives.
    fn start(&self) -> tracing::subscriber::DefaultGuard {
        let log = self.clone();
        let sub = tracing_subscriber::fmt()
            .with_writer(move || log.clone())
            .with_ansi(false)
            .with_max_level(tracing::Level::INFO)
            .finish();
        let guard = tracing::subscriber::set_default(sub);
        tracing::callsite::rebuild_interest_cache();
        guard
    }

    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

#[tokio::test]
async fn a_tab_logs_the_length_of_the_board_text_and_not_the_text() {
    let _serial = INJECTED_CAPTURE_SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let ctx = o8_ctx(dir.path(), false).await;
    let active = game(detect::MatchOutcome::Unknown, None, test_now());
    let mut analysis = o8_analysis(Some("ana"), None);
    let raw_text = "QXSTRANGER 12 4 3\nQXOTHERTEAM 9 2".to_string();
    let len = raw_text.len();
    analysis.ocr = Ok(ocr::OcrResult {
        raw_text,
        confidence: 80,
    });
    *INJECTED_CAPTURE.lock().unwrap() = Some(InjectedCapture {
        analysis,
        board: None,
    });
    let log = Log::default();
    let guard = log.start();
    let req = build_capture_request(&active, true, test_now());
    handle_capture(&ctx, req).await.unwrap();
    drop(guard);
    let text = log.text();
    let line = text.lines().find(|l| l.contains("OCR result"));
    let line = line.unwrap_or_else(|| panic!("the line stays:\n{text}"));
    assert!(line.contains(&format!("text_len={len}")), "{line}");
    assert!(!text.contains("QXSTRANGER"), "{text}");
    assert!(!text.contains("QXOTHERTEAM"), "{text}");
}

#[test]
fn a_refused_website_url_is_logged_without_its_login() {
    let log = Log::default();
    let _guard = log.start();
    let sync = config::SyncConfig::new("http://bob:hunter2@crew.example", "tok-secret");
    assert!(open_sync_client(Some(&sync)).is_none());
    let text = log.text();
    assert!(text.contains("server_url=http://crew.example/"), "{text}");
    for secret in ["bob", "hunter2", "tok-secret"] {
        assert!(!text.contains(secret), "{text}");
    }
}
