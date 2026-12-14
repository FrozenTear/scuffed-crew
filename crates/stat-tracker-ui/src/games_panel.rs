//! The open Games row (UX Spec v2, variant A): Map, Heroes (timeline and
//! split), Result and Time on the left; the six stat tiles with their
//! Read/set and "vs avg" lines in the middle; the upload status box and
//! the Edit, Report misread and Scoreboard picture buttons on the right.
//! Under 1100px wide the tiles go 3x2 and the status and buttons drop to
//! one row under both columns. The words and numbers come from
//! [`crate::games_detail`]; the tiles are [`crate::stat_tiles`]'s.

use iced::widget::{Row, button, column, container, image, row, space, text};
use iced::{Alignment, Background, Border, Color, Element, Fill, FillPortion, Padding, Theme};

use crate::app::{Message, TrackerApp};
use crate::commands::SegmentStep;
use crate::games_detail::{self as detail, DeltaLine, Stat, Upload};
use crate::games_picker::{self, Field, Picker};
use crate::games_rows::{self, UnsureItem};
use crate::games_table::{Msg, pill_box, portrait, small_chip, small_chip_owned, warn_chip};
use crate::icons::{self, Icon};
use crate::model::{Game, Outcome};
use crate::report::ReportMessage;
use crate::stat_tiles::{self, TileExtras};
use crate::theme::{
    self, ACCENT, BORDER, FONT_BOLD, FONT_SEMIBOLD, SIZE_BODY, SIZE_LABEL, SIZE_META, TEXT, TEXT_2,
    TEXT_3,
};
use crate::widgets;

/// The left column at 1366 (spec: 304px).
const LEFT_W: f32 = 304.0;
/// The tile column at 1024 (spec: 420px, 3x2).
const TILES_W_NARROW: f32 = 420.0;
/// Every v2-only line (deltas, Read/set, notes, status) is 12px.
const SMALL: f32 = 12.0;

/// Whether the Games tab treats a website as linked: the panel, its
/// picker and the Edit save's toast all read it here. The games fixture
/// stands for a signed-in player: its rows upload, and some were refused,
/// so it reads as with sync on.
pub(crate) fn sync_on(app: &TrackerApp) -> bool {
    app.sync_on() || app.fixture == Some(crate::cli::FixtureKind::Games)
}

/// The panel under the open row. `narrow` is the 1024 layout.
pub fn panel<'a>(
    app: &'a TrackerApp,
    g: &Game,
    narrow: bool,
    in_progress: bool,
) -> Element<'a, Message> {
    let has_kit = app.sessions_with_kit.contains(&g.session_id);
    // At 1024 the left column takes what the 420px tile column leaves.
    let picker = games_picker::open_picker(app).filter(|p| p.sid == g.session_id);
    let sync_on = sync_on(app);
    let ctx = Ctx {
        in_progress,
        sync_on,
        editing: app.editing,
    };
    let left =
        container(left_column(g, ctx, picker)).width(if narrow { Fill } else { LEFT_W.into() });
    let editing = app.editing && app.edit.session_id == g.session_id;
    let stats = stats_column(app, g, narrow, in_progress);
    let status = status_box(g, in_progress, sync_on);
    // Delete game's confirm strip replaces the actions; the status stays.
    let confirming = app.confirm_delete.as_deref() == Some(g.session_id.as_str());
    let strip = confirming.then(|| {
        crate::games_delete::strip(
            &g.session_id,
            crate::games_delete::reach(g, in_progress),
            sync_on,
            &app.games_tab.focus,
        )
    });
    let delete = crate::games_delete::button_for(
        &g.session_id,
        app.games_tab.focus == games_rows::Focus::DeleteButton,
    );
    let mut body = if narrow {
        let actions_row = match strip {
            // The status keeps the left, the strip takes the right (1:1.5).
            Some(strip) => row![
                container(status).width(FillPortion(2)),
                container(strip).width(FillPortion(3)),
            ]
            .spacing(12)
            .align_y(Alignment::Start),
            None => {
                // "Only on this computer" follows the buttons; Delete game
                // is the last cell, at least 12px plus the gap further on.
                let mut r = row![
                    container(status).width(Fill),
                    actions(g, has_kit, narrow, editing, in_progress),
                ]
                .spacing(12)
                .align_y(Alignment::Center);
                if has_kit {
                    r = r.push(local_only());
                }
                r.push(container(delete).padding(Padding {
                    left: 12.0,
                    ..Padding::ZERO
                }))
            }
        };
        column![
            row![left, container(stats).width(TILES_W_NARROW)].spacing(24),
            actions_row,
        ]
        .spacing(16)
    } else {
        let mut right = column![status].spacing(10);
        match strip {
            Some(strip) => right = right.push(strip),
            None => {
                right = right.push(actions(g, has_kit, narrow, editing, in_progress));
                // The picture is the only local-only thing, so the note
                // goes with it.
                if has_kit {
                    right = right.push(local_only());
                }
                // Delete game: right-aligned at the bottom, 16px more
                // than the column's gap above it.
                right = right.push(
                    container(row![space().width(Fill), delete]).padding(Padding {
                        top: 16.0,
                        ..Padding::ZERO
                    }),
                );
            }
        }
        column![
            row![
                left,
                // The right column fills the rest (spec: at least 232px;
                // about 300 at 1366).
                container(stats).width(FillPortion(2)),
                container(right).width(FillPortion(1)),
            ]
            .spacing(24)
        ]
        .spacing(16)
    };
    if editing {
        body = body.push(widgets::edit_form(&app.edit, &g.session_id));
    }
    if let Some(block) = crate::games_bans_view::view(g) {
        body = body.push(block);
    }
    body = body.push(footer(app.fixture.is_some()));
    // The 2px accent edge down the open panel (spec: "2px edge").
    container(
        row![
            container(space().width(2))
                .width(2)
                .height(Fill)
                .style(theme::stripe_color(ACCENT)),
            container(body).padding(Padding::from([16, 20])).width(Fill),
        ]
        .width(Fill),
    )
    .width(Fill)
    .clip(true)
    .into()
}

/// What the left column's Set controls and picker read off the app.
#[derive(Debug, Clone, Copy)]
struct Ctx {
    in_progress: bool,
    sync_on: bool,
    /// Edit is open: no Set controls, so a click can't drop the form.
    editing: bool,
}

/// MAP, HEROES, RESULT, TIME. A map, hero or result read still unsure
/// gets "⚠ Unsure" beside its label, the detail view's per-item mark.
fn left_column(g: &Game, ctx: Ctx, picker: Option<&Picker>) -> Element<'static, Message> {
    let in_progress = ctx.in_progress;
    let items = games_rows::unsure_items(g, in_progress);
    let unsure = |item| items.contains(&item);
    let open = |field| picker.filter(|p| p.field == field);
    column![
        block(
            "MAP",
            unsure(UnsureItem::Map),
            map_line(g, ctx, open(Field::Map))
        ),
        block(
            "HEROES",
            unsure(UnsureItem::Hero),
            heroes(g, ctx, open(Field::Hero))
        ),
        block("RESULT", unsure(UnsureItem::Result), result(g, in_progress)),
        block("TIME", false, time(g, in_progress)),
    ]
    .spacing(14)
    .into()
}

fn block(
    label: &'static str,
    unsure: bool,
    body: Element<'static, Message>,
) -> Element<'static, Message> {
    let mut head = row![section_label(label)]
        .spacing(8)
        .align_y(Alignment::Center);
    if unsure {
        head = head.push(warn_chip("Unsure".into()));
    }
    column![head, body].spacing(8).into()
}

fn section_label(label: &'static str) -> Element<'static, Message> {
    text(label)
        .size(SIZE_LABEL)
        .font(FONT_BOLD)
        .color(TEXT_3)
        .into()
}

/// The map, EDITED when set by hand, then its chips ([`detail::map_chips`]:
/// the mode, then the confident queue), and "Set map" (or the open picker)
/// when the field offers Set. Under the line: the read vs set note for a
/// hand fix, then the queue warning ([`detail::queue_warning`]) when the
/// game has a queue title with no confident value. With the reader off
/// there is neither the queue chip nor the warning.
fn map_line(g: &Game, ctx: Ctx, picker: Option<&Picker>) -> Element<'static, Message> {
    if let Some(p) = picker.filter(|p| p.field == Field::Map) {
        return games_picker::view(g, p, ctx.in_progress, ctx.sync_on);
    }
    let (name, known) = games_picker::map_label(g);
    let (font, color) = if known {
        (FONT_BOLD, TEXT)
    } else {
        (iced::Font::DEFAULT, TEXT_2)
    };
    let mut r = row![text(name).size(SIZE_BODY).font(font).color(color)]
        .spacing(8)
        .align_y(Alignment::Center);
    if edited(g, Field::Map) {
        r = r.push(games_picker::edited_badge());
    }
    for chip in detail::map_chips(g) {
        r = r.push(small_chip_owned(chip, TEXT_2, BORDER));
    }
    r = with_set(r, g, Field::Map, ctx.editing);
    let line = with_correction(r.into(), detail::read_vs_set_name(g, "map_name"));
    // The game's queue is not known: say so under the line, in words.
    match detail::queue_warning(g) {
        Some(w) => column![line, text(w).size(SMALL).color(theme::WARN)]
            .spacing(4)
            .into(),
        None => line,
    }
}

fn edited(g: &Game, field: Field) -> bool {
    g.edited_fields.iter().any(|f| f == field.edited_name())
}

/// "Set map" / "Set hero" on a field that offers Set.
fn with_set<'a>(r: Row<'a, Message>, g: &Game, field: Field, editing: bool) -> Row<'a, Message> {
    if !editing && games_picker::offers_set(g, field) {
        return r.push(games_picker::set_button(&g.session_id, field));
    }
    r
}

/// `line` with "Read X, you set Y" under it for a hand fix.
fn with_correction(
    line: Element<'static, Message>,
    correction: Option<String>,
) -> Element<'static, Message> {
    match correction {
        Some(c) => column![line, text(c).size(SMALL).color(TEXT_2)]
            .spacing(4)
            .into(),
        None => line,
    }
}

/// The main hero, the 8px timeline bar, the split, a prompt under each
/// unconfirmed one-snapshot swap, and an Undo for each dismissed run. No
/// prompts while the game is still on: the runs are not final.
fn heroes(g: &Game, ctx: Ctx, picker: Option<&Picker>) -> Element<'static, Message> {
    let in_progress = ctx.in_progress;
    let split = detail::hero_split(g);
    let unknown = is_unknown(&split.main);
    let mut head = row![
        portrait(24.0, 16.0),
        text(hero_name(&split.main))
            .size(SIZE_BODY)
            .font(if unknown {
                iced::Font::DEFAULT
            } else {
                FONT_BOLD
            })
            .color(if unknown { TEXT_2 } else { TEXT }),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    if edited(g, Field::Hero) {
        head = head.push(games_picker::edited_badge());
    }
    if !unknown {
        head = head.push(
            text(g.role.label().to_uppercase())
                .size(SIZE_LABEL)
                .font(FONT_BOLD)
                .color(theme::role_color(g.role)),
        );
    }
    let head = with_set(head, g, Field::Hero, ctx.editing);
    let picker = picker.filter(|p| p.field == Field::Hero);

    let mut bar = Row::new().spacing(2).height(8).width(Fill);
    for part in &split.bar {
        bar = bar.push(bar_part(part));
    }

    let mut legend = Row::new().spacing(10).align_y(Alignment::Center);
    for p in &split.split {
        let bar_part = split.bar.iter().find(|b| b.hero == p.hero);
        let main = bar_part.is_some_and(|b| b.main);
        let swatch = container(space()).width(8).height(8).style(swatch_style(
            main,
            p.unconfirmed,
            is_unknown(&p.hero),
        ));
        let mut item = row![
            swatch,
            text(format!("{} {}%", hero_name(&p.hero), p.percent))
                .size(SMALL)
                .font(FONT_SEMIBOLD)
                .color(TEXT),
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        if p.unconfirmed {
            item = item.push(text("unconfirmed").size(SMALL).color(TEXT_3));
        }
        legend = legend.push(item);
    }

    // The whole split as one line on hover.
    let bar = iced::widget::tooltip(
        bar,
        container(text(split.line()).size(SMALL).color(TEXT))
            .padding(Padding::from([4, 8]))
            .style(pill_box(BORDER)),
        iced::widget::tooltip::Position::Bottom,
    );
    let mut col = match picker {
        // The picker takes the hero line's place, under the bar.
        Some(p) => column![
            bar,
            legend,
            games_picker::view(g, p, ctx.in_progress, ctx.sync_on)
        ],
        None => column![
            with_correction(head.into(), detail::read_vs_set_name(g, "hero")),
            bar,
            legend
        ],
    }
    .spacing(8);
    if in_progress {
        return col.into();
    }
    let small_btn = |label: &'static str, index: u32, step: SegmentStep| {
        button(text(label).size(SMALL).font(FONT_SEMIBOLD).color(TEXT))
            .padding(Padding::from([3, 10]))
            .style(theme::quiet_btn(6.0))
            .on_press(Message::ResolveSegment {
                session_id: g.session_id.clone(),
                segment: index,
                step,
            })
    };
    for (index, prompt) in split.swaps() {
        col = col.push(
            column![
                text(prompt).size(SMALL).color(TEXT_2),
                row![
                    small_btn("Confirm", index, SegmentStep::Confirm),
                    small_btn("Dismiss", index, SegmentStep::Dismiss)
                ]
                .spacing(4),
            ]
            .spacing(4),
        );
    }
    for (index, line) in detail::dismissed_runs(g) {
        col = col.push(
            row![
                text(line).size(SMALL).color(TEXT_3),
                small_btn("Undo", index, SegmentStep::Undo)
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    }
    col.into()
}

/// One run in the bar: the main hero solid accent, another accent at 45%,
/// an unconfirmed swap a muted outline with a dashed centre line.
fn bar_part(part: &detail::BarPart) -> Element<'static, Message> {
    let portion = FillPortion(part.snapshots.clamp(1, u16::MAX as u32) as u16);
    if is_unknown(&part.hero) {
        // No hero read: an amber outline until it is set (spec).
        return container(space())
            .width(portion)
            .height(8)
            .style(swatch_style(false, false, true))
            .into();
    }
    if part.unconfirmed {
        let mut dashes = Row::new().spacing(2).align_y(Alignment::Center);
        for _ in 0..12 {
            dashes = dashes.push(
                container(space())
                    .width(3)
                    .height(1)
                    .style(theme::stripe_color(TEXT_3)),
            );
        }
        return container(dashes)
            .width(portion)
            .height(8)
            .center_y(8)
            .clip(true)
            .style(|_: &Theme| container::Style {
                border: Border {
                    color: TEXT_3,
                    width: 1.0,
                    radius: 2.0.into(),
                },
                ..container::Style::default()
            })
            .into();
    }
    let color = if part.main {
        ACCENT
    } else {
        Color { a: 0.45, ..ACCENT }
    };
    container(space())
        .width(portion)
        .height(8)
        .style(move |_: &Theme| container::Style {
            background: Some(Background::Color(color)),
            border: Border {
                radius: 2.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

fn is_unknown(hero: &str) -> bool {
    games_picker::hero_unknown(hero)
}

/// "Unknown" in the panel for a hero not read (spec).
fn hero_name(hero: &str) -> String {
    if is_unknown(hero) {
        "Unknown".into()
    } else {
        hero.to_string()
    }
}

fn swatch_style(
    main: bool,
    unconfirmed: bool,
    unknown: bool,
) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        if unknown {
            container::Style {
                border: Border {
                    color: theme::WARN,
                    width: 1.0,
                    radius: 2.0.into(),
                },
                ..container::Style::default()
            }
        } else if unconfirmed {
            container::Style {
                border: Border {
                    color: TEXT_3,
                    width: 1.0,
                    radius: 2.0.into(),
                },
                ..container::Style::default()
            }
        } else {
            let color = if main {
                ACCENT
            } else {
                Color { a: 0.45, ..ACCENT }
            };
            container::Style {
                background: Some(Background::Color(color)),
                border: Border {
                    radius: 2.0.into(),
                    ..Border::default()
                },
                ..container::Style::default()
            }
        }
    }
}

/// Win / Loss / Draw, or "Undecided" with the no-outcome chip and "Pick
/// one and it counts." under the same control. "Playing" while it is on.
fn result(g: &Game, in_progress: bool) -> Element<'static, Message> {
    if in_progress {
        return text("Playing")
            .size(SIZE_BODY)
            .font(FONT_BOLD)
            .color(ACCENT)
            .into();
    }
    let sid = g.session_id.clone();
    let seg = |label: &'static str, o: Outcome| {
        button(text(label).size(SIZE_META).font(FONT_SEMIBOLD))
            .padding(Padding::from([4, 12]))
            .style(theme::filter_segment(ACCENT, g.outcome == o))
            .on_press(Message::SetOutcome {
                session_id: sid.clone(),
                outcome: o,
            })
    };
    let control = container(
        row![
            seg("Win", Outcome::Win),
            seg("Loss", Outcome::Loss),
            seg("Draw", Outcome::Draw),
        ]
        .spacing(2),
    )
    .padding(2)
    .style(pill_box(BORDER));
    if g.outcome != Outcome::Unknown {
        return control.into();
    }
    column![
        row![
            text("Undecided")
                .size(SIZE_BODY)
                .font(FONT_SEMIBOLD)
                .color(TEXT_3),
            warn_chip("No outcome · Set".into()),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        row![
            control,
            text("Pick one and it counts.").size(SMALL).color(TEXT_2),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(8)
    .into()
}

/// "Tracked 9:14", the Length line, a warning when the real length is not
/// known (a live game does not warn that its end is not seen yet), and the
/// note. A real length is bold like Tracked; the Tab span floor stays grey.
fn time(g: &Game, in_progress: bool) -> Element<'static, Message> {
    let t = detail::tracked(g);
    let len = detail::game_length(g);
    let length = if len.is_real() {
        text(len.length_line())
            .size(SIZE_BODY)
            .font(FONT_BOLD)
            .color(TEXT)
    } else {
        text(len.length_line()).size(SIZE_BODY).color(TEXT_2)
    };
    let mut col = column![
        text(t.line()).size(SIZE_BODY).font(FONT_BOLD).color(TEXT),
        length,
    ]
    .spacing(4);
    if let Some(warning) = len.warning(in_progress) {
        col = col.push(text(warning).size(SMALL).color(theme::WARN));
    }
    if let Some(note) = len.note() {
        col = col.push(text(note).size(SMALL).color(TEXT_3));
    }
    col.into()
}

/// STATS with the edited and unsure chips, the six tiles, and the one
/// caption. While the game is on the tiles are the latest read, so the
/// caption says that instead of comparing with the averages.
fn stats_column<'a>(
    app: &'a TrackerApp,
    g: &Game,
    narrow: bool,
    in_progress: bool,
) -> Element<'a, Message> {
    let mut head = row![section_label("STATS")]
        .spacing(10)
        .align_y(Alignment::Center);
    if stats_edited(g) {
        head = head.push(small_chip("Edited", theme::WARN, theme::WARN));
    }
    if let Some(label) = g.unsure_label() {
        head = head.push(
            button(warn_chip(format!("{label} · Check")))
                .padding(0)
                .style(|_: &Theme, _| button::Style::default())
                .on_press(Message::ToggleEdit),
        );
    }
    let avg = if in_progress || is_unknown(&g.hero) {
        detail::Averages {
            hero: g.hero.clone(),
            games: 0,
            window: 0,
            means: None,
        }
    } else {
        detail::averages(g, &app.games)
    };
    let tiles: Vec<Element<'static, Message>> = Stat::ALL
        .iter()
        .map(|&s| tile(g, s, &avg, narrow))
        .collect();
    let caption = if in_progress {
        crate::model::NOT_FINAL_NOTE.to_string()
    } else if is_unknown(&g.hero) {
        detail::AVG_HERO_UNSET.to_string()
    } else {
        avg.caption()
    };
    let grid: Element<'static, Message> = if narrow {
        let mut it = tiles.into_iter();
        let mut rows = column![].spacing(8);
        for _ in 0..2 {
            let mut r = Row::new().spacing(8).width(Fill);
            for t in it.by_ref().take(3) {
                r = r.push(t);
            }
            rows = rows.push(r);
        }
        rows.into()
    } else {
        Row::with_children(tiles).spacing(8).width(Fill).into()
    };
    column![head, grid, text(caption).size(SMALL).color(TEXT_3),]
        .spacing(10)
        .into()
}

/// STATS gets its Edited chip for a fix to one of the six stats only. A
/// map, hero, role or result fix has its own EDITED badge on that field.
fn stats_edited(g: &Game) -> bool {
    Stat::ALL
        .iter()
        .any(|s| g.edited_fields.iter().any(|f| f == s.edit_name()))
}

/// One tile: the corrected value, an EDITED badge and "Read 22, you set
/// 24" for a hand fix, then the delta or "Check first".
fn tile(g: &Game, stat: Stat, avg: &detail::Averages, narrow: bool) -> Element<'static, Message> {
    let unsure = g.unsure_now(stat.flat());
    let mut extras = TileExtras {
        fill: true,
        ..TileExtras::default()
    };
    if let Some((read, set)) = detail::read_vs_set(g, stat) {
        // At 1366 the hand-fix tile grows to keep "Read 22, you set 24" on
        // one line; the 1024 grid keeps all six equal.
        extras.fill = narrow;
        extras.badge = Some("EDITED");
        extras
            .lines
            .push((detail::read_vs_set_line(stat, read, set), TEXT_2));
    }
    // An Unsure stat of the latest game says how sure the reader was.
    if let Some(line) =
        crate::unsure_reads::line(&g.session_id, stat.flat(), stat.value(g)).filter(|_| unsure)
    {
        extras.lines.push((line, TEXT_2));
    }
    // The delta is neutral (for D a minus is good); "Check first" muted.
    let delta = detail::delta_line(g, stat, avg);
    if let Some(line) = delta.text() {
        let color = if delta == DeltaLine::CheckFirst {
            TEXT_3
        } else {
            TEXT_2
        };
        extras.lines.push((line, color));
    }
    stat_tiles::tile_with(
        stat.label(),
        detail::tile_value(stat, stat.value(g)),
        unsure,
        extras,
    )
}

/// The upload and reader status box. Only a rejected upload is coloured,
/// always with the sign and the words, and it has its own Retry upload. A game
/// held for a missing map or hero reads "Needs a look" in amber.
fn status_box(g: &Game, in_progress: bool, sync_on: bool) -> Element<'static, Message> {
    let up = detail::upload(g, in_progress, sync_on);
    let rejected = up.rejected();
    let (icon, title_color) = match up {
        Upload::Uploaded => (Icon::Upload, TEXT),
        Upload::Waiting | Upload::InProgress | Upload::SyncOff | Upload::Undecided => {
            (Icon::Clock, TEXT)
        }
        Upload::Held(_) => (Icon::Warn, theme::WARN),
        Upload::Rejected(_) => (Icon::WarnLoss, theme::DANGER),
    };
    let title = text(up.title())
        .size(SMALL)
        .font(FONT_BOLD)
        .color(title_color);
    let detail_line = text(up.detail(&g.recognizer)).size(SMALL).color(TEXT_2);
    let notice = detail::site_fix_notice(g, &up);
    let body: Element<'static, Message> = match up {
        // "Uploaded · Read by cv-v1" on one line, and for a game an older
        // build sent with no map or hero, why it offers Set.
        Upload::Uploaded => {
            let line = row![title, text("·").size(SMALL).color(TEXT_3), detail_line]
                .spacing(6)
                .align_y(Alignment::Center);
            match notice {
                Some(n) => column![line, text(n).size(SMALL).color(theme::WARN)]
                    .spacing(4)
                    .into(),
                None => line.into(),
            }
        }
        // The outlined Retry upload beside the server's words.
        Upload::Rejected(_) => column![
            title,
            row![
                container(detail_line).width(Fill),
                crate::games_retry::retry_button(&g.session_id),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(4)
        .into(),
        _ => column![title, detail_line].spacing(2).into(),
    };
    let border = if rejected { theme::DANGER } else { BORDER };
    container(
        row![image(icons::handle(icon)).width(12).height(12), body]
            .spacing(8)
            .align_y(Alignment::Start),
    )
    .padding(Padding::from([8, 12]))
    .width(Fill)
    .style(move |_: &Theme| container::Style {
        border: Border {
            color: border,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..container::Style::default()
    })
    .into()
}

/// An outlined button with an icon: full width in the right column, sized
/// to its label in the 1024 action row.
/// `msg` None draws it disabled.
fn outline_btn(
    icon: Icon,
    label: &'static str,
    full: bool,
    msg: Option<Message>,
) -> Element<'static, Message> {
    let color = if msg.is_some() { TEXT } else { TEXT_3 };
    let b = button(
        row![
            image(icons::handle(icon)).width(12).height(12),
            text(label).size(SIZE_META).font(FONT_SEMIBOLD).color(color),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([7, 12]))
    .style(|_: &Theme, status| button::Style {
        background: theme::hover_tint(status),
        text_color: TEXT,
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..button::Style::default()
    })
    .on_press_maybe(msg);
    if full { b.width(Fill).into() } else { b.into() }
}

/// Edit ("Editing" while the form is open; pressing it closes the form),
/// Report misread, and Scoreboard picture only when one is saved. Report
/// waits for a saved picture while the game is on, as the classic card did.
fn actions(
    g: &Game,
    has_kit: bool,
    narrow: bool,
    editing: bool,
    in_progress: bool,
) -> Element<'static, Message> {
    let sid = g.session_id.clone();
    let full = !narrow;
    let report = (!in_progress || has_kit).then(|| {
        Message::Report(ReportMessage::OpenGame {
            session_id: Some(sid.clone()),
            category: None,
            training: false,
            choices: Vec::new(),
        })
    });
    let edit = if editing { "Editing" } else { "Edit" };
    let mut items = vec![
        outline_btn(Icon::Pencil, edit, full, Some(Message::ToggleEdit)),
        outline_btn(Icon::Flag, "Report misread", full, report),
    ];
    if has_kit {
        items.push(outline_btn(
            Icon::Picture,
            "Scoreboard picture",
            full,
            Some(Message::Games(Msg::OpenScoreboard(sid))),
        ));
    }
    if narrow {
        Row::with_children(items).spacing(8).into()
    } else {
        iced::widget::Column::with_children(items).spacing(8).into()
    }
}

fn local_only() -> Element<'static, Message> {
    row![
        image(icons::handle(Icon::Lock)).width(12).height(12),
        text("Only on this computer")
            .size(SMALL)
            .color(TEXT_3)
            .wrapping(iced::widget::text::Wrapping::None),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .into()
}

/// The Example data chip (fixture only) and the key hint.
fn footer(example: bool) -> Element<'static, Message> {
    let mut r = row![].spacing(10).align_y(Alignment::Center);
    if example {
        r = r.push(key_cap("Example data")).push(
            text("FrozenTear · sample numbers")
                .size(SMALL)
                .color(TEXT_3),
        );
    }
    r.push(space().width(Fill))
        .push(key_cap("Esc"))
        .push(text("or").size(SMALL).color(TEXT_3))
        .push(key_cap("Enter"))
        .push(
            text("closes · one game open at a time")
                .size(SMALL)
                .color(TEXT_3),
        )
        .into()
}

pub(crate) fn key_cap(label: &'static str) -> Element<'static, Message> {
    container(text(label).size(SIZE_LABEL).font(FONT_BOLD).color(TEXT_2))
        .padding(Padding::from([1, 6]))
        .style(|_: &Theme| container::Style {
            background: Some(Background::Color(BORDER)),
            border: Border {
                radius: 4.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

/// Whether the status button forwards Esc, Enter, Space, Delete and the
/// arrows to the Games tab: only under the top tabs, while a row is open
/// or has the focus after a delete (the classic card has its own keys).
/// There is no second key listener. Tab is forwarded when the row wants
/// its ring.
pub fn listens(app: &TrackerApp) -> bool {
    let row_focus = matches!(app.games_tab.focus, games_rows::Focus::Row(_));
    (app.expanded.is_some() || row_focus) && app.nav_style == crate::nav::NavStyle::TopTabs
}

/// The row-key mapping, checked here. The status button forwards these
/// keys itself. Nothing subscribes to this. Esc, Enter, Space, Delete,
/// Up or Down that no widget took (so never while a text input has the
/// focus; Up and Down move the picker's highlight). Tab is not here: the
/// status button hands an open row its ring when that row wants it. Esc closes the
/// picker, cancels the delete strip or an edit, else closes the row.
/// Enter and Space press the focused button, Enter else closes the row.
/// Delete opens the delete confirm ([`crate::games_table::update`]). The
/// picker's search box takes Esc, so a taken Esc cancels the picker (a
/// no-op when none is open). An edit field's Enter is
/// [`crate::games_table::Msg::EditSubmit`], not this Enter.
#[cfg(test)]
pub fn close_keys(
    event: iced::Event,
    status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    let iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, .. }) = event else {
        return None;
    };
    key_msg(&key, status).map(Message::Games)
}

#[cfg(test)]
fn key_msg(key: &iced::keyboard::Key, status: iced::event::Status) -> Option<Msg> {
    use iced::keyboard::{Key, key::Named};
    if status != iced::event::Status::Ignored {
        return matches!(key, Key::Named(Named::Escape))
            .then_some(Msg::Picker(crate::games_picker::Msg::Cancel));
    }
    match key {
        Key::Named(Named::Escape) => Some(Msg::Escape),
        Key::Named(Named::Enter) => Some(Msg::Enter),
        // The status button decides Tab, then may forward it to the row.
        Key::Named(Named::Tab) => None,
        Key::Named(Named::Space) => Some(Msg::Space),
        Key::Named(Named::Delete) => Some(Msg::DeleteKey),
        // The search box leaves Up and Down: they move the picker's
        // highlight (a no-op when none is open).
        Key::Named(Named::ArrowUp) => Some(Msg::Picker(crate::games_picker::Msg::Move(-1))),
        Key::Named(Named::ArrowDown) => Some(Msg::Picker(crate::games_picker::Msg::Move(1))),
        _ => None,
    }
}

/// The kit's scoreboard picture, opened in the desktop's image viewer.
/// The error is the toast's words.
pub fn open_scoreboard(data_dir: &std::path::Path, sid: &str) -> Result<(), String> {
    use stat_tracker::report::kit::{SCOREBOARD_PNG, session_dir};
    let path = session_dir(data_dir, sid)
        .map(|dir| dir.join(SCOREBOARD_PNG))
        .filter(|p| p.is_file())
        .ok_or_else(|| "No scoreboard picture saved for this game".to_string())?;
    std::process::Command::new("xdg-open")
        .arg(&path)
        .spawn()
        .map(drop)
        .map_err(|e| format!("Could not open the scoreboard picture: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::event::Status;
    use iced::keyboard::{Key, key::Named};

    #[test]
    fn the_keys_count_only_when_nothing_took_them() {
        let esc = Key::Named(Named::Escape);
        let enter = Key::Named(Named::Enter);
        assert_eq!(key_msg(&esc, Status::Ignored), Some(Msg::Escape));
        // The picker's search box takes Esc: that one cancels the picker.
        let cancel = Msg::Picker(crate::games_picker::Msg::Cancel);
        assert_eq!(key_msg(&esc, Status::Captured), Some(cancel));
        assert_eq!(key_msg(&enter, Status::Ignored), Some(Msg::Enter));
        assert_eq!(key_msg(&enter, Status::Captured), None);
        let tab = Key::Named(Named::Tab);
        assert_eq!(
            key_msg(&tab, Status::Ignored),
            None,
            "Tab is the status button's"
        );
        assert_eq!(key_msg(&tab, Status::Captured), None);
        let space = Key::Named(Named::Space);
        assert_eq!(key_msg(&space, Status::Ignored), Some(Msg::Space));
        assert_eq!(key_msg(&Key::Character("d".into()), Status::Ignored), None);
        // A focused text input takes Delete, so it never reaches the tab.
        let delete = Key::Named(Named::Delete);
        assert_eq!(key_msg(&delete, Status::Ignored), Some(Msg::DeleteKey));
        assert_eq!(key_msg(&delete, Status::Captured), None);
        let mouse = iced::Event::Mouse(iced::mouse::Event::CursorMoved {
            position: iced::Point::ORIGIN,
        });
        assert!(close_keys(mouse, Status::Ignored, iced::window::Id::unique()).is_none());
    }

    /// Esc cancels the edit first, then closes; Enter never closes over
    /// the form; the classic layout keeps its own keys.
    #[test]
    fn esc_cancels_the_edit_before_closing() {
        let dir = tempfile::tempdir().unwrap();
        let mut cli = crate::fixtures::test_cli(dir.path());
        cli.fixture = Some(crate::cli::FixtureKind::Games);
        let mut app = crate::app::TrackerApp::new(cli).0;
        app.nav_style = crate::nav::NavStyle::TopTabs;
        app.expanded = Some(crate::fixtures_games::NORMAL.into());
        app.editing = true;
        assert!(listens(&app));
        let _ = crate::games_table::update(&mut app, Msg::Enter);
        assert!(app.editing && app.expanded.is_some());
        let _ = crate::games_table::update(&mut app, Msg::Escape);
        assert!(!app.editing && app.expanded.is_some());
        let _ = crate::games_table::update(&mut app, Msg::Escape);
        assert_eq!(app.expanded, None);
        app.expanded = Some(crate::fixtures_games::NORMAL.into());
        let _ = crate::games_table::update(&mut app, Msg::Enter);
        assert_eq!(app.expanded, None);
        app.expanded = Some(crate::fixtures_games::NORMAL.into());
        app.nav_style = crate::nav::NavStyle::ClassicSidebar;
        assert!(!listens(&app));
    }

    #[test]
    fn a_missing_scoreboard_picture_says_so() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            open_scoreboard(dir.path(), "nope"),
            Err("No scoreboard picture saved for this game".into())
        );
    }

    /// STATS reads Edited for a stat fix only; a map, hero or result fix
    /// marks its own field (the picker's "no STATS chip").
    #[test]
    fn the_stats_chip_is_for_stat_fixes_only() {
        let all = crate::snapshot::games_from_snapshot(&crate::fixtures_games::snapshot());
        let mut g = all
            .into_iter()
            .find(|g| g.session_id == crate::fixtures_games::NORMAL)
            .unwrap();
        assert!(stats_edited(&g), "E was set by hand");
        for fields in [
            vec!["map_name"],
            vec!["hero", "role"],
            vec!["outcome"],
            vec![],
        ] {
            g.edited_fields = fields.iter().map(|f| f.to_string()).collect();
            g.edited = !fields.is_empty();
            assert!(!stats_edited(&g), "{fields:?}");
        }
        for stat in Stat::ALL {
            g.edited_fields = vec!["map_name".into(), stat.edit_name().into()];
            assert!(stats_edited(&g), "{stat:?}");
        }
    }

    #[test]
    fn every_fixture_state_draws_at_both_widths() {
        let dir = tempfile::tempdir().unwrap();
        let mut cli = crate::fixtures::test_cli(dir.path());
        cli.fixture = Some(crate::cli::FixtureKind::Games);
        let mut app = crate::app::TrackerApp::new(cli).0;
        assert!(
            app.sessions_with_kit
                .contains(crate::fixtures_games::NORMAL)
        );
        let games = app.games.clone();
        let find = |sid: &str| games.iter().find(|g| g.session_id == sid).unwrap();
        // The queue states the panel and the list row draw: a confident
        // queue chip on a long map name with an unsure map read, and an
        // unsure queue with its warning and no chip.
        let sure = find(crate::fixtures_games::QUEUE_SURE);
        assert!(detail::map_chips(sure).contains(&"6V6 OPEN QUEUE".to_string()));
        assert_eq!(detail::queue_warning(sure), None);
        let sure_items = games_rows::unsure_items(sure, false);
        assert!(sure_items.contains(&games_rows::UnsureItem::Map));
        let unsure_queue = find(crate::fixtures_games::QUEUE_UNSURE);
        assert_eq!(detail::queue_value(unsure_queue), None);
        assert!(detail::queue_warning(unsure_queue).is_some());
        for sid in [
            crate::fixtures_games::NORMAL,
            crate::fixtures_games::UNSURE,
            crate::fixtures_games::UNDECIDED,
            crate::fixtures_games::REJECTED_2,
            crate::fixtures_games::QUEUE_SURE,
            crate::fixtures_games::QUEUE_UNSURE,
            crate::fixtures_games::HELD,
        ] {
            let g = games.iter().find(|g| g.session_id == sid).unwrap();
            for narrow in [false, true] {
                for in_progress in [false, true] {
                    app.confirm_delete = None;
                    let _ = panel(&app, g, narrow, in_progress);
                    // The Delete game confirm strip in place of the actions.
                    app.confirm_delete = Some(sid.into());
                    let _ = panel(&app, g, narrow, in_progress);
                }
            }
        }
        // The top tabs table at each grid's window width. This builds the
        // view only: an unsure map's cell is a `responsive` whose name, sign
        // and chips are built at layout, which
        // `games_table::tests::the_unsure_map_sign_keeps_its_width_when_laid_out`
        // runs.
        app.confirm_delete = None;
        app.nav_style = crate::nav::NavStyle::TopTabs;
        for width in [780.0, 1100.0, 1280.0, 1440.0] {
            let _ = crate::games::view(&app, width, width);
        }
    }

    /// The held game draws its Held status box ("Needs a look") and, with
    /// a picker open on either field, `games_picker::view` in its place,
    /// at both widths, with and without a query and a pick.
    #[test]
    fn the_held_game_draws_with_an_open_picker() {
        use crate::games_picker::{Field, Picker};
        let dir = tempfile::tempdir().unwrap();
        let mut cli = crate::fixtures::test_cli(dir.path());
        cli.fixture = Some(crate::cli::FixtureKind::Games);
        let mut app = crate::app::TrackerApp::new(cli).0;
        app.nav_style = crate::nav::NavStyle::TopTabs;
        let sid = crate::fixtures_games::HELD;
        let g = app
            .games
            .iter()
            .find(|g| g.session_id == sid)
            .unwrap()
            .clone();
        assert_eq!(
            detail::upload(&g, false, true),
            Upload::Held("map and hero")
        );
        app.expanded = Some(sid.into());
        for (field, name) in [(Field::Map, "Ilios"), (Field::Hero, "Ana")] {
            for (query, picked) in [("", None), ("a", Some(name)), ("zzz", None)] {
                app.games_tab.picker = Some(Picker {
                    sid: sid.into(),
                    field,
                    query: query.into(),
                    picked: picked.map(str::to_string),
                    active: 0,
                    top: 0,
                });
                assert!(games_picker::open_picker(&app).is_some());
                for narrow in [false, true] {
                    let _ = panel(&app, &g, narrow, false);
                }
            }
        }
    }
}
