use super::Config;
use std::path::PathBuf;

fn data_dir(args: &[&str]) -> PathBuf {
    let mut config = Config {
        data_dir: "/from/config".into(),
        ..Config::default()
    };
    config.use_data_dir_arg(args.iter().map(Into::into));
    config.data_dir
}

#[test]
fn the_data_dir_argument_wins_over_the_config_file() {
    let tracker = "scuffed-stat-tracker";
    for (args, want) in [
        (vec![tracker, "--data-dir", "/other"], "/other"),
        (vec![tracker, "--vacuum", "--data-dir", "/a b"], "/a b"),
        (vec![tracker], "/from/config"),
        (vec![tracker, "--data-dir"], "/from/config"),
        (vec![tracker, "--data-dir", ""], "/from/config"),
    ] {
        assert_eq!(data_dir(&args), PathBuf::from(want), "{args:?}");
    }
}
