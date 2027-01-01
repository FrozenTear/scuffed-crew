//! How `--token`, `--server` and `--ocr-threads` are read from the command
//! line.

use super::file::value_in;

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|arg| arg.to_string()).collect()
}

/// `--token=X` used to be ignored without a word, so sync stayed off.
#[test]
fn a_value_is_read_after_a_space_or_an_equals_sign() {
    for list in [
        args(&["tracker", "--token", "t1", "--server", "https://site"]),
        args(&["tracker", "--token=t1", "--server=https://site"]),
        args(&["tracker", "--server", "https://site", "--token=t1"]),
    ] {
        assert_eq!(value_in(&list, "--token").as_deref(), Some("t1"));
        assert_eq!(value_in(&list, "--server").as_deref(), Some("https://site"));
        assert_eq!(value_in(&list, "--ocr-threads"), None);
    }
}

#[test]
fn only_the_first_equals_sign_splits_and_other_flags_do_not_match() {
    let list = args(&["tracker", "--token-file=x", "--token=a=b", "--token=c"]);
    assert_eq!(value_in(&list, "--token").as_deref(), Some("a=b"));
    assert_eq!(value_in(&args(&["tracker", "--token"]), "--token"), None);
    // Blank is given as blank; the caller treats it as not given.
    let blank = args(&["tracker", "--token="]);
    assert_eq!(value_in(&blank, "--token").as_deref(), Some(""));
}
