//! The focus gate's log lines name the focused window (`window=`): its app
//! id or `WM_CLASS`. In a report that would say which other programs the
//! member used, so only Overwatch's own ids leave the PC.

use std::borrow::Cow;

use crate::mouse::OVERWATCH_WINDOW_IDS;

/// What stands for another program's window id.
pub const PH_WINDOW: &str = "[other-window]";

const KEY: &str = " window=";
/// The field after `window=` on every focus gate line.
const NEXT: &str = " pregame=";

/// `line` with the value of its `window=` field hidden, unless every id is
/// Overwatch's own or the value is `none` or `unknown`. An id can hold any
/// text, so the value runs to the last `pregame=` of the line, or to the
/// line's end.
pub fn hide_other_window(line: &str) -> Cow<'_, str> {
    let Some(at) = line.find(KEY) else {
        return Cow::Borrowed(line);
    };
    let start = at + KEY.len();
    let end = line[start..].rfind(NEXT).map_or(line.len(), |i| start + i);
    let value = line[start..end].trim_end();
    let ours = |id: &str| {
        OVERWATCH_WINDOW_IDS
            .iter()
            .any(|known| id.eq_ignore_ascii_case(known))
    };
    if matches!(value, "none" | "unknown") || value.split(',').all(ours) {
        return Cow::Borrowed(line);
    }
    Cow::Owned(format!("{}{PH_WINDOW}{}", &line[..start], &line[end..]))
}
