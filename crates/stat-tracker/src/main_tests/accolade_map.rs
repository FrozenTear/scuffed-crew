//! Accolade-map adoption helper for the daemon tests.

use super::*;

/// One confirmed result-word tick that read `Ilios` off the accolade screen, on a session whose map
/// is `fallback` (a text fallback) or not known.
pub(crate) async fn adopt_accolade_map_over(
    store: &storage::LocalStore,
    dir: &std::path::Path,
    session_id: &str,
    use_new_reader: bool,
    fallback: Option<&str>,
) -> ActiveGame {
    let now = Instant::now();
    let mut g = game(detect::MatchOutcome::Unknown, None, now);
    g.session_id = session_id.into();
    g.session_created = true;
    g.map = fallback.map(str::to_string);
    g.map_source = fallback.map(|_| boundary::MapSource::TextFallback);
    let mut st = session(Some(g), now);
    let decision = {
        let g = st.active_game.as_ref().unwrap();
        let tick = ResolvedWordTick {
            signal: Some(detect::MatchOutcome::Victory),
            signal_confirmed: true,
            accolade_map: Some("Ilios".into()),
            source: None,
        };
        boundary::decide_poll(&poll_input_from_game(
            g,
            tick.signal,
            tick.signal_confirmed,
            tick.accolade_map.as_deref(),
            None,
            false,
            now,
        ))
    };
    apply_poll_decision(
        &mut st,
        store,
        dir,
        decision,
        now,
        use_new_reader,
        Some(detect::match_end::OutcomeSource::ResultWord),
    )
    .await;
    st.active_game.expect("the accolade stays on this session")
}
