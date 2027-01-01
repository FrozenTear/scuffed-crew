//! "What leaves your PC": the dialog the Website account's link opens
//! (spec p6). It lists every time this app or the tracker sends anything
//! off this computer, and what goes with it. Each line follows the code:
//! the upload body (`StatsUploadEntry` in the types crate), the opt-in
//! training crops (`stat_tracker::sync::training`), the reader packs
//! (`stat_tracker::packs`), the player name request at start, the update
//! check (GitHub releases), the season list, the sign-in and token check,
//! and Report a problem.

use iced::widget::{
    Column, button, column, container, mouse_area, opaque, responsive, row, space, text,
};
use iced::{Element, Fill, Padding};

use crate::app::{Message, TrackerApp};
use crate::scroll_gutter::guttered_scrollable;
use crate::settings_open::OpenMsg;
use crate::settings_update::Msg;
use crate::theme::{
    self, FONT_BOLD, FONT_MEDIUM, FONT_SEMIBOLD, SIZE_BODY, SIZE_LABEL, SIZE_META, TEXT, TEXT_2,
};

const TITLE: &str = "What leaves your PC";

/// Inset around the card, same as the other dialog shells.
const LAYER_PAD: f32 = 28.0;
const CARD_PAD: f32 = 24.0;
const CARD_MAX_WIDTH: f32 = 560.0;
/// Soft cap, same as the Uninstall dialog. A short window caps it lower.
const CARD_MAX_HEIGHT: f32 = 560.0;
/// Reserved for the title and Close row so the body cap does not eat them.
const TITLE_SLOT: f32 = 32.0;
const CLOSE_SLOT: f32 = 36.0;
const COL_SPACING: f32 = 16.0;

/// The bans and picks in the game upload: values only, never a picture.
/// Bans read at 2560x1440 or 1920x1080, picks at 2560x1440 only, and the
/// switch starts on.
pub(crate) const BANS_PICKS_LINE: &str = "With Read bans and picks on (it starts on): the bans and picks the tracker read (bans at 2560x1440 or 1920x1080, picks at 2560x1440 only), sent with the game as values only, never a picture.";

/// The rank fields in the game upload: read values only, never a picture.
/// Rank screen pictures go only as training crops, when the member turns
/// that kind on, or in a report: the result word (`crops/outcome.png`)
/// always, the rest (`crops/rank.png`) only with Include rank screen on.
pub(crate) const RANK_LINE: &str = "With Read my rank after Comp games on: what the tracker read on the rank screen after the game (role, rank, division, progress and its change, its labels, the share of players you rank above, hero SR and its change, the next mode banner) and on the queue title before it, each with how sure the reader was, and the queue the game was played in (role or open queue, 5v5 or 6v6, Quick Play, Stadium, or unknown). A Competitive game with no rank screen read still sends the queue when the queue title was read as role or open queue. A Quick Play, Unranked or Stadium game sends the queue and the queue title, never the Competitive rank screen fields. A Stadium map with no queue title still sends stadium. Only the values it read are sent with the game, never a picture of either screen. Parts of the rank screen go only as training crops (below), when you turn that kind on, or in a report you send: the result word, and with Include rank screen on also the role line, the rank emblem and the progress bar. Arcade and Custom games send none of this. A confident Arcade or Custom title on a Stadium map stays on this PC.";

/// Heading and lines for each thing that is sent.
pub(crate) const SECTIONS: [(&str, &[&str]); 7] = [
    (
        "Game uploads, while a website is connected",
        &[
            "After each game, your own row: hero, role, map, mode, result, eliminations, deaths, assists, damage, healing, mitigation, when it was played, the in-game name of the account you were playing on when the tracker knows it, and the main account name.",
            "With it: whether you edited the game, which reader read it and which numbers it was not sure of.",
            BANS_PICKS_LINE,
            RANK_LINE,
            "Games you delete here are deleted on the website too.",
            "No pictures, and no other player's name or stats. It goes only to the website you connected, with your token.",
            "Game uploads are on while a website and token are set. live_upload = false in config.toml, above the first line in [brackets], turns them off once the tracker restarts.",
        ],
    ),
    (
        "Training crops, only the kinds you turn on at the website",
        &[
            "Small pictures of what the tracker read, at their own size. From a Tab it keeps for its game: the map name banner, and with the New reader your hero portrait from the career panel and the number cells of your own row. From the rank screen after a competitive game, up to three parts: your role icon and name when you queued for a role, the rank emblem and tier, and the progress bar with your progress, the \"Higher ranked than N%\" percentile and its change.",
            "With each: a random number for the game, the screen size and which screen it came from. The website also keeps the tracker version (its User-Agent) with each one. With a hero portrait, the hero when the tracker recognized it, the name of the hero picture pack it was compared with, and how sure the reader was. With a number cell, its column and your hero. With a rank screen part, which part it is and where on the screen it was cut. Never whole screens or other players' rows, and never a part where the game shows names or chat, but text another program draws over the game can still show in one.",
            "Sent with your token while game uploads are on. Delete my training crops, under Website account, removes them from the website.",
            "While game uploads are on, the tracker itself asks the website which kinds you allow, with your token, when it starts and every 10 minutes, even with every kind off, and before each send. That question sends no pictures and no games.",
        ],
    ),
    (
        "Website account",
        &[
            "Signing in sends the website the name \"Scuffed Tracker\" and the app version. Checking a token you paste in the setup guide sends that token.",
            "Opening Settings asks the website which account the saved token belongs to, who can see your stats and which training crops you allow. Saving a website or token while Settings is open asks again which training crops you allow. The app also reads the website's season list, at start and every 30 minutes.",
            "When the tracker starts with no main in-game name set, it asks the website for the one saved there, with your token.",
            "None of these sends your games.",
        ],
    ),
    (
        "Reader packs",
        &[
            "The tracker downloads its reader packs (the templates it reads screens with) from the website you connected, also with game uploads off. With your token and the tracker version it asks for the list when it starts, again while a pack is missing, and about every hour between games, and it downloads the packs that are new. Download reader pack in the setup guide asks too. Nothing about your games is sent.",
        ],
    ),
    (
        "Update check",
        &[
            "At start, every 6 hours and on Check now the app asks GitHub for the list of releases. Installing an update downloads it from GitHub. Nothing about you or your games is sent.",
        ],
    ),
    (
        "Report a problem",
        &["Only when you send a report from its window, with what that window lists."],
    ),
    (
        "Not sent",
        &[
            "Screen captures, debug images and the stored games stay on this computer, apart from the training crops above (parts of a Tab and of the rank screen) and a report you send. Share stat pictures and Report pictures are not read by this version and start off when they come.",
            "Mouse stats stay on this PC.",
        ],
    ),
];

/// The dialog as a layer over the window, while it is open. Esc closes it.
pub(crate) fn layer(app: &TrackerApp) -> Option<crate::dialog_focus::Dialog<'_>> {
    let open = app.page_state.opened.what_leaves_open;
    open.then(|| crate::dialog_focus::Dialog::new(dialog(), Some(close())))
}

fn close() -> Message {
    Message::SettingsPage(Msg::Open(OpenMsg::WhatLeaves(false)))
}

fn dialog<'a>() -> Element<'a, Message> {
    // iced draws the scrollbar over the right edge of the body, so the
    // body uses [`guttered_scrollable`]: the Settings gutter stays free
    // on the right whether or not the bar shows, and the lines do not
    // rewrap when the window gets short enough to scroll.
    //
    // The card shrinks to its content, capped at [`CARD_MAX_HEIGHT`] or
    // the window minus [`LAYER_PAD`] on each side, and the body scrolls
    // so Close stays in view. Height(Fill) used to keep Close visible
    // after Shrink clipped it, but it also stretched the card over the
    // window. Presses on the dimmed backdrop close the dialog; the card
    // is opaque so a click on the title, the body, or the 24 px panel
    // padding does not fall through.
    let mut backdrop = theme::BG;
    backdrop.a = 0.88;
    let dim = move |_theme: &iced::Theme| container::Style {
        background: Some(iced::Background::Color(backdrop)),
        ..container::Style::default()
    };
    responsive(move |size| {
        let card_max = (size.height - LAYER_PAD * 2.0).clamp(
            TITLE_SLOT + CLOSE_SLOT + COL_SPACING * 2.0 + CARD_PAD * 2.0,
            CARD_MAX_HEIGHT,
        );
        let body_max =
            (card_max - CARD_PAD * 2.0 - TITLE_SLOT - CLOSE_SLOT - COL_SPACING * 2.0).max(64.0);
        let mut body = Column::new().spacing(14);
        for (heading, lines) in SECTIONS {
            let mut part =
                column![text(heading).size(SIZE_META).font(FONT_BOLD).color(TEXT)].spacing(4);
            for line in lines {
                part = part.push(text(*line).size(SIZE_LABEL).font(FONT_MEDIUM).color(TEXT_2));
            }
            body = body.push(part);
        }
        let done = button(
            text("Close")
                .size(SIZE_META)
                .font(FONT_SEMIBOLD)
                .color(TEXT),
        )
        .padding(Padding::from([7, 14]))
        .style(theme::ghost_btn())
        .on_press(close());
        let card = container(
            column![
                text(TITLE)
                    .size(SIZE_BODY + 4.0)
                    .font(FONT_BOLD)
                    .color(TEXT),
                container(guttered_scrollable(body)).max_height(body_max),
                row![space().width(Fill), done],
            ]
            .spacing(COL_SPACING),
        )
        .padding(CARD_PAD)
        .max_width(CARD_MAX_WIDTH)
        .max_height(card_max)
        .style(theme::surface_panel);
        // Content is updated first, so opaque(card) absorbs presses on
        // the title, body, and padding; only a press on the dimmed area
        // reaches on_press and closes. The outer opaque reports Idle over
        // the whole layer (a bare mouse_area reports None), so the window
        // Stack hides the cursor from the page: no wheel or hover below.
        opaque(
            mouse_area(
                container(opaque(card))
                    .padding(LAYER_PAD)
                    .center(Fill)
                    .width(Fill)
                    .height(Fill)
                    .style(dim),
            )
            .on_press(close()),
        )
    })
    .into()
}

#[cfg(test)]
mod tests {
    use stat_tracker::sync::UploadKind;

    use super::*;

    #[test]
    fn the_dialog_opens_and_closes_from_its_messages() {
        let (_dir, mut app) = crate::fixtures::test_app();
        assert!(layer(&app).is_none());
        let _ = app.update(Message::SettingsPage(Msg::Open(OpenMsg::WhatLeaves(true))));
        assert!(
            layer(&app).is_some(),
            "a demo may open it: it changes nothing"
        );
        let _ = app.update(close());
        assert!(layer(&app).is_none());
    }

    #[test]
    fn the_upload_lines_name_every_stat_field_sent() {
        let upload = SECTIONS[0].1.join(" ");
        for field in [
            "hero",
            "role",
            "map",
            "mode",
            "result",
            "eliminations",
            "deaths",
            "assists",
            "damage",
            "healing",
            "mitigation",
            "played",
        ] {
            assert!(upload.contains(field), "{field}");
        }
    }

    /// The bans and picks line sits under Game uploads, says they start on,
    /// are read at 2560x1440 (bans also at 1920x1080), and go with the game
    /// as values only.
    #[test]
    fn the_bans_picks_line_says_values_go_with_uploads_at_2560x1440() {
        assert!(SECTIONS[0].0.starts_with("Game uploads"));
        assert_eq!(SECTIONS[0].1[2], BANS_PICKS_LINE);
        assert!(
            BANS_PICKS_LINE.contains("it starts on")
                && BANS_PICKS_LINE.contains("2560x1440")
                && BANS_PICKS_LINE.contains("1920x1080")
                && BANS_PICKS_LINE.contains("values only")
                && BANS_PICKS_LINE.contains("never a picture"),
            "{BANS_PICKS_LINE}"
        );
        assert!(SECTIONS[0].1[0].starts_with("After each game, your own row:"));
        assert!(!SECTIONS[0].1[0].contains("own row only"));
    }

    /// The rank line sits under Game uploads, says the rank fields are what
    /// was read (not a picture), and matches the switch's help.
    #[test]
    fn the_rank_line_says_the_read_values_go_with_uploads_not_a_picture() {
        assert!(SECTIONS[0].0.starts_with("Game uploads"));
        assert_eq!(SECTIONS[0].1[3], RANK_LINE);
        assert_eq!(
            RANK_LINE,
            "With Read my rank after Comp games on: what the tracker read on the rank screen after the game (role, rank, division, progress and its change, its labels, the share of players you rank above, hero SR and its change, the next mode banner) and on the queue title before it, each with how sure the reader was, and the queue the game was played in (role or open queue, 5v5 or 6v6, Quick Play, Stadium, or unknown). A Competitive game with no rank screen read still sends the queue when the queue title was read as role or open queue. A Quick Play, Unranked or Stadium game sends the queue and the queue title, never the Competitive rank screen fields. A Stadium map with no queue title still sends stadium. Only the values it read are sent with the game, never a picture of either screen. Parts of the rank screen go only as training crops (below), when you turn that kind on, or in a report you send: the result word, and with Include rank screen on also the role line, the rank emblem and the progress bar. Arcade and Custom games send none of this. A confident Arcade or Custom title on a Stadium map stays on this PC."
        );
        let help = crate::settings_keys::RANK_HELP;
        assert!(
            help.contains("uploads") && help.contains("never a picture"),
            "{help}"
        );
        assert!(SECTIONS[0].1[5].starts_with("No pictures"));
    }

    /// What the training crop lines must say for `kind`. An exhaustive
    /// match, so a new `UploadKind` does not build until it has copy here.
    fn kind_copy(kind: UploadKind) -> &'static [&'static str] {
        match kind {
            UploadKind::HeroIcon => &["hero portrait"],
            UploadKind::StatDigits => &["number cells of your own row"],
            UploadKind::MapName => &["map name banner"],
            UploadKind::Rank => &[
                "rank screen after a competitive game",
                "role icon",
                "rank emblem and tier",
                "progress bar",
                "\"Higher ranked than N%\" percentile",
                "With a rank screen part, which part it is and where on the screen it was cut.",
            ],
        }
    }

    /// The training crop lines name every kind the tracker can send, and
    /// Not sent does not say rank screen pictures stay on this computer.
    #[test]
    fn the_training_lines_name_every_upload_kind() {
        assert!(SECTIONS[1].0.starts_with("Training crops"));
        let training = SECTIONS[1].1.join(" ");
        for kind in UploadKind::ALL {
            for said in kind_copy(kind) {
                assert!(training.contains(said), "{kind:?}: {said}");
            }
        }
        assert!(SECTIONS[6].0 == "Not sent" && SECTIONS[6].1[0].contains("rank screen"));
        // A report sends pictures too.
        assert!(SECTIONS[6].1[0].contains("and a report you send"));
    }

    /// What the daemon asks the website at start besides the uploads
    /// (`daemon::lifecycle::run`): the in-game name and the reader packs.
    #[test]
    fn the_lines_name_the_name_request_and_the_pack_downloads() {
        let text = |heading: &str| {
            let (_, lines) = SECTIONS.iter().find(|(h, _)| *h == heading).unwrap();
            lines.join(" ")
        };
        let account = text("Website account");
        for said in [
            "asks the website for the one saved there",
            "who can see your stats",
        ] {
            assert!(account.contains(said), "{said}");
        }
        assert!(account.contains(crate::setup_guide::DEVICE_LABEL));
        let packs = text("Reader packs");
        for said in ["downloads", "when it starts", "every hour", "your token"] {
            assert!(packs.contains(said), "{said}");
        }
        assert_eq!(stat_tracker::packs::RECHECK_EVERY.as_secs(), 60 * 60);
        assert!(text("Update check").contains("every 6 hours"));
        assert_eq!(crate::update::UPDATE_RECHECK_EVERY.as_secs(), 6 * 60 * 60);
    }

    /// The upload switch has no row in Settings, so no text may point to it.
    #[test]
    fn no_line_names_the_hidden_upload_switch() {
        assert!(!crate::settings_model::row_shown("live_upload"));
        for (heading, lines) in SECTIONS {
            for line in [&heading].into_iter().chain(lines) {
                assert!(!line.contains("Upload games"), "{line}");
            }
        }
        assert!(!crate::training_card::ABOUT.contains("Upload games"));
    }

    /// Below a `[table]` line TOML reads the key as part of that table and it
    /// does nothing, so the dialog says where it goes.
    #[test]
    fn the_upload_line_says_where_live_upload_goes_in_the_file() {
        let uploads = SECTIONS[0].1.join(" ");
        assert!(uploads.contains(
            "live_upload = false in config.toml, above the first line in [brackets], turns them off"
        ));
        let file = |above: &str, below: &str| {
            let text = format!(
                "data_dir = \"/tmp/sst\"\n{above}[sync]\nserver_url = \"https://site.example\"\ntoken = \"t\"\n{below}"
            );
            stat_tracker::config::Config::parse_file_contents(&text).expect("loads")
        };
        assert!(!file("live_upload = false\n", "").live_upload);
        assert!(file("", "live_upload = false\n").live_upload);
    }

    /// The training crop lines say what goes with each crop, and that the
    /// tracker reads the consent on its own, not only when Settings opens.
    #[test]
    fn the_training_lines_name_the_trackers_own_consent_read_and_version() {
        let training = SECTIONS[1].1.join(" ");
        assert!(SECTIONS[1].0.starts_with("Training crops"));
        for said in [
            "User-Agent",
            "tracker version",
            "when it starts and every 10 minutes",
            "even with every kind off",
        ] {
            assert!(training.contains(said), "{said}");
        }
        for (_, lines) in SECTIONS {
            for line in lines {
                assert!(
                    !line.contains('\u{2014}') && !line.contains('\u{2013}'),
                    "{line}"
                );
            }
        }
    }
}
