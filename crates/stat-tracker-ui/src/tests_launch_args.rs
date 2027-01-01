//! How this app starts its two other processes, and what a second launch
//! prints.

use std::path::Path;

fn args(cmd: &std::process::Command) -> Vec<&std::ffi::OsStr> {
    cmd.get_args().collect()
}

#[test]
fn an_updated_app_starts_the_companion_from_the_new_file() {
    let cmd = crate::overlay::companion_command(
        Path::new("/home/ada/.local/bin/stat-tracker-gui (deleted)"),
        Path::new("/data"),
        None,
    );
    assert_eq!(cmd.get_program(), "/home/ada/.local/bin/stat-tracker-gui");
    assert_eq!(args(&cmd), ["--companion", "--data-dir", "/data"]);
}

/// With `--data-dir` the tracker ends up on the app's folder, not on the one
/// in config.toml.
#[test]
fn the_tracker_gets_the_folder_the_app_was_started_with() {
    let dir = Path::new("/tmp/other tracker data");
    let app_args = ["stat-tracker-gui", "--data-dir", "/tmp/other tracker data"];
    let cmd = crate::daemon::daemon_command(
        Path::new("/bin/scuffed-stat-tracker"),
        dir,
        app_args.map(Into::into),
    );
    let mut config = stat_tracker::config::Config::default();
    assert_ne!(config.data_dir, dir);
    config.use_data_dir_arg(cmd.get_args().map(Into::into));
    assert_eq!(config.data_dir, dir);
}

/// The app read config.toml when it opened. The tracker reads it again.
#[test]
fn without_the_argument_the_tracker_uses_config_toml() {
    let cmd = crate::daemon::daemon_command(
        Path::new("/bin/scuffed-stat-tracker"),
        Path::new("/read/when/the/app/opened"),
        ["stat-tracker-gui", "--replace"].map(Into::into),
    );
    assert_eq!(cmd.get_args().count(), 0);
}

#[test]
fn a_second_launch_says_why_it_ended() {
    let plain = crate::cli::already_running(None);
    assert!(plain.contains("already running"), "{plain}");
    assert!(plain.contains("show its window"), "{plain}");
    assert!(!plain.contains("folder"), "{plain}");
    let other = crate::cli::already_running(Some(Path::new("/tmp/other")));
    assert!(other.contains("already running"), "{other}");
    assert!(other.contains("to open /tmp/other"), "{other}");
}

/// Without GTK this used to panic. No test starts GTK.
#[test]
fn a_report_opens_without_gtk() {
    assert!(!gtk::is_initialized());
    assert_eq!(
        crate::report::display_resolution(),
        crate::report::FALLBACK_RESOLUTION
    );
}
