//! Which sessions have a picture to offer, cheap enough to ask for every
//! game in a list.

use std::path::Path;

use super::blank;
use super::store::{SCOREBOARD_PNG, read_reads, session_dir};

/// [`super::has_kit`] without reading the picture: reads under the current
/// blank table that name a picture, and the file is there. A damaged file
/// is listed too. [`super::load`] checks the hash before one is shown or
/// sent.
pub fn lists_kit(data_dir: &Path, session_id: &str) -> bool {
    let Some(dir) = session_dir(data_dir, session_id) else {
        return false;
    };
    dir.join(SCOREBOARD_PNG).is_file()
        && read_reads(&dir).is_some_and(|reads| {
            reads.blank_table == blank::BLANK_TABLE_VERSION && !reads.scoreboard_sha256.is_empty()
        })
}

#[cfg(test)]
mod tests {
    use super::super::{KitReads, READS_JSON, has_kit};
    use super::*;

    fn write(data_dir: &Path, sid: &str, png: &[u8], blank_table: u32, sha: String) {
        let dir = session_dir(data_dir, sid).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(SCOREBOARD_PNG), png).unwrap();
        let reads = KitReads {
            captured_at: "2026-10-12T08:00:00Z".parse().unwrap(),
            width: 2560,
            height: 1440,
            team_size: Some(5),
            map: None,
            mode: None,
            result: None,
            recognizer: "cv-v5".into(),
            blank_table,
            scoreboard_sha256: sha,
            reads: Default::default(),
        };
        let json = serde_json::to_vec(&reads).unwrap();
        std::fs::write(dir.join(READS_JSON), json).unwrap();
    }

    #[test]
    fn a_list_agrees_with_the_full_check_and_does_not_hash_the_picture() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path();
        let sha = crate::report::hash::sha256_hex;
        let now = blank::BLANK_TABLE_VERSION;
        write(data, "good", b"png", now, sha(b"png"));
        write(data, "old-table", b"png", now - 1, sha(b"png"));
        write(data, "no-picture", b"png", now, String::new());
        write(data, "gone", b"png", now, sha(b"png"));
        let gone = session_dir(data, "gone").unwrap();
        std::fs::remove_file(gone.join(SCOREBOARD_PNG)).unwrap();
        for (sid, listed) in [
            ("good", true),
            ("old-table", false),
            ("no-picture", false),
            ("gone", false),
            ("never-saved", false),
            ("../good", false),
        ] {
            assert_eq!(lists_kit(data, sid), listed, "{sid}");
            assert_eq!(has_kit(data, sid), listed, "{sid}");
        }
        // Only the full check reads the bytes.
        write(data, "damaged", b"png", now, sha(b"other"));
        assert!(lists_kit(data, "damaged"));
        assert!(!has_kit(data, "damaged"));
    }
}
