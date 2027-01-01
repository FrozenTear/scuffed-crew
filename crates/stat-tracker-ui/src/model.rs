//! GUI screens and edit forms. The game rows, roles and outcomes live in
//! `stat_tracker::games::model` (shared with the tracker) and are re-exported
//! here, so `crate::model::Game` keeps working.

pub use stat_tracker::games::model::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Screen {
    #[default]
    Overview,
    Games,
    Heroes,
    Maps,
    Seasons,
    Settings,
}

impl Screen {
    pub fn label(self) -> &'static str {
        match self {
            Screen::Overview => "Overview",
            Screen::Games => "Games",
            Screen::Heroes => "Heroes",
            Screen::Maps => "Maps",
            Screen::Seasons => "Seasons",
            Screen::Settings => "Settings",
        }
    }

    pub const fn all() -> [Screen; 6] {
        [
            Screen::Overview,
            Screen::Games,
            Screen::Heroes,
            Screen::Maps,
            Screen::Seasons,
            Screen::Settings,
        ]
    }
}

/// Editable text state for `EditMatch`. One `String` per field (parsed on save).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EditForm {
    pub session_id: String,
    pub hero: String,
    pub role: String,
    pub map_name: String,
    pub elims: String,
    pub deaths: String,
    pub assists: String,
    pub damage: String,
    pub healing: String,
    pub mitigation: String,
    /// The game as it was when the form opened. A field that still holds
    /// its value was not touched, whatever a Tab read since.
    pub opened: Option<Box<Game>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditField {
    Hero,
    Role,
    Map,
    Elims,
    Deaths,
    Assists,
    Damage,
    Healing,
    Mitigation,
}

impl EditForm {
    pub fn from_game(g: &Game) -> Self {
        Self {
            session_id: g.session_id.clone(),
            hero: g.hero.clone(),
            role: g.role.label().to_string(),
            map_name: g.map_name.clone(),
            elims: g.elims.to_string(),
            deaths: g.deaths.to_string(),
            assists: g.assists.to_string(),
            damage: g.damage.to_string(),
            healing: g.healing.to_string(),
            mitigation: g.mitigation.to_string(),
            opened: Some(Box::new(g.clone())),
        }
    }

    pub fn set(&mut self, field: EditField, value: String) {
        match field {
            EditField::Hero => self.hero = value,
            EditField::Role => self.role = value,
            EditField::Map => self.map_name = value,
            EditField::Elims => self.elims = value,
            EditField::Deaths => self.deaths = value,
            EditField::Assists => self.assists = value,
            EditField::Damage => self.damage = value,
            EditField::Healing => self.healing = value,
            EditField::Mitigation => self.mitigation = value,
        }
    }

    /// Only fields the member changed since the form opened, and that
    /// differ from the game's current effective values.
    /// With `confirm`, also any stat the reader was unsure of ("Check
    /// first") that the form shows at its current value: saving it confirms
    /// the read and clears the mark. [`crate::commands::save_edit`] asks for
    /// that only when the save would otherwise send nothing.
    pub fn diff(&self, g: &Game, confirm: bool) -> stat_tracker::storage::MatchEdit {
        let was = self.opened.as_deref().unwrap_or(g);
        let mut e = stat_tracker::storage::MatchEdit::default();
        let txt = |cur: &str, was: &str, disp: &str| {
            let t = cur.trim();
            (!t.is_empty() && t != was && t != disp).then(|| t.to_string())
        };
        e.hero = txt(&self.hero, &was.hero, &g.hero);
        e.role = txt(&self.role, was.role.label(), g.role.label());
        e.map_name = txt(&self.map_name, &was.map_name, &g.map_name);
        let num = |cur: &str, was: u32, disp: u32, field: &str| {
            cur.trim().parse::<u32>().ok().filter(|v| {
                if *v == disp {
                    confirm && g.unsure_now(field)
                } else {
                    *v != was
                }
            })
        };
        e.elims = num(&self.elims, was.elims, g.elims, "elims");
        e.deaths = num(&self.deaths, was.deaths, g.deaths, "deaths");
        e.assists = num(&self.assists, was.assists, g.assists, "assists");
        e.damage = num(&self.damage, was.damage, g.damage, "damage");
        e.healing = num(&self.healing, was.healing, g.healing, "healing");
        e.mitigation = num(&self.mitigation, was.mitigation, g.mitigation, "mitigation");
        e
    }

    /// A stat field holds text that is not a number ("12,345"). [`Self::diff`]
    /// leaves it out, as it does a blank one, so the save must not read it
    /// as "nothing changed" and confirm the Check first stats.
    pub fn has_unparsed_stat(&self) -> bool {
        [
            &self.elims,
            &self.deaths,
            &self.assists,
            &self.damage,
            &self.healing,
            &self.mitigation,
        ]
        .iter()
        .any(|s| {
            let t = s.trim();
            !t.is_empty() && t.parse::<u32>().is_err()
        })
    }
}

/// `None` = all time. `Some(id)` = that season.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SeasonSel {
    #[default]
    AllTime,
    Season(String),
}

impl SeasonSel {
    pub fn as_id(&self) -> Option<&str> {
        match self {
            SeasonSel::AllTime => None,
            SeasonSel::Season(id) => Some(id.as_str()),
        }
    }
}
