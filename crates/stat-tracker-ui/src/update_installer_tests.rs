use super::*;
use crate::update::INSTALL_LOG;
use std::path::PathBuf;

#[tokio::test]
async fn installer_output_goes_to_the_log_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let log = dir.path().join(INSTALL_LOG);
    let mut cmd = tokio::process::Command::new("bash");
    cmd.arg("-c").arg("echo to-stdout; echo to-stderr >&2");
    let status = run_logged(cmd, &log).await.expect("ran");
    assert!(status.success());
    let text = std::fs::read_to_string(&log).expect("log");
    assert!(text.contains("to-stdout"), "{text}");
    assert!(text.contains("to-stderr"), "{text}");
}

fn process_gone(pid: u32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Err(_) => true,
        // `pid (comm) Z ...`: dead, waiting to be reaped.
        Ok(stat) => stat
            .rsplit_once(") ")
            .is_some_and(|(_, rest)| rest.starts_with('Z')),
    }
}

/// The timeout drops the install future. That must kill the installer's
/// children too (curl), not only bash.
#[tokio::test]
async fn dropping_the_installer_kills_its_children() {
    let dir = tempfile::tempdir().expect("tempdir");
    let log = dir.path().join(INSTALL_LOG);
    let pidfile = dir.path().join("child.pid");
    let mut cmd = tokio::process::Command::new("bash");
    cmd.arg("-c").arg(format!(
        "sleep 60 & echo $! > '{}'; wait",
        pidfile.display()
    ));
    // Boxed so `drop` below really drops the future (a stack pin would
    // only drop the reference).
    let mut run = Box::pin(run_logged(cmd, &log));
    let mut child_pid = None;
    for _ in 0..200 {
        tokio::select! {
            _ = &mut run => panic!("the installer exited early"),
            _ = tokio::time::sleep(Duration::from_millis(10)) => {}
        }
        if let Some(pid) = std::fs::read_to_string(&pidfile)
            .ok()
            .and_then(|t| t.trim().parse::<u32>().ok())
        {
            child_pid = Some(pid);
            break;
        }
    }
    let pid = child_pid.expect("the child wrote its pid");
    assert!(!process_gone(pid), "the child runs before the drop");
    drop(run);
    let mut gone = false;
    for _ in 0..300 {
        if process_gone(pid) {
            gone = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(gone, "child {pid} outlived the dropped installer");
}

#[test]
fn the_work_dir_is_new_and_private() {
    let (one, two) = (work_dir().unwrap(), work_dir().unwrap());
    assert_ne!(one.path(), two.path());
    let mode = std::fs::metadata(one.path()).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700, "only this user can look inside");
    // The name other app versions look for.
    let name = one.path().file_name().unwrap().to_string_lossy();
    let pid = std::process::id();
    assert!(
        name.starts_with(&format!("sst-gui-update-{pid}-")),
        "{name}"
    );
}

/// Serves `body` once as bootstrap.sh and returns its URL.
fn serve(body: &'static str) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/bootstrap.sh", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = stream.read(&mut [0; 4096]);
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
    });
    url
}

/// Runs both halves of an update with `body` as the release's bootstrap.sh.
async fn both_halves(body: &'static str) -> (Result<(), String>, Result<String, String>, String) {
    let work = work_dir().unwrap();
    let script = work.path().join("bootstrap.sh");
    let log = work.path().join(INSTALL_LOG);
    std::fs::write(&log, "an older update\n").unwrap();
    let prefix = PathBuf::from("/nonexistent/prefix");
    let download = download(&serve(body), &script, "0.9.0", &prefix, &log).await;
    let lock = InstallLock::take(&prefix).await.unwrap();
    let tag = "stat-tracker-v0.9.0";
    let install = install(&script, "0.9.0", &prefix, tag, &log, false, &lock).await;
    let text = std::fs::read_to_string(&log).unwrap();
    (download, install, text)
}

#[tokio::test]
async fn the_script_runs_once_to_download_and_once_to_install() {
    let (download, install, log) =
        both_halves("echo \"step ${STAT_TRACKER_STEP-none} in ${STAT_TRACKER_DIR##*/}\"").await;
    download.unwrap();
    assert_eq!(
        install.unwrap(),
        "Installed stat-tracker-v0.9.0. step install in dl"
    );
    assert_eq!(log, "step download in dl\nstep install in dl\n");
}

/// Told to run half of its work, an older script would do all of it with the
/// tracker running.
#[tokio::test]
async fn a_release_without_the_two_halves_only_runs_for_the_install() {
    let (download, install, log) = both_halves("echo all at once").await;
    download.unwrap();
    install.unwrap();
    assert_eq!(log, "all at once\n");
}

#[tokio::test]
async fn a_failed_download_gives_the_scripts_last_line() {
    let (download, _, _) =
        both_halves("echo \"$STAT_TRACKER_STEP: sha256 mismatch\"; exit 1").await;
    let err = download.unwrap_err();
    assert!(err.starts_with("Could not download the update"), "{err}");
    assert!(err.contains("download: sha256 mismatch"), "{err}");
}
