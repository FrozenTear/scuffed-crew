//! The app's website calls read a capped body. The server here sends more
//! than the cap and never finishes the body, so a read without a cap waits
//! for the rest and runs into the deadline.

use std::io::{Read as _, Write as _};
use std::sync::Arc;
use std::time::Duration;

use crate::setup_guide::{TokenCheckResult, check_token, poll_link, start_link};

/// A website that answers one request with `status` and a body that passes
/// every cap and then stalls. It hangs up when the client does, or after
/// 10 s.
pub(crate) fn stalling_site(status: u16) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let mut buf = [0u8; 4096];
        let _ = stream.read(&mut buf);
        let head = format!("HTTP/1.1 {status} X\r\nConnection: close\r\n\r\n");
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&vec![b' '; 256 * 1024 + 1]);
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("timeout");
        while stream.read(&mut buf).is_ok_and(|n| n > 0) {}
    });
    url
}

pub(crate) async fn in_time<T>(call: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(5), call)
        .await
        .expect("answers without waiting for the rest of the body")
}

#[tokio::test]
async fn sign_in_and_token_check_answers_are_capped() {
    let start = start_link(stalling_site(200), "pc".into(), "1.0".into());
    assert!(in_time(start).await.is_err());
    let poll = poll_link(stalling_site(200), "a".repeat(64));
    assert!(in_time(poll).await.is_err());
    let check = check_token(stalling_site(502), "tok".into());
    assert_eq!(
        in_time(check).await,
        Ok(TokenCheckResult::SiteProblem { status: 502 })
    );
}

#[tokio::test]
async fn the_report_answer_is_capped() {
    let zip = Arc::new(stat_tracker::report::ReportZip {
        bytes: vec![1, 2, 3],
        manifest_json: "{}".into(),
        files: Vec::new(),
        log_text: String::new(),
        images: Vec::new(),
        left_out: Vec::new(),
    });
    let sent = in_time(crate::report::send(stalling_site(413), "tok".into(), zip)).await;
    let crate::report::SendOutcome::Failed(text) = sent else {
        panic!("{sent:?}")
    };
    assert!(text.contains("too large to send"), "{text}");
}

#[tokio::test]
async fn the_season_list_is_capped() {
    let url = crate::seasons::seasons_url_from_server(&stalling_site(200));
    assert!(in_time(crate::seasons::fetch_seasons(url)).await.is_err());
}
