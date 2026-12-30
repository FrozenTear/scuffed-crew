//! Report a problem dialog layout: fixed title, scrolling middle, pinned
//! footer. Keyboard stays in the dialog layer (`dialog_focus`).

use iced::widget::{
    Column, Row, button, column, container, row, scrollable, space, text, text_input,
};
use iced::{Alignment, Background, Element, Fill, Length, Padding, Theme};

use super::report_answers::{PICK_GAME_COPY, empty_picker_copy, needs_game_pick, visible_choices};
use super::report_preview::{OFFICERS_LINE, picture_caption, plain_file_name, send_needs_own_row};
use super::{
    GameReportCategory, NAME_HINT, PickedKind, ReportDialog, ReportMessage, ReportUi, SendOutcome,
    SendState, category_label, msg,
};
use crate::app::Message;
use crate::scroll_gutter::{guttered_scrollable, wrap_text};
use crate::theme::{
    self, FONT_BOLD, FONT_EXTRABOLD, FONT_MEDIUM, FONT_SEMIBOLD, ON_ACCENT, SIZE_BODY,
    SIZE_FEATURED, SIZE_LABEL, SIZE_META, TEXT, TEXT_2, TEXT_3,
};
use chrono::Local;
use stat_tracker::report::GameCategory;
use stat_tracker::report::LogOnlyCategory;
use stat_tracker::report::bundle::REASON_TEXT_MAX_CHARS;

pub fn view<'a>(ui: &'a ReportUi) -> Element<'a, Message> {
    let card = match ui {
        ReportUi::CrashPrompt { last_seen } => crash_card(*last_seen),
        ReportUi::Dialog(dialog) => dialog_card(dialog),
    };
    let mut backdrop = theme::BG;
    backdrop.a = 0.88;
    iced::widget::opaque(
        container(card)
            .padding(16)
            .center(Fill)
            .style(move |_theme| container::Style {
                background: Some(Background::Color(backdrop)),
                ..container::Style::default()
            }),
    )
}

fn crash_card(last_seen: Option<chrono::DateTime<chrono::Utc>>) -> Element<'static, Message> {
    let when = last_seen
        .map(|t| {
            format!(
                "It stopped around {}.",
                t.with_timezone(&Local).format("%Y-%m-%d %H:%M")
            )
        })
        .unwrap_or_default();
    let body = column![
        text("The tracker stopped unexpectedly. Send a report?")
            .size(theme::SIZE_TITLE)
            .font(FONT_BOLD)
            .color(TEXT),
        text(when).size(SIZE_META).font(FONT_MEDIUM).color(TEXT_2),
        text("You see the report before anything is sent.")
            .size(SIZE_META)
            .font(FONT_MEDIUM)
            .color(TEXT_3),
        row![
            btn("No", TEXT)
                .style(theme::ghost_btn())
                .on_press(msg(ReportMessage::CrashNo)),
            btn("Yes", ON_ACCENT)
                .style(theme::chip(true))
                .on_press(msg(ReportMessage::CrashYes)),
        ]
        .spacing(8),
    ]
    .spacing(10)
    .width(Fill);
    container(body)
        .padding(24)
        .width(Length::Fixed(640.0))
        .max_height(300.0)
        .style(theme::surface_panel)
        .into()
}

fn dialog_card(d: &ReportDialog) -> Element<'_, Message> {
    let title = text("Report a problem")
        .size(SIZE_FEATURED)
        .font(FONT_EXTRABOLD)
        .color(TEXT);
    let middle = container(guttered_scrollable(dialog_body(d)).height(Fill).width(Fill))
        .height(Fill)
        .width(Fill)
        .clip(true);
    let card = column![title, middle, footer(d)]
        .spacing(12)
        .width(Fill)
        .height(Fill);
    container(card)
        .padding(20)
        .width(Fill)
        .max_width(720.0)
        .height(Fill)
        .style(theme::surface_panel)
        .into()
}

fn dialog_body(d: &ReportDialog) -> Element<'_, Message> {
    let mut body = column![].spacing(10).width(Fill);
    body = body.push(group_label("About the tracker"));
    body = body.push(log_chips(d));
    body = body.push(game_row(d));
    body = body.push(
        text(match d.picked() {
            Some(PickedKind::Log(category)) => category_hint(category),
            Some(PickedKind::Game(category)) => game_hint(category),
            None if d.is_game() => "Pick what was wrong with this game before you send the report.",
            None => "Pick what kind of problem this is before you send the report.",
        })
        .size(SIZE_META)
        .font(FONT_MEDIUM)
        .color(TEXT_3),
    );
    if needs_game_pick(d) {
        body = body.push(
            text(PICK_GAME_COPY)
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_2),
        );
    }
    body = body.push(answer_fields(d));
    body = body.push(note_box(d));
    body = body.push(training_switch(d));
    if d.is_game() {
        body = body.push(super::rank::rank_box(d));
    }
    if d.is_game() && !d.kit_images.is_empty() {
        body = body.push(kit_pictures(d));
    } else if let Some(note) = d.pictures_note() {
        body = body.push(text(note).size(SIZE_META).font(FONT_MEDIUM).color(TEXT_3));
    }
    body = body.push(preview_block(d));
    body.into()
}

fn group_label(label: &'static str) -> Element<'static, Message> {
    text(label)
        .size(SIZE_META)
        .font(FONT_SEMIBOLD)
        .color(TEXT_2)
        .into()
}

fn log_chips(d: &ReportDialog) -> Element<'_, Message> {
    let mut chips = Row::new().spacing(6);
    for category in [
        LogOnlyCategory::Crash,
        LogOnlyCategory::Performance,
        LogOnlyCategory::Other,
    ] {
        let selected = d.is_picked(PickedKind::Log(category));
        let mut chip = btn(
            category_label(category),
            if selected { ON_ACCENT } else { TEXT_2 },
        )
        .style(theme::chip(selected));
        if !d.busy() && !d.sent() {
            chip = chip.on_press(msg(ReportMessage::Category(category)));
        }
        chips = chips.push(chip);
    }
    chips.into()
}

fn game_row(d: &ReportDialog) -> Element<'_, Message> {
    let mut col = column![group_label("About a game")].spacing(6).width(Fill);
    for row_cats in GameCategory::ALL.chunks(4) {
        let mut chips = Row::new().spacing(6);
        for category in row_cats.iter().copied() {
            let selected = d.is_picked(PickedKind::Game(category));
            let mut chip = btn(category.label(), if selected { ON_ACCENT } else { TEXT_2 })
                .style(theme::chip(selected));
            if !d.busy() && !d.sent() {
                chip = chip.on_press(msg(ReportMessage::GameCategory(category)));
            }
            chips = chips.push(chip);
        }
        col = col.push(chips);
    }
    if d.is_game() && !d.game_category.is_some_and(|c| c.allows_missing_kit()) {
        col = col.push(game_picker(d));
    }
    col.into()
}

fn game_picker(d: &ReportDialog) -> Element<'_, Message> {
    let mut col = column![
        text("Which game")
            .size(SIZE_META)
            .font(FONT_SEMIBOLD)
            .color(TEXT_2)
    ]
    .spacing(4)
    .width(Fill);
    if d.game_choices.is_empty() {
        return col
            .push(
                text(empty_picker_copy(d.list_unreadable))
                    .size(SIZE_META)
                    .font(FONT_MEDIUM)
                    .color(TEXT_3),
            )
            .into();
    }
    let shown = visible_choices(d);
    let newest = d.game_choices.first().map(|c| c.session_id.as_str());
    for choice in shown {
        let selected = d.game_session.as_deref() == Some(choice.session_id.as_str());
        let enabled = choice.has_kit;
        let mut label = choice.label.clone();
        if newest == Some(choice.session_id.as_str()) {
            label.push_str("  Newest");
        }
        let mut chip = btn(
            label,
            if selected {
                ON_ACCENT
            } else if enabled {
                TEXT_2
            } else {
                TEXT_3
            },
        )
        .style(theme::chip(selected));
        if enabled && !d.busy() && !d.sent() {
            chip = chip.on_press(msg(ReportMessage::PickGame(choice.session_id.clone())));
        }
        col = col.push(chip);
    }
    if !d.show_all_games && d.game_choices.len() > super::report_answers::PICKER_PREVIEW {
        let mut more = btn("Show more games", TEXT).style(theme::ghost_btn());
        if !d.busy() && !d.sent() {
            more = more.on_press(msg(ReportMessage::ShowMoreGames));
        }
        col = col.push(more);
    }
    col.into()
}

fn answer_fields(d: &ReportDialog) -> Element<'_, Message> {
    match d.picked() {
        Some(PickedKind::Game(GameCategory::MissedGame)) => row![
            labelled_input(
                "Roughly when was the game?",
                "Today, around 21:30",
                &d.missed_when,
                d,
                ReportMessage::MissedWhen,
            ),
            labelled_input(
                "Which map?",
                "Nepal",
                &d.missed_map,
                d,
                ReportMessage::MissedMap,
            ),
        ]
        .spacing(10)
        .into(),
        Some(PickedKind::Game(category)) if super::report_answers::asks_right_value(category) => {
            labelled_input(
                "What should the right value have been?",
                "Eliminations 21, not 12",
                &d.right_value,
                d,
                ReportMessage::RightValue,
            )
        }
        Some(PickedKind::Game(_)) => space().height(0).into(),
        _ => space().height(0).into(),
    }
}

fn labelled_input<'a>(
    label: &'static str,
    placeholder: &'static str,
    value: &'a str,
    d: &ReportDialog,
    on_input: fn(String) -> ReportMessage,
) -> Element<'a, Message> {
    let mut input = text_input(placeholder, value)
        .padding(Padding::from([8, 10]))
        .size(SIZE_BODY)
        .style(theme::text_input_style)
        .width(Fill);
    if !d.busy() && !d.sent() {
        input = input.on_input(move |t| msg(on_input(t)));
    }
    column![
        text(label)
            .size(SIZE_META)
            .font(FONT_SEMIBOLD)
            .color(TEXT_2),
        input,
    ]
    .spacing(4)
    .width(Fill)
    .into()
}

fn note_box(d: &ReportDialog) -> Element<'_, Message> {
    let mut input = text_input(d.note_hint(), &d.text)
        .padding(Padding::from([8, 10]))
        .size(SIZE_BODY)
        .style(theme::text_input_style)
        .width(Fill);
    if !d.busy() && !d.sent() {
        input = input.on_input(|t| msg(ReportMessage::Text(t)));
    }
    column![
        text("Note (optional)")
            .size(SIZE_META)
            .font(FONT_SEMIBOLD)
            .color(TEXT_2),
        input,
        text(format!(
            "{NAME_HINT} Names are scrubbed anyway. {} of {REASON_TEXT_MAX_CHARS} characters left.",
            super::report_answers::remaining_reason_chars(d)
        ))
        .size(SIZE_LABEL)
        .font(FONT_MEDIUM)
        .color(TEXT_3),
    ]
    .spacing(4)
    .width(Fill)
    .into()
}

fn training_switch(d: &ReportDialog) -> Element<'_, Message> {
    let toggle = if d.busy() || d.sent() {
        None
    } else {
        Some(Box::new(|on| msg(ReportMessage::Training(on))) as Box<dyn Fn(bool) -> Message>)
    };
    container(
        row![
            column![
                text("Keep this report for training")
                    .size(SIZE_META)
                    .font(FONT_SEMIBOLD)
                    .color(TEXT),
                text("Without this, it is deleted 30 days after it is sent.")
                    .size(SIZE_LABEL)
                    .font(FONT_MEDIUM)
                    .color(TEXT_3),
            ]
            .spacing(2)
            .width(Fill),
            crate::settings_rows::switch(d.training, toggle),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding(12)
    .style(theme::stat_box)
    .into()
}

fn kit_pictures(d: &ReportDialog) -> Element<'_, Message> {
    let mut col = column![
        text("Pictures in this report")
            .size(SIZE_META)
            .font(FONT_SEMIBOLD)
            .color(TEXT_2),
        btn(
            if d.image_actual {
                "Fit to the dialog"
            } else {
                "Actual size"
            },
            TEXT,
        )
        .style(theme::ghost_btn())
        .on_press(msg(ReportMessage::ToggleImageScale)),
    ]
    .spacing(6)
    .width(Fill);
    for image in &d.kit_images {
        let widget = iced::widget::image(image.handle.clone());
        let shown: Element<'_, Message> = if d.image_actual {
            scrollable(
                widget
                    .width(Length::Fixed(image.width as f32))
                    .height(Length::Fixed(image.height as f32)),
            )
            .direction(iced::widget::scrollable::Direction::Both {
                vertical: iced::widget::scrollable::Scrollbar::default(),
                horizontal: iced::widget::scrollable::Scrollbar::default(),
            })
            .width(Fill)
            .height(Length::Fixed(320.0))
            .into()
        } else {
            widget.width(Fill).into()
        };
        col = col.push(
            text(picture_caption(&image.path))
                .size(SIZE_LABEL)
                .font(FONT_MEDIUM)
                .color(TEXT_3),
        );
        col = col.push(shown);
    }
    col.into()
}

fn preview_block(d: &ReportDialog) -> Element<'_, Message> {
    let mut col = column![
        text(if d.sent() {
            "Sent"
        } else {
            "What will be sent"
        })
        .size(SIZE_BODY)
        .font(FONT_BOLD)
        .color(TEXT)
    ]
    .spacing(6)
    .width(Fill);
    match &d.built {
        _ if d.building.is_some() || d.text_edited_at.is_some() => {
            col = col.push(
                text("Updating the preview...")
                    .size(SIZE_META)
                    .font(FONT_MEDIUM)
                    .color(TEXT_3),
            );
        }
        None => {}
        Some(Err(e)) => {
            col = col.push(
                wrap_text(e.as_str())
                    .size(SIZE_META)
                    .font(FONT_MEDIUM)
                    .color(theme::DANGER),
            );
        }
        Some(Ok(zip)) => {
            let pictures = if zip.images.is_empty() {
                "No pictures."
            } else {
                "The pictures above are the ones in the zip."
            };
            col = col.push(
                text(format!(
                    "One zip, {}. {pictures} The log is scrubbed before it leaves this PC.",
                    size_text(zip.bytes.len() as u64)
                ))
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_2),
            );
            col = col.push(plain_file_row(
                plain_file_name("manifest.json"),
                zip.manifest_json.len() as u64,
            ));
            for file in &zip.files {
                col = col.push(plain_file_row(plain_file_name(&file.path), file.bytes));
            }
            if d.show_file_details {
                col = col.push(file_details(
                    "manifest.json",
                    zip.manifest_json.len() as u64,
                    &stat_tracker::report::bundle::sha256_hex(zip.manifest_json.as_bytes()),
                ));
                for file in &zip.files {
                    col = col.push(file_details(&file.path, file.bytes, &file.sha256));
                }
            }
            for line in super::left_out_lines(zip) {
                col = col.push(super::rank::left_out_text(line));
            }
            col = col.push(
                row![
                    btn(
                        if d.show_file_details {
                            "Hide file details"
                        } else {
                            "Show file details"
                        },
                        TEXT,
                    )
                    .style(theme::ghost_btn())
                    .on_press(msg(ReportMessage::ToggleFileDetails)),
                    btn(
                        if d.show_log {
                            "Hide the log"
                        } else {
                            "Show the log"
                        },
                        TEXT,
                    )
                    .style(theme::ghost_btn())
                    .on_press(msg(ReportMessage::ToggleLog)),
                ]
                .spacing(8),
            );
            if d.show_log {
                let log = if zip.log_text.trim().is_empty() {
                    "(no log lines in the window)"
                } else {
                    zip.log_text.as_str()
                };
                col = col.push(
                    container(
                        guttered_scrollable(
                            text(log)
                                .size(SIZE_LABEL)
                                .font(iced::Font::MONOSPACE)
                                .color(TEXT_2)
                                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                        )
                        .height(Length::Fixed(220.0))
                        .width(Fill),
                    )
                    .padding(8)
                    .style(theme::stat_box),
                );
            }
        }
    }
    col.into()
}

fn plain_file_row<'a>(name: &'a str, bytes: u64) -> Element<'a, Message> {
    row![
        text(name).size(SIZE_META).font(FONT_SEMIBOLD).color(TEXT),
        space().width(Fill),
        text(size_text(bytes))
            .size(SIZE_META)
            .font(FONT_MEDIUM)
            .color(TEXT_3),
    ]
    .into()
}

fn file_details<'a>(path: &str, bytes: u64, sha256: &str) -> Element<'a, Message> {
    column![
        wrap_text(format!("{path}, {}", size_text(bytes)))
            .size(SIZE_META)
            .font(FONT_SEMIBOLD)
            .color(TEXT),
        wrap_text(format!("sha256 {sha256}"))
            .size(SIZE_LABEL)
            .font(iced::Font::MONOSPACE)
            .color(TEXT_3),
    ]
    .spacing(2)
    .into()
}

fn size_text(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} bytes")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn footer(d: &ReportDialog) -> Element<'_, Message> {
    container(
        column![status_block(d), officers_line(d), actions(d)]
            .spacing(8)
            .width(Fill),
    )
    .padding(Padding {
        top: 8.0,
        right: 0.0,
        bottom: 4.0,
        left: 0.0,
    })
    .width(Fill)
    .into()
}

fn officers_line(d: &ReportDialog) -> Element<'_, Message> {
    if d.sent() || !d.linked {
        return space().height(0).into();
    }
    text(OFFICERS_LINE)
        .size(SIZE_META)
        .font(FONT_MEDIUM)
        .color(TEXT_2)
        .into()
}

fn status_block(d: &ReportDialog) -> Element<'_, Message> {
    let mut col = column![].spacing(6).width(Fill);
    if !d.linked && !d.sent() {
        col = col.push(
            text(
                "The tracker is not linked, so Send is off. Link it in Settings, or use Save \
                 report and give the file to an officer.",
            )
            .size(SIZE_META)
            .font(FONT_MEDIUM)
            .color(theme::WARN),
        );
    }
    match &d.send {
        SendState::Idle => {}
        SendState::Sending => {
            col = col.push(
                text("Sending...")
                    .size(SIZE_META)
                    .font(FONT_MEDIUM)
                    .color(TEXT_2),
            );
        }
        SendState::Done(SendOutcome::Sent {
            id,
            expires_at,
            reports_url,
        }) => {
            let expiry = match expires_at {
                Some(t) => format!(
                    "It is deleted on {} (your local time, UTC{}).",
                    t.with_timezone(&Local).format("%Y-%m-%d %H:%M"),
                    t.with_timezone(&Local).format("%:z")
                ),
                None => "It is kept for training until you withdraw it.".into(),
            };
            col = col.push(
                wrap_text(format!("Report sent. Id {id}. {expiry}"))
                    .size(SIZE_META)
                    .font(FONT_SEMIBOLD)
                    .color(theme::OK),
            );
            if !reports_url.is_empty() {
                col = col.push(
                    row![
                        text("Delete it or withdraw training on My reports.")
                            .size(SIZE_META)
                            .font(FONT_MEDIUM)
                            .color(TEXT_2),
                        btn("Open My reports", TEXT)
                            .style(theme::ghost_btn())
                            .on_press(msg(ReportMessage::OpenMyReports(reports_url.clone()))),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                );
            }
        }
        SendState::Done(SendOutcome::Failed(reason)) => {
            col = col.push(
                wrap_text(reason.as_str())
                    .size(SIZE_META)
                    .font(FONT_SEMIBOLD)
                    .color(theme::DANGER),
            );
        }
    }
    if d.confirm_save {
        col = col.push(
            text(super::PRIVATE_WARNING)
                .size(SIZE_META)
                .font(FONT_SEMIBOLD)
                .color(theme::WARN),
        );
    }
    match &d.saved {
        Some(Ok(path)) => {
            col = col.push(
                wrap_text(format!("Saved to {}", path.display()))
                    .size(SIZE_META)
                    .font(FONT_SEMIBOLD)
                    .color(theme::OK),
            );
        }
        Some(Err(e)) => {
            col = col.push(
                wrap_text(e.as_str())
                    .size(SIZE_META)
                    .font(FONT_SEMIBOLD)
                    .color(theme::DANGER),
            );
        }
        None => {}
    }
    col.into()
}

fn actions(d: &ReportDialog) -> Element<'_, Message> {
    let mut close = btn(if d.sent() { "Done" } else { "Cancel" }, TEXT).style(theme::ghost_btn());
    if !d.busy() {
        close = close.on_press(msg(ReportMessage::Close));
    }
    if d.confirm_save {
        let label = if d.saving { "Saving..." } else { "Save anyway" };
        return row![
            close,
            btn("Don't save", TEXT)
                .style(theme::ghost_btn())
                .on_press(msg(ReportMessage::CancelSave)),
            action_btn(label, true, d.can_save(), ReportMessage::Save),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into();
    }
    if d.sent() {
        return row![close].into();
    }
    let save_primary = !d.linked;
    let send_label = d.send_label();
    let busy = d.busy();
    let sent = d.sent();
    iced::widget::responsive(move |size| {
        let mut close = btn("Cancel", TEXT).style(theme::ghost_btn());
        if !busy && !sent {
            close = close.on_press(msg(ReportMessage::Close));
        }
        let save = action_btn(
            "Save report",
            save_primary,
            d.can_save(),
            ReportMessage::Save,
        );
        if send_needs_own_row(&send_label, size.width) {
            let send = send_control(d, send_label.clone(), true);
            column![
                send,
                row![close, space().width(Fill), save]
                    .spacing(8)
                    .align_y(Alignment::Center),
            ]
            .spacing(8)
            .width(Fill)
            .into()
        } else {
            let send = send_control(d, send_label.clone(), false);
            row![close, space().width(Fill), save, send]
                .spacing(8)
                .align_y(Alignment::Center)
                .into()
        }
    })
    .height(Length::Shrink)
    .into()
}

fn send_control<'a>(d: &ReportDialog, label: String, fill: bool) -> Element<'a, Message> {
    if d.can_send() {
        let mut send = action_btn(label, true, true, ReportMessage::Send);
        if fill {
            send = send.width(Fill);
        }
        return send.into();
    }
    // The dashed outline is the not-linked treatment from the approved
    // mockup. Other disabled states (nothing picked, preview still
    // building) keep the ordinary dim button.
    if !d.linked {
        return dashed_disabled(label, fill);
    }
    let mut send = action_btn(label, false, false, ReportMessage::Send);
    if fill {
        send = send.width(Fill);
    }
    send.into()
}

fn dashed_disabled<'a>(label: String, fill: bool) -> Element<'a, Message> {
    let dash_h = || {
        container(space())
            .width(Fill)
            .height(2)
            .style(|_: &Theme| container::Style {
                background: Some(Background::Color(theme::BORDER_STRONG)),
                ..container::Style::default()
            })
    };
    let gap_h = || container(space()).width(Fill).height(2);
    let dashes = || {
        let mut r = Row::new().spacing(0).width(Fill);
        for i in 0..36 {
            if i % 2 == 0 {
                r = r.push(dash_h());
            } else {
                r = r.push(gap_h());
            }
        }
        r
    };
    let dash_v = || {
        container(space())
            .width(2)
            .height(5)
            .style(|_: &Theme| container::Style {
                background: Some(Background::Color(theme::BORDER_STRONG)),
                ..container::Style::default()
            })
    };
    let gap_v = || container(space()).width(2).height(4);
    let side = || {
        let mut c = Column::new().spacing(0);
        for i in 0..6 {
            if i % 2 == 0 {
                c = c.push(dash_v());
            } else {
                c = c.push(gap_v());
            }
        }
        c
    };
    let width = if fill { Fill } else { Length::Shrink };
    container(
        column![
            dashes(),
            row![
                side(),
                container(
                    text(label)
                        .size(SIZE_META)
                        .font(FONT_SEMIBOLD)
                        .color(TEXT_3)
                        .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
                )
                .padding(Padding::from([8, 16]))
                .width(width)
                .center_x(width),
                side(),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .width(width),
            dashes(),
        ]
        .spacing(3)
        .width(width),
    )
    .padding(2)
    .width(width)
    .into()
}

fn action_btn<'a>(
    label: impl iced::widget::text::IntoFragment<'a>,
    primary: bool,
    enabled: bool,
    on_press: ReportMessage,
) -> button::Button<'a, Message> {
    if !enabled {
        return btn(label, TEXT_3).style(theme::chip(false));
    }
    let (style, ink) = if primary {
        (theme::chip(true), ON_ACCENT)
    } else {
        (theme::chip(false), TEXT)
    };
    btn(label, ink).style(style).on_press(msg(on_press))
}

fn btn<'a>(
    label: impl iced::widget::text::IntoFragment<'a>,
    color: iced::Color,
) -> button::Button<'a, Message> {
    button(text(label).size(SIZE_META).font(FONT_SEMIBOLD).color(color))
        .padding(Padding::from([8, 16]))
}

fn category_hint(category: LogOnlyCategory) -> &'static str {
    match category {
        LogOnlyCategory::Crash => {
            "The tracker stopped or closed by itself. The log covers the last 30 minutes. \
             After a crash the app noticed, it also covers the 30 minutes before the stop and \
             2 minutes after."
        }
        LogOnlyCategory::Performance => {
            "Low FPS, stutter, or the tracker using a lot of CPU. Sends only the performance \
             log (CPU, memory, capture and OCR timing, and your setup). No pictures."
        }
        LogOnlyCategory::Other => "Anything else. The log covers the last 30 minutes.",
    }
}

fn game_hint(category: GameCategory) -> &'static str {
    match category {
        GameCategory::MissedGame => "A game the tracker never recorded. No pictures are required.",
        _ => "The pictures are the blanked scoreboard and the result banner stored for this game.",
    }
}
