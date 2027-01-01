//! One Games table row: stripe, result, map, hero, stats, rank, time, marks.

use iced::widget::{column, container, image, mouse_area, responsive, row, space, text};
use iced::{Alignment, Border, Color, Element, Fill, Length, Padding, Theme};

use super::games_table::{
    CHEVRON, Msg, cell_len, games_msg, hero_cell, map_cell, marks_cell, result_cell,
};
use crate::app::Message;
use crate::games_rows::{self, Col, TabState, UnsureItem, Width};
use crate::icons::{self, Icon};
use crate::model::{Game, Outcome};
use crate::theme::{self, ACCENT, FONT_BOLD, SIZE_LABEL, SIZE_META, TEXT, TEXT_2, TEXT_3, WARN};

/// One game row; the open one has an accent outline and a down chevron.
#[allow(clippy::too_many_arguments)]
pub(crate) fn game_row(
    g: &Game,
    cols: &[(Col, Width)],
    state: TabState,
    in_progress: bool,
    rank_waiting: bool,
    open: bool,
    focused: bool,
    account_label: Option<String>,
) -> Element<'static, Message> {
    let h = state.row_height();
    let undecided = g.outcome == Outcome::Unknown && !in_progress;
    let main = if undecided { TEXT_3 } else { TEXT };
    let items = games_rows::unsure_items(g, in_progress);
    let account_for_map = account_label.clone();
    let unsure = |item| items.contains(&item);
    let mut r = row![].spacing(12).height(h).align_y(Alignment::Center);
    for &(c, w) in cols {
        let cell: Element<'static, Message> = match c {
            Col::Stripe => container(space())
                .width(4)
                .height(h - 16.0)
                .style(theme::stripe_color(if in_progress {
                    ACCENT
                } else {
                    theme::outcome_color(g.outcome)
                }))
                .into(),
            Col::Result => result_cell(g, in_progress, unsure(UnsureItem::Result)),
            Col::Map => {
                let account_for_map = account_for_map.clone();
                let (name, known) = crate::games_picker::map_label(g);
                let doubt = unsure(UnsureItem::Map);
                let color = match (doubt, known) {
                    (true, _) => WARN,
                    (false, false) => TEXT_2,
                    _ => main,
                };
                let font = if known {
                    FONT_BOLD
                } else {
                    iced::Font::DEFAULT
                };
                // The sign right after the name and before the chips. The
                // Map column is a share, so the cell reads its width: with
                // the sign it caps the name, which wraps inside the cap, and
                // keeps the sign's full width (map_name_max_width), and a
                // chip that does not fit is shortened with "…" and the cell
                // gets a tooltip with the full names (games_map_fit).
                let parts = crate::games_detail::map_cell_parts(g, doubt);
                if parts.len() > 1 {
                    let mode = games_rows::mode_chip(&g.map_name);
                    responsive(move |size| {
                        let fit = crate::games_map_fit::fit(
                            size.width,
                            size.height,
                            &name,
                            font,
                            &parts,
                            mode,
                        );
                        let shown = fit.name.as_deref().unwrap_or(&name);
                        let m = map_cell(shown, color, font, &fit.parts, fit.name_max);
                        let m = with_account_label(m, account_for_map.clone());
                        let m = container(m).center_y(Fill);
                        match fit.tip {
                            Some(tip) => crate::games_bans_view::with_tip(m, tip),
                            None => m.into(),
                        }
                    })
                    .width(Fill)
                    .height(Length::Fixed(h))
                    .into()
                } else {
                    with_account_label(
                        map_cell(&name, color, font, &parts, None),
                        account_label.clone(),
                    )
                }
            }
            Col::Hero => hero_cell(g, unsure(UnsureItem::Hero)),
            Col::Eda => text(games_rows::eda(g))
                .size(SIZE_META)
                .color(if games_rows::eda_unsure(g) {
                    WARN
                } else {
                    TEXT_2
                })
                .into(),
            Col::Length => match crate::games_detail::game_length(g).length_cell() {
                Some(len) => text(len).size(SIZE_META).color(TEXT_2).into(),
                None => text("-").size(SIZE_META).color(TEXT_3).into(),
            },
            Col::Rank => crate::games_rank::cell(g, rank_waiting),
            // Not recorded by the tracker (the Sort note says so).
            Col::Crew => text("-").size(SIZE_META).color(TEXT_3).into(),
            Col::Time => {
                let (date, hm) = games_rows::time_cell_in(g, state.grouping, &chrono::Local);
                let hm = text(hm).size(SIZE_META).color(TEXT_2);
                match date {
                    Some(d) => column![text(d).size(SIZE_LABEL).color(TEXT_3), hm].into(),
                    None => hm.into(),
                }
            }
            Col::Unsure => marks_cell(g, in_progress),
        };
        r = r.push(container(cell).width(cell_len(w)).clip(true));
    }
    r = r.push(
        image(icons::handle(if open {
            Icon::FoldOpen
        } else {
            Icon::FoldClosed
        }))
        .width(CHEVRON)
        .height(CHEVRON),
    );
    let outline = if open || focused {
        ACCENT
    } else {
        Color::TRANSPARENT
    };
    // The focus ring after a delete is 2px, the open row's outline 1px.
    let width = if focused { 2.0 } else { 1.0 };
    mouse_area(
        container(r)
            .padding(Padding {
                right: 16.0,
                ..Padding::ZERO
            })
            .style(move |_: &Theme| container::Style {
                border: Border {
                    color: outline,
                    width,
                    radius: 0.0.into(),
                },
                ..container::Style::default()
            }),
    )
    .on_press(games_msg(Msg::Toggle(g.row_key().into_owned())))
    .into()
}

/// Account name sits on the same line as the map so a 32 px compact row
/// does not clip it.
fn with_account_label(
    cell: Element<'static, Message>,
    account_label: Option<String>,
) -> Element<'static, Message> {
    match account_label {
        Some(label) => row![cell, text(label).size(SIZE_META).color(TEXT_2),]
            .spacing(8)
            .align_y(Alignment::Center)
            .into(),
        None => cell,
    }
}
