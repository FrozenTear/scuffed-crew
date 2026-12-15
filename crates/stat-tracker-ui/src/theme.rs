//! Rev 2 tokens (colours, radii and pads), plus later 0.6 sizes. The
//! rev 2 writeup is `docs/notes/stat-tracker-gui-redesign-2026-09-02.md`
//! on the unmerged branch `docs/tracker-gui-redesign` (PR #55). The 0.6
//! spec (variant A, top tabs) is not in this tree either. This file
//! holds the colours, radii and the pads below. Other 0.6 sizes live
//! elsewhere too, including `settings_bar.rs` (the bar pad and
//! `ONE_LINE_MIN`), `nav_fit.rs`, `nav.rs`, `layout.rs`,
//! `settings_page.rs`, `settings_model.rs`, `settings_rows.rs`,
//! `status_pill.rs`, `overview_page.rs` and `widgets.rs`.
//!
//! Urbanist is the labelled *tracker product face* (OFL; bundled TTFs).
//! `RADIUS_CARD` 16 is a product exception. `PAD_INNER` 12 replaces the
//! writeup's inner padding 16. Page pad is 24/32.

use iced::border::Radius;
use iced::font::{Family, Stretch, Style, Weight};
use iced::gradient::Linear;
use iced::widget::{button, container, toggler};
use iced::{Background, Border, Color, Degrees, Font, Shadow, Theme, Vector, theme};

use crate::model::{Outcome, Role};

pub const FONT_BYTES_MEDIUM: &[u8] = include_bytes!("../fonts/Urbanist-Medium.ttf");
pub const FONT_BYTES_SEMIBOLD: &[u8] = include_bytes!("../fonts/Urbanist-SemiBold.ttf");
pub const FONT_BYTES_BOLD: &[u8] = include_bytes!("../fonts/Urbanist-Bold.ttf");
pub const FONT_BYTES_EXTRABOLD: &[u8] = include_bytes!("../fonts/Urbanist-ExtraBold.ttf");

const fn urbanist(weight: Weight) -> Font {
    Font {
        family: Family::Name("Urbanist"),
        weight,
        stretch: Stretch::Normal,
        style: Style::Normal,
    }
}

pub const FONT_MEDIUM: Font = urbanist(Weight::Medium);
pub const FONT_SEMIBOLD: Font = urbanist(Weight::Semibold);
pub const FONT_BOLD: Font = urbanist(Weight::Bold);
pub const FONT_EXTRABOLD: Font = urbanist(Weight::ExtraBold);

pub const BG: Color = Color::from_rgb(
    0x12 as f32 / 255.0,
    0x12 as f32 / 255.0,
    0x18 as f32 / 255.0,
);
pub const SURFACE: Color = Color::from_rgb(
    0x1c as f32 / 255.0,
    0x1c as f32 / 255.0,
    0x25 as f32 / 255.0,
);
/// Inner tiles and tracks on a surface (spec `--surface2`).
pub const SURFACE_2: Color = Color::from_rgb(
    0x23 as f32 / 255.0,
    0x23 as f32 / 255.0,
    0x2e as f32 / 255.0,
);
pub const BORDER: Color = Color::from_rgb(
    0x2a as f32 / 255.0,
    0x2a as f32 / 255.0,
    0x36 as f32 / 255.0,
);
/// Resting edge of a text field. The site's `--border-strong` (`#72727f`),
/// 3.57:1 on [`SURFACE`]. [`BORDER`] is 1.19:1 there, under 3:1 for a control.
pub const BORDER_STRONG: Color = Color::from_rgb(
    0x72 as f32 / 255.0,
    0x72 as f32 / 255.0,
    0x7f as f32 / 255.0,
);
pub const TEXT: Color = Color::from_rgb(
    0xf2 as f32 / 255.0,
    0xf2 as f32 / 255.0,
    0xf7 as f32 / 255.0,
);
pub const TEXT_2: Color = Color::from_rgb(
    0xc9 as f32 / 255.0,
    0xc9 as f32 / 255.0,
    0xd6 as f32 / 255.0,
);
pub const TEXT_3: Color = Color::from_rgb(
    0x8d as f32 / 255.0,
    0x8d as f32 / 255.0,
    0xa0 as f32 / 255.0,
);
pub const ACCENT: Color = Color::from_rgb(
    0x8f as f32 / 255.0,
    0x73 as f32 / 255.0,
    0xff as f32 / 255.0,
);
/// Ink for text on an [`ACCENT`] fill, and on the role fills that share that
/// selected treatment. [`TEXT`] on [`ACCENT`] is 3.10:1; this is [`BG`],
/// 5.39:1, which clears 4.5:1 for 14 px semibold.
pub const ON_ACCENT: Color = BG;
pub const OK: Color = Color::from_rgb(
    0x46 as f32 / 255.0,
    0xd8 as f32 / 255.0,
    0xa4 as f32 / 255.0,
);
pub const DANGER: Color = Color::from_rgb(
    0xff as f32 / 255.0,
    0x5c as f32 / 255.0,
    0x7a as f32 / 255.0,
);
pub const WARN: Color = Color::from_rgb(
    0xf5 as f32 / 255.0,
    0xb8 as f32 / 255.0,
    0x4a as f32 / 255.0,
);
/// Spec `--accent-soft`: the accent at 16%.
pub const ACCENT_SOFT: Color = Color { a: 0.16, ..ACCENT };
/// The amber outline on undecided and need-a-look items (never a fill).
pub const WARN_LINE: Color = Color { a: 0.45, ..WARN };

/// Mint at 50% or above, red below (Best and Worst lists).
pub fn pct_color(pct: u32) -> Color {
    if pct >= 50 { OK } else { DANGER }
}

pub const ROLE_TANK: Color = Color::from_rgb(
    0x5b as f32 / 255.0,
    0x8d as f32 / 255.0,
    0xef as f32 / 255.0,
);
pub const ROLE_DAMAGE: Color = Color::from_rgb(
    0xff as f32 / 255.0,
    0x7a as f32 / 255.0,
    0x59 as f32 / 255.0,
);
pub const ROLE_SUPPORT: Color = OK;

/// Card radius 16, the rev 2 product exception (Nirify 16-20 range).
pub const RADIUS_CARD: f32 = 16.0;
/// Inner blocks / stat boxes.
pub const RADIUS_INNER: f32 = 12.0;
pub const RADIUS_CHIP: f32 = 999.0;
/// Card / inner-block padding (task: inner pad 12).
pub const PAD_INNER: f32 = 12.0;
pub const PAGE_PAD_Y: f32 = 24.0;
pub const PAGE_PAD_X: f32 = 32.0;
/// 0.6 side gutter below [`WIDE_GUTTER_MIN`] ([`page_gutter`]).
pub const PAGE_PAD_X_NARROW: f32 = 24.0;
/// Window width from which the 0.6 gutter is [`PAGE_PAD_X`].
pub const WIDE_GUTTER_MIN: f32 = 1440.0;
pub const GRID_GAP: f32 = 12.0;
/// Outcome stripe, 4 px, not a Fill-height child (that collapses in Row).
pub const STRIPE: f32 = 4.0;
pub const HEIGHT_FEATURED: f32 = 216.0;
pub const HEIGHT_COMPACT: f32 = 180.0;
/// Open game on the Games tab: label, two stat rows, and the not-final note.
pub const HEIGHT_IN_PROGRESS: f32 = 292.0;
pub const HEIGHT_HERO: f32 = 160.0;
/// Maps screen compact card, name, featured WR, games · W-L, win bar.
pub const HEIGHT_MAP: f32 = 148.0;
/// Fixed sidebar; the content pane flexes (rev 3, no left-pinned 1400 cap).
pub const SIDEBAR_WIDTH: f32 = 168.0;

pub const SIZE_LABEL: f32 = 11.0;
pub const SIZE_META: f32 = 13.0;
pub const SIZE_BODY: f32 = 14.0;
pub const SIZE_TITLE: f32 = 20.0;
pub const SIZE_FEATURED: f32 = 28.0;

/// Side gutter of the 0.6 top bar and the page under it at window `width`
/// (spec: 24 px at 1024, 32 px at 1600). Both use it, so the brand and the
/// page line up. The classic sidebar layout keeps [`PAGE_PAD_X`].
pub fn page_gutter(width: f32) -> f32 {
    if width.is_finite() && width >= WIDE_GUTTER_MIN {
        PAGE_PAD_X
    } else {
        PAGE_PAD_X_NARROW
    }
}

pub fn iced_theme() -> Theme {
    Theme::custom(
        "scuffed-tracker",
        theme::Palette {
            background: BG,
            text: TEXT,
            primary: ACCENT,
            success: OK,
            warning: WARN,
            danger: DANGER,
        },
    )
}

pub fn role_color(role: Role) -> Color {
    match role {
        Role::Tank => ROLE_TANK,
        Role::Damage => ROLE_DAMAGE,
        Role::Support => ROLE_SUPPORT,
        Role::Unknown => TEXT_3,
    }
}

pub fn outcome_color(outcome: Outcome) -> Color {
    match outcome {
        Outcome::Win => OK,
        Outcome::Loss => DANGER,
        Outcome::Draw | Outcome::Unknown => TEXT_3,
    }
}

/// Role tint at alpha 0x55 over the card, fading to surface at 160°.
pub fn role_card_background(role: Role) -> Background {
    let mut tint = role_color(role);
    tint.a = 0x55 as f32 / 255.0;
    let linear = Linear::new(Degrees(160.0))
        .add_stop(0.0, tint)
        .add_stop(1.0, SURFACE);
    Background::Gradient(linear.into())
}

pub fn card_radius() -> Radius {
    RADIUS_CARD.into()
}

pub fn inner_radius() -> Radius {
    RADIUS_INNER.into()
}

pub fn page_background(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG)),
        text_color: Some(TEXT),
        ..container::Style::default()
    }
}

pub fn surface_panel(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SURFACE)),
        text_color: Some(TEXT),
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: card_radius(),
        },
        ..container::Style::default()
    }
}

/// Translucent companion pane. Design §3: shadows only on this surface.
/// Compositor blur (`org_kde_kwin_blur`) is a follow-up, not v1.
pub fn companion_panel(_theme: &Theme) -> container::Style {
    let mut fill = SURFACE;
    fill.a = 0.88;
    container::Style {
        background: Some(Background::Color(fill)),
        text_color: Some(TEXT),
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: card_radius(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.35),
            offset: Vector::new(0.0, 8.0),
            blur_radius: 24.0,
        },
        ..container::Style::default()
    }
}

pub fn selected_surface_panel(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SURFACE)),
        text_color: Some(TEXT),
        border: Border {
            color: ACCENT,
            width: 2.0,
            radius: card_radius(),
        },
        ..container::Style::default()
    }
}

pub fn role_card(role: Role) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(role_card_background(role)),
        text_color: Some(TEXT),
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: card_radius(),
        },
        ..container::Style::default()
    }
}

pub fn stripe(outcome: Outcome) -> impl Fn(&Theme) -> container::Style {
    stripe_color(outcome_color(outcome))
}

pub fn stripe_color(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(color)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 0.0.into(),
        },
        ..container::Style::default()
    }
}

pub fn stat_box(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG)),
        text_color: Some(TEXT),
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: inner_radius(),
        },
        ..container::Style::default()
    }
}

/// Ink on a [`chip`] fill: dark on the accent chip. The quiet arm is
/// [`TEXT`], the update banner's body text, not the [`TEXT_2`] that
/// `chip(false)` sets as its `text_color`, so a label that takes this ink
/// paints full body text on a chip that cannot be pressed.
pub fn chip_ink(on: bool) -> Color {
    if on { ON_ACCENT } else { TEXT }
}

pub fn chip(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, _status| {
        if selected {
            button::Style {
                background: Some(Background::Color(ACCENT)),
                text_color: ON_ACCENT,
                border: Border {
                    color: ACCENT,
                    width: 1.0,
                    radius: RADIUS_CHIP.into(),
                },
                shadow: Shadow::default(),
                snap: false,
            }
        } else {
            button::Style {
                background: Some(Background::Color(SURFACE)),
                text_color: TEXT_2,
                border: Border {
                    color: BORDER,
                    width: 1.0,
                    radius: RADIUS_CHIP.into(),
                },
                shadow: Shadow::default(),
                snap: false,
            }
        }
    }
}

/// Header filter segment inside a season or role tray.
///
/// Selected treatment is the same shape for every group: a filled pill,
/// semibold [`ON_ACCENT`] text. `accent` is the brand accent for season and
/// the role colour for role. Unselected segments are flat text in the tray,
/// not a second bordered pill.
pub fn filter_segment(
    accent: Color,
    selected: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
        if selected {
            button::Style {
                background: Some(Background::Color(accent)),
                text_color: ON_ACCENT,
                border: Border {
                    color: accent,
                    width: 0.0,
                    radius: RADIUS_CHIP.into(),
                },
                shadow: Shadow::default(),
                snap: false,
            }
        } else {
            button::Style {
                background: hot.then_some(Background::Color(BORDER)),
                text_color: if hot { TEXT } else { TEXT_2 },
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: RADIUS_CHIP.into(),
                },
                shadow: Shadow::default(),
                snap: false,
            }
        }
    }
}

/// Companion show/hide switch. Track + knob, not a filter pill.
pub fn companion_toggle(_theme: &Theme, status: toggler::Status) -> toggler::Style {
    let (on, hot) = match status {
        toggler::Status::Active { is_toggled } => (is_toggled, false),
        toggler::Status::Hovered { is_toggled } => (is_toggled, true),
        toggler::Status::Disabled { is_toggled } => (is_toggled, false),
    };
    let track = if on { ACCENT } else { SURFACE };
    let track_border = if on {
        ACCENT
    } else if hot {
        TEXT_3
    } else {
        BORDER
    };
    let knob = if on || hot { TEXT } else { TEXT_2 };
    toggler::Style {
        background: Background::Color(track),
        background_border_width: 1.0,
        background_border_color: track_border,
        foreground: Background::Color(knob),
        foreground_border_width: 0.0,
        foreground_border_color: Color::TRANSPARENT,
        text_color: Some(if on { TEXT } else { TEXT_2 }),
        border_radius: None,
        padding_ratio: 0.16,
    }
}

pub fn nav_btn(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, _status| {
        if selected {
            button::Style {
                background: Some(Background::Color(ACCENT)),
                text_color: ON_ACCENT,
                border: Border {
                    color: ACCENT,
                    width: 1.0,
                    radius: inner_radius(),
                },
                shadow: Shadow::default(),
                snap: false,
            }
        } else {
            button::Style {
                background: Some(Background::Color(SURFACE)),
                text_color: TEXT_2,
                border: Border {
                    color: BORDER,
                    width: 1.0,
                    radius: inner_radius(),
                },
                shadow: Shadow::default(),
                snap: false,
            }
        }
    }
}

pub fn ghost_btn() -> impl Fn(&Theme, button::Status) -> button::Style {
    |_theme, _status| button::Style {
        background: Some(Background::Color(SURFACE)),
        text_color: TEXT,
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: RADIUS_CHIP.into(),
        },
        shadow: Shadow::default(),
        snap: false,
    }
}

/// Background tint for a quiet button (a tab, a link, a fold row) while
/// it is hovered or pressed, so it reacts like the other controls. `None`
/// at rest.
pub fn hover_tint(status: button::Status) -> Option<Background> {
    let alpha = match status {
        button::Status::Hovered => 0.05,
        button::Status::Pressed => 0.09,
        button::Status::Active | button::Status::Disabled => return None,
    };
    Some(Background::Color(Color { a: alpha, ..TEXT }))
}

/// No chrome at rest, [`hover_tint`] on hover and press. `radius` rounds
/// the tint.
pub fn quiet_btn(radius: f32) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| button::Style {
        background: hover_tint(status),
        text_color: TEXT,
        border: Border {
            radius: radius.into(),
            ..Border::default()
        },
        shadow: Shadow::default(),
        snap: false,
    }
}

/// Ink on a [`danger_btn`]. Armed text sits on the danger fill, so it
/// uses [`ON_ACCENT`] (about 6:1). A quiet danger button keeps [`DANGER`]
/// on the surface.
pub fn danger_ink(armed: bool) -> Color {
    if armed { ON_ACCENT } else { DANGER }
}

pub fn danger_btn(armed: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, _status| button::Style {
        background: Some(Background::Color(if armed { DANGER } else { SURFACE })),
        text_color: danger_ink(armed),
        border: Border {
            color: DANGER,
            width: 1.0,
            radius: RADIUS_CHIP.into(),
        },
        shadow: Shadow::default(),
        snap: false,
    }
}

/// The edge of a dropdown (a pick list): [`BORDER_STRONG`] at rest, so the
/// field shows on the surface, and [`ACCENT`] while hovered or open.
pub fn pick_list_edge(status: iced::widget::pick_list::Status) -> Color {
    match status {
        iced::widget::pick_list::Status::Active => BORDER_STRONG,
        _ => ACCENT,
    }
}

pub fn text_input_style(
    _theme: &Theme,
    status: iced::widget::text_input::Status,
) -> iced::widget::text_input::Style {
    use iced::widget::text_input::Status;
    // Focus is 2 px. A 1 px accent edge on the strong resting edge is
    // 1.37:1, so hue alone does not show the focus. The border is drawn
    // inside the field, so the extra pixel does not move the text.
    // A disabled field keeps the quiet [`BORDER`], or a locked, demo or
    // sending field would look ready to type.
    let (color, width) = match status {
        Status::Focused { .. } => (ACCENT, 2.0),
        Status::Disabled => (BORDER, 1.0),
        Status::Active | Status::Hovered => (BORDER_STRONG, 1.0),
    };
    iced::widget::text_input::Style {
        background: Background::Color(BG),
        border: Border {
            color,
            width,
            radius: inner_radius(),
        },
        icon: TEXT_3,
        placeholder: TEXT_3,
        value: TEXT,
        // Selected text sits on this wash over the field, not on solid accent.
        selection: Color { a: 0.4, ..ACCENT },
    }
}

/// WCAG contrast of two opaque colours. Test-only so the UI checks share
/// one formula ([`crate::bans_picks_setting`] uses it too).
#[cfg(test)]
pub(crate) fn contrast(a: Color, b: Color) -> f32 {
    fn lin(c: f32) -> f32 {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }
    fn lum(c: Color) -> f32 {
        0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
    }
    let (hi, lo) = {
        let (la, lb) = (lum(a), lum(b));
        if la > lb { (la, lb) } else { (lb, la) }
    };
    (hi + 0.05) / (lo + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::{button, toggler};

    fn segment(accent: Color, selected: bool, status: button::Status) -> button::Style {
        filter_segment(accent, selected)(&iced_theme(), status)
    }

    #[test]
    fn header_filters_share_one_selected_treatment() {
        let season = segment(ACCENT, true, button::Status::Active);
        let role = segment(ROLE_TANK, true, button::Status::Active);
        assert_eq!(season.text_color, ON_ACCENT);
        assert_eq!(role.text_color, ON_ACCENT);
        assert_eq!(season.border.radius, role.border.radius);
        assert_eq!(season.border.width, role.border.width);
        assert_eq!(season.background, Some(Background::Color(ACCENT)));
        assert_eq!(role.background, Some(Background::Color(ROLE_TANK)));
        assert_eq!(
            segment(ROLE_DAMAGE, true, button::Status::Active).background,
            Some(Background::Color(ROLE_DAMAGE))
        );
        assert_eq!(
            segment(ROLE_SUPPORT, true, button::Status::Active).background,
            Some(Background::Color(ROLE_SUPPORT))
        );

        let off = segment(ACCENT, false, button::Status::Active);
        assert!(off.background.is_none());
        assert_eq!(off.text_color, TEXT_2);
        assert_ne!(off.background, season.background);
    }

    #[test]
    fn bar_and_page_share_one_gutter() {
        assert_eq!(page_gutter(1000.0), 24.0);
        assert_eq!(page_gutter(1280.0), 24.0);
        assert_eq!(page_gutter(WIDE_GUTTER_MIN - 1.0), 24.0);
        assert_eq!(page_gutter(WIDE_GUTTER_MIN), PAGE_PAD_X);
        assert_eq!(page_gutter(1600.0), 32.0);
        assert_eq!(page_gutter(f32::NAN), PAGE_PAD_X_NARROW);
    }

    #[test]
    fn quiet_buttons_react_to_hover_and_press() {
        let style = |status| quiet_btn(6.0)(&iced_theme(), status);
        assert!(style(button::Status::Active).background.is_none());
        assert!(style(button::Status::Disabled).background.is_none());
        let alpha = |status| match style(status).background {
            Some(Background::Color(c)) => c.a,
            _ => 0.0,
        };
        assert!(alpha(button::Status::Hovered) > 0.0);
        assert!(alpha(button::Status::Pressed) > alpha(button::Status::Hovered));
    }

    #[test]
    fn companion_toggle_is_a_switch_not_a_filled_chip() {
        let on = companion_toggle(&iced_theme(), toggler::Status::Active { is_toggled: true });
        let off = companion_toggle(&iced_theme(), toggler::Status::Active { is_toggled: false });
        assert_eq!(on.background, Background::Color(ACCENT));
        assert_eq!(on.foreground, Background::Color(TEXT));
        assert_eq!(off.background, Background::Color(SURFACE));
        assert_eq!(off.background_border_color, BORDER);
        assert_ne!(off.background, on.background);
        assert_eq!(on.text_color, Some(TEXT));
        assert_eq!(off.text_color, Some(TEXT_2));
        assert!(on.border_radius.is_none(), "switch track stays round");
    }

    fn near(ratio: f32, expected: f32) {
        assert!(
            (ratio - expected).abs() < 0.02,
            "{ratio:.3}:1, expected {expected:.2}:1"
        );
    }

    #[test]
    fn on_accent_clears_body_text_on_accent_and_role_fills() {
        // The pairs the 0.7 review measured, checked here rather than copied.
        near(contrast(TEXT, ACCENT), 3.10);
        assert!(contrast(TEXT, ACCENT) < 4.5);
        assert_eq!(ON_ACCENT, BG);
        near(contrast(ON_ACCENT, ACCENT), 5.39);
        assert!(contrast(ON_ACCENT, ACCENT) >= 4.5);
        for fill in [ACCENT, ROLE_TANK, ROLE_DAMAGE, ROLE_SUPPORT] {
            let ratio = contrast(ON_ACCENT, fill);
            assert!(ratio >= 4.5, "{ratio:.3}:1 on {fill:?}");
        }

        let active = button::Status::Active;
        assert_eq!(chip(true)(&iced_theme(), active).text_color, ON_ACCENT);
        assert_eq!(chip(false)(&iced_theme(), active).text_color, TEXT_2);
        assert_eq!(nav_btn(true)(&iced_theme(), active).text_color, ON_ACCENT);
        assert_eq!(nav_btn(false)(&iced_theme(), active).text_color, TEXT_2);
        assert_eq!(
            filter_segment(ACCENT, true)(&iced_theme(), active).text_color,
            ON_ACCENT
        );
        let primary = crate::settings_page::primary_btn(true)(&iced_theme(), active);
        assert_eq!(primary.text_color, ON_ACCENT);
        assert!(contrast(primary.text_color, ACCENT) >= 4.5);
        let disabled = crate::settings_page::primary_btn(false)(&iced_theme(), active);
        assert_eq!(disabled.text_color, Color { a: 0.45, ..TEXT });
        assert_eq!(crate::settings_page::primary_ink(true), ON_ACCENT);
        assert_eq!(
            crate::settings_page::primary_ink(false),
            Color { a: 0.45, ..TEXT }
        );
        assert_eq!(chip_ink(true), ON_ACCENT);
        assert_eq!(chip_ink(false), TEXT);
        let armed = danger_btn(true)(&iced_theme(), active);
        assert_eq!(armed.text_color, ON_ACCENT);
        assert_eq!(danger_ink(true), ON_ACCENT);
        let danger_ratio = contrast(armed.text_color, DANGER);
        assert!(
            danger_ratio >= 4.5,
            "armed danger ink is {danger_ratio:.3}:1"
        );
        assert_eq!(danger_btn(false)(&iced_theme(), active).text_color, DANGER);
        let hover = crate::settings_page::primary_btn(true)(&iced_theme(), button::Status::Hovered);
        let Some(Background::Color(fill)) = hover.background else {
            panic!("primary hover has a fill");
        };
        let over_surface = composite(fill, SURFACE);
        let hover_ratio = contrast(ON_ACCENT, over_surface);
        assert!(
            hover_ratio >= 4.5,
            "ON_ACCENT on a hovered primary is {hover_ratio:.3}:1"
        );
    }

    fn composite(fg: Color, bg: Color) -> Color {
        let mix = |f: f32, b: f32| f * fg.a + b * (1.0 - fg.a);
        Color {
            r: mix(fg.r, bg.r),
            g: mix(fg.g, bg.g),
            b: mix(fg.b, bg.b),
            a: 1.0,
        }
    }

    #[test]
    fn text_fields_show_a_focus_edge_and_a_strong_resting_edge() {
        use iced::widget::text_input::Status;

        near(contrast(BORDER, SURFACE), 1.19);
        assert!(contrast(BORDER, SURFACE) < 3.0);
        near(contrast(BORDER_STRONG, SURFACE), 3.57);
        assert!(contrast(BORDER_STRONG, SURFACE) >= 3.0);
        assert!(contrast(BORDER_STRONG, BG) >= 3.0);
        near(contrast(ACCENT, BG), 5.39);
        assert!(contrast(ACCENT, BG) >= 3.0);

        let theme = iced_theme();
        let edge = |status| text_input_style(&theme, status).border;
        let resting = edge(Status::Active);
        assert_eq!(resting.color, BORDER_STRONG);
        assert!((resting.width - 1.0).abs() < f32::EPSILON);
        assert_eq!(edge(Status::Hovered).color, BORDER_STRONG);
        assert!((edge(Status::Hovered).width - 1.0).abs() < f32::EPSILON);
        assert_eq!(edge(Status::Disabled).color, BORDER);
        assert!((edge(Status::Disabled).width - 1.0).abs() < f32::EPSILON);
        let focused = edge(Status::Focused { is_hovered: false });
        assert_eq!(focused.color, ACCENT);
        assert!((focused.width - 2.0).abs() < f32::EPSILON);
        assert_eq!(edge(Status::Focused { is_hovered: true }).color, ACCENT);
        let selection = text_input_style(&theme, Status::Active).selection;
        assert!((selection.a - 0.4).abs() < f32::EPSILON);
        let wash = composite(selection, BG);
        assert!(
            contrast(TEXT, wash) >= 4.5,
            "selected text on the field is {:.3}:1",
            contrast(TEXT, wash)
        );
    }

    /// The filter chip, Overview chip and Settings row dropdowns all take
    /// their edge from [`pick_list_edge`] (#1145 nit 5).
    #[test]
    fn dropdowns_rest_on_the_strong_edge_and_show_accent_when_live() {
        use iced::widget::pick_list::Status;

        assert_eq!(pick_list_edge(Status::Active), BORDER_STRONG);
        assert_eq!(pick_list_edge(Status::Hovered), ACCENT);
        assert_eq!(pick_list_edge(Status::Opened { is_hovered: false }), ACCENT);
        assert_eq!(pick_list_edge(Status::Opened { is_hovered: true }), ACCENT);
    }
}
