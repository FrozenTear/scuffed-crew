//! Loading and saving `config.toml`: the CLI/env overlay of [`Config::load`],
//! the file path, and the owner-only atomic write.

use super::{Config, SyncConfig};

/// The tracker's argument for a data folder other than the one in
/// config.toml.
pub const DATA_DIR_FLAG: &str = "--data-dir";

/// The folder [`DATA_DIR_FLAG`] names in `args`, if any. The app and the
/// tracker spell the argument the same.
pub fn data_dir_arg(
    args: impl IntoIterator<Item = std::ffi::OsString>,
) -> Option<std::path::PathBuf> {
    let mut args = args.into_iter().skip_while(|arg| arg != DATA_DIR_FLAG);
    args.nth(1).filter(|dir| !dir.is_empty()).map(Into::into)
}

impl Config {
    /// Load config from file, then overlay CLI args / env vars.
    ///
    /// CLI args take precedence over the file. If a token/server are supplied
    /// without a pre-existing config file, the resolved config is written back
    /// so the user doesn't have to pass flags on every start.
    pub fn load() -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let config_dir = dirs::config_dir()
            .ok_or("no config directory found")?
            .join("scuffed-stat-tracker");

        let config_path = config_dir.join("config.toml");

        let mut config = Self::read_at(&config_path)?;
        config.overlay_sync(&config_path);

        // Auto-save if we built a usable sync config from CLI args and there was
        // no file yet, avoids requiring flags on every subsequent start.
        if !config_path.exists()
            && let Some(sync) = &config.sync
            && !sync.server_url.is_empty()
            && !sync.token.is_empty()
        {
            match config.save() {
                Ok(()) => {
                    tracing::info!(path = %config_path.display(), "wrote initial config.toml")
                }
                Err(e) => tracing::warn!(error = %e, "failed to write initial config.toml"),
            }
        }

        config.overlay_run_env();
        Ok(config)
    }

    /// `self`, the file at `config_path` as written, with the CLI / env
    /// overlay of [`Self::load`] on top: the sync token and server, debug
    /// images and OCR workers. Unlike `load` it never writes the file. The
    /// desktop app shows and acts on this config and saves against the file
    /// as written, so an override is never stored by a save.
    pub fn with_env_overlay(mut self, config_path: &std::path::Path) -> Self {
        self.overlay_sync(config_path);
        self.overlay_run_env();
        self
    }

    /// Which settings the CLI / env overlay of [`Self::load`] sets in this
    /// process, so Settings can mark them as set outside the app.
    pub fn env_overlay() -> EnvOverlay {
        EnvOverlay {
            token: Self::cli_or_env("--token", "SCUFFED_TOKEN").is_some(),
            server: Self::cli_or_env("--server", "SCUFFED_SERVER").is_some(),
            debug_ocr: Self::env_truthy("STAT_TRACKER_DEBUG_OCR"),
            ocr_threads: Self::arg_value("--ocr-threads")
                .or_else(|| std::env::var(super::reader::OCR_THREADS_ENV).ok())
                .and_then(|raw| super::reader::ocr_threads_override(&raw)),
        }
    }

    /// The `[sync]` part of the overlay: --token / SCUFFED_TOKEN and
    /// --server / SCUFFED_SERVER.
    fn overlay_sync(&mut self, config_path: &std::path::Path) {
        // A blank value counts as not given, and a given one is trimmed
        // (`non_blank`).
        let cli_token = Self::cli_or_env("--token", "SCUFFED_TOKEN");
        let cli_server = Self::cli_or_env("--server", "SCUFFED_SERVER");

        // A `[sync]` table without a token loads as sync off. Its URL still
        // pairs with a token from --token / SCUFFED_TOKEN.
        let token_less_sync = if self.sync.is_none() {
            Self::token_less_sync_url(config_path)
        } else {
            None
        };
        // Once per process: the desktop app re-reads config.toml (the overlay
        // does so about once per game), and the file has not changed.
        if cli_token.is_none() && token_less_sync.is_some() && first_time(&SYNC_OFF_WARNED) {
            tracing::warn!(
                "config.toml has a [sync] section without a token, so sync is off. \
                 Add the token in Settings, or check that the key is spelled `token`."
            );
        }
        self.sync = Self::sync_with_cli(
            self.sync.take(),
            token_less_sync.flatten(),
            cli_token,
            cli_server,
        );
    }

    /// The run-time part of the overlay: debug images and OCR workers.
    fn overlay_run_env(&mut self) {
        // Env overlay for OCR debug dumps (config flag OR STAT_TRACKER_DEBUG_OCR=1).
        if Self::env_truthy("STAT_TRACKER_DEBUG_OCR") {
            self.debug_ocr = true;
        }

        // SCUFFED_SHADOW_RECOGNIZER is read by `shadow_recognizer_control()`,
        // never folded into the struct, so a Settings save can't persist it.

        // OCR worker count: CLI > env > config file > auto (None).
        if let Some(raw) = Self::arg_value("--ocr-threads")
            .or_else(|| std::env::var(super::reader::OCR_THREADS_ENV).ok())
        {
            match super::reader::ocr_threads_override(&raw) {
                Some(n) => self.ocr_threads = Some(n),
                None => tracing::warn!(
                    value = %raw,
                    "STAT_TRACKER_OCR_THREADS / --ocr-threads must be a whole number of 1 or more; ignoring"
                ),
            }
        }
    }

    /// `[sync]` after the CLI / env overlay of [`Self::load`].
    ///
    /// No CLI token keeps the file's value. A CLI token pairs with the CLI
    /// server, else the file's server URL: from `file_sync`, or from
    /// `stored_url`, the `server_url` of a `[sync]` table that loaded as off
    /// because it has no token.
    ///
    /// A blank CLI token or server (empty or only spaces, e.g.
    /// `SCUFFED_TOKEN=`) counts as not given, the same rule as a blank file
    /// token. Otherwise it would replace a working file token, and the
    /// daemon would send an empty bearer and pause sync on the 401.
    pub(super) fn sync_with_cli(
        file_sync: Option<SyncConfig>,
        stored_url: Option<String>,
        cli_token: Option<String>,
        cli_server: Option<String>,
    ) -> Option<SyncConfig> {
        let Some(token) = non_blank(cli_token) else {
            return file_sync;
        };
        let server_url = non_blank(cli_server)
            .or_else(|| file_sync.map(|sync| sync.server_url))
            .or(stored_url)
            .unwrap_or_default();
        Some(SyncConfig::new(&server_url, token))
    }

    /// `Some` when `path` has a `[sync]` table, holding its `server_url` if
    /// that is a string. Only asked when the table loaded as sync off.
    pub(super) fn token_less_sync_url(path: &std::path::Path) -> Option<Option<String>> {
        let text = std::fs::read_to_string(path).ok()?;
        let doc = text.parse::<toml::Table>().ok()?;
        let sync = doc.get("sync")?.as_table()?;
        Some(
            sync.get("server_url")
                .and_then(|url| url.as_str())
                .map(str::to_string),
        )
    }

    /// Parse `config.toml` text the way [`Self::load`] reads the file.
    ///
    /// No CLI or env overlay. A missing `shadow_recognizer` stays off.
    ///
    /// The error names the line and toml's reason but never quotes the file,
    /// and secret values (the sync token) are redacted from it, so it is safe
    /// for Settings and the logs (`config/parse_error.rs`).
    pub fn parse_file_contents(
        content: &str,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        toml::from_str(content)
            .map_err(|err| unreadable_config(super::parse_error::describe(content, &err)))
    }

    /// The `data_dir` a config file with this content names, or `None` when
    /// it leaves the default. An error when it cannot be told: the file does
    /// not parse, or the folder is not a full path.
    pub fn named_data_dir(
        content: &str,
    ) -> Result<Option<std::path::PathBuf>, Box<dyn std::error::Error + Send + Sync>> {
        match toml::from_str::<toml::Table>(content)?.get("data_dir") {
            None => Ok(None),
            Some(toml::Value::String(path)) if path.starts_with('/') => Ok(Some(path.into())),
            Some(_) => Err("data_dir is not a full path".into()),
        }
    }

    /// Use the folder [`data_dir_arg`] finds in `args`, if any. Not part of
    /// [`Self::load`]: the app calls that too, and has its own `--data-dir`.
    pub fn use_data_dir_arg(&mut self, args: impl IntoIterator<Item = std::ffi::OsString>) {
        if let Some(dir) = data_dir_arg(args) {
            self.data_dir = dir;
        }
    }

    /// Read the on-disk file [`Self::load`] starts from, without env overlays.
    pub fn read_stored() -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        Self::read_at(&Self::config_path()?)
    }

    /// Re-read `config.toml` at `path`. Settings calls this on every Save.
    ///
    /// A missing file is the default config. A file that does not parse is an
    /// error, and the caller must not write over it.
    pub fn read_at(
        config_path: &std::path::Path,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        if config_path.exists() {
            // The file carries the sync bearer token. Tighten permissions on
            // files written before saves enforced 0600.
            Self::restrict_permissions(config_path);
            let content = std::fs::read_to_string(config_path)?;
            Self::parse_file_contents(&content)
        } else {
            Ok(Self::default())
        }
    }

    /// Path of the user config file (`~/.config/scuffed-stat-tracker/config.toml`).
    pub fn config_path() -> Result<std::path::PathBuf, Box<dyn std::error::Error + Send + Sync>> {
        Ok(dirs::config_dir()
            .ok_or("no config directory found")?
            .join("scuffed-stat-tracker")
            .join("config.toml"))
    }

    /// Serialize and write the config, owner-readable only. The file carries
    /// the sync bearer token.
    ///
    /// When the file already on disk parses as this same config, it is left
    /// untouched, so comments and key layout survive an unchanged Settings save.
    /// A file that does not parse is left untouched too: save returns an error
    /// instead of replacing it with defaults.
    pub fn save(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.save_at(&Self::config_path()?)
    }

    /// In-place write of this config to `path`. Same rules as [`Self::save`].
    pub fn save_at(
        &self,
        path: &std::path::Path,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.save_to_path(path)
    }

    pub(super) fn save_to_path(
        &self,
        path: &std::path::Path,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        if let Some(dir) = path.parent()
            && !dir.as_os_str().is_empty()
        {
            std::fs::create_dir_all(dir)?;
        }
        let existing = read_existing(path)?;
        let toml = Self::text_for_save(existing.as_deref(), self)?;
        if existing.as_deref() == Some(toml.as_str()) {
            return Ok(());
        }
        atomic_write_600(path, toml.as_bytes())
    }

    /// Best-effort chmod 600 (no-op off unix).
    pub(super) fn restrict_permissions(path: &std::path::Path) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        #[cfg(not(unix))]
        let _ = path;
    }

    /// `--flag value`, else the env var, skipping blank values: a blank
    /// `--token ""` still lets `SCUFFED_TOKEN` through, and a blank pair
    /// leaves the file's value.
    fn cli_or_env(flag: &str, env: &str) -> Option<String> {
        non_blank(Self::arg_value(flag)).or_else(|| non_blank(std::env::var(env).ok()))
    }

    /// Find a `--key value` pair in std::env::args().
    fn arg_value(key: &str) -> Option<String> {
        let args: Vec<String> = std::env::args().collect();
        args.windows(2).find(|w| w[0] == key).map(|w| w[1].clone())
    }
}

/// What [`Config::env_overlay`] found: the settings this process's CLI
/// arguments or environment override. The tracker service has its own
/// environment, so this is what the desktop app sees, not the service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EnvOverlay {
    /// `--token` / `SCUFFED_TOKEN` is set (not blank).
    pub token: bool,
    /// `--server` / `SCUFFED_SERVER` is set (not blank). It only counts
    /// together with a token.
    pub server: bool,
    /// `STAT_TRACKER_DEBUG_OCR` turns debug images on.
    pub debug_ocr: bool,
    /// The worker count `--ocr-threads` / `STAT_TRACKER_OCR_THREADS` sets.
    pub ocr_threads: Option<u32>,
}

/// Set once [`Config::load`] has logged the "sync is off" warning.
static SYNC_OFF_WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `true` only on the first call for `flag`, from any thread.
pub(super) fn first_time(flag: &std::sync::atomic::AtomicBool) -> bool {
    !flag.swap(true, std::sync::atomic::Ordering::Relaxed)
}

/// `None` for a missing, empty or whitespace-only value, else the value
/// trimmed. A token read with `$(cat token)` ends in a newline, which
/// reqwest refuses in a header and the first-run auto-save would write into
/// config.toml.
pub(super) fn non_blank(value: Option<String>) -> Option<String> {
    let value = value?;
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else if trimmed.len() == value.len() {
        Some(value)
    } else {
        Some(trimmed.to_string())
    }
}

pub(super) fn unreadable_config(message: String) -> Box<dyn std::error::Error + Send + Sync> {
    message.into()
}

/// The text of `path`, or `None` when there is no file. A file that is there
/// but cannot be read is an error, so a save never replaces it.
pub(super) fn read_existing(
    path: &std::path::Path,
) -> Result<Option<String>, Box<dyn std::error::Error + Send + Sync>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(unreadable_config(format!(
            "config.toml could not be read, so it was not replaced: {err}"
        ))),
    }
}

/// The file `path` stands for: where its symlinks lead (the last one may
/// point at a file that is not there yet), or `path` itself.
pub fn behind_links(path: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    let mut file = path.to_path_buf();
    // Linux itself follows at most 40.
    for _ in 0..40 {
        let Ok(target) = std::fs::read_link(&file) else {
            return Ok(file);
        };
        file = match file.parent() {
            Some(dir) => dir.join(target),
            None => target,
        };
    }
    Err(std::io::Error::other(format!(
        "{} is a symlink that leads nowhere",
        path.display()
    )))
}

/// Write `bytes` by creating a 0600 temp file in the same directory, fsyncing
/// it, and renaming it over `path`. A failed write removes the temp file.
/// When `path` is a symlink, the file behind it is replaced and the link stays.
pub(super) fn atomic_write_600(
    path: &std::path::Path,
    bytes: &[u8],
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let path = behind_links(path)?;
    let dir = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| unreadable_config("config path has no directory".to_string()))?;
    let file_name = path
        .file_name()
        .ok_or_else(|| unreadable_config("config path has no file name".to_string()))?;
    let mut tmp_name = file_name.to_os_string();
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    tmp_name.push(format!(".{}.{unique}.tmp", std::process::id()));
    let tmp_path = dir.join(tmp_name);

    let write_result = (|| -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let mut file = open_private(&tmp_path)?;
        use std::io::Write;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&tmp_path, &path)?;
        Ok(())
    })();
    if write_result.is_err() {
        let _ = std::fs::remove_file(&tmp_path);
    }
    write_result
}

fn open_private(
    path: &std::path::Path,
) -> Result<std::fs::File, Box<dyn std::error::Error + Send + Sync>> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        Ok(file)
    }
    #[cfg(not(unix))]
    {
        Ok(std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?)
    }
}
