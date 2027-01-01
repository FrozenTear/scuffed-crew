//! The running tracker follows the website link in config.toml: Sign out
//! stops the uploads, and a token saved later is used without a restart.

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::{main_tests::*, *};

/// Write `[sync]` the way the app saves it, in a new file each time.
fn save_link(dir: &Path, pair: Option<(&str, &str)>) -> PathBuf {
    let path = dir.join("config.toml");
    let config = config::Config {
        sync: pair.map(|(url, token)| config::SyncConfig::new(url, token)),
        ..config::Config::default()
    };
    config.save_at(&path).unwrap();
    path
}

fn link_to(url: &str, token: &str, live_upload: bool) -> SyncLink {
    let saved = Some(config::SyncConfig::new(url, token));
    SyncLink::new(open_sync_client(saved.as_ref()), saved, live_upload)
}

fn token(client: Option<sync::SyncClient>) -> Option<String> {
    client.map(|c| c.credentials().token)
}

const SITE: &str = "https://crew.example";

#[test]
fn a_look_finds_sign_out_sign_in_and_another_token() {
    let dir = tempfile::tempdir().unwrap();
    let path = save_link(dir.path(), Some((SITE, "old")));
    let link = link_to(SITE, "old", true);
    assert_eq!(link.look(&path), LinkChange::Same);

    save_link(dir.path(), None);
    assert_eq!(link.look(&path), LinkChange::SignedOut);
    assert!(link.client().is_none() && link.uploads().is_none());
    assert_eq!(link.look(&path), LinkChange::Same, "said once");

    save_link(dir.path(), Some((SITE, "new")));
    assert_eq!(link.look(&path), LinkChange::NewPair);
    assert_eq!(token(link.uploads()).as_deref(), Some("new"));

    save_link(dir.path(), Some((SITE, "third")));
    assert_eq!(link.look(&path), LinkChange::NewPair);
    assert_eq!(token(link.client()).as_deref(), Some("third"));

    // The token never goes to an unsafe URL.
    save_link(dir.path(), Some(("http://crew.example", "third")));
    assert_eq!(link.look(&path), LinkChange::SignedOut);
    assert!(link.client().is_none());
}

/// A file that is gone or broken does not say that the member signed out.
#[test]
fn a_file_that_cannot_be_read_keeps_the_link() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let link = link_to(SITE, "tok", true);
    assert_eq!(link.look(&path), LinkChange::Same);
    std::fs::write(&path, "[sync\n").unwrap();
    assert_eq!(link.look(&path), LinkChange::Same);
    assert_eq!(token(link.uploads()).as_deref(), Some("tok"));
    // It is read again once it is whole.
    std::fs::remove_file(&path).unwrap();
    save_link(dir.path(), None);
    assert_eq!(link.look(&path), LinkChange::SignedOut);
}

/// The reader packs follow the link too, also with uploads off.
#[test]
fn uploads_off_stays_off_and_the_packs_client_follows() {
    let dir = tempfile::tempdir().unwrap();
    let path = save_link(dir.path(), Some((SITE, "new")));
    let link = link_to(SITE, "old", false);
    assert!(link.uploads().is_none());
    assert_eq!(link.look(&path), LinkChange::NewPair);
    assert!(link.uploads().is_none());
    assert_eq!(token(link.client()).as_deref(), Some("new"));
}

/// Everything one test needs around [`follow_saved_sync`], with one game
/// that waits for its upload.
struct Rig {
    dir: tempfile::TempDir,
    store: storage::LocalStore,
    backoff: Arc<std::sync::Mutex<sync::SyncBackoff>>,
    sync_task: Option<tokio::task::JoinHandle<()>>,
    site: TcpListener,
    url: String,
}

impl Rig {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = storage::LocalStore::open(&dir.path().join("data"))
            .await
            .unwrap();
        store
            .insert_match(test_match("s1", "victory"))
            .await
            .unwrap();
        let site = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}", site.local_addr().unwrap().port());
        Self {
            dir,
            store,
            backoff: Arc::new(std::sync::Mutex::new(sync::SyncBackoff::default())),
            sync_task: None,
            site,
            url,
        }
    }

    fn follow(&mut self, link: &SyncLink) {
        follow_saved_sync(
            link,
            &self.dir.path().join("config.toml"),
            &mut self.sync_task,
            &self.backoff,
            &self.store,
            self.dir.path(),
        );
    }

    fn upload(&mut self, link: &SyncLink) {
        schedule_store_sync(
            &mut self.sync_task,
            &self.backoff,
            &self.store,
            link.uploads().as_ref(),
            self.dir.path(),
            None,
        );
    }

    /// Whether a request is waiting at the site.
    fn asked(&self) -> bool {
        self.site.set_nonblocking(true).unwrap();
        let asked = self.site.accept().is_ok();
        self.site.set_nonblocking(false).unwrap();
        asked
    }

    async fn unsent(&self) -> usize {
        self.store.get_unsynced().await.unwrap().len()
    }
}

#[tokio::test]
async fn after_sign_out_a_finished_game_is_not_uploaded() {
    let mut rig = Rig::new().await;
    let link = link_to(&rig.url, "tok", true);
    save_link(rig.dir.path(), None);
    rig.follow(&link);
    rig.upload(&link);
    rig.sync_task.take().unwrap().await.unwrap();
    assert!(!rig.asked(), "nothing goes to the site");
    assert_eq!(rig.unsent().await, 1, "the game stays queued here");
}

/// The upload that runs at the moment of Sign out ends with it.
#[tokio::test]
async fn sign_out_stops_an_upload_that_is_running() {
    let mut rig = Rig::new().await;
    let link = link_to(&rig.url, "tok", true);
    rig.upload(&link);
    // The site takes the connection and never answers.
    let site = rig.site.try_clone().unwrap();
    let held = tokio::task::spawn_blocking(move || site.accept().unwrap())
        .await
        .unwrap();
    save_link(rig.dir.path(), None);
    rig.follow(&link);
    let task = rig.sync_task.take().unwrap();
    let ended = tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("stopped, not waited out");
    assert!(ended.unwrap_err().is_cancelled());
    drop(held);
    assert_eq!(rig.unsent().await, 1);
}

/// A tracker that started without a token takes the one the setup guide
/// saves, and so does one whose old token was refused.
#[tokio::test]
async fn a_token_saved_later_uploads_the_waiting_games() {
    for refused in [false, true] {
        let mut rig = Rig::new().await;
        let link = if refused {
            rig.backoff.lock().unwrap().record_auth_rejected();
            link_to(&rig.url, "old", true)
        } else {
            SyncLink::off()
        };
        save_link(rig.dir.path(), Some((&rig.url, "new")));
        rig.follow(&link);
        let site = rig.site.try_clone().unwrap();
        let server = std::thread::spawn(move || {
            let (mut sock, _) = site.accept().unwrap();
            sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let request = read_http_request(&mut sock);
            let body = serde_json::to_string(&upload_ok()).unwrap();
            let answer = format!(
                "HTTP/1.1 200 X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            std::io::Write::write_all(&mut sock, answer.as_bytes()).unwrap();
            request.to_ascii_lowercase()
        });
        let task = rig.sync_task.take().expect("an upload at once");
        tokio::time::timeout(Duration::from_secs(10), task)
            .await
            .unwrap()
            .unwrap();
        let request = server.join().unwrap();
        assert!(request.contains("authorization: bearer new"), "{request}");
        assert_eq!(rig.unsent().await, 0);
        // The same file again starts nothing.
        rig.follow(&link);
        assert!(rig.sync_task.is_none());
    }
}

/// The whole request, so closing the socket never resets it.
fn read_http_request(sock: &mut std::net::TcpStream) -> String {
    let (mut got, mut buf) = (Vec::new(), [0u8; 8192]);
    loop {
        let n = std::io::Read::read(sock, &mut buf).unwrap();
        got.extend_from_slice(&buf[..n]);
        let text = String::from_utf8_lossy(&got).into_owned();
        let length = text
            .to_ascii_lowercase()
            .split("content-length: ")
            .nth(1)
            .and_then(|rest| rest.lines().next()?.trim().parse::<usize>().ok())
            .unwrap_or(0);
        let end = text.find("\r\n\r\n").map(|at| at + 4 + length);
        if n == 0 || end.is_some_and(|end| got.len() >= end) {
            return text;
        }
    }
}

/// A training crop pass does not go on after Sign out, or with the old pair
/// after another website or token was saved.
#[tokio::test]
async fn sign_out_or_another_pair_stops_a_running_training_pass() {
    let client =
        |url: &str, token: &str| sync::SyncClient::new(config::SyncConfig::new(url, token));
    for (now, stops) in [
        (None, true),
        (Some(client(SITE, "new")), true),
        (Some(client("https://other.example", "old")), true),
        (Some(client(SITE, "old")), false),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut training = TrainingSched::default();
        training.set_pass(
            tokio::spawn(std::future::pending()),
            config::SyncConfig::new(SITE, "old"),
        );
        // Also while stats sync is paused on the old token.
        training.tick(now.as_ref(), true, dir.path(), Instant::now());
        let pass = training.take_task().expect("the pass");
        let wait = Duration::from_millis(if stops { 5000 } else { 100 });
        match tokio::time::timeout(wait, pass).await {
            Ok(ended) => assert!(stops && ended.unwrap_err().is_cancelled()),
            Err(_) => assert!(!stops, "stopped, not waited out"),
        }
    }
}

/// The loop looks on every command tick and before an upload at exit, and
/// the reader pack job asks the link, not the client from start.
#[test]
fn the_daemon_takes_every_client_from_the_link() {
    let run_loop = fn_source("run_loop");
    assert_eq!(run_loop.matches("follow_saved_sync(").count(), 1);
    assert_eq!(run_loop.matches(".uploads_at_exit()").count(), 3);
    let top = run_loop.find("\n    loop {").expect("the loop");
    assert!(
        run_loop[top..].starts_with("\n    loop {\n        let uploads = ctx.sync_link.uploads();")
    );
    assert!(fn_source("run").contains("pack_credentials(&data_dir, &link.client()?)"));
}
