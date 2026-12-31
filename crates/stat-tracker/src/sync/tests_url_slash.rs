//! A Website URL that ends in a slash (or has spaces around it) still gives
//! every request its plain `/api/...` path. The site does not take
//! `//api/...` as an API path, so an upload there fails.

use scuffed_types::api::training_crops::TrainingCropUploadMeta;

use crate::config::Config;

use super::*;

/// The path of each request, until `count` came or 3 seconds passed without
/// one. Every request is answered 404, so no caller goes on to a second one.
fn paths_seen(
    listener: std::net::TcpListener,
    count: usize,
) -> std::thread::JoinHandle<Vec<String>> {
    listener.set_nonblocking(true).expect("nonblocking");
    std::thread::spawn(move || {
        let mut paths = Vec::new();
        let mut deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while paths.len() < count && std::time::Instant::now() < deadline {
            let Ok((mut sock, _)) = listener.accept() else {
                std::thread::sleep(std::time::Duration::from_millis(5));
                continue;
            };
            sock.set_nonblocking(false).ok();
            sock.set_read_timeout(Some(std::time::Duration::from_secs(2)))
                .ok();
            let mut got = Vec::new();
            let mut buf = [0u8; 4096];
            while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                match std::io::Read::read(&mut sock, &mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => got.extend_from_slice(&buf[..n]),
                }
            }
            let _ = std::io::Write::write_all(
                &mut sock,
                b"HTTP/1.1 404 no\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
            let head = String::from_utf8_lossy(&got).into_owned();
            paths.push(head.split(' ').nth(1).unwrap_or_default().to_string());
            deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        }
        paths
    })
}

/// The client the tracker makes from a `config.toml` holding `url`.
fn client_from_file(url: &str) -> SyncClient {
    let text = format!("data_dir = \"/tmp\"\n[sync]\nserver_url = \"{url}\"\ntoken = \"tok\"\n");
    let config = Config::parse_file_contents(&text).expect("config");
    SyncClient::try_new(config.sync.expect("sync on")).expect("loopback URL")
}

#[tokio::test]
async fn every_request_has_its_plain_path_when_the_saved_url_ends_in_a_slash() {
    for tail in ["", "/", "// "] {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let port = listener.local_addr().expect("addr").port();
        let server = paths_seen(listener, 8);
        let client = client_from_file(&format!("http://127.0.0.1:{port}{tail}"));
        let creds = client.credentials();
        let crop = QueuedCrop {
            id: "0a".to_string(),
            png: Vec::new(),
            meta: TrainingCropUploadMeta::default(),
        };

        let _ = client.fetch_daemon_config().await;
        let _ = client.fetch_stats_visibility().await;
        let _ = client.fetch_hero_icon_consent().await;
        let _ = client.upload_matches(&[], &[]).await;
        let _ = client.fetch_training_consent().await;
        let _ = client
            .upload_training_crops(&creds, UploadKind::MapName, &[crop])
            .await;
        let _ = client.delete_training_crop(&creds, "0a").await;
        let _ = client.delete_own_training_crops().await;

        assert_eq!(
            server.join().expect("server"),
            [
                "/api/stats/daemon-config",
                "/api/stats/daemon-config",
                "/api/training-crops/consent",
                "/api/stats/upload",
                "/api/training-crops/consent",
                "/api/training-crops?kind=map_name",
                "/api/training-crops/0a",
                "/api/training-crops/mine",
            ],
            "URL ending in {tail:?}"
        );
    }
}

/// A pause written before URLs were normalised names the URL as it was
/// typed. The same token on the same site is still refused.
#[test]
fn a_pause_recorded_with_a_slash_still_matches() {
    let dir = tempfile::tempdir().expect("tempdir");
    write_auth_pause(dir.path(), "https://crew.example/", "old-token").unwrap();
    assert!(auth_pause_matches(
        dir.path(),
        "https://crew.example",
        "old-token"
    ));
    assert!(!auth_pause_matches(
        dir.path(),
        "https://crew.example",
        "new-token"
    ));
}
