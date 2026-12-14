//! The Overview's copy of the 0.6 filter chips (spec p1 and p2). The
//! chips: Season, queues, one role, Crew, Hero and Map. A chip that
//! filters reads as an accent outline with its value and "×" to clear it
//! ("Season 5 ×"). One that does not is a dropdown ("Hero ▾"). Behind
//! "Filters (n)" only the chips that filter show; opening it shows the
//! dropdowns too.
//!
//! The Games PR owns the shared filter_chips.rs, which has moved on from
//! this copy:
//! - Its roles are multi-select (`roles_to_add`, `Message::ToggleRole`);
//!   here one role is picked through the page (`single_role`,
//!   `Msg::PickRole`).
//! - It offers an "Any result" dropdown; here a result only shows as a
//!   set chip, cleared with "×".
//! - It shows and counts Needs a look on every page; here only on Games,
//!   so the Overview never counts a filter it does not apply.
//!
//! The Overview can switch to filter_chips.rs once that module shows
//! Needs a look on Games only; the role and result changes then come
//! with it.
//!
//! "All queues" is drawn disabled: a game has a stored queue only when the
//! queue title reader (off by default) recognized its title, so there is
//! no queue filter yet. "Crew: anyone" is drawn disabled until the tracker
//! stores a crew for each game.

use iced::widget::{Row, button, container, pick_list, row, text};
use iced::{Alignment, Background, Border, Element, Padding, Theme};

use crate::app::{Message, TrackerApp};
use crate::model::{Role, RoleFilter, SeasonSel};
use crate::theme::{
    self, ACCENT, BORDER, BORDER_STRONG, FONT_SEMIBOLD, SIZE_META, SURFACE, TEXT, TEXT_2, TEXT_3,
};

/// A season the Season dropdown offers.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SeasonPick {
    id: String,
    name: String,
}

impl std::fmt::Display for SeasonPick {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name)
    }
}

/// A hero or map the dropdowns offer.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Pick {
    value: String,
    label: String,
}

impl std::fmt::Display for Pick {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

/// The role a single-role filter holds, if it holds exactly one.
pub fn single_role(roles: RoleFilter) -> Option<Role> {
    let on: Vec<Role> = [Role::Tank, Role::Damage, Role::Support]
        .into_iter()
        .filter(|r| roles.is_on(*r))
        .collect();
    match on.as_slice() {
        [one] => Some(*one),
        _ => None,
    }
}

/// "Needs a look" filters Games only: elsewhere it is neither shown nor
/// counted, though it stays on for when Games opens again.
fn needs_look_here(app: &TrackerApp) -> bool {
    app.needs_look_filter && app.screen == crate::model::Screen::Games
}

/// Chips a page leaves out because it does not apply that filter, so a
/// chip never shows (or counts in "Filters (n)") without doing anything.
/// The default hides none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Hidden {
    pub season: bool,
    pub hero: bool,
    pub map: bool,
    /// The result chip a Games filter leaves on ("Win ×").
    pub result: bool,
}

/// Filters that are on, less the chips `hide` leaves out: each is a "×"
/// chip.
pub fn active_count_except(app: &TrackerApp, hide: Hidden) -> usize {
    usize::from(needs_look_here(app))
        + usize::from(
            !hide.season
                && matches!(app.season, SeasonSel::Season(_))
                && crate::seasons::show_season_picker(&app.seasons.seasons),
        )
        + usize::from(!app.roles.unrestricted())
        + usize::from(!hide.hero && app.filter_hero.is_some())
        + usize::from(!hide.map && app.filter_map.is_some())
        + usize::from(!hide.result && app.filter_outcome.is_some())
}

/// The chip row, without the chips `hide` leaves out. `heroes` and `maps`
/// are the values the current season and role leave, so a dropdown never
/// offers a choice with no games. With `open` false only the chips that
/// filter show. The row also holds "Needs a look ×" while the top bar's
/// filter is on.
pub fn bar_except<'a>(
    app: &'a TrackerApp,
    heroes: &[String],
    maps: &[String],
    open: bool,
    hide: Hidden,
) -> Element<'a, Message> {
    let mut chips = Row::new().spacing(8).align_y(Alignment::Center);
    if needs_look_here(app) {
        chips = chips.push(set_chip(
            "Needs a look".to_string(),
            Message::Nav(crate::nav::Msg::ClearNeedsLook),
        ));
    }
    let season_set = matches!(app.season, SeasonSel::Season(_));
    if !hide.season
        && crate::seasons::show_season_picker(&app.seasons.seasons)
        && (open || season_set)
    {
        chips = chips.push(season_chip(app));
    }
    if open {
        chips = chips.push(disabled_chip("All queues"));
    }
    if open || !app.roles.unrestricted() {
        chips = chips.push(role_chip(app.roles));
    }
    if open {
        chips = chips.push(disabled_chip("Crew: anyone"));
    }
    if !hide.hero && (open || app.filter_hero.is_some()) {
        chips = chips.push(value_chip(
            "Hero",
            app.filter_hero.as_deref(),
            heroes,
            crate::model::display_hero_name,
            Message::FilterHero,
        ));
    }
    if !hide.map && (open || app.filter_map.is_some()) {
        chips = chips.push(value_chip(
            "Map",
            app.filter_map.as_deref(),
            maps,
            |m: &str| m.to_string(),
            Message::FilterMap,
        ));
    }
    if let Some(outcome) = app.filter_outcome.filter(|_| !hide.result) {
        chips = chips.push(set_chip(
            outcome.label().to_string(),
            Message::FilterOutcome(None),
        ));
    }
    chips.wrap().into()
}

/// A filter not offered yet (no data, or too little to filter on): greyed,
/// does nothing.
/// Its "▾" is iced's icon arrow: the page font has no "▾".
fn disabled_chip(label: &'static str) -> Element<'static, Message> {
    container(
        row![
            text(label)
                .size(SIZE_META)
                .font(FONT_SEMIBOLD)
                .color(TEXT_3),
            crate::overview_page::glyph('▾')
                .size(SIZE_META)
                .color(TEXT_3),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([5, 12]))
    .style(|_: &Theme| container::Style {
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: theme::RADIUS_CHIP.into(),
        },
        ..container::Style::default()
    })
    .into()
}

fn season_chip(app: &TrackerApp) -> Element<'_, Message> {
    if let SeasonSel::Season(id) = &app.season {
        let name = app
            .seasons
            .seasons
            .iter()
            .find(|s| &s.id == id)
            .map_or_else(|| "Season".to_string(), |s| s.name.clone());
        return set_chip(name, Message::SelectSeason(SeasonSel::AllTime));
    }
    let options: Vec<SeasonPick> = app
        .seasons
        .seasons
        .iter()
        .map(|s| SeasonPick {
            id: s.id.clone(),
            name: if s.is_current {
                format!("{} · current", s.name)
            } else {
                s.name.clone()
            },
        })
        .collect();
    dropdown_chip(options, "All time", |s: SeasonPick| {
        Message::SelectSeason(SeasonSel::Season(s.id))
    })
}

fn role_chip(roles: RoleFilter) -> Element<'static, Message> {
    match single_role(roles) {
        Some(role) => set_chip(
            role.label().to_string(),
            Message::OverviewPage(crate::overview_page::Msg::PickRole(None)),
        ),
        None if !roles.unrestricted() => set_chip(
            "Some roles".to_string(),
            Message::OverviewPage(crate::overview_page::Msg::PickRole(None)),
        ),
        None => dropdown_chip(
            vec![
                RolePick(Role::Tank),
                RolePick(Role::Damage),
                RolePick(Role::Support),
            ],
            "All roles",
            |r: RolePick| Message::OverviewPage(crate::overview_page::Msg::PickRole(Some(r.0))),
        ),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RolePick(Role);

impl std::fmt::Display for RolePick {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0.label())
    }
}

fn value_chip(
    name: &'static str,
    current: Option<&str>,
    values: &[String],
    label: fn(&str) -> String,
    msg: fn(Option<String>) -> Message,
) -> Element<'static, Message> {
    if let Some(v) = current {
        return set_chip(label(v), msg(None));
    }
    let options: Vec<Pick> = values
        .iter()
        .map(|v| Pick {
            value: v.clone(),
            label: label(v),
        })
        .collect();
    dropdown_chip(options, name, move |p: Pick| msg(Some(p.value)))
}

/// A filter that is on: its value and "×", pressing clears it.
fn set_chip(label: String, clear: Message) -> Element<'static, Message> {
    button(
        row![
            text(label).size(SIZE_META).font(FONT_SEMIBOLD).color(TEXT),
            text("×").size(SIZE_META).font(FONT_SEMIBOLD).color(TEXT_2),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([5, 12]))
    .style(|_: &Theme, status| button::Style {
        background: Some(Background::Color(iced::Color {
            a: if matches!(status, button::Status::Hovered) {
                0.28
            } else {
                0.16
            },
            ..ACCENT
        })),
        text_color: TEXT,
        border: Border {
            color: ACCENT,
            width: 1.0,
            radius: theme::RADIUS_CHIP.into(),
        },
        ..button::Style::default()
    })
    .on_press(clear)
    .into()
}

/// A filter that is off: a chip-shaped dropdown with `placeholder`.
fn dropdown_chip<T>(
    options: Vec<T>,
    placeholder: &'static str,
    on_pick: impl Fn(T) -> Message + 'static,
) -> Element<'static, Message>
where
    T: ToString + PartialEq + Clone + 'static,
{
    pick_list(options, None::<T>, on_pick)
        .placeholder(placeholder)
        .text_size(SIZE_META)
        .font(FONT_SEMIBOLD)
        .padding(Padding::from([5, 12]))
        .style(|_: &Theme, status| iced::widget::pick_list::Style {
            text_color: TEXT,
            placeholder_color: TEXT_2,
            handle_color: TEXT_2,
            background: Background::Color(SURFACE),
            border: Border {
                color: match status {
                    iced::widget::pick_list::Status::Active => BORDER_STRONG,
                    _ => ACCENT,
                },
                width: 1.0,
                radius: theme::RADIUS_CHIP.into(),
            },
        })
        .menu_style(|_: &Theme| iced::overlay::menu::Style {
            background: Background::Color(SURFACE),
            border: Border {
                color: BORDER,
                width: 1.0,
                radius: 8.0.into(),
            },
            text_color: TEXT,
            selected_text_color: TEXT,
            selected_background: Background::Color(iced::Color { a: 0.25, ..ACCENT }),
            shadow: iced::Shadow::default(),
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_a_look_is_shown_and_counted_on_games_only() {
        let (_dir, mut app) = crate::fixtures::test_app();
        app.needs_look_filter = true;
        for screen in [crate::model::Screen::Overview, crate::model::Screen::Heroes] {
            app.screen = screen;
            assert_eq!(
                active_count_except(&app, Hidden::default()),
                0,
                "{screen:?}"
            );
            assert!(!needs_look_here(&app));
        }
        app.screen = crate::model::Screen::Games;
        assert_eq!(active_count_except(&app, Hidden::default()), 1);
    }

    #[test]
    fn one_role_on_is_a_single_role() {
        let none = RoleFilter::default();
        assert_eq!(single_role(none), None);
        let tank = none.toggle(Role::Tank);
        assert_eq!(single_role(tank), Some(Role::Tank));
        assert_eq!(single_role(tank.toggle(Role::Support)), None);
    }
}
