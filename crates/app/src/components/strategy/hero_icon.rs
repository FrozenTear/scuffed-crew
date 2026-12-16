//! Roster icon for the hero picker and team panel.
//!
//! The file is `/assets/heroes/{id}/icon.webp`, where `id` is the pack stem
//! (`hudson` for Hudson). TODO(pack): no hero art ships in the app yet, so a
//! missing file shows one letter (the hero's initial) instead of a broken
//! image. The canvas chip is a separate fallback and uses two or three
//! characters, not this one letter.

use dioxus::prelude::*;

use super::hero_catalog::{hero_letter, icon_path};

/// What the icon slot draws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum IconFace {
    Image(String),
    Initial(String),
}

/// `failed_src` is the browser's error on that file. The initial shows only
/// when it equals this hero's path, so a later image can still load.
pub(super) fn icon_face(failed_src: Option<&str>, id: &str, name: &str) -> IconFace {
    let src = icon_path(id);
    if failed_src == Some(src.as_str()) {
        IconFace::Initial(hero_letter(name))
    } else {
        IconFace::Image(src)
    }
}

/// One letter in the circle. Font size follows the icon class: 24px slot,
/// 36px picker, 40px detail. `flex-shrink: 0` keeps the circle from going
/// oval in the `.assigned-hero` row.
pub(super) const HERO_ICON_INITIAL_CSS: &str = r#"
    .hero-icon-initial {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        flex-shrink: 0;
        font-weight: 700;
        line-height: 1;
    }
    .slot-hero-icon.hero-icon-initial { font-size: 0.65rem; }
    .hero-icon.hero-icon-initial { font-size: 0.9rem; }
    .hero-detail-icon.hero-icon-initial { font-size: 1rem; }
"#;

const HERO_ICON_INITIAL_STYLE_ID: &str = "scuffed-css-components-strategy-hero-icon-initial";

// Test-only seed for the src that already failed. Production starts empty.
#[cfg(test)]
thread_local! {
    static START_FAILED_SRC: std::cell::Cell<Option<String>> = const { std::cell::Cell::new(None) };
}

fn starting_failed_src() -> Option<String> {
    #[cfg(test)]
    {
        START_FAILED_SRC.with(|cell| cell.take())
    }
    #[cfg(not(test))]
    {
        None
    }
}

/// `class` is the existing icon class (`hero-icon`, `slot-hero-icon`,
/// `hero-detail-icon`) so the slot keeps its size when the file is missing.
#[component]
pub(super) fn RosterIcon(id: String, name: String, class: &'static str) -> Element {
    // The src that failed. Remembering the path, not a bool, lets the next
    // hero request its own file on this same instance.
    let mut failed_src: Signal<Option<String>> = use_signal(starting_failed_src);
    let face = icon_face(failed_src().as_deref(), &id, &name);
    let rendered = match face {
        IconFace::Image(src) => {
            let failed = src.clone();
            rsx! {
                img {
                    class: "{class}",
                    src: "{src}",
                    alt: "",
                    onerror: move |_| failed_src.set(Some(failed.clone())),
                }
            }
        }
        IconFace::Initial(label) => rsx! {
            span {
                class: "{class} hero-icon-initial",
                aria_hidden: "true",
                "{label}"
            }
        },
    };
    rsx! {
        crate::styles::StyleOnce { id: HERO_ICON_INITIAL_STYLE_ID, css: HERO_ICON_INITIAL_CSS }
        {rendered}
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[derive(Clone, Copy)]
    struct IconProbe {
        id: Signal<String>,
    }

    thread_local! {
        static ICON_PROBE: Cell<Option<IconProbe>> = const { Cell::new(None) };
    }

    fn clear_failed_seed() {
        START_FAILED_SRC.with(|cell| cell.set(None));
    }

    #[test]
    fn a_failed_src_hides_only_that_file() {
        let hudson = icon_path("hudson");
        let ana = icon_path("ana");
        assert_eq!(
            icon_face(None, "hudson", "Hudson"),
            IconFace::Image(hudson.clone())
        );
        assert_eq!(
            icon_face(Some(&hudson), "hudson", "Hudson"),
            IconFace::Initial("H".into())
        );
        assert_eq!(
            icon_face(Some(&hudson), "hudson", ""),
            IconFace::Initial("?".into())
        );
        assert_eq!(
            icon_face(Some(&hudson), "ana", "Ana"),
            IconFace::Image(ana.clone()),
            "a failed Hudson file must not hide Ana"
        );
        assert_eq!(
            icon_face(Some(&ana), "hudson", "Hudson"),
            IconFace::Image(hudson.clone())
        );
        assert_eq!(
            icon_face(Some(&hudson), "dva", "D.Va"),
            IconFace::Image(icon_path("dva"))
        );
        assert_eq!(hero_letter("D.Va"), "D");
    }

    #[test]
    fn hudson_icon_markup_requests_the_file_until_it_fails() {
        clear_failed_seed();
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
        assert!(
            html.contains("alt=\"\""),
            "the name next to the icon is the accessible name: {html}"
        );
        assert!(
            !html.contains("hero-icon-initial"),
            "the initial shows only after this file fails: {html}"
        );
    }

    #[test]
    fn a_failed_file_renders_one_letter_with_no_accessible_name() {
        START_FAILED_SRC.with(|cell| cell.set(Some(icon_path("hudson"))));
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
            html.contains("class=\"hero-icon hero-icon-initial\""),
            "{html}"
        );
        assert!(html.contains("aria-hidden=\"true\""), "{html}");
        assert!(html.contains(">H<"), "{html}");
        assert!(!html.contains("role=\"img\""), "{html}");
        assert!(!html.contains("aria-label"), "{html}");
        assert!(!html.contains("<img"), "{html}");
    }

    fn switch_probe() -> Element {
        let id = use_signal(|| "hudson".to_string());
        ICON_PROBE.with(|slot| slot.set(Some(IconProbe { id })));
        rsx! {
            RosterIcon {
                id: id(),
                name: "Hudson".to_string(),
                class: "hero-detail-icon",
            }
        }
    }

    #[test]
    fn a_failed_src_does_not_block_the_next_hero() {
        START_FAILED_SRC.with(|cell| cell.set(Some(icon_path("hudson"))));
        ICON_PROBE.with(|slot| slot.set(None));
        let mut dom = VirtualDom::new(switch_probe);
        dom.rebuild_in_place();
        let first = dioxus_ssr::render(&dom);
        assert!(first.contains("hero-icon-initial"), "{first}");
        assert!(first.contains(">H<"), "{first}");

        let mut probe = ICON_PROBE.with(|slot| slot.get().expect("probe mounted"));
        dom.in_runtime(|| probe.id.set("ana".to_string()));
        dom.render_immediate_to_vec();
        let second = dioxus_ssr::render(&dom);
        assert!(
            second.contains("src=\"/assets/heroes/ana/icon.webp\""),
            "{second}"
        );
        assert!(
            !second.contains("hero-icon-initial"),
            "the next hero still requests its file: {second}"
        );
    }

    /// SSR does not emit `onerror` or the `StyleOnce` mount, so this reads
    /// the component source. Deleting either line fails the test.
    #[test]
    fn the_component_records_a_failed_src_and_mounts_the_initial_css() {
        let prod = include_str!("hero_icon.rs")
            .split("#[cfg(test)]\nmod tests")
            .next()
            .expect("component source");
        assert!(
            prod.contains("onerror: move |_| failed_src.set(Some(failed.clone()))"),
            "the image must record the src that failed"
        );
        assert!(
            prod.contains(
                "crate::styles::StyleOnce { id: HERO_ICON_INITIAL_STYLE_ID, css: HERO_ICON_INITIAL_CSS }"
            ),
            "the initial rules must be mounted with the icon"
        );
    }

    #[test]
    fn initial_css_sets_flex_shrink_and_a_size_per_icon_class() {
        assert!(HERO_ICON_INITIAL_CSS.contains("flex-shrink: 0"));
        assert!(
            HERO_ICON_INITIAL_CSS
                .contains(".slot-hero-icon.hero-icon-initial { font-size: 0.65rem; }")
        );
        assert!(
            HERO_ICON_INITIAL_CSS.contains(".hero-icon.hero-icon-initial { font-size: 0.9rem; }")
        );
        assert!(
            HERO_ICON_INITIAL_CSS
                .contains(".hero-detail-icon.hero-icon-initial { font-size: 1rem; }")
        );
    }
}
