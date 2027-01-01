//! No message or state that carries the sync token shows it in `Debug`, and
//! no error for the log names a login in the website URL.

use stat_tracker::config::{Config, SyncConfig};

use crate::app::Message;
use crate::settings::SettingsField;
use crate::settings_open::OpenMsg;
use crate::settings_update::Msg;
use crate::tests_answer_cap::{in_time, stalling_site};
use crate::training_card::TrainingMsg;

const TOKEN: &str = "sct_SECRET";

#[test]
fn messages_and_config_do_not_show_the_token() {
    let key = SyncConfig::new("https://bob:hunter2@crew.example", TOKEN);
    let config = Config {
        sync: Some(key.clone()),
        ..Config::default()
    };
    let open = |msg| Message::SettingsPage(Msg::Open(msg));
    let shown = [
        format!("{config:?}"),
        format!(
            "{:?}",
            Message::SettingsText(SettingsField::SyncToken, TOKEN.into())
        ),
        format!(
            "{:?}",
            open(OpenMsg::AccountChecked {
                key: key.clone(),
                name: None,
            })
        ),
        format!(
            "{:?}",
            open(OpenMsg::VisibilityChecked {
                key: key.clone(),
                value: None,
            })
        ),
        format!(
            "{:?}",
            open(OpenMsg::Training(TrainingMsg::ConsentRead {
                key,
                value: Err("no".into()),
            }))
        ),
    ];
    for text in shown {
        assert!(text.contains("[redacted]"), "{text}");
        assert!(!text.contains(TOKEN) && !text.contains("hunter2"), "{text}");
    }
}

/// The seasons error goes to the app's log.
#[tokio::test]
async fn a_refused_season_list_does_not_name_the_password() {
    let site = stalling_site(500).replace("http://", "http://bob:hunter2@");
    let url = crate::seasons::seasons_url_from_server(&site);
    let err = in_time(crate::seasons::fetch_seasons(url))
        .await
        .unwrap_err();
    assert!(
        err.contains("/api/public/seasons") && err.contains("500"),
        "{err}"
    );
    assert!(!err.contains("hunter2") && !err.contains("bob"), "{err}");
}

/// An address the request cannot be built from fails before any answer.
#[tokio::test]
async fn an_address_without_https_does_not_put_the_password_in_the_error() {
    let url = crate::seasons::seasons_url_from_server("bob:hunter2@crew.example");
    let err = in_time(crate::seasons::fetch_seasons(url))
        .await
        .unwrap_err();
    assert!(err.starts_with("GET "), "{err}");
    assert!(!err.contains("hunter2") && !err.contains("bob"), "{err}");
}
