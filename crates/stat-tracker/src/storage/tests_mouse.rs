//! Local mouse summary storage, keyed by session id.

use super::tests::snap;
use super::*;

fn sample(session_id: &str) -> serde_json::Value {
    serde_json::json!({
        "schema_version": 2,
        "session_id": session_id,
        "bin_ms": 4,
        "captured_ms": 1200,
        "quality": {
            "syn_dropped": 0,
            "partial": false,
            "focus_unconfirmed_ms": 0,
            "device_lost": false,
            "buffer_overflow": false
        },
        "flick": {
            "count": 0,
            "with_correction": 0,
            "linked_corrections": 0,
            "median_primary_sparc": null,
            "median_settle_ms": null,
            "median_straightness": null,
            "median_corr_ratio": null,
            "median_peak_counts_per_s": null
        },
        "tracking": {
            "segments": 0,
            "total_ms": 0,
            "median_sparc": null,
            "lateral_tremor_ratio": null
        }
    })
}

#[tokio::test]
async fn mouse_summary_round_trips_and_delete_session_removes_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalStore::open(dir.path()).await.expect("open store");
    store.insert_match(snap("s1", 1)).await.unwrap();
    save_mouse_summary(dir.path(), "s1", &sample("s1")).unwrap();
    assert_eq!(list_mouse_summary_ids(dir.path()), vec!["s1".to_string()]);
    assert!(
        !dir.path().join("mouse-summaries/s1.json.tmp").exists(),
        "atomic write must not leave the temp file"
    );
    save_mouse_summary(dir.path(), "s1", &sample("s1")).unwrap();
    let loaded: serde_json::Value = load_mouse_summary(dir.path(), "s1").expect("stored");
    assert_eq!(loaded["session_id"], "s1");
    assert!(loaded["flick"]["median_primary_sparc"].is_null());

    store.delete_session("s1").await.unwrap();
    assert!(load_mouse_summary::<serde_json::Value>(dir.path(), "s1").is_none());
}

#[tokio::test]
async fn clear_all_data_removes_mouse_summaries() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalStore::open(dir.path()).await.expect("open store");
    save_mouse_summary(dir.path(), "s1", &sample("s1")).unwrap();
    save_mouse_summary(dir.path(), "s2", &sample("s2")).unwrap();
    store.clear_all_data().await.unwrap();
    assert!(load_mouse_summary::<serde_json::Value>(dir.path(), "s1").is_none());
    assert!(load_mouse_summary::<serde_json::Value>(dir.path(), "s2").is_none());
}

#[tokio::test]
async fn clear_all_data_removes_mouse_status() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalStore::open(dir.path()).await.expect("open store");
    save_mouse_status(
        dir.path(),
        &MouseStatus {
            state: "ready".into(),
            device: Some("/dev/input/event6".into()),
            message: None,
        },
    );
    assert!(load_mouse_status(dir.path()).is_some());
    store.clear_all_data().await.unwrap();
    assert!(load_mouse_status(dir.path()).is_none());
}

#[tokio::test]
async fn snapshot_export_and_report_stay_free_of_mouse_summaries() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalStore::open(dir.path()).await.expect("open store");
    store.insert_match(snap("s1", 3)).await.unwrap();
    save_mouse_summary(dir.path(), "s1", &sample("s1")).unwrap();
    store.export_snapshot(dir.path()).await.unwrap();
    let snap_text = std::fs::read_to_string(dir.path().join("live_snapshot.json")).unwrap();
    assert!(!snap_text.contains("median_primary_sparc"));
    assert!(!snap_text.contains("mouse-summaries"));
    let compact = store.compact_snapshot().await.unwrap();
    let compact_text = serde_json::to_string(&compact).unwrap();
    assert!(!compact_text.contains("median_primary_sparc"));
}
