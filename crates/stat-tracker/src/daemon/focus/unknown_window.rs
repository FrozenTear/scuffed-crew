//! Tab presses ignored while the game runs but its window was never seen in
//! front. Then the window the Tabs went to is probably the game, under an
//! id the tracker does not know (Battle.net through Lutris, for example).

/// Ignored Tabs on one window before the app names it. An Alt+Tab on the
/// way into the game is a Tab too.
const TABS: u32 = 3;

/// Window ids kept at once.
const WINDOWS: usize = 16;

/// Longest id shown. A real app id or class is far shorter.
const ID_MAX: usize = 100;

/// The ignored Tabs of this game, per window id.
#[derive(Debug, Default)]
pub(super) struct IgnoredTabs {
    /// The game's window was in front since the game started: its id is
    /// known, and other windows are just other windows.
    seen_game: bool,
    shown: bool,
    counts: Vec<(String, u32)>,
}

impl IgnoredTabs {
    /// Count one ignored Tab on the window with this label
    /// ([`super::window_of`]). The id to show: the one most Tabs went to,
    /// so a few Tabs in a browser do not replace the game.
    pub(super) fn ignored(&mut self, label: &str) -> Option<String> {
        // The class or app id is last from every source. The one before it
        // can be a name many windows share (`wine64-preloader`).
        let id = label.split(',').rfind(|id| !id.trim().is_empty())?;
        if self.seen_game || id == "none" || id == "unknown" || id.len() > ID_MAX {
            return None;
        }
        if let Some((_, tabs)) = self.counts.iter_mut().find(|(known, _)| known == id) {
            *tabs = tabs.saturating_add(1);
        } else if self.counts.len() < WINDOWS {
            self.counts.push((id.to_string(), 1));
        }
        let (id, tabs) = self.counts.iter().max_by_key(|(_, tabs)| *tabs)?;
        if *tabs < TABS {
            return None;
        }
        self.shown = true;
        Some(id.clone())
    }

    /// Forget the counts: the game started, or its window was seen in front
    /// (`seen_game`). True when a window was shown and no longer should be.
    pub(super) fn restart(&mut self, seen_game: bool) -> bool {
        self.counts.clear();
        self.seen_game = seen_game;
        std::mem::take(&mut self.shown)
    }
}
