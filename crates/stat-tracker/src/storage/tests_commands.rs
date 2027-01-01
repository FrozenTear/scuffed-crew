//! Tests of the GUI to daemon command files.

use super::*;

#[test]
fn command_queue_roundtrip() {
    let dir = tempfile::tempdir().expect("tempdir");
    let a = StoreCommand::SetOutcome {
        session_id: "s1".into(),
        outcome: "defeat".into(),
    };
    let b = StoreCommand::DeleteSession {
        session_id: "s2".into(),
    };
    queue_command(dir.path(), &a).unwrap();
    queue_command(dir.path(), &b).unwrap();
    let cmds = read_commands(dir.path());
    assert_eq!(cmds.len(), 2);
    assert!(
        matches!(&cmds[0].1, StoreCommand::SetOutcome { session_id, outcome }
        if session_id == "s1" && outcome == "defeat")
    );
    assert!(
        matches!(&cmds[1].1, StoreCommand::DeleteSession { session_id }
        if session_id == "s2")
    );
    // Two-phase: still queued until the caller removes the files...
    assert_eq!(read_commands(dir.path()).len(), 2);
    // ...and gone once each applied command's file is removed.
    for (path, _) in &cmds {
        remove_command_file(path);
    }
    assert!(read_commands(dir.path()).is_empty());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir_mode = std::fs::metadata(dir.path().join("commands"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700, "command queue dir must be owner-only");
        // Files are removed after the roundtrip; write one more and check it.
        queue_command(
            dir.path(),
            &StoreCommand::DeleteSession {
                session_id: "perm".into(),
            },
        )
        .unwrap();
        let queued = read_commands(dir.path());
        assert_eq!(queued.len(), 1);
        let file_mode = std::fs::metadata(&queued[0].0)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(file_mode, 0o600, "command queue files must be owner-only");
    }
}

fn write_command(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join("commands").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, body).unwrap();
    path
}

const DELETE: &str = r#"{"op":"delete_session","session_id":"s2"}"#;

#[test]
fn a_command_of_a_later_version_keeps_its_file_and_holds_nothing_up() {
    let dir = tempfile::tempdir().expect("tempdir");
    let body = r#"{"op":"from_later","session_id":"s1"}"#;
    let later = write_command(dir.path(), "cmd_1.json", body);
    write_command(dir.path(), "cmd_2.json", DELETE);
    for _ in 0..3 {
        assert_eq!(read_commands(dir.path()).len(), 1);
    }
    assert_eq!(std::fs::read_to_string(&later).unwrap(), body);
}

/// The later command may change the same game, so it does not overtake one
/// whose file cannot be read right now. It does not wait for good.
#[test]
fn a_read_error_keeps_the_file_and_the_order_up_to_a_limit() {
    let dir = tempfile::tempdir().expect("tempdir");
    write_command(dir.path(), "cmd_0.json", DELETE);
    // A directory: reading it fails like a bad disk does.
    let blocked = dir.path().join("commands").join("cmd_1.json");
    std::fs::create_dir_all(&blocked).unwrap();
    write_command(dir.path(), "cmd_2.json", DELETE);
    assert_eq!(read_commands(dir.path()).len(), 1, "only the one before it");

    // The read works again: all of them, in order.
    std::fs::remove_dir(&blocked).unwrap();
    write_command(dir.path(), "cmd_1.json", DELETE);
    assert_eq!(read_commands(dir.path()).len(), 3);

    std::fs::remove_file(&blocked).unwrap();
    std::fs::create_dir_all(&blocked).unwrap();
    for _ in 1..super::commands::READ_TRIES {
        assert_eq!(read_commands(dir.path()).len(), 1);
    }
    assert_eq!(read_commands(dir.path()).len(), 2, "no longer waited for");
    assert!(blocked.exists(), "never removed");

    std::fs::remove_dir(&blocked).unwrap();
    write_command(dir.path(), "cmd_1.json", DELETE);
    super::commands::forget_read_failures(dir.path());
    assert_eq!(read_commands(dir.path()).len(), 3, "a restart reads it");
}
