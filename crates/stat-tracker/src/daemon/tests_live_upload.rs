//! `live_upload` decides whether the daemon gets an upload client
//! ([`super::upload_client`]).

use crate::{main_tests::*, *};

fn client() -> Option<sync::SyncClient> {
    open_sync_client(Some(&config::SyncConfig {
        server_url: "https://crew.example".into(),
        token: "secret".into(),
    }))
}

#[test]
fn live_upload_on_keeps_the_client() {
    assert!(client().is_some(), "the test URL must make a client");
    assert!(upload_client(client(), true).is_some());
}

#[test]
fn live_upload_off_drops_the_client_so_nothing_uploads() {
    assert!(upload_client(client(), false).is_none());
}

#[test]
fn no_sync_stays_no_client_either_way() {
    assert!(upload_client(None, true).is_none());
    assert!(upload_client(None, false).is_none());
}

#[test]
fn default_config_keeps_uploads_on() {
    let cfg = config::Config::default();
    assert!(cfg.live_upload);
    assert!(upload_client(client(), cfg.live_upload).is_some());
}

/// The daemon's one upload client goes through the gate. Every upload path
/// (`try_sync` callers and the shutdown drain) reads `SyncLink::uploads`.
#[test]
fn the_daemon_context_takes_the_gated_client() {
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let run = norm(fn_source("run"));
    assert!(
        run.contains(
            "SyncLink::new( sync_client.clone(), config.sync.clone(), config.live_upload, )"
        ),
        "the link must be gated on live_upload"
    );
    for loop_or_tab in ["run_loop", "start_tab_capture"] {
        let source = fn_source(loop_or_tab);
        assert!(source.contains("ctx.sync_link.uploads()"), "{loop_or_tab}");
        assert!(!source.contains("sync_link.client()"), "{loop_or_tab}");
    }
}

/// Uploads off still leaves the install linked: the bans and picks reader
/// is told about the site client that did not go through the gate, so its missing pack
/// notice says the pack is on its way, not that no account is linked.
#[test]
fn bans_and_picks_see_the_link_before_the_gate() {
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let run = norm(fn_source("run"));
    assert!(run.contains("let sync_client = open_sync_client(config.sync.as_ref());"));
    assert!(
        run.contains("let site_linked = sync_client.is_some();"),
        "the link is read from the ungated client"
    );
    assert!(run.contains("&ctx.data_dir, site_linked, );"));
    assert!(!run.contains("sync_link.uploads()"));
}
