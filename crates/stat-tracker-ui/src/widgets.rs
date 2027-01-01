use iced::Color;
use iced::widget::scrollable::{Direction, Scrollbar};
use iced::widget::text::Wrapping;
use iced::widget::{
    Row, button, column, container, mouse_area, row, scrollable, space, text, text_input, toggler,
};
use iced::{Alignment, Element, Fill, Length, Padding};

use crate::layout::SCROLLBAR_WIDTH;

use crate::aggregate::{HeroAgg, MapAgg, Record};
use crate::app::{Message, TrackerApp};
use crate::model::{
    EditField, EditForm, Game, IN_PROGRESS_LABEL, NOT_FINAL_NOTE, Outcome, Role, Screen, SeasonSel,
    UPLOAD_REJECTED_LABEL, display_hero_name, local_hm,
};
use crate::theme::{
    self, FONT_BOLD, FONT_EXTRABOLD, FONT_MEDIUM, FONT_SEMIBOLD, GRID_GAP, PAD_INNER, SIZE_BODY,
    SIZE_FEATURED, SIZE_LABEL, SIZE_META, SIZE_TITLE, STRIPE, TEXT, TEXT_2, TEXT_3,
};
use scuffed_types::Season;

/// One amber line for a problem that needs the user, such as the keyboard
/// notice under the top tabs page title.
pub fn warn_line(notice: &str) -> Element<'static, Message> {
    text(notice.to_string())
        .size(SIZE_BODY)
        .font(FONT_MEDIUM)
        .color(theme::WARN)
        .into()
}

pub fn label_text(s: &str) -> text::Text<'static> {
    text(s.to_ascii_uppercase())
        .size(SIZE_LABEL)
        .font(FONT_SEMIBOLD)
        .color(TEXT_3)
}

pub fn app_header(app: &TrackerApp) -> Element<'_, Message> {
    let title = text("Scuffed Tracker")
        .size(SIZE_FEATURED)
        .font(FONT_EXTRABOLD)
        .color(TEXT);
    let status = crate::tracker_status::classic_status_for(app);

    // Status stays on the title line so a read-only indicator is not another
    // control in the row below.
    column![
        row![
            title,
            space().width(Fill),
            status_stub(
                &app.live_status,
                crate::tracker_status::classic_status_color(status)
            )
        ]
        .spacing(16)
        .align_y(Alignment::Center)
        .width(Fill),
        header_controls(app),
    ]
    .spacing(12)
    .width(Fill)
    .into()
}

/// The season switch, the role chips and the Companion switch in one
/// wrapping row. The classic header and the 0.6 stats tabs both draw it.
/// The first two filter the stats; the Companion switch shows or hides the
/// in-game overlay.
pub fn header_controls(app: &TrackerApp) -> Element<'_, Message> {
    let mut controls = Row::new().spacing(12).align_y(Alignment::Center);
    if crate::seasons::show_season_picker(&app.seasons.seasons) {
        controls = controls.push(season_switch(&app.seasons.seasons, &app.season));
    }
    controls = controls.push(role_chips(app.roles));
    controls = controls.push(
        row![space().width(8), overlay_toggle(app.companion_chip()),]
            .spacing(0)
            .align_y(Alignment::Center),
    );
    controls.wrap().into()
}

pub fn sidebar(current: Screen) -> Element<'static, Message> {
    let mut col = column![].spacing(8).height(Fill);
    for screen in Screen::all() {
        col = col.push(
            button(
                text(screen.label())
                    .size(SIZE_BODY)
                    .font(FONT_SEMIBOLD)
                    .color(if screen == current {
                        theme::ON_ACCENT
                    } else {
                        TEXT_2
                    }),
            )
            .padding(Padding::from([10, 14]))
            .width(Fill)
            .style(theme::nav_btn(screen == current))
            .on_press(Message::Navigate(screen)),
        );
    }
    col = col.push(space().height(Fill)).push(
        button(
            text("Report a problem")
                .size(SIZE_BODY)
                .font(FONT_SEMIBOLD)
                .color(TEXT_2),
        )
        .padding(Padding::from([10, 14]))
        .width(Fill)
        .style(theme::nav_btn(false))
        .on_press(Message::Report(crate::report::ReportMessage::Open(None))),
    );
    col = col.push(
        button(
            text("Uninstall")
                .size(SIZE_BODY)
                .font(FONT_SEMIBOLD)
                .color(TEXT_2),
        )
        .padding(Padding::from([10, 14]))
        .width(Fill)
        .style(theme::nav_btn(false))
        .on_press(Message::OpenUninstall),
    );
    col = col.push(
        button(
            text("About")
                .size(SIZE_BODY)
                .font(FONT_SEMIBOLD)
                .color(TEXT_2),
        )
        .padding(Padding::from([10, 14]))
        .width(Fill)
        .style(theme::nav_btn(false))
        .on_press(Message::OpenAbout),
    );
    col.into()
}

pub fn role_chips(filter: crate::model::RoleFilter) -> Element<'static, Message> {
    let mut chips = Row::new().spacing(2).align_y(Alignment::Center);
    for role in Role::all_playable() {
        let on = filter.is_on(role);
        chips = chips.push(segment_chip(
            role.label().to_string(),
            on,
            theme::role_color(role),
            Message::ToggleRole(role),
        ));
    }
    filter_tray(chips.into())
}

pub fn season_switch<'a>(seasons: &'a [Season], selected: &'a SeasonSel) -> Element<'a, Message> {
    if seasons.is_empty() {
        return space().width(0).into();
    }
    let mut chips = Row::new().spacing(2).align_y(Alignment::Center);
    chips = chips.push(season_chip(
        "All time".into(),
        matches!(selected, SeasonSel::AllTime),
        Message::SelectSeason(SeasonSel::AllTime),
    ));
    for s in seasons {
        let sel = matches!(selected, SeasonSel::Season(id) if id == &s.id);
        let label = if s.is_current {
            format!("{} · current", s.name)
        } else {
            s.name.clone()
        };
        chips = chips.push(season_chip(
            label,
            sel,
            Message::SelectSeason(SeasonSel::Season(s.id.clone())),
        ));
    }
    filter_tray(chips.into())
}

fn season_chip(label: String, selected: bool, msg: Message) -> Element<'static, Message> {
    segment_chip(label, selected, theme::ACCENT, msg)
}

/// One filter option. Selected fill uses `accent` (brand accent or role colour).
fn segment_chip(
    label: String,
    selected: bool,
    accent: Color,
    msg: Message,
) -> Element<'static, Message> {
    button(
        text(label)
            .size(SIZE_META)
            .font(FONT_SEMIBOLD)
            .color(if selected { theme::ON_ACCENT } else { TEXT_2 }),
    )
    .padding(Padding::from([5, 12]))
    .style(theme::filter_segment(accent, selected))
    .on_press(msg)
    .into()
}

/// Season or role options share one tray so they read as a filter group.
fn filter_tray<'a>(chips: Element<'a, Message>) -> Element<'a, Message> {
    container(chips)
        .padding(Padding::from(3))
        .style(|_t| container::Style {
            background: Some(iced::Background::Color(theme::SURFACE)),
            border: iced::Border {
                color: theme::BORDER,
                width: 1.0,
                radius: theme::RADIUS_CHIP.into(),
            },
            ..container::Style::default()
        })
        .into()
}

/// The Companion switch, drawn disabled while Settings turns it off.
pub fn overlay_toggle(chip: crate::companion_gate::CompanionChip) -> Element<'static, Message> {
    toggler(chip.showing)
        .label(chip.label())
        .on_toggle_maybe(chip.enabled.then_some(|_| Message::ToggleOverlay))
        .size(20)
        .text_size(SIZE_META)
        .font(FONT_SEMIBOLD)
        .spacing(8)
        .style(theme::companion_toggle)
        .into()
}

/// Read-only status indicator: a dot and one run of text, no button chrome
/// and no hover. The caller picks both: the classic header passes its
/// capture line and the 0.5 dot colour, the 0.6 Settings strip its words
/// and dot from [`crate::tracker_status`]. The 0.6 top bar draws its own
/// line with the time in a separate span ([`crate::nav`]).
pub fn status_stub<'a>(
    live: impl iced::widget::text::IntoFragment<'a>,
    dot: Color,
) -> Element<'a, Message> {
    row![
        container(space().width(8).height(8))
            .width(8)
            .height(8)
            .style(move |_| container::Style {
                background: Some(iced::Background::Color(dot)),
                border: iced::Border {
                    radius: 999.0.into(),
                    ..iced::Border::default()
                },
                ..container::Style::default()
            }),
        text(live).size(SIZE_META).font(FONT_MEDIUM).color(TEXT_2),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}

/// One meta-size line in the toast, including the font's line box
/// (`SIZE_META` * 1.3, rounded up).
pub(crate) const TOAST_LINE: f32 = 17.0;
/// How many lines of toast text stay visible; longer messages scroll
/// inside the toast so the reserved page inset can stay fixed.
pub(crate) const TOAST_LINES: f32 = 4.0;
const TOAST_PAD_Y: f32 = 8.0;
const TOAST_BORDER: f32 = 1.0;
/// Tallest the toast bar gets: padding, border, and [`TOAST_LINES`].
pub(crate) const TOAST_MAX: f32 = TOAST_BORDER * 2.0 + TOAST_PAD_Y * 2.0 + TOAST_LINE * TOAST_LINES;

pub fn toast_bar(msg: &str, action: Option<Message>) -> Element<'static, Message> {
    // Right padding keeps glyphs out from under the bar: iced draws the
    // scrollbar over the last SCROLLBAR_WIDTH px of the scrollable.
    let body = scrollable(
        container(
            text(msg.to_string())
                .size(SIZE_META)
                .font(FONT_SEMIBOLD)
                .color(TEXT)
                .width(Fill)
                .wrapping(Wrapping::WordOrGlyph),
        )
        .padding(Padding {
            top: 0.0,
            right: SCROLLBAR_WIDTH,
            bottom: 0.0,
            left: 0.0,
        })
        .width(Fill),
    )
    .direction(Direction::Vertical(
        Scrollbar::new()
            .width(SCROLLBAR_WIDTH)
            .scroller_width(SCROLLBAR_WIDTH),
    ))
    .width(Fill);
    let mut line = row![
        container(body)
            .width(Fill)
            .max_height(TOAST_LINE * TOAST_LINES)
    ];
    if let Some(action) = action {
        line = line.push(
            button(
                text("Send this fix to help training")
                    .size(SIZE_META)
                    .font(FONT_SEMIBOLD)
                    .color(theme::ON_ACCENT),
            )
            .padding(Padding::from([4, 10]))
            .style(theme::chip(true))
            .on_press(action),
        );
    }
    container(
        line.push(
            button(
                text("Dismiss")
                    .size(SIZE_META)
                    .font(FONT_MEDIUM)
                    .color(TEXT_2),
            )
            .padding(Padding::from([4, 10]))
            .style(theme::ghost_btn())
            .on_press(Message::DismissToast),
        )
        .align_y(Alignment::Start)
        .spacing(12),
    )
    .padding(Padding::from([TOAST_PAD_Y, 14.0]))
    .width(Fill)
    .max_height(TOAST_MAX)
    .style(|_t| container::Style {
        background: Some(iced::Background::Color(theme::SURFACE)),
        border: iced::Border {
            color: theme::ACCENT,
            width: 1.0,
            radius: theme::inner_radius(),
        },
        ..container::Style::default()
    })
    .into()
}

/// Card mark for a game that counts in the top bar's "need a look".
pub const NEEDS_LOOK_MARK: &str = "needs a look";

/// `in_progress`: the game is the open session ([`role_and_edited`]).
pub fn featured_game_card(game: &Game, in_progress: bool) -> Element<'static, Message> {
    let stats = if game.has_stat_line() {
        Some(stat_line(game))
    } else {
        None
    };
    let body = column![
        role_and_edited(game, in_progress),
        map_block(game, SIZE_FEATURED, FONT_EXTRABOLD),
        with_unsure(
            text(format!(
                "{} ({})  ·  {} {}",
                game.display_hero(),
                game.role.label(),
                game.played_at
                    .with_timezone(&chrono::Local)
                    .format("%Y-%m-%d"),
                local_hm(game.played_at)
            ))
            .size(SIZE_BODY)
            .font(FONT_MEDIUM)
            .color(TEXT_2)
            .into(),
            game.field_unsure("hero"),
        ),
        with_unsure(outcome_label(game.outcome), game.field_unsure("result")),
    ]
    .spacing(6);
    let mut inner = column![body].spacing(GRID_GAP);
    if let Some(stats) = stats {
        inner = inner.push(stats);
    }
    card_shell(
        game.role,
        game.outcome,
        inner.into(),
        theme::HEIGHT_FEATURED,
    )
}

pub fn compact_game_card(game: &Game, in_progress: bool) -> Element<'static, Message> {
    compact_game_card_inner(game, false, in_progress)
}

pub fn compact_game_card_clickable(
    game: &Game,
    selected: bool,
    in_progress: bool,
) -> Element<'static, Message> {
    mouse_area(compact_game_card_inner(game, selected, in_progress))
        .on_press(Message::ToggleGame(game.row_key().into_owned()))
        .into()
}

fn compact_game_card_inner(
    game: &Game,
    selected: bool,
    in_progress: bool,
) -> Element<'static, Message> {
    let mut body = column![
        role_and_edited(game, in_progress),
        map_block(game, SIZE_TITLE, FONT_BOLD),
        with_unsure(
            text(game.display_hero())
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_2)
                .into(),
            game.field_unsure("hero"),
        ),
        text(local_hm(game.played_at))
            .size(SIZE_META)
            .font(FONT_MEDIUM)
            .color(TEXT_3),
        if in_progress {
            in_progress_label()
        } else {
            with_unsure(outcome_label(game.outcome), game.field_unsure("result"))
        },
    ]
    .spacing(4);
    if in_progress {
        body = body.push(in_progress_stats(game));
    }
    let height = if in_progress {
        theme::HEIGHT_IN_PROGRESS
    } else {
        theme::HEIGHT_COMPACT
    };
    let card = card_shell(game.role, game.outcome, body.into(), height);
    if selected {
        container(card)
            .style(|_t| container::Style {
                border: iced::Border {
                    color: theme::ACCENT,
                    width: 2.0,
                    radius: theme::card_radius(),
                },
                ..container::Style::default()
            })
            .into()
    } else {
        card
    }
}

pub fn hero_card(hero: &HeroAgg) -> Element<'static, Message> {
    let wr = format!("{:.0}%", hero.record.win_rate_pct());
    let body = column![
        label_text(hero.role.label()),
        text(display_hero_name(&hero.hero))
            .size(SIZE_TITLE)
            .font(FONT_BOLD)
            .color(TEXT),
        text(wr)
            .size(SIZE_FEATURED)
            .font(FONT_EXTRABOLD)
            .color(TEXT),
        text(hero.record.games_label())
            .size(SIZE_META)
            .font(FONT_MEDIUM)
            .color(TEXT_2),
        win_bar(hero.record.win_rate()),
    ]
    .spacing(6);
    card_shell(hero.role, Outcome::Unknown, body.into(), theme::HEIGHT_HERO)
}

pub fn season_panel(
    record: &Record,
    all_time: &Record,
    has_season: bool,
) -> Element<'static, Message> {
    let delta = if has_season && all_time.win_rate() > 0.0 {
        let d = (record.win_rate() - all_time.win_rate()) * 100.0;
        format!("{d:+.0} vs all time")
    } else {
        "All time".into()
    };
    container(
        column![
            label_text("Season"),
            text(format!("{:.0}%", record.win_rate_pct()))
                .size(SIZE_FEATURED)
                .font(FONT_EXTRABOLD)
                .color(TEXT),
            text(format!(
                "{}-{}-{}",
                record.wins, record.losses, record.draws
            ))
            .size(SIZE_BODY)
            .font(FONT_SEMIBOLD)
            .color(TEXT_2),
            text(record.games_label())
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_3),
            text(delta).size(SIZE_META).font(FONT_MEDIUM).color(TEXT_3),
            win_bar(record.win_rate()),
        ]
        .spacing(8),
    )
    .padding(PAD_INNER)
    .width(Fill)
    .style(theme::surface_panel)
    .into()
}

pub fn maps_panel(maps: &[MapAgg], show_empty: bool) -> Element<'static, Message> {
    if maps.is_empty() && !show_empty {
        return column![].into();
    }
    let mut col = column![label_text("Maps")].spacing(10);
    if maps.is_empty() {
        col = col.push(
            text("No maps in this window")
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_3),
        );
    } else {
        for m in maps.iter().take(4) {
            col = col.push(map_row(m));
        }
    }
    container(col)
        .padding(PAD_INNER)
        .width(Fill)
        .style(theme::surface_panel)
        .into()
}

pub fn map_row(m: &MapAgg) -> Element<'static, Message> {
    column![
        row![
            text(m.map_name.clone())
                .size(SIZE_BODY)
                .font(FONT_SEMIBOLD)
                .color(TEXT)
                .width(Fill),
            text(format!("{:.0}%", m.record.win_rate_pct()))
                .size(SIZE_BODY)
                .font(FONT_BOLD)
                .color(TEXT_2),
        ]
        .align_y(Alignment::Center),
        text(format!(
            "{} · {}",
            m.record.games_label(),
            m.record.wl_label()
        ))
        .size(SIZE_META)
        .font(FONT_MEDIUM)
        .color(TEXT_3),
        win_bar(m.record.win_rate()),
    ]
    .spacing(6)
    .into()
}

/// Compact Maps-screen card. Surface + 4 px WR stripe (no role tint, a map
/// is not a single role). Same hierarchy as [`hero_card`]: title, featured WR,
/// games · W-L, FillPortion win bar.
pub fn map_card(m: &MapAgg) -> Element<'static, Message> {
    let wr = format!("{:.0}%", m.record.win_rate_pct());
    let body = column![
        text(m.map_name.clone())
            .size(SIZE_TITLE)
            .font(FONT_BOLD)
            .color(TEXT),
        text(wr)
            .size(SIZE_FEATURED)
            .font(FONT_EXTRABOLD)
            .color(TEXT),
        text(format!(
            "{} · {}",
            m.record.games_label(),
            m.record.wl_label()
        ))
        .size(SIZE_META)
        .font(FONT_MEDIUM)
        .color(TEXT_2),
        win_bar(m.record.win_rate()),
    ]
    .spacing(6);
    surface_stat_card(
        map_stripe_outcome(&m.record),
        false,
        theme::HEIGHT_MAP,
        body.into(),
    )
}

/// Stripe from decided win rate. Neutral at 50% and when nothing is decided.
pub fn map_stripe_outcome(record: &Record) -> Outcome {
    if record.wins + record.losses + record.draws == 0 {
        return Outcome::Unknown;
    }
    let wr = record.win_rate();
    if wr > 0.5 {
        Outcome::Win
    } else if wr < 0.5 {
        Outcome::Loss
    } else {
        Outcome::Unknown
    }
}

/// Surface card + 4 px WR stripe (no role tint). Maps and Seasons share this
/// chrome. `selected` is the accent border used on the current season.
pub fn surface_stat_card(
    outcome: Outcome,
    selected: bool,
    height: f32,
    content: Element<'static, Message>,
) -> Element<'static, Message> {
    container(
        row![
            container(space().width(STRIPE).height(height))
                .width(STRIPE)
                .height(height)
                .style(theme::stripe(outcome)),
            container(content)
                .padding(PAD_INNER)
                .width(Fill)
                .height(height),
        ]
        .spacing(0)
        .width(Fill)
        .height(height),
    )
    .style(move |t| {
        if selected {
            theme::selected_surface_panel(t)
        } else {
            theme::surface_panel(t)
        }
    })
    .width(Fill)
    .height(height)
    .clip(true)
    .into()
}

pub fn health_panel(
    status: &str,
    hint: Option<&str>,
    companion: crate::companion_gate::CompanionChip,
) -> Element<'static, Message> {
    let mut col = column![
        label_text("Tracker health"),
        text(status.to_string())
            .size(SIZE_BODY)
            .font(FONT_MEDIUM)
            .color(TEXT_2),
    ]
    .spacing(8);
    if let Some(hint) = hint {
        col = col.push(
            text(hint.to_string())
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_3),
        );
    }
    container(col.push(overlay_toggle(companion)))
        .padding(PAD_INNER)
        .width(Fill)
        .style(theme::surface_panel)
        .into()
}

pub fn empty_surface(copy: &str) -> Element<'static, Message> {
    container(
        text(copy.to_string())
            .size(SIZE_BODY)
            .font(FONT_MEDIUM)
            .color(TEXT_3),
    )
    .padding(PAD_INNER)
    .width(Fill)
    .style(theme::surface_panel)
    .into()
}

pub fn filter_chip(label: String, selected: bool, msg: Message) -> Element<'static, Message> {
    button(
        text(label)
            .size(SIZE_META)
            .font(FONT_SEMIBOLD)
            .color(if selected { theme::ON_ACCENT } else { TEXT_2 }),
    )
    .padding(Padding::from([6, 14]))
    .style(theme::chip(selected))
    .on_press(msg)
    .into()
}

pub fn expanded_game_card<'a>(
    game: &Game,
    editing: bool,
    edit: &'a EditForm,
    confirm_delete: bool,
    in_progress: bool,
    has_kit: bool,
    account: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let sid = game.session_id.clone();
    let result = if in_progress {
        column![in_progress_label(), in_progress_note()]
            .spacing(4)
            .into()
    } else {
        with_unsure(outcome_label(game.outcome), game.field_unsure("result"))
    };
    let mut body = column![
        role_and_edited(game, in_progress),
        map_block(game, SIZE_TITLE, FONT_BOLD),
        with_unsure(
            text(format!(
                "{} ({})  ·  {} {}",
                game.display_hero(),
                game.role.label(),
                game.played_at
                    .with_timezone(&chrono::Local)
                    .format("%Y-%m-%d"),
                local_hm(game.played_at)
            ))
            .size(SIZE_BODY)
            .font(FONT_MEDIUM)
            .color(TEXT_2)
            .into(),
            game.field_unsure("hero"),
        ),
        result,
        stat_line_with(game, (!editing).then_some(Message::ToggleEdit)),
        action_row(game, editing, confirm_delete, has_kit || !in_progress),
    ]
    .spacing(10);

    if game.needs_review() {
        body = body.push(review_panel(game));
    }

    if let Some(message) = game.upload_reject.as_deref() {
        body = body.push(upload_rejected_panel(game.session_id.clone(), message));
    }

    let corr = game.corrections();
    if !corr.is_empty() {
        let mut block = column![label_text("Corrections")].spacing(4);
        for (label, ocr, fixed) in corr {
            block = block.push(
                text(format!("{label}: OCR {ocr} → {fixed}"))
                    .size(SIZE_META)
                    .font(FONT_MEDIUM)
                    .color(TEXT_2),
            );
        }
        body = body.push(block);
    }

    if game.show_timeline() {
        body = body.push(segment_list(game));
    }

    if editing {
        if let Some(account) = account {
            body = body.push(account);
        }
        body = body.push(edit_form(edit, &sid));
    }

    // Column-hosted card: stripe uses the content's measured height (not a
    // Row shelf). Do not use height(Fill) on a stripe inside a shrink Row.
    container(
        row![
            container(space().width(STRIPE))
                .width(STRIPE)
                .style(theme::stripe(game.outcome)),
            container(body).padding(PAD_INNER).width(Fill),
        ]
        .spacing(0)
        .width(Fill),
    )
    .style(theme::role_card(game.role))
    .width(Fill)
    .clip(true)
    .into()
}

fn action_row(
    game: &Game,
    editing: bool,
    confirm_delete: bool,
    has_kit: bool,
) -> Element<'static, Message> {
    let sid = game.session_id.clone();
    let sid_del = sid.clone();
    let mut report = button(
        text("Report this game")
            .size(SIZE_META)
            .font(FONT_SEMIBOLD)
            .color(if has_kit { TEXT } else { TEXT_3 }),
    )
    .padding(Padding::from([6, 14]))
    .style(theme::ghost_btn());
    if has_kit {
        report = report.on_press(Message::Report(crate::report::ReportMessage::OpenGame {
            session_id: Some(sid.clone()),
            category: None,
            training: false,
            choices: Vec::new(),
        }));
    }
    row![
        report,
        label_text("Set outcome"),
        filter_chip(
            "Victory".into(),
            game.outcome == Outcome::Win,
            Message::SetOutcome {
                session_id: sid.clone(),
                outcome: Outcome::Win,
            },
        ),
        filter_chip(
            "Defeat".into(),
            game.outcome == Outcome::Loss,
            Message::SetOutcome {
                session_id: sid.clone(),
                outcome: Outcome::Loss,
            },
        ),
        filter_chip(
            "Draw".into(),
            game.outcome == Outcome::Draw,
            Message::SetOutcome {
                session_id: sid,
                outcome: Outcome::Draw,
            },
        ),
        button(
            text(if editing { "Cancel edit" } else { "Edit stats" })
                .size(SIZE_META)
                .font(FONT_SEMIBOLD)
                .color(TEXT),
        )
        .padding(Padding::from([6, 14]))
        .style(theme::ghost_btn())
        .on_press(Message::ToggleEdit),
        button(
            text(if confirm_delete {
                "Click again to confirm"
            } else {
                "Delete session"
            })
            .size(SIZE_META)
            .font(FONT_SEMIBOLD),
        )
        .padding(Padding::from([6, 14]))
        .style(theme::danger_btn(confirm_delete))
        .on_press(if confirm_delete {
            Message::DeleteSession(sid_del)
        } else {
            Message::ConfirmDelete(game.session_id.clone())
        }),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    // Wrap onto a second line on a narrow window so Delete session is never
    // cut off at the right edge.
    .wrap()
    .into()
}

fn segment_list(game: &Game) -> Element<'static, Message> {
    let mut col = column![label_text(
        "Hero timeline · confirm real swaps, dismiss misreads"
    )]
    .spacing(6);
    for seg in &game.segments {
        let sid = game.session_id.clone();
        let sid2 = sid.clone();
        col = col.push(
            row![
                text(seg.hero.clone())
                    .size(SIZE_BODY)
                    .font(FONT_SEMIBOLD)
                    .color(TEXT)
                    .width(Fill),
                text(seg.role.label())
                    .size(SIZE_META)
                    .font(FONT_MEDIUM)
                    .color(TEXT_2),
                text(format!("{} caps", seg.snapshots))
                    .size(SIZE_META)
                    .font(FONT_MEDIUM)
                    .color(TEXT_3),
                text(seg.status_label())
                    .size(SIZE_META)
                    .font(FONT_SEMIBOLD)
                    .color(TEXT_2),
                filter_chip(
                    "Confirm".into(),
                    seg.confirmed && !seg.dismissed,
                    Message::ResolveSegment {
                        session_id: sid,
                        segment: seg.index,
                        step: crate::commands::SegmentStep::Confirm,
                    },
                ),
                button(
                    text("Dismiss")
                        .size(SIZE_META)
                        .font(FONT_SEMIBOLD)
                        .color(dismiss_ink(seg.dismissed)),
                )
                .padding(Padding::from([6, 14]))
                .style(theme::danger_btn(seg.dismissed))
                .on_press(Message::ResolveSegment {
                    session_id: sid2,
                    segment: seg.index,
                    step: crate::commands::SegmentStep::Dismiss,
                }),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    }
    col.into()
}

/// Label ink on a segment's Dismiss button: the armed danger ink once the
/// segment is dismissed, body [`TEXT`] before. The quiet `danger_btn(false)`
/// style paints [`theme::DANGER`], so the label keeps its own colour.
fn dismiss_ink(dismissed: bool) -> Color {
    if dismissed {
        theme::danger_ink(true)
    } else {
        TEXT
    }
}

pub(crate) fn edit_form<'a>(form: &'a EditForm, _sid: &str) -> Element<'a, Message> {
    column![
        label_text(
            "Correct stats (blank / unchanged fields keep the OCR read; saving with no change confirms Check first stats, except ones marked No read)",
        ),
        row![
            field_input("Hero", &form.hero, EditField::Hero),
            field_input("Role", &form.role, EditField::Role),
            field_input("Map", &form.map_name, EditField::Map),
        ]
        .spacing(8),
        row![
            field_input("Elims", &form.elims, EditField::Elims),
            field_input("Deaths", &form.deaths, EditField::Deaths),
            field_input("Assists", &form.assists, EditField::Assists),
        ]
        .spacing(8),
        row![
            field_input("Damage", &form.damage, EditField::Damage),
            field_input("Healing", &form.healing, EditField::Healing),
            field_input("Mitigation", &form.mitigation, EditField::Mitigation),
        ]
        .spacing(8),
        button(
            text("Save corrections")
                .size(SIZE_META)
                .font(FONT_SEMIBOLD)
                .color(theme::ON_ACCENT),
        )
        .padding(Padding::from([8, 16]))
        .style(theme::chip(true))
        .on_press(Message::SaveEdit),
    ]
    .spacing(10)
    .into()
}

fn edit_input_id(field: EditField) -> iced::widget::Id {
    iced::widget::Id::new(match field {
        EditField::Hero => "edit-hero",
        EditField::Role => "edit-role",
        EditField::Map => "edit-map",
        EditField::Elims => "edit-elims",
        EditField::Deaths => "edit-deaths",
        EditField::Assists => "edit-assists",
        EditField::Damage => "edit-damage",
        EditField::Healing => "edit-healing",
        EditField::Mitigation => "edit-mitigation",
    })
}

fn field_input<'a>(label: &'static str, value: &'a str, field: EditField) -> Element<'a, Message> {
    // Enter stays in the field, so the status button does not see it.
    // EditSubmit carries no text: a character and Enter in one frame must
    // not put back the value from when this view was built. It does not
    // save and does not close the form.
    column![
        label_text(label),
        text_input(label, value)
            .id(edit_input_id(field))
            .on_input(move |v| Message::EditField(field, v))
            .on_submit(Message::Games(crate::games_table::Msg::EditSubmit))
            .padding(Padding::from([8, 10]))
            .size(SIZE_BODY)
            .style(theme::text_input_style)
            .width(Fill),
    ]
    .spacing(4)
    .width(Fill)
    .into()
}

fn review_panel(game: &Game) -> Element<'static, Message> {
    let fields = game.review_fields();
    let notice = game.review_notice().unwrap_or("");
    let mut col =
        column![
            text(notice)
                .size(SIZE_BODY)
                .font(FONT_MEDIUM)
                .color(if game.held_locally() {
                    theme::WARN
                } else {
                    TEXT_2
                }),
        ]
        .spacing(8)
        .width(Fill);

    if fields
        .iter()
        .any(|field| *field == "map" || *field == "mode")
    {
        col = col.push(label_text("Pick a map"));
        col = col.push(
            text("Mode follows the map.")
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_3),
        );
        let mut chips = row![].spacing(8).width(Fill);
        for name in stat_tracker::parse::known_map_names() {
            let sid = game.session_id.clone();
            chips = chips.push(filter_chip(
                name.to_string(),
                game.map_name == name,
                Message::PickMap {
                    session_id: sid,
                    map: name.to_string(),
                },
            ));
        }
        col = col.push(chips.wrap());
    }

    if fields.contains(&"hero") {
        col = col.push(label_text("Pick a hero"));
        let mut chips = row![].spacing(8).width(Fill);
        for name in scuffed_types::HEROES {
            let sid = game.session_id.clone();
            chips = chips.push(filter_chip(
                (*name).to_string(),
                // An older row may hold the plain spelling ("Lucio").
                crate::aggregate::hero_name(&game.hero) == *name,
                Message::PickHero {
                    session_id: sid,
                    hero: (*name).to_string(),
                },
            ));
        }
        col = col.push(chips.wrap());
    }

    col.into()
}

/// Status chips over the map. `in_progress` is true for the open session,
/// whose missing result is not a reason to look ([`Game::needs_look`]).
fn role_and_edited(game: &Game, in_progress: bool) -> Element<'static, Message> {
    // The role sits next to the hero name below; here it read like a
    // label for the map.
    let mut r = row![].spacing(8).align_y(Alignment::Center);
    // One word with the bar's chip: a game held back for a missing map or
    // hero needs a look too (`needs_look` covers it).
    if game.needs_look(in_progress) {
        r = r.push(status_chip(NEEDS_LOOK_MARK, theme::WARN));
    }
    if game.edited {
        r = r.push(status_chip("edited", theme::WARN));
    }
    if game.upload_reject.is_some() {
        r = r.push(status_chip(UPLOAD_REJECTED_LABEL, theme::DANGER));
    }
    r.into()
}

fn status_chip(label: &'static str, color: iced::Color) -> Element<'static, Message> {
    container(text(label).size(SIZE_LABEL).font(FONT_BOLD).color(color))
        .padding(Padding::from([2, 8]))
        .style(move |_t| container::Style {
            background: Some(iced::Background::Color(theme::BG)),
            border: iced::Border {
                color,
                width: 1.0,
                radius: theme::RADIUS_CHIP.into(),
            },
            ..container::Style::default()
        })
        .into()
}

fn upload_rejected_panel(session_id: String, message: &str) -> Element<'static, Message> {
    column![
        text(UPLOAD_REJECTED_LABEL)
            .size(SIZE_META)
            .font(FONT_BOLD)
            .color(theme::DANGER),
        text(message.to_string())
            .size(SIZE_META)
            .font(FONT_MEDIUM)
            .color(TEXT_2)
            .width(Fill),
        button(
            text("Retry")
                .size(SIZE_META)
                .font(FONT_SEMIBOLD)
                .color(TEXT),
        )
        .padding(Padding::from([6, 14]))
        .style(theme::ghost_btn())
        .on_press(Message::RetryUpload(session_id)),
    ]
    .spacing(6)
    .width(Fill)
    .into()
}

fn outcome_label(outcome: Outcome) -> Element<'static, Message> {
    text(outcome.label().to_ascii_uppercase())
        .size(SIZE_LABEL)
        .font(FONT_BOLD)
        .color(theme::outcome_color(outcome))
        .into()
}

fn in_progress_label() -> Element<'static, Message> {
    text(IN_PROGRESS_LABEL)
        .size(SIZE_LABEL)
        .font(FONT_BOLD)
        .color(theme::WARN)
        .into()
}

fn in_progress_note() -> Element<'static, Message> {
    text(NOT_FINAL_NOTE)
        .size(SIZE_LABEL)
        .font(FONT_MEDIUM)
        .color(TEXT_3)
        .into()
}

/// Latest saved E / D / A / damage / healing / mitigation, plus the note
/// that they are not the closed-game line yet.
fn in_progress_stats(game: &Game) -> Element<'static, Message> {
    column![
        row![
            stat_box("E", game.elims, game.field_unsure("e"), None),
            stat_box("D", game.deaths, game.field_unsure("d"), None),
            stat_box("A", game.assists, game.field_unsure("a"), None),
        ]
        .spacing(6)
        .width(Fill),
        row![
            stat_box("DMG", game.damage, game.field_unsure("dmg"), None),
            stat_box("HEAL", game.healing, game.field_unsure("h"), None),
            stat_box("MIT", game.mitigation, game.field_unsure("mit"), None),
        ]
        .spacing(6)
        .width(Fill),
        in_progress_note(),
    ]
    .spacing(6)
    .width(Fill)
    .into()
}

const UNSURE_MARK: &str = "unsure";

fn unsure_label() -> text::Text<'static> {
    text(UNSURE_MARK)
        .size(SIZE_LABEL)
        .font(FONT_SEMIBOLD)
        .color(theme::WARN)
}

fn with_unsure(body: Element<'static, Message>, unsure: bool) -> Element<'static, Message> {
    if !unsure {
        return body;
    }
    row![body, unsure_label()]
        .spacing(6)
        .align_y(Alignment::Center)
        .into()
}

fn map_block(game: &Game, size: f32, font: iced::Font) -> Element<'static, Message> {
    let map = with_unsure(
        text(game.display_map())
            .size(size)
            .font(font)
            .color(TEXT)
            .into(),
        game.field_unsure("map"),
    );
    if !game.field_unsure("mode") {
        return map;
    }
    column![
        map,
        text("mode unsure")
            .size(SIZE_LABEL)
            .font(FONT_SEMIBOLD)
            .color(theme::WARN),
    ]
    .spacing(2)
    .into()
}

fn stat_line(game: &Game) -> Element<'static, Message> {
    stat_line_with(game, None)
}

/// The stat row. With `fix` set (the expanded card, not editing), an
/// unsure stat is a button that opens Edit stats in one click.
fn stat_line_with(game: &Game, fix: Option<Message>) -> Element<'static, Message> {
    let b = |label: &'static str, value: u32, field: &str| {
        stat_box(label, value, game.field_unsure(field), fix.clone())
    };
    row![
        b("E", game.elims, "e"),
        b("D", game.deaths, "d"),
        b("A", game.assists, "a"),
        b("DMG", game.damage, "dmg"),
        b("HEAL", game.healing, "h"),
        b("MIT", game.mitigation, "mit"),
    ]
    .spacing(8)
    .into()
}

fn stat_box(
    label: &'static str,
    value: u32,
    unsure: bool,
    fix: Option<Message>,
) -> Element<'static, Message> {
    let mut body = column![
        text(label)
            .size(SIZE_LABEL)
            .font(FONT_SEMIBOLD)
            .color(TEXT_3),
        text(format_stat(value))
            .size(SIZE_BODY)
            .font(FONT_BOLD)
            .color(TEXT),
    ]
    .spacing(2)
    .align_x(Alignment::Center);
    if unsure {
        body = body.push(unsure_label());
    }
    let boxed = container(body)
        .padding(Padding::from([8, 10]))
        .style(theme::stat_box);
    match fix.filter(|_| unsure) {
        Some(msg) => button(boxed)
            .padding(0)
            .style(theme::ghost_btn())
            .on_press(msg)
            .into(),
        None => boxed.into(),
    }
}

fn format_stat(n: u32) -> String {
    if n >= 1000 {
        format!("{:.1}k", n as f32 / 1000.0)
    } else {
        n.to_string()
    }
}

/// Fill / rest portions for a 0-1 win rate. Portions go on the *containers*
/// (not Shrink-wrapped `space()` children) or the bar stays ~50/50.
pub fn win_bar_portions(rate: f32) -> (u16, u16) {
    let fill = (rate.clamp(0.0, 1.0) * 100.0).round() as u16;
    let rest = 100u16.saturating_sub(fill);
    (fill, rest)
}

/// Public so the Seasons screen can reuse the same 4-8 px bar.
pub fn win_bar_for(rate: f32) -> Element<'static, Message> {
    win_bar(rate)
}

fn win_bar(rate: f32) -> Element<'static, Message> {
    let (fill, rest) = win_bar_portions(rate);
    let mut parts = Row::new().spacing(0).width(Fill).height(6);
    if fill > 0 {
        parts = parts.push(
            container(space().height(6))
                .width(Length::FillPortion(fill))
                .height(6)
                .style(|_| container::Style {
                    background: Some(iced::Background::Color(theme::OK)),
                    border: iced::Border {
                        radius: 999.0.into(),
                        ..iced::Border::default()
                    },
                    ..container::Style::default()
                }),
        );
    }
    if rest > 0 {
        parts = parts.push(
            container(space().height(6))
                .width(Length::FillPortion(rest))
                .height(6)
                .style(|_| container::Style {
                    background: Some(iced::Background::Color(theme::BORDER)),
                    border: iced::Border {
                        radius: 999.0.into(),
                        ..iced::Border::default()
                    },
                    ..container::Style::default()
                }),
        );
    }
    if fill == 0 && rest == 0 {
        parts = parts.push(
            container(space().height(6))
                .width(Fill)
                .height(6)
                .style(|_| container::Style {
                    background: Some(iced::Background::Color(theme::BORDER)),
                    border: iced::Border {
                        radius: 999.0.into(),
                        ..iced::Border::default()
                    },
                    ..container::Style::default()
                }),
        );
    }
    container(parts).width(Fill).into()
}

fn card_shell(
    role: Role,
    outcome: Outcome,
    content: Element<'static, Message>,
    height: f32,
) -> Element<'static, Message> {
    // Fixed height + explicit stripe height (not Fill). A Fill-height stripe
    // inside a shrink-height Row resolves to 0, featured worked only because
    // it sat in a Column that already had a measured height.
    container(
        row![
            container(space().width(STRIPE).height(height))
                .width(STRIPE)
                .height(height)
                .style(theme::stripe(outcome)),
            container(content)
                .padding(PAD_INNER)
                .width(Fill)
                .height(height),
        ]
        .spacing(0)
        .width(Fill)
        .height(height),
    )
    .style(theme::role_card(role))
    .width(Fill)
    .height(height)
    .clip(true)
    .into()
}

#[cfg(test)]
mod tests {
    use super::{dismiss_ink, map_stripe_outcome, win_bar_portions};
    use crate::aggregate::Record;
    use crate::model::Outcome;
    use crate::theme;

    /// The armed Dismiss label matches its danger fill's own ink; the quiet
    /// one stays body text, not the quiet style's DANGER (#1145 nit 5).
    #[test]
    fn the_dismiss_label_ink_follows_the_segment() {
        let look = theme::iced_theme();
        let active = iced::widget::button::Status::Active;
        assert_eq!(
            dismiss_ink(true),
            theme::danger_btn(true)(&look, active).text_color
        );
        assert_eq!(dismiss_ink(false), theme::TEXT);
        assert_ne!(
            dismiss_ink(false),
            theme::danger_btn(false)(&look, active).text_color
        );
    }

    #[test]
    fn win_bar_portions_match_rate() {
        assert_eq!(win_bar_portions(0.0), (0, 100));
        assert_eq!(win_bar_portions(0.18), (18, 82));
        assert_eq!(win_bar_portions(0.5), (50, 50));
        assert_eq!(win_bar_portions(0.7), (70, 30));
        assert_eq!(win_bar_portions(1.0), (100, 0));
    }

    #[test]
    fn map_stripe_follows_decided_win_rate() {
        let unbeaten = Record {
            games: 4,
            wins: 3,
            losses: 1,
            draws: 0,
        };
        assert_eq!(map_stripe_outcome(&unbeaten), Outcome::Win);
        assert_eq!(win_bar_portions(unbeaten.win_rate()), (75, 25));

        let losing = Record {
            games: 30,
            wins: 12,
            losses: 14,
            draws: 0,
        };
        assert_eq!(map_stripe_outcome(&losing), Outcome::Loss);
        assert_eq!(win_bar_portions(losing.win_rate()), (46, 54));

        let even = Record {
            games: 2,
            wins: 1,
            losses: 1,
            draws: 0,
        };
        assert_eq!(map_stripe_outcome(&even), Outcome::Unknown);
        assert_eq!(win_bar_portions(even.win_rate()), (50, 50));

        let none = Record {
            games: 0,
            wins: 0,
            losses: 0,
            draws: 0,
        };
        assert_eq!(map_stripe_outcome(&none), Outcome::Unknown);
        assert_eq!(win_bar_portions(none.win_rate()), (0, 100));
    }
}
