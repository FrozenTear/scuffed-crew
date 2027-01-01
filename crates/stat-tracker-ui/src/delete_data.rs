//! The confirmation of "Delete all local match data": what goes, what
//! stays, and the one choice, the pictures the tracker learned.

use iced::Element;
use iced::widget::{checkbox, column, text};

use crate::app::Message;
use crate::form_widgets::{checkbox_style, hint};
use crate::theme::{self, FONT_MEDIUM, FONT_SEMIBOLD, SIZE_BODY, SIZE_META, TEXT};

const QUESTION: &str = "Delete all local match data?";
const GOES: &str = "Deleted: your games and their backups, scoreboard pictures, logs and debug images, changes still waiting to be saved, training crops not sent yet, and the screen-share permission.";
const STAYS: &str =
    "Kept: your settings, the website sign-in, reader packs, and everything on the website.";
const LEARNED: &str =
    "Also delete the pictures the tracker learned of your name and hero portraits";
const LEARNED_HELP: &str =
    "They help the tracker read your screen. Without them it has to learn again.";
const FINAL: &str = "This cannot be undone.";

/// `learned`: the box is ticked. It starts off each time.
pub(crate) fn confirmation(learned: bool) -> Element<'static, Message> {
    let line = |copy| text(copy).size(SIZE_META).font(FONT_MEDIUM).color(TEXT);
    column![
        text(QUESTION)
            .size(SIZE_BODY)
            .font(FONT_SEMIBOLD)
            .color(theme::DANGER),
        line(GOES),
        line(STAYS),
        checkbox(learned)
            .label(LEARNED)
            .size(16)
            .text_size(SIZE_META)
            .style(checkbox_style)
            .on_toggle(|on| Message::ConfirmClear(Some(on))),
        hint(LEARNED_HELP),
        text(FINAL)
            .size(SIZE_META)
            .font(FONT_MEDIUM)
            .color(theme::DANGER),
    ]
    .spacing(6)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::TrackerApp;
    use crate::fixtures::test_app;

    #[test]
    fn the_confirmation_says_what_goes_and_what_stays() {
        let (_dir, mut app) = test_app();
        let shown =
            |app: &TrackerApp| crate::chrome::texts_of(crate::settings::data_body(app, false));
        assert!(!shown(&app).iter().any(|t| t == GOES));
        let _ = app.update(Message::ConfirmClear(Some(false)));
        let texts = shown(&app);
        for line in [QUESTION, GOES, STAYS, LEARNED, LEARNED_HELP, FINAL] {
            assert!(texts.iter().any(|t| t == line), "{line}: {texts:?}");
        }
    }

    /// The choice lasts for one confirmation only.
    #[test]
    fn the_learned_pictures_box_starts_off_every_time() {
        let (_dir, mut app) = test_app();
        // A demo app ignores the delete. The returned task is never run.
        app.fixture = None;
        let _ = app.update(Message::ConfirmClear(Some(true)));
        assert_eq!(app.confirm_clear, Some(true));
        let _ = app.update(Message::ClearData);
        assert_eq!(app.confirm_clear, None);
        let _ = app.update(Message::ConfirmClear(Some(true)));
        let _ = app.update(Message::ConfirmClear(None));
        assert_eq!(app.confirm_clear, None);
    }
}
