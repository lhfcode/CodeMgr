//! Pin the discriminants consumed by the frontend; stale and pending are not success.
use crate::commands::MarkResult;
use serde_json::{json, to_value};

#[test]
fn wire_outcomes_separate_completed_pending_and_stale() {
    assert_eq!(
        to_value(MarkResult::Resolved).unwrap(),
        json!({"status":"resolved"})
    );
    assert_eq!(
        to_value(MarkResult::MarkPending {
            token: "id".into(),
            message: "busy".into()
        })
        .unwrap(),
        json!({"status":"mark_pending","token":"id","message":"busy"})
    );
    assert_eq!(
        to_value(MarkResult::WrittenStale {
            message: "changed".into()
        })
        .unwrap(),
        json!({"status":"written_stale","message":"changed"})
    );
}
