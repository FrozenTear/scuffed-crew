//! Draws teammate pills, the Cards and List toggles, and the extended
//! Teammates panel. Aggregation and state live in [`crate::heroes_teammates`].

use iced::widget::{
    Column, Row, button, column, container, pick_list, row, scrollable, space, text, tooltip,
};
use iced::{Alignment, Background, Border, Color, Element, Fill, Padding, Theme};

use crate::aggregate::HeroAgg;
use crate::app::{Message, TrackerApp};
use crate::heroes_page::Msg as PageMsg;
use crate::heroes_teammates::{
    self as mates, CardPreview, MapChoice, PANEL_NOTE, Pill, PillBand, QueueSize, Source, TABLE_ID,
    TOP_TEAMMATES,
};
use crate::model::display_hero_name;
use crate::settings_rows::{Segment, segmented};
use crate::small_sample::TOO_FEW;
use crate::theme::{
    self, ACCENT, BORDER, DANGER, FONT_BOLD, FONT_MEDIUM, FONT_SEMIBOLD, OK, RADIUS_CHIP,
    SIZE_LABEL, SIZE_META, SURFACE, SURFACE_2, TEXT, TEXT_2, TEXT_3,
};
use crate::widgets;

fn page_msg(m: mates::Msg) -> Message {
    Message::HeroesPage(PageMsg::Teammates(m))
}

fn mix(over: Color, under: Color, t: f32) -> Color {
    Color {
        r: under.r * (1.0 - t) + over.r * t,
        g: under.g * (1.0 - t) + over.g * t,
        b: under.b * (1.0 - t) + over.b * t,
        a: 1.0,
    }
}

fn pill_fill(band: PillBand) -> Color {
    match band {
        PillBand::High => mix(OK, SURFACE, 0.16),
        PillBand::Low => mix(DANGER, SURFACE, 0.16),
        PillBand::Neutral | PillBand::Muted => SURFACE_2,
    }
}

fn pill_ink(band: PillBand) -> Color {
    match band {
        PillBand::Muted => TEXT_2,
        _ => TEXT,
    }
}

fn panel_open_for(app: &TrackerApp, hero: &str) -> bool {
    app.heroes_page
        .teammates
        .panel
        .as_ref()
        .is_some_and(|p| crate::aggregate::hero_key(&p.hero) == crate::aggregate::hero_key(hero))
}

/// Accent border on the open card.
pub fn card_border(app: &TrackerApp, hero: &str) -> Color {
    if panel_open_for(app, hero) {
        ACCENT
    } else {
        BORDER
    }
}

fn toggle_btn(label: String, open: bool, tip: String, msg: Message) -> Element<'static, Message> {
    let btn =
        button(
            text(label)
                .size(SIZE_META)
                .font(FONT_BOLD)
                .color(if open { TEXT } else { TEXT_2 }),
        )
        .padding(Padding::from([4, 8]))
        .style(move |_t: &Theme, status| {
            let mut s = theme::quiet_btn(6.0)(_t, status);
            if open {
                s.border = Border {
                    color: ACCENT,
                    width: 1.0,
                    radius: 6.0.into(),
                };
            }
            s
        })
        .on_press(msg);
    tooltip(btn, tip_box(tip), tooltip::Position::Top)
        .gap(4)
        .into()
}

fn tip_box(words: String) -> Element<'static, Message> {
    container(text(words).size(SIZE_LABEL).font(FONT_MEDIUM).color(TEXT))
        .padding(Padding::from([4, 8]))
        .style(|_: &Theme| container::Style {
            background: Some(Background::Color(SURFACE_2)),
            border: Border {
                color: BORDER,
                width: 1.0,
                radius: 6.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

fn pill_btn(hero: &str, pill: &Pill) -> Element<'static, Message> {
    let fill = pill_fill(pill.band);
    let ink = pill_ink(pill.band);
    let label = pill.label.clone();
    let btn = button(text(label).size(SIZE_LABEL).font(FONT_SEMIBOLD).color(ink))
        .padding(Padding::from([3, 8]))
        .style(move |_t: &Theme, _s| button::Style {
            background: Some(Background::Color(fill)),
            text_color: ink,
            border: Border {
                color: fill,
                width: 0.0,
                radius: RADIUS_CHIP.into(),
            },
            ..button::Style::default()
        })
        .on_press(page_msg(mates::Msg::OpenPill {
            hero: hero.to_string(),
            teammate: pill.hero.clone(),
        }));
    tooltip(btn, tip_box(pill.tip.clone()), tooltip::Position::Top)
        .gap(4)
        .into()
}

/// Cards footer: Top teammates, All (N) or Hide, then pills or the empty line.
pub fn card_footer(
    app: &TrackerApp,
    h: &HeroAgg,
    page: &mates::ByHero,
) -> Element<'static, Message> {
    let hero = h.hero.as_str();
    let preview = mates::card_preview(app, h, page);
    let open = panel_open_for(app, hero);
    let toggle = toggle_btn(
        mates::cards_toggle_label(open, preview.n),
        open,
        mates::toggle_name(hero),
        page_msg(mates::Msg::Toggle(hero.to_string())),
    );
    let header = row![
        text(TOP_TEAMMATES)
            .size(SIZE_LABEL)
            .font(FONT_MEDIUM)
            .color(TEXT_2),
        space().width(Fill),
        toggle,
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    let body: Element<'static, Message> = if preview.empty {
        text(mates::NO_DATA)
            .size(SIZE_LABEL)
            .font(FONT_MEDIUM)
            .color(TEXT_3)
            .into()
    } else {
        pills_row(hero, &preview)
    };
    column![header, body].spacing(8).into()
}

fn pills_row(hero: &str, preview: &CardPreview) -> Element<'static, Message> {
    let mut r = Row::new().spacing(6);
    for pill in &preview.pills {
        r = r.push(pill_btn(hero, pill));
    }
    r.wrap().into()
}

/// List trailing toggle after Last played.
pub fn list_toggle(app: &TrackerApp, hero: &str) -> Element<'static, Message> {
    let open = panel_open_for(app, hero);
    toggle_btn(
        mates::list_toggle_label(open).into(),
        open,
        mates::toggle_name(hero),
        page_msg(mates::Msg::Toggle(hero.to_string())),
    )
}

/// Extended panel, or nothing when none is open.
pub fn panel(app: &TrackerApp) -> Option<Element<'static, Message>> {
    let state = app.heroes_page.teammates.panel.as_ref()?;
    let hero = display_hero_name(&state.hero);
    let games = mates::panel_games(app);
    let rows = mates::pairings(&games, &state.hero);
    let cov = mates::coverage(&games, &state.hero);
    let (main, fold) = mates::split_table(&rows);
    let signed_reason = mates::crew_disabled_reason(app);

    let close = button(text("Close").size(SIZE_META).font(FONT_BOLD).color(TEXT))
        .padding(Padding::from([4, 8]))
        .style(theme::quiet_btn(6.0))
        .on_press(page_msg(mates::Msg::Close));

    let title = column![
        text(format!("Teammates with {hero}"))
            .size(15)
            .font(FONT_BOLD)
            .color(TEXT),
        text(match state.source {
            Source::YourGames => mates::YOUR_GAMES_SUB,
            Source::Crew => mates::CREW_SUB,
        })
        .size(SIZE_META)
        .font(FONT_MEDIUM)
        .color(TEXT_2),
    ]
    .spacing(2);

    let head = row![title, space().width(Fill), close]
        .spacing(12)
        .align_y(Alignment::Center);

    let source = source_row(state.source, signed_reason);
    let queue = queue_row(state.queue);
    let maps = map_dropdown(app, state.map.clone());
    let controls = row![source, queue, maps]
        .spacing(12)
        .align_y(Alignment::Center);

    let mut body = Column::new().spacing(10).width(Fill);
    body = body.push(head).push(controls);
    if rows.is_empty() {
        body = body.push(
            text(mates::NO_DATA)
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_3),
        );
    } else {
        body = body.push(
            text(cov.line(&state.hero))
                .size(SIZE_META)
                .font(FONT_MEDIUM)
                .color(TEXT_2),
        );
        body = body.push(table_header());
        let highlight = state.highlight.clone();
        let mut table = Column::new().spacing(0).width(Fill);
        for r in &main {
            table = table.push(table_row(r, highlight.as_deref()));
        }
        if !fold.is_empty() {
            table = table.push(fold_row(fold.len(), state.show_others));
            if state.show_others {
                for r in &fold {
                    table = table.push(table_row(r, highlight.as_deref()));
                }
            }
        }
        body = body.push(
            scrollable(table)
                .id(iced::widget::Id::new(TABLE_ID))
                .height(iced::Length::Fixed(220.0)),
        );
    }
    body = body.push(
        text(PANEL_NOTE)
            .size(SIZE_LABEL)
            .font(FONT_MEDIUM)
            .color(TEXT_3),
    );

    Some(
        container(body)
            .padding(Padding::from(16))
            .width(Fill)
            .style(theme::surface_panel)
            .into(),
    )
}

fn source_row(selected: Source, crew_reason: &'static str) -> Element<'static, Message> {
    let yours = button(
        text(Source::YourGames.label())
            .size(SIZE_META)
            .font(FONT_SEMIBOLD)
            .color(TEXT),
    )
    .padding(Padding::from([4, 8]))
    .style(theme::quiet_btn(6.0))
    .on_press(page_msg(mates::Msg::Source(Source::YourGames)));
    let crew = button(
        text(Source::Crew.label())
            .size(SIZE_META)
            .font(FONT_SEMIBOLD)
            .color(TEXT_3),
    )
    .padding(Padding::from([4, 8]))
    .style(theme::quiet_btn(6.0));
    let crew = tooltip(crew, tip_box(crew_reason.into()), tooltip::Position::Top).gap(4);
    let _ = selected;
    row![
        text("Source")
            .size(SIZE_LABEL)
            .font(FONT_MEDIUM)
            .color(TEXT_2),
        yours,
        crew,
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}

fn queue_row(selected: QueueSize) -> Element<'static, Message> {
    let seg = |q: QueueSize| Segment {
        label: q.label(),
        selected: selected == q,
        msg: Some(page_msg(mates::Msg::Queue(q))),
    };
    row![
        text("Queue size")
            .size(SIZE_LABEL)
            .font(FONT_MEDIUM)
            .color(TEXT_2),
        segmented(vec![
            seg(QueueSize::All),
            seg(QueueSize::Five),
            seg(QueueSize::Six),
        ]),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}

fn map_dropdown(app: &TrackerApp, selected: Option<String>) -> Element<'static, Message> {
    let options = mates::map_choices(app);
    let current = MapChoice(selected);
    pick_list(options, Some(current), |choice: MapChoice| {
        page_msg(mates::Msg::Map(choice.0))
    })
    .text_size(SIZE_META)
    .font(FONT_SEMIBOLD)
    .padding(Padding::from([5, 12]))
    .style(|_: &Theme, status| iced::widget::pick_list::Style {
        text_color: TEXT,
        placeholder_color: TEXT_2,
        handle_color: TEXT_2,
        background: Background::Color(SURFACE),
        border: Border {
            color: theme::pick_list_edge(status),
            width: 1.0,
            radius: theme::RADIUS_CHIP.into(),
        },
    })
    .into()
}

fn table_header() -> Element<'static, Message> {
    container(
        row![
            container(widgets::label_text("Teammate hero")).width(iced::Length::FillPortion(3)),
            container(widgets::label_text("Games")).width(70),
            container(widgets::label_text("Record")).width(90),
            container(widgets::label_text("Win rate")).width(iced::Length::FillPortion(2)),
        ]
        .spacing(12),
    )
    .padding(Padding::from([6, 0]))
    .into()
}

fn table_row(r: &mates::PairingRow, highlight: Option<&str>) -> Element<'static, Message> {
    let on = highlight
        .is_some_and(|h| crate::aggregate::hero_key(h) == crate::aggregate::hero_key(&r.hero));
    let rate_cell: Element<'static, Message> = match r.rate() {
        Some(p) => row![
            text(format!("{p}%"))
                .size(SIZE_META)
                .font(FONT_BOLD)
                .color(TEXT)
                .width(44),
            crate::winrate_bar::bar(p as f32),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .into(),
        None => text(TOO_FEW)
            .size(SIZE_META)
            .font(FONT_MEDIUM)
            .color(TEXT_3)
            .into(),
    };
    container(
        row![
            container(
                text(display_hero_name(&r.hero))
                    .size(SIZE_META)
                    .font(FONT_SEMIBOLD)
                    .color(TEXT)
            )
            .width(iced::Length::FillPortion(3)),
            container(
                text(r.games.to_string())
                    .size(SIZE_META)
                    .font(FONT_SEMIBOLD)
                    .color(TEXT)
            )
            .width(70),
            container(
                text(r.record_label())
                    .size(SIZE_META)
                    .font(FONT_SEMIBOLD)
                    .color(TEXT)
            )
            .width(90),
            container(rate_cell).width(iced::Length::FillPortion(2)),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([6, 8]))
    .style(move |_: &Theme| container::Style {
        background: on.then_some(Background::Color(SURFACE_2)),
        border: Border {
            color: if on { ACCENT } else { Color::TRANSPARENT },
            width: if on { 1.0 } else { 0.0 },
            radius: 6.0.into(),
        },
        ..container::Style::default()
    })
    .into()
}

fn fold_row(n: usize, open: bool) -> Element<'static, Message> {
    row![
        text(format!("Other teammates ({n})"))
            .size(SIZE_META)
            .font(FONT_MEDIUM)
            .color(TEXT_2),
        space().width(Fill),
        button(
            text(if open { "Hide" } else { "Show" })
                .size(SIZE_META)
                .font(FONT_BOLD)
                .color(TEXT),
        )
        .padding(Padding::from([4, 8]))
        .style(theme::quiet_btn(6.0))
        .on_press(page_msg(mates::Msg::ToggleOthers)),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .into()
}
