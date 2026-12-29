//! Mouse device discovery filter.
//!
//! Accept only relative mice: REL_X + REL_Y + BTN_LEFT, no alphabetic or
//! editing keys, and no touchpad or multitouch capabilities.

use evdev::{AbsoluteAxisCode, KeyCode, PropType, RelativeAxisCode};

/// Capability snapshot used by the filter. Tests fill this without hardware.
#[derive(Debug, Clone, Default)]
pub struct DeviceCaps {
    pub path: String,
    pub name: String,
    pub physical_path: Option<String>,
    pub rel_x: bool,
    pub rel_y: bool,
    pub btn_left: bool,
    pub keys: Vec<u16>,
    pub abs_mt_position_x: bool,
    pub btn_tool_finger: bool,
    pub buttonpad: bool,
    pub direct: bool,
}

const KEY_ENTER: u16 = 28;
const KEY_TAB: u16 = 15;

/// Linux letter keycodes are not contiguous: Q-P 16-25, A-L 30-38, Z-M 44-50.
fn is_keyboard_key(code: u16) -> bool {
    (16..=25).contains(&code)
        || (30..=38).contains(&code)
        || (44..=50).contains(&code)
        || code == KEY_ENTER
        || code == KEY_TAB
}

/// Indices of one node per `physical_path()`. Nodes with no path stay.
/// The first node of a shared path wins, so a sorted open list is stable.
pub fn one_per_physical_path<'a>(paths: impl IntoIterator<Item = Option<&'a str>>) -> Vec<usize> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (i, path) in paths.into_iter().enumerate() {
        match path.filter(|p| !p.is_empty()) {
            Some(p) => {
                if seen.insert(p.to_string()) {
                    out.push(i);
                }
            }
            None => out.push(i),
        }
    }
    out
}

/// True when this device is a mouse we may open for passive delta reads.
pub fn is_mouse_device(caps: &DeviceCaps, selector: Option<&str>) -> bool {
    if !caps.rel_x || !caps.rel_y || !caps.btn_left {
        return false;
    }
    if caps.keys.iter().copied().any(is_keyboard_key) {
        return false;
    }
    if caps.abs_mt_position_x || caps.btn_tool_finger || caps.buttonpad || caps.direct {
        return false;
    }
    match selector {
        None | Some("") => true,
        Some(sel) => {
            caps.path == sel
                || caps.name == sel
                || caps.physical_path.as_deref() == Some(sel)
                || caps.path.ends_with(sel)
        }
    }
}

/// Read capabilities from an opened raw device.
pub fn caps_from_device(path: &str, device: &evdev::raw_stream::RawDevice) -> DeviceCaps {
    let keys = device
        .supported_keys()
        .map(|set| set.iter().map(|k| k.0).collect())
        .unwrap_or_default();
    let rel = device.supported_relative_axes();
    let abs = device.supported_absolute_axes();
    let props = device.properties();
    DeviceCaps {
        path: path.to_string(),
        name: device.name().unwrap_or("").to_string(),
        physical_path: device.physical_path().map(str::to_string),
        rel_x: rel.is_some_and(|a| a.contains(RelativeAxisCode::REL_X)),
        rel_y: rel.is_some_and(|a| a.contains(RelativeAxisCode::REL_Y)),
        btn_left: device
            .supported_keys()
            .is_some_and(|k| k.contains(KeyCode::BTN_LEFT)),
        keys,
        abs_mt_position_x: abs.is_some_and(|a| a.contains(AbsoluteAxisCode::ABS_MT_POSITION_X)),
        btn_tool_finger: device
            .supported_keys()
            .is_some_and(|k| k.contains(KeyCode::BTN_TOOL_FINGER)),
        buttonpad: props.contains(PropType::BUTTONPAD),
        direct: props.contains(PropType::DIRECT),
    }
}

/// Keyboard-like caps for tests.
#[cfg(test)]
pub fn keyboard_caps() -> DeviceCaps {
    DeviceCaps {
        path: "/dev/input/event0".into(),
        name: "AT keyboard".into(),
        physical_path: None,
        rel_x: false,
        rel_y: false,
        btn_left: false,
        keys: vec![16, 30, 44, KEY_ENTER, KEY_TAB],
        abs_mt_position_x: false,
        btn_tool_finger: false,
        buttonpad: false,
        direct: false,
    }
}

/// Touchpad-like caps for tests.
#[cfg(test)]
pub fn touchpad_caps() -> DeviceCaps {
    DeviceCaps {
        path: "/dev/input/event1".into(),
        name: "Touchpad".into(),
        physical_path: None,
        rel_x: true,
        rel_y: true,
        btn_left: true,
        keys: vec![0x110],
        abs_mt_position_x: true,
        btn_tool_finger: true,
        buttonpad: true,
        direct: false,
    }
}

/// Plain mouse caps for tests.
#[cfg(test)]
pub fn mouse_caps() -> DeviceCaps {
    DeviceCaps {
        path: "/dev/input/event2".into(),
        name: "USB Mouse".into(),
        physical_path: Some("usb-mouse".into()),
        rel_x: true,
        rel_y: true,
        btn_left: true,
        keys: vec![0x110, 0x111, 0x112],
        abs_mt_position_x: false,
        btn_tool_finger: false,
        buttonpad: false,
        direct: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_node_receivers_keep_one_node_per_physical_path() {
        let keep = one_per_physical_path([
            Some("usb-receiver"),
            Some("usb-receiver"),
            Some("usb-other"),
            None,
            Some(""),
        ]);
        assert_eq!(keep, vec![0, 2, 3, 4]);
    }
}
