//! One check of the repo's copy rule over the 0.6 modules: no em dash and
//! no en dash anywhere in their source, so every string they draw (consts,
//! inline literals, the pieces `format!` joins) and every comment is
//! covered, with the README and the help text.

/// The modules the 0.6 top tabs and Settings page added or rewrote.
const SOURCES: &[(&str, &str)] = &[
    ("account_card.rs", include_str!("account_card.rs")),
    ("account_edit.rs", include_str!("account_edit.rs")),
    ("account_filter.rs", include_str!("account_filter.rs")),
    ("account_move.rs", include_str!("account_move.rs")),
    (
        "bans_picks_setting.rs",
        include_str!("bans_picks_setting.rs"),
    ),
    ("capture_reading.rs", include_str!("capture_reading.rs")),
    ("capture_shared.rs", include_str!("capture_shared.rs")),
    ("chrome.rs", include_str!("chrome.rs")),
    ("cli.rs", include_str!("cli.rs")),
    ("companion_gate.rs", include_str!("companion_gate.rs")),
    ("filter_chips.rs", include_str!("filter_chips.rs")),
    ("fixtures_games.rs", include_str!("fixtures_games.rs")),
    ("form_widgets.rs", include_str!("form_widgets.rs")),
    ("games_delete.rs", include_str!("games_delete.rs")),
    ("games_detail.rs", include_str!("games_detail.rs")),
    ("games_mouse.rs", include_str!("games_mouse.rs")),
    ("mouse_range.rs", include_str!("mouse_range.rs")),
    ("settings_mouse.rs", include_str!("settings_mouse.rs")),
    ("games_length.rs", include_str!("games_length.rs")),
    ("games_panel.rs", include_str!("games_panel.rs")),
    ("games_picker.rs", include_str!("games_picker.rs")),
    ("games_retry.rs", include_str!("games_retry.rs")),
    ("games_rows.rs", include_str!("games_rows.rs")),
    ("games_sessions.rs", include_str!("games_sessions.rs")),
    ("games_state.rs", include_str!("games_state.rs")),
    ("games_table.rs", include_str!("games_table.rs")),
    ("games_table_row.rs", include_str!("games_table_row.rs")),
    ("hero_pack_hint.rs", include_str!("hero_pack_hint.rs")),
    ("heroes_banned.rs", include_str!("heroes_banned.rs")),
    (
        "heroes_banned_view.rs",
        include_str!("heroes_banned_view.rs"),
    ),
    ("heroes_page.rs", include_str!("heroes_page.rs")),
    ("heroes_teammates.rs", include_str!("heroes_teammates.rs")),
    (
        "heroes_teammates_view.rs",
        include_str!("heroes_teammates_view.rs"),
    ),
    ("icons.rs", include_str!("icons.rs")),
    ("maps_tab.rs", include_str!("maps_tab.rs")),
    ("nav.rs", include_str!("nav.rs")),
    ("nav_fit.rs", include_str!("nav_fit.rs")),
    ("overlay_bans.rs", include_str!("overlay_bans.rs")),
    ("overlay_pages.rs", include_str!("overlay_pages.rs")),
    (
        "overlay_bans_tests.rs",
        include_str!("overlay_bans_tests.rs"),
    ),
    (
        "fixtures_companion.rs",
        include_str!("fixtures_companion.rs"),
    ),
    ("overlay_map_vote.rs", include_str!("overlay_map_vote.rs")),
    (
        "overlay_map_vote_tests.rs",
        include_str!("overlay_map_vote_tests.rs"),
    ),
    ("overlay_matchup.rs", include_str!("overlay_matchup.rs")),
    (
        "overlay_matchup_tests.rs",
        include_str!("overlay_matchup_tests.rs"),
    ),
    (
        "overlay_matchup_refresh.rs",
        include_str!("overlay_matchup_refresh.rs"),
    ),
    ("overview_chips.rs", include_str!("overview_chips.rs")),
    ("overview_heroes.rs", include_str!("overview_heroes.rs")),
    ("overview_main.rs", include_str!("overview_main.rs")),
    ("overview_mouse.rs", include_str!("overview_mouse.rs")),
    ("overview_page.rs", include_str!("overview_page.rs")),
    ("overview_side.rs", include_str!("overview_side.rs")),
    ("queued_changes.rs", include_str!("queued_changes.rs")),
    ("seasons.rs", include_str!("seasons.rs")),
    ("seasons_tab.rs", include_str!("seasons_tab.rs")),
    ("session_bits.rs", include_str!("session_bits.rs")),
    ("settings_account.rs", include_str!("settings_account.rs")),
    ("settings_cards.rs", include_str!("settings_cards.rs")),
    ("settings_env.rs", include_str!("settings_env.rs")),
    ("settings_fixed.rs", include_str!("settings_fixed.rs")),
    ("settings_keys.rs", include_str!("settings_keys.rs")),
    ("settings_model.rs", include_str!("settings_model.rs")),
    ("settings_open.rs", include_str!("settings_open.rs")),
    ("settings_page.rs", include_str!("settings_page.rs")),
    ("settings_rows.rs", include_str!("settings_rows.rs")),
    ("settings_save.rs", include_str!("settings_save.rs")),
    ("settings_update.rs", include_str!("settings_update.rs")),
    (
        "games/per_map.rs",
        include_str!("../../stat-tracker/src/games/per_map.rs"),
    ),
    (
        "games/tests_per_map.rs",
        include_str!("../../stat-tracker/src/games/tests_per_map.rs"),
    ),
    (
        "games/small_sample.rs",
        include_str!("../../stat-tracker/src/games/small_sample.rs"),
    ),
    ("stat_tiles.rs", include_str!("stat_tiles.rs")),
    ("tab_bits.rs", include_str!("tab_bits.rs")),
    ("tracker_status.rs", include_str!("tracker_status.rs")),
    ("update_check.rs", include_str!("update_check.rs")),
    ("what_leaves.rs", include_str!("what_leaves.rs")),
    ("winrate_bar.rs", include_str!("winrate_bar.rs")),
    ("README.md", include_str!("../README.md")),
    (
        "assets/draw_icons.py",
        include_str!("../assets/draw_icons.py"),
    ),
];

#[test]
fn the_0_6_modules_have_no_em_or_en_dashes() {
    for (name, source) in SOURCES {
        for (i, line) in source.lines().enumerate() {
            assert!(
                !line.contains('\u{2014}') && !line.contains('\u{2013}'),
                "{name}:{}: {line}",
                i + 1
            );
        }
    }
}
