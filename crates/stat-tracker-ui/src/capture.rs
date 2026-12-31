//! One-shot capture preview through the existing capture backends.
//!
//! This is not a software layout `--preview` path and not `preview.rs`.

use image::DynamicImage;
use stat_tracker::capture::{self, CaptureBackend};

#[derive(Debug, Clone)]
pub struct PreviewShot {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub captured_at: String,
}

/// Same 800×450 thumbnail the Dioxus preview used.
pub fn thumbnail_rgba(img: &DynamicImage) -> (u32, u32, Vec<u8>) {
    let thumb = img.thumbnail(800, 450);
    let rgba = thumb.to_rgba8();
    (rgba.width(), rgba.height(), rgba.into_raw())
}

pub fn backend_ready(backend: Option<CaptureBackend>) -> Result<CaptureBackend, String> {
    match backend {
        None => Err("Still looking for a capture method. Try again in a moment".into()),
        Some(CaptureBackend::None) => Err("No capture method is available on this computer".into()),
        Some(b) => Ok(b),
    }
}

pub async fn list_outputs(backend: CaptureBackend) -> Vec<String> {
    capture::list_outputs(backend).await.unwrap_or_default()
}

pub async fn capture_now(
    backend: CaptureBackend,
    output: Option<String>,
    data_dir: std::path::PathBuf,
) -> Result<PreviewShot, String> {
    let backend = backend_ready(Some(backend))?;
    let img = capture::capture_screen_oneshot(&backend, output.as_deref(), &data_dir)
        .await
        .map_err(|e| format!("Capture failed: {e}"))?;
    let (width, height, rgba) = tokio::task::spawn_blocking(move || thumbnail_rgba(&img))
        .await
        .map_err(|e| format!("Could not prepare the preview: {e}"))?;
    Ok(PreviewShot {
        width,
        height,
        rgba,
        captured_at: chrono::Local::now().format("%H:%M:%S").to_string(),
    })
}

pub fn tessdata_installed() -> bool {
    stat_tracker::setup::tessdata_dir()
        .join("koverwatch.traineddata")
        .exists()
}

/// Settings → Install reading model. Puts back the model that ships with
/// the release (READ-1). It never trains on this host: that needs text2image,
/// which hangs or segfaults on most current distros.
pub async fn install_reading_model(install_prefix: std::path::PathBuf) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let dirs = stat_tracker::setup::bundled_tessdata_dirs(Some(&install_prefix));
        let restored = stat_tracker::setup::restore_bundled_koverwatch(
            &dirs,
            &stat_tracker::setup::tessdata_dir(),
        );
        model_install_message(restored, &reinstall_command())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The pinned one-liner for the installed version, which ships the model.
fn reinstall_command() -> String {
    crate::update::install_command_for(None, crate::update::current_version().as_deref())
}

pub(crate) fn model_install_message(
    restored: std::io::Result<stat_tracker::setup::ModelRestore>,
    reinstall: &str,
) -> Result<String, String> {
    use stat_tracker::setup::ModelRestore;
    match restored {
        Ok(ModelRestore::AlreadyCurrent) => {
            Ok("The reading model is installed and matches this release.".into())
        }
        Ok(ModelRestore::Restored { backup: None, .. }) => {
            Ok("Reading model installed from this release.".into())
        }
        Ok(ModelRestore::Restored {
            backup: Some(bak), ..
        }) => Ok(format!(
            "Reading model installed from this release. The one that was there is kept at {}.",
            bak.display()
        )),
        Ok(ModelRestore::NoBundledCopy) => Err(format!(
            "This install has no copy of the reading model to put back. Reinstall the tracker to get it: {reinstall}"
        )),
        Err(e) => Err(format!("Could not install the reading model: {e}")),
    }
}

/// Run `job` on its own thread with a [`ENGINE_STACK_SIZE`] stack and a
/// current-thread runtime, and await its result.
///
/// The jobs below open the embedded SurrealDB store. iced runs tasks on
/// Tokio workers with the 2 MiB default stack, which SurrealDB 4.x (it
/// recurses on the native stack) asks to be 10 MiB. Only these store paths
/// move; the rest of the GUI keeps its threads as they are.
///
/// [`ENGINE_STACK_SIZE`]: stat_tracker::storage::ENGINE_STACK_SIZE
async fn on_store_thread<F, Fut>(job: F) -> Result<String, String>
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<String, String>>,
{
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("store-job".into())
        .stack_size(stat_tracker::storage::ENGINE_STACK_SIZE)
        .spawn(move || {
            let result = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .thread_stack_size(stat_tracker::storage::ENGINE_STACK_SIZE)
                .build()
                .map_err(|e| format!("Could not start the store runtime: {e}"))
                .and_then(|rt| rt.block_on(job()));
            let _ = tx.send(result);
        })
        .map_err(|e| format!("Could not start the store thread: {e}"))?;
    rx.await
        .map_err(|_| "The store thread stopped before it finished".to_string())?
}

/// Wait for the engine to finish its close. Call it at the end of a store
/// job that opened the store, on every path: dropping the store only starts
/// the close, as a task on the job's own runtime. When that runtime ends
/// first, this process keeps SurrealKV's `LOCK`, and the tracker cannot open
/// the store until the app is closed. `false`: it did not close in time.
async fn wait_for_store_close(data_dir: &std::path::Path) -> bool {
    let within = std::time::Duration::from_secs(10);
    let closed = stat_tracker::storage::wait_for_engine_close(data_dir, within).await;
    if !closed {
        tracing::warn!(
            "the store did not finish closing; restart the app if the tracker cannot start"
        );
    }
    closed
}

pub async fn vacuum_store(data_dir: std::path::PathBuf) -> Result<String, String> {
    on_store_thread(move || vacuum_store_here(data_dir)).await
}

async fn vacuum_store_here(data_dir: std::path::PathBuf) -> Result<String, String> {
    if crate::daemon::is_daemon_running(&data_dir) {
        return Err("Stop the tracker before compacting stored data".into());
    }
    let before = stat_tracker::storage::maintain::store_size_bytes(&data_dir);
    let vacuumed = stat_tracker::storage::LocalStore::vacuum(&data_dir).await;
    // A busy store is another process's: it was not opened here.
    if !matches!(&vacuumed, Err(e) if stat_tracker::storage::is_store_busy(e.as_ref())) {
        wait_for_store_close(&data_dir).await;
    }
    let (matches, sessions, _tombstones) =
        vacuumed.map_err(|e| format!("Could not compact stored data: {e}"))?;
    let after = stat_tracker::storage::maintain::store_size_bytes(&data_dir);
    Ok(format!(
        "Compacted {matches} games, {sessions} sessions ({:.1} → {:.1} MB)",
        before as f64 / 1e6,
        after as f64 / 1e6
    ))
}

/// `learned`: also the pictures the tracker learned of the member's name and
/// hero portraits.
pub async fn clear_store(data_dir: std::path::PathBuf, learned: bool) -> Result<String, String> {
    on_store_thread(move || clear_store_here(data_dir, learned)).await
}

async fn clear_store_here(data_dir: std::path::PathBuf, learned: bool) -> Result<String, String> {
    if crate::daemon::is_daemon_running(&data_dir) {
        return Err("Tracker started while confirming. Stop it first".into());
    }
    let opened = stat_tracker::storage::LocalStore::open(&data_dir).await;
    if matches!(&opened, Err(e) if stat_tracker::storage::is_store_busy(e.as_ref())) {
        return Err("Stop the tracker before deleting stored data".into());
    }
    let emptied = match opened {
        Ok(store) => store.clear_all_data().await,
        Err(_) => Ok(()),
    };
    let closed = wait_for_store_close(&data_dir).await;
    let cleared = match emptied {
        // The rows are still there: leave the files too.
        Err(e) if !e.is::<stat_tracker::storage::NotDeleted>() => Err(e.to_string()),
        _ if !closed => Err(
            "The store is still closing, so some match data may still be on this PC. Restart the app, then delete again."
                .into(),
        ),
        // The store folder too, and a second try at what was left.
        _ => stat_tracker::storage::force_clear_data_dir(&data_dir).map_err(|e| e.to_string()),
    };
    let cleared = match (cleared, learned) {
        (cleared, false) => cleared,
        (cleared, true) => match stat_tracker::storage::delete_learned_pictures(&data_dir) {
            Ok(()) => cleared,
            Err(e) => Err(cleared
                .err()
                .map_or(e.to_string(), |first| format!("{first} {e}"))),
        },
    };
    // The screen-share permission goes too, so the next share asks again.
    // Same gate as the store: the daemon is stopped here.
    let token = stat_tracker::capture::remove_restore_token(&data_dir);
    match (cleared, token) {
        (Ok(()), Ok(())) => Ok("All local match data deleted".into()),
        // The matches are already gone, so this is a warning on a finished
        // delete (Ok), and the window still drops its games.
        (Ok(()), Err(e)) => Ok(format!(
            "All local match data deleted, but the screen-share permission could not be removed: {e}"
        )),
        (Err(e), Ok(())) => Err(e),
        (Err(e), Err(token)) => Err(format!(
            "{e} The screen-share permission could not be removed either: {token}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgba};

    /// A store job runs on its own large-stack thread, and a job that dies
    /// is an error for the caller, not a hang.
    #[tokio::test]
    async fn store_jobs_run_on_their_own_thread_and_report_a_dead_one() {
        let name = on_store_thread(|| async {
            Ok(std::thread::current().name().unwrap_or("").to_string())
        })
        .await;
        assert_eq!(name.as_deref(), Ok("store-job"));
        let failed = on_store_thread(|| async { Err("no store".to_string()) }).await;
        assert_eq!(failed, Err("no store".to_string()));
        let dead = on_store_thread(|| async { panic!("job died") }).await;
        assert!(dead.unwrap_err().contains("stopped before it finished"));
    }

    #[test]
    fn missing_bundled_model_names_the_reinstall_command() {
        let err = super::model_install_message(
            Ok(stat_tracker::setup::ModelRestore::NoBundledCopy),
            "curl … | bash",
        )
        .expect_err("nothing to restore");
        assert!(err.contains("Reinstall the tracker"), "{err}");
        assert!(err.ends_with("curl … | bash"), "{err}");
    }

    #[tokio::test]
    async fn install_puts_back_the_bundled_model_without_training() {
        // The live path reads the prefix and the user tessdata dir; this
        // runs the same pieces on temp dirs.
        let prefix = tempfile::tempdir().unwrap();
        let bundle = prefix.path().join("share/scuffed-stat-tracker/tessdata");
        std::fs::create_dir_all(&bundle).unwrap();
        std::fs::write(bundle.join("koverwatch.traineddata"), b"ci").unwrap();
        let user = tempfile::tempdir().unwrap();
        let dirs = stat_tracker::setup::bundled_tessdata_dirs(Some(prefix.path()));
        let msg = super::model_install_message(
            stat_tracker::setup::restore_bundled_koverwatch(&dirs, user.path()),
            "cmd",
        )
        .expect("restored");
        assert_eq!(msg, "Reading model installed from this release.");
        assert_eq!(
            std::fs::read(user.path().join("koverwatch.traineddata")).unwrap(),
            b"ci"
        );
    }

    #[test]
    fn backend_ready_rejects_missing_and_none() {
        assert!(backend_ready(None).is_err());
        assert!(backend_ready(Some(CaptureBackend::None)).is_err());
        assert_eq!(
            backend_ready(Some(CaptureBackend::Wayshot)).unwrap(),
            CaptureBackend::Wayshot
        );
    }

    #[test]
    fn thumbnail_fits_preview_budget() {
        let img = DynamicImage::ImageRgba8(ImageBuffer::<Rgba<u8>, _>::from_pixel(
            1920,
            1080,
            Rgba([1, 2, 3, 255]),
        ));
        let (w, h, rgba) = thumbnail_rgba(&img);
        assert!(w <= 800 && h <= 450, "{w}x{h}");
        assert_eq!(rgba.len(), (w * h * 4) as usize);
    }

    async fn assert_store_is_free(dir: &std::path::Path, after: &str) {
        assert!(
            stat_tracker::storage::wait_for_engine_close(dir, std::time::Duration::ZERO).await,
            "{after}: this process still holds the store's LOCK"
        );
        stat_tracker::storage::LocalStore::open(dir)
            .await
            .unwrap_or_else(|e| panic!("{after}: the tracker cannot open its store: {e}"));
        let closed =
            stat_tracker::storage::wait_for_engine_close(dir, std::time::Duration::from_secs(10));
        assert!(closed.await);
    }

    /// The tracker starts again after a store job while the app stays open,
    /// so a job must not leave the engine's lock behind.
    #[tokio::test]
    async fn store_jobs_leave_the_store_free_for_the_tracker() {
        let dir = tempfile::tempdir().expect("tempdir");
        clear_store(dir.path().to_path_buf(), false)
            .await
            .expect("clear");
        assert_store_is_free(dir.path(), "clear").await;
        vacuum_store(dir.path().to_path_buf())
            .await
            .expect("vacuum");
        assert_store_is_free(dir.path(), "vacuum").await;
        // A dangling link where the compact copy goes: the vacuum opens the
        // store, then fails.
        std::os::unix::fs::symlink("/nonexistent/x", dir.path().join("vacuum.tmp")).unwrap();
        vacuum_store(dir.path().to_path_buf())
            .await
            .expect_err("no place for the copy");
        assert_store_is_free(dir.path(), "failed vacuum").await;
    }

    #[tokio::test]
    async fn clear_store_removes_the_screencast_restore_token() {
        let dir = tempfile::tempdir().expect("tempdir");
        let token = dir.path().join("screencast-restore-token");
        let tmp = dir.path().join("screencast-restore-token.tmp");
        std::fs::write(&token, "tok").unwrap();
        std::fs::write(&tmp, "half").unwrap();
        let backup = dir
            .path()
            .join("stats.surrealkv.pre-timeline-20261029_101500");
        std::fs::create_dir_all(&backup).unwrap();
        std::fs::write(backup.join("db"), "games").unwrap();
        let last_size = dir
            .path()
            .join(stat_tracker::storage::maintain::LAST_VACUUM_SIZE_FILE);
        std::fs::write(&last_size, "33200000").unwrap();
        assert!(stat_tracker::capture::share_restorable(dir.path()));

        clear_store(dir.path().to_path_buf(), false)
            .await
            .expect("clear with the tracker stopped");

        assert!(!stat_tracker::capture::share_restorable(dir.path()));
        assert!(!token.exists(), "restore token left behind");
        assert!(!tmp.exists(), "restore token temp file left behind");
        assert!(!backup.exists(), "the hero-timeline backup holds games too");
        assert!(
            !last_size.exists(),
            "the old store's vacuum size would hold back auto-vacuum"
        );
    }

    #[tokio::test]
    async fn clear_store_counts_a_stuck_token_as_done_with_a_warning() {
        let dir = tempfile::tempdir().expect("tempdir");
        // A directory at the token path makes its removal fail.
        std::fs::create_dir(dir.path().join("screencast-restore-token")).unwrap();
        let tmp = dir.path().join("screencast-restore-token.tmp");
        std::fs::write(&tmp, "half").unwrap();

        let msg = clear_store(dir.path().to_path_buf(), false)
            .await
            .expect("matches are deleted, so the delete is done");
        assert!(msg.contains("could not be removed"), "{msg}");
        assert!(!tmp.exists(), "the .tmp goes even when the token fails");
    }

    fn files_with(dir: &std::path::Path, text: &str) -> Vec<std::path::PathBuf> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                found.extend(files_with(&entry.path(), text));
            } else if kind.is_file() {
                let bytes = std::fs::read(entry.path()).unwrap();
                if bytes.windows(text.len()).any(|w| w == text.as_bytes()) {
                    found.push(entry.path());
                }
            }
        }
        found
    }

    /// S4: the whole data folder, for a store that opens and one that does
    /// not. What is left holds no game, and a leftover is an error.
    #[tokio::test]
    async fn clear_store_leaves_no_copy_of_the_games_and_names_a_leftover() {
        const GAME: &str = "Watchpoint Unforgotten";
        for store_opens in [true, false] {
            let dir = tempfile::tempdir().expect("tempdir");
            let at = |name: &str| dir.path().join(name);
            for folder in [
                "stats.surrealkv.pre-vacuum-20261028_223456",
                "report-kit/s1",
                "commands",
                "debug/poll",
                "training_crops/outbox/map_name",
            ] {
                std::fs::create_dir_all(at(folder)).unwrap();
                std::fs::write(at(folder).join("cmd_1_2.json"), GAME).unwrap();
            }
            for file in ["active_game.json", "stat_reads.json", "matches.jsonl"] {
                std::fs::write(at(file), GAME).unwrap();
            }
            let kept = [
                "training_crops/consent.json",
                "sync_auth.json",
                "ui_state.json",
            ];
            for file in kept {
                std::fs::write(at(file), "a choice").unwrap();
            }
            if !store_opens {
                std::fs::write(at("stats.surrealkv"), GAME).unwrap();
            }
            let outside = tempfile::tempdir().expect("tempdir");
            std::os::unix::fs::symlink(outside.path(), at("shadow")).unwrap();

            let error = clear_store(dir.path().to_path_buf(), false)
                .await
                .expect_err("the link is left");
            assert!(error.contains("shadow (a link, not followed)"), "{error}");
            assert!(!error.contains("surrealkv"), "{error}");

            assert_eq!(
                files_with(dir.path(), GAME),
                Vec::<std::path::PathBuf>::new()
            );
            assert!(!at("stats.surrealkv").exists());
            for file in kept {
                assert!(at(file).exists(), "{file}");
            }
        }
    }

    /// The box in the confirmation. Files next to the two folders stay.
    #[tokio::test]
    async fn clear_store_deletes_the_learned_pictures_only_when_asked() {
        let dir = tempfile::tempdir().expect("tempdir");
        let private = dir.path().join("private");
        let folders = [
            stat_tracker::detect::own_row::seed_dir(dir.path()),
            stat_tracker::detect::hud_own_hero::cache_dir(dir.path()),
        ];
        for folder in &folders {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join("learned"), "x").unwrap();
        }
        std::fs::write(private.join("notes.txt"), "x").unwrap();
        let clear = |learned| clear_store(dir.path().to_path_buf(), learned);
        clear(false).await.expect("clear");
        assert!(folders.iter().all(|f| f.join("learned").exists()));
        clear(true).await.expect("clear");
        assert!(folders.iter().all(|f| !f.exists()));
        assert!(private.join("notes.txt").exists());

        // A link is not followed, and the member is told.
        std::fs::remove_dir_all(&private).unwrap();
        let outside = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(outside.path().join("own-name")).unwrap();
        std::os::unix::fs::symlink(outside.path(), &private).unwrap();
        let error = clear(true).await.expect_err("a link");
        assert!(error.contains("private (a link, not followed)"), "{error}");
        assert!(outside.path().join("own-name").exists());
    }

    #[tokio::test]
    async fn clear_store_does_not_wipe_a_locked_store() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _held = stat_tracker::storage::LocalStore::open(dir.path())
            .await
            .expect("open");
        std::fs::write(dir.path().join("live_snapshot.json"), "{}").unwrap();
        std::fs::write(dir.path().join("screencast-restore-token"), "tok").unwrap();
        let err = clear_store(dir.path().to_path_buf(), false)
            .await
            .expect_err("locked store");
        assert!(
            err.contains("Stop the tracker"),
            "busy lock must not be treated as a corrupt store: {err}"
        );
        assert!(
            dir.path().join("stats.surrealkv").exists(),
            "force-clear must not run while the store lock is held"
        );
        assert!(dir.path().join("live_snapshot.json").exists());
        assert!(
            stat_tracker::capture::share_restorable(dir.path()),
            "a refused delete keeps the screen-share permission"
        );
    }
}
