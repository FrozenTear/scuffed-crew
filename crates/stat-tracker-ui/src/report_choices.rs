//! The game picker of the report dialog: which games it lists. Kits are
//! kept for up to 300 games, and the picker lists the newest 50 with a
//! saved picture and the newest 8 without one, plus the selected game.

use crate::app::TrackerApp;
use crate::model::local_hm;
use crate::report::ReportDialog;

/// Ends the label of a game without a saved picture.
const NO_PICTURE: &str = " · no picture saved";

impl ReportDialog {
    /// The pictures of the selected game were looked for and none came
    /// back. The list does not read the files, so it still offers a
    /// damaged picture: the label says so from here on.
    pub(crate) fn note_no_picture(&mut self) {
        let sid = self.game_session.as_deref();
        let mut choices = self.game_choices.iter_mut();
        if let Some(choice) = choices.find(|c| Some(c.session_id.as_str()) == sid)
            && !choice.label.ends_with(NO_PICTURE)
        {
            choice.label.push_str(NO_PICTURE);
        }
    }
}

impl TrackerApp {
    pub(crate) fn game_choices(&self, selected: Option<&str>) -> Vec<crate::report::GameChoice> {
        // `games` is newest first. Kits are kept for up to 300 games, so the
        // games with a saved picture are capped too, at the newest 50, and
        // the games without one at the newest 8: a long history is not a
        // column of hundreds of chips. A game already selected stays listed.
        const RECENT_WITH_KIT: usize = 50;
        const RECENT_WITHOUT_KIT: usize = 8;
        let mut with_kit = 0;
        let mut without_kit = 0;
        let mut choices = Vec::new();
        for game in &self.games {
            // Every stored game can be reported: without a saved picture
            // the report carries the stored values and the session id.
            let has_picture = self.sessions_with_kit.contains(&game.session_id);
            let has_kit = true;
            let (listed, cap) = if has_picture {
                (&mut with_kit, RECENT_WITH_KIT)
            } else {
                (&mut without_kit, RECENT_WITHOUT_KIT)
            };
            if *listed == cap {
                if selected != Some(game.session_id.as_str()) {
                    continue;
                }
            } else {
                *listed += 1;
            }
            choices.push(crate::report::GameChoice {
                session_id: game.session_id.clone(),
                label: format!(
                    "{} · {} · {} {}{}",
                    game.display_hero(),
                    game.display_map(),
                    game.played_at
                        .with_timezone(&chrono::Local)
                        .format("%Y-%m-%d"),
                    local_hm(game.played_at),
                    if has_picture { "" } else { NO_PICTURE }
                ),
                has_kit,
            });
        }
        choices
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Message;
    use crate::report::{GameCategory, ReportMessage};

    /// A damaged picture is only found when it is loaded. From then on the
    /// picker says the game has none, before a category is picked and after.
    #[tokio::test]
    async fn a_damaged_picture_is_named_in_the_picker_once_it_was_loaded() {
        use crate::fixtures_games::{NORMAL, UNSURE};
        use stat_tracker::report::kit::{SCOREBOARD_PNG, session_dir};
        let tmp = tempfile::tempdir().unwrap();
        let mut cli = crate::fixtures::test_cli(tmp.path());
        cli.fixture = Some(crate::cli::FixtureKind::Games);
        let mut app = TrackerApp::new(cli).0;
        let png = session_dir(tmp.path(), UNSURE).unwrap();
        std::fs::write(png.join(SCOREBOARD_PNG), b"damaged").unwrap();
        fn noted(app: &mut TrackerApp, sid: &str) -> bool {
            let d = app.report_dialog_mut().unwrap();
            let c = d.game_choices.iter().find(|c| c.session_id == sid);
            c.unwrap().label.ends_with(NO_PICTURE)
        }

        for (sid, damaged) in [(NORMAL, false), (UNSURE, true)] {
            for category in [None, Some(GameCategory::WrongStats)] {
                let ctx = format!("{sid} {category:?}");
                let _ = app.update(Message::Report(ReportMessage::OpenGame {
                    session_id: Some(sid.into()),
                    category,
                    training: false,
                    choices: Vec::new(),
                }));
                assert!(!noted(&mut app, sid), "{ctx}: not loaded yet");
                let mut config = app.saved_config.clone();
                config.data_dir = tmp.path().to_path_buf();
                let d = app.report_dialog_mut().unwrap();
                let done = if let Some(category) = category {
                    let backend = stat_tracker::capture::CaptureBackend::None;
                    let req = d.game_build_request(config, sid.into(), category, backend);
                    let built = crate::report::build_game(req).await;
                    assert!(built.is_ok(), "{ctx}: {built:?}");
                    ReportMessage::Built(d.building.unwrap(), built)
                } else {
                    let images = crate::report::load_kit_preview(config.data_dir, sid.into());
                    ReportMessage::KitLoaded(d.kit_loading.unwrap(), images.await)
                };
                let _ = app.update(Message::Report(done));
                assert_eq!(noted(&mut app, sid), damaged, "{ctx}");
                let other = if damaged { NORMAL } else { UNSURE };
                assert!(!noted(&mut app, other), "{ctx}: only the selected game");
                let _ = app.update(Message::Report(ReportMessage::Close));
            }
        }
    }

    /// Kits are kept for 300 games: the picker lists the newest 50 games
    /// with a picture and the newest 8 without, plus a selected older game.
    #[test]
    fn game_picker_lists_the_newest_50_kit_games() {
        let tmp = tempfile::tempdir().unwrap();
        let mut app = TrackerApp::new(crate::fixtures::test_cli(tmp.path())).0;
        let template = crate::snapshot::games_from_snapshot(&crate::fixtures_games::snapshot())
            .into_iter()
            .next()
            .expect("a fixture game");
        let newest = template.played_at;
        let game = |i: usize, sid: String| {
            let mut g = template.clone();
            g.session_id = sid;
            g.played_at = newest - chrono::Duration::minutes(i as i64);
            g
        };
        // Newest first, like the snapshot: 300 kit games, then 20 without.
        app.games = (0..300)
            .map(|i| game(i, format!("kit{i:03}")))
            .chain((0..20).map(|i| game(300 + i, format!("bare{i:02}"))))
            .collect();
        app.sessions_with_kit = (0..300).map(|i| format!("kit{i:03}")).collect();

        let sids = |choices: Vec<crate::report::GameChoice>| -> Vec<String> {
            choices.into_iter().map(|c| c.session_id).collect()
        };
        let listed = sids(app.game_choices(None));
        let want: Vec<String> = (0..50)
            .map(|i| format!("kit{i:03}"))
            .chain((0..8).map(|i| format!("bare{i:02}")))
            .collect();
        assert_eq!(listed, want, "newest 50 kit games, then newest 8 without");

        let listed = sids(app.game_choices(Some("kit250")));
        assert_eq!(listed.len(), 59);
        assert_eq!(listed[50], "kit250", "the selected game stays listed");
        assert_eq!(&listed[..50], &want[..50]);
    }

    /// A selected game without a picture that is older than the newest 8
    /// games without one stays listed, after them in newest-first order.
    #[test]
    fn game_picker_keeps_a_selected_older_game_without_a_picture() {
        let tmp = tempfile::tempdir().unwrap();
        let mut app = TrackerApp::new(crate::fixtures::test_cli(tmp.path())).0;
        let template = crate::snapshot::games_from_snapshot(&crate::fixtures_games::snapshot())
            .into_iter()
            .next()
            .expect("a fixture game");
        let newest = template.played_at;
        // Newest first: 20 games, none with a saved picture.
        app.games = (0..20)
            .map(|i| {
                let mut g = template.clone();
                g.session_id = format!("bare{i:02}");
                g.played_at = newest - chrono::Duration::minutes(i as i64);
                g
            })
            .collect();
        app.sessions_with_kit.clear();

        let listed: Vec<String> = app
            .game_choices(Some("bare15"))
            .into_iter()
            .map(|c| c.session_id)
            .collect();
        let want: Vec<String> = (0..8)
            .map(|i| format!("bare{i:02}"))
            .chain(["bare15".to_string()])
            .collect();
        assert_eq!(listed, want, "the newest 8, then the selected bare15");
    }
}
