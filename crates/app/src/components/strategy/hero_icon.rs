//! Roster icon for the hero picker and team panel.
//!
//! The file is `/assets/heroes/{id}/icon.webp`, where `id` is the pack stem
//! (`hudson` for Hudson). TODO: Hudson's official portrait is not confirmed,
//! so no image file is added. A failed load shows the hero's initial instead
//! of a broken image. The canvas does the same for `/assets/heroes/{id}.png`.

use dioxus::prelude::*;

use super::hero_catalog::icon_path;

/// What the icon slot draws. `load_failed` is the browser's error on the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum IconFace {
    Image(String),
    Initial(String),
}

/// First letter or digit of `name`, or "?" when there is none.
pub(super) fn icon_fallback_label(name: &str) -> String {
    name.chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".to_string())
}

pub(super) fn icon_face(load_failed: bool, id: &str, name: &str) -> IconFace {
    if load_failed {
        IconFace::Initial(icon_fallback_label(name))
    } else {
        IconFace::Image(icon_path(id))
    }
}

/// `class` is the existing icon class (`hero-icon`, `slot-hero-icon`,
/// `hero-detail-icon`) so the slot keeps its size when the file is missing.
#[component]
pub(super) fn RosterIcon(id: String, name: String, class: &'static str) -> Element {
    let mut failed = use_signal(|| false);
    let face = icon_face(failed(), &id, &name);
    rsx! {
        match face {
            IconFace::Image(src) => rsx! {
                img {
                    class: "{class}",
                    src: "{src}",
                    alt: "{name}",
                    onerror: move |_| failed.set(true),
                }
            },
            IconFace::Initial(label) => rsx! {
                span {
                    class: "{class}",
                    role: "img",
                    aria_label: "{name}",
                    style: "display: inline-flex; align-items: center; justify-content: center; font-weight: 700; font-size: 0.65rem; line-height: 1;",
                    "{label}"
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_hudson_icon_falls_back_to_an_initial() {
        assert_eq!(icon_path("hudson"), "/assets/heroes/hudson/icon.webp");
        assert_eq!(
            icon_face(false, "hudson", "Hudson"),
            IconFace::Image("/assets/heroes/hudson/icon.webp".into())
        );
        assert_eq!(
            icon_face(true, "hudson", "Hudson"),
            IconFace::Initial("H".into())
        );
        assert_eq!(icon_face(true, "hudson", ""), IconFace::Initial("?".into()));
    }

    #[test]
    fn hudson_icon_markup_requests_the_file_until_it_fails() {
        fn view() -> Element {
            rsx! {
                RosterIcon {
                    id: "hudson".to_string(),
                    name: "Hudson".to_string(),
                    class: "hero-icon",
                }
            }
        }
        let mut dom = VirtualDom::new(view);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(
            html.contains("src=\"/assets/heroes/hudson/icon.webp\""),
            "{html}"
        );
        assert!(html.contains("alt=\"Hudson\""), "{html}");
        assert!(
            !html.contains("role=\"img\""),
            "the initial shows only after the file fails: {html}"
        );
    }
}
