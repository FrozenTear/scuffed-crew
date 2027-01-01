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

/// The tracker ends up on the app's folder, not on the one in config.toml.
#[test]
fn the_tracker_gets_the_apps_data_folder() {
    let dir = Path::new("/tmp/other tracker data");
    let cmd = crate::daemon::daemon_command(Path::new("/bin/scuffed-stat-tracker"), dir);
    let mut config = stat_tracker::config::Config::default();
    assert_ne!(config.data_dir, dir);
    config.use_data_dir_arg(cmd.get_args().map(Into::into));
    assert_eq!(config.data_dir, dir);
}

#[test]
fn a_second_launch_says_why_it_ended() {
    let text = crate::cli::already_running(Path::new("/tmp/other"));
    assert!(text.contains("already running"), "{text}");
    assert!(text.contains("open the folder /tmp/other"), "{text}");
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
