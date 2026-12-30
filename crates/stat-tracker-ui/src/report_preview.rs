//! Plain names for the report preview. Paths and hashes sit behind
//! "Show file details".

/// Player-facing name of a zip path.
pub fn plain_file_name(path: &str) -> &'static str {
    match path {
        "manifest.json" => "Report details",
        "log.txt" => "Tracker log",
        "crops/scoreboard.png" => "Scoreboard picture",
        "crops/outcome.png" => "Result banner picture",
        "crops/rank.png" => "Rank screen picture",
        "crops/rank_banner.png" => "Rank banner picture",
        "crops/frame.png" => "Full frame picture",
        _ if path.starts_with("crops/") => "Picture",
        _ => "File",
    }
}

/// Caption under a preview picture.
pub fn picture_caption(path: &str) -> &'static str {
    match path {
        "crops/scoreboard.png" => "Scoreboard (names blanked)",
        "crops/outcome.png" => "Result banner",
        "crops/rank.png" => "Rank screen",
        _ => "Picture",
    }
}

/// True when a long Send label should sit on its own row.
pub fn send_needs_own_row(label: &str) -> bool {
    label.chars().count() > 36
}

/// Footer line: the report goes to the officers on the linked site.
pub const OFFICERS_LINE: &str =
    "Goes to the officers on the linked site. You can delete it later on My reports.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_uses_plain_names_not_paths() {
        assert_eq!(plain_file_name("manifest.json"), "Report details");
        assert_eq!(plain_file_name("log.txt"), "Tracker log");
        assert_eq!(
            plain_file_name("crops/scoreboard.png"),
            "Scoreboard picture"
        );
        assert_eq!(
            plain_file_name("crops/outcome.png"),
            "Result banner picture"
        );
        assert!(!plain_file_name("manifest.json").contains('.'));
    }

    #[test]
    fn a_long_send_label_takes_its_own_row() {
        assert!(send_needs_own_row(
            "Send game report: Wrong stats (with pictures)"
        ));
        assert!(!send_needs_own_row("Send"));
        assert!(!send_needs_own_row("Sending..."));
    }
}
