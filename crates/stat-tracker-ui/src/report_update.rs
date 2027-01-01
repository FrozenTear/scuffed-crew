//! Report a problem message handling, kept out of `app.rs` so that file
//! stays within its size cap.

use iced::Task;
use stat_tracker::report::LogOnlyCategory;

use crate::app::{Message, TrackerApp};
use crate::report::{
    GameReportCategory, ReportDialog, ReportMessage, ReportUi, SendOutcome, SendState,
};
use crate::update;

pub(crate) fn on_report(app: &mut TrackerApp, message: ReportMessage) -> Task<Message> {
    match message {
        ReportMessage::Open(category) => {
            if app.report_dialog_mut().is_some_and(|d| d.busy()) {
                return Task::none();
            }
            let linked = app.saved_config.sync.is_some();
            let mut dialog = ReportDialog::new(category, linked);
            dialog.list_unreadable = app.games_list_unreadable();
            app.report = Some(ReportUi::Dialog(Box::new(dialog)));
            app.rebuild_report()
        }
        ReportMessage::OpenGame {
            session_id,
            category,
            training,
            choices,
        } => {
            if app.report_dialog_mut().is_some_and(|d| d.busy()) {
                return Task::none();
            }
            if app
                .report_dialog_mut()
                .is_some_and(|d| !d.is_game() && !d.sent() && !d.text.trim().is_empty())
            {
                app.replace_toast("Finish or close the open report first.");
                return Task::none();
            }
            app.refresh_kit_sessions();
            let linked = app.saved_config.sync.is_some();
            let mut dialog = ReportDialog::for_game(category, linked);
            dialog.game_session = session_id;
            dialog.training = training;
            dialog.list_unreadable = app.games_list_unreadable();
            dialog.game_choices = if choices.is_empty() {
                app.game_choices(dialog.game_session.as_deref())
            } else {
                choices
            };
            if dialog.game_session.is_none()
                && dialog
                    .game_category
                    .is_some_and(|c| !c.allows_missing_kit())
                && !dialog.list_unreadable
                && let Some(first) = dialog.game_choices.first()
            {
                dialog.game_session = Some(first.session_id.clone());
            }
            app.report = Some(ReportUi::Dialog(Box::new(dialog)));
            app.toast = None;
            app.toast_action = None;
            app.rebuild_report()
        }
        ReportMessage::CrashYes => {
            let linked = app.saved_config.sync.is_some();
            let mut dialog = ReportDialog::new(Some(LogOnlyCategory::Crash), linked);
            dialog.list_unreadable = app.games_list_unreadable();
            app.report = Some(ReportUi::Dialog(Box::new(dialog)));
            app.rebuild_report()
        }
        ReportMessage::CrashNo => {
            app.dismiss_crash_marker();
            app.report = None;
            Task::none()
        }
        ReportMessage::Close => {
            match &app.report {
                Some(ReportUi::Dialog(d)) if d.busy() => return Task::none(),
                _ => app.report = None,
            }
            Task::none()
        }
        ReportMessage::Category(category) => {
            let Some(d) = app.report_dialog_mut() else {
                return Task::none();
            };
            if !d.pick_log(category) {
                return Task::none();
            }
            app.rebuild_report()
        }
        ReportMessage::GameCategory(category) => {
            let selected = app.report_dialog_mut().and_then(|d| d.game_session.clone());
            app.refresh_kit_sessions();
            let choices = app.game_choices(selected.as_deref());
            let unreadable = app.games_list_unreadable();
            let Some(dialog) = app.report_dialog_mut() else {
                return Task::none();
            };
            dialog.list_unreadable = unreadable;
            if !dialog.pick_game(category, choices) {
                return Task::none();
            }
            app.rebuild_report()
        }
        ReportMessage::PickGame(session_id) => {
            let Some(d) = app.report_dialog_mut() else {
                return Task::none();
            };
            if !d.pick_session(session_id) {
                return Task::none();
            }
            app.rebuild_report()
        }
        ReportMessage::ToggleImageScale => {
            if let Some(d) = app.report_dialog_mut() {
                d.image_actual = !d.image_actual;
            }
            Task::none()
        }
        ReportMessage::ShowMoreGames => {
            if let Some(d) = app.report_dialog_mut() {
                d.show_all_games = true;
            }
            Task::none()
        }
        ReportMessage::ToggleFileDetails => {
            if let Some(d) = app.report_dialog_mut() {
                d.show_file_details = !d.show_file_details;
            }
            Task::none()
        }
        ReportMessage::Training(on) | ReportMessage::RankIncluded(on) => {
            let Some(d) = app.report_dialog_mut() else {
                return Task::none();
            };
            match message {
                ReportMessage::Training(_) => d.training = on,
                _ => d.rank_included = on,
            }
            app.rebuild_report()
        }
        ReportMessage::Text(value) => {
            if let Some(d) = app.report_dialog_mut() {
                d.text = crate::report::report_answers::clamp_note_budget(d, &value);
                d.text_edited_at = Some(std::time::Instant::now());
                d.bump();
            }
            Task::none()
        }
        ReportMessage::RightValue(value) => edit_answer(app, |d| {
            d.right_value = crate::report::report_answers::clamp_right_value(d, &value);
        }),
        ReportMessage::MissedWhen(value) => edit_answer(app, |d| {
            d.missed_when = crate::report::report_answers::clamp_missed_when(d, &value);
        }),
        ReportMessage::MissedMap(value) => edit_answer(app, |d| {
            d.missed_map = crate::report::report_answers::clamp_missed_map(d, &value);
        }),
        ReportMessage::ToggleLog => {
            if let Some(d) = app.report_dialog_mut() {
                d.show_log = !d.show_log;
            }
            Task::none()
        }
        ReportMessage::Built(generation, result) => {
            if let Some(d) = app.report_dialog_mut()
                && d.building == Some(generation)
            {
                d.building = None;
                if d.generation == generation {
                    d.kit_images = match (&result, d.is_game()) {
                        (Ok(zip), true) => crate::report::kit_images_from_zip(zip),
                        _ => Vec::new(),
                    };
                    if result.is_ok() && d.kit_images.is_empty() {
                        d.note_no_picture();
                    }
                    d.built = Some(result);
                }
            }
            Task::none()
        }
        ReportMessage::KitLoaded(generation, images) => {
            if let Some(d) = app.report_dialog_mut()
                && d.kit_loading == Some(generation)
            {
                d.kit_loading = None;
                if d.generation == generation && d.building.is_none() {
                    d.kit_images = crate::report::kit_images_from_report_images(images);
                    if d.kit_images.is_empty() {
                        d.note_no_picture();
                    }
                }
            }
            Task::none()
        }
        ReportMessage::Send => {
            let sync = app.saved_config.sync.clone();
            let Some(d) = app.report_dialog_mut() else {
                return Task::none();
            };
            let (Some(sync), Some(zip)) = (sync, d.zip()) else {
                return Task::none();
            };
            if !d.can_send() {
                return Task::none();
            }
            d.send = SendState::Sending;
            d.confirm_save = false;
            Task::perform(
                crate::report::send(sync.server_url, sync.token, zip),
                |outcome| Message::Report(ReportMessage::Sent(outcome)),
            )
        }
        ReportMessage::Sent(outcome) => {
            let sent = matches!(outcome, SendOutcome::Sent { .. });
            let data_dir = app.data_dir.clone();
            if let Some(d) = app.report_dialog_mut() {
                if sent {
                    d.built = None;
                    d.show_log = false;
                    if let Some(sid) = d.game_session.clone().filter(|_| d.is_game()) {
                        stat_tracker::report::kit::remove_sent(&data_dir, &sid);
                    }
                }
                d.send = SendState::Done(outcome);
            }
            if sent {
                app.dismiss_crash_marker();
            }
            Task::none()
        }
        ReportMessage::Save => {
            let Some(d) = app.report_dialog_mut() else {
                return Task::none();
            };
            if !d.can_save() {
                return Task::none();
            }
            if !d.confirm_save {
                d.confirm_save = true;
                return Task::none();
            }
            let Some(zip) = d.zip() else {
                return Task::none();
            };
            d.saving = true;
            Task::perform(crate::report::save(zip), |result| {
                Message::Report(ReportMessage::Saved(result))
            })
        }
        ReportMessage::CancelSave => {
            if let Some(d) = app.report_dialog_mut() {
                d.confirm_save = false;
            }
            Task::none()
        }
        ReportMessage::Saved(result) => {
            if let Some(d) = app.report_dialog_mut() {
                d.saving = false;
                d.confirm_save = false;
                d.saved = Some(result);
            }
            Task::none()
        }
        ReportMessage::OpenMyReports(url) => {
            update::open_release_page(&url);
            Task::none()
        }
    }
}

fn edit_answer(app: &mut TrackerApp, edit: impl FnOnce(&mut ReportDialog)) -> Task<Message> {
    if let Some(d) = app.report_dialog_mut() {
        edit(d);
        d.text_edited_at = Some(std::time::Instant::now());
        d.bump();
    }
    Task::none()
}
