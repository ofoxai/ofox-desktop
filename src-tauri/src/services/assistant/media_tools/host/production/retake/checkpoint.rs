//! Reconcile a saved receipt exactly once. A returned state never submits,
//! downloads, renders, or gives permission for another generation.
pub fn restore(current: &str, receipt: Option<&str>, has_job: bool) -> Option<&'static str> {
    if !matches!(
        current,
        "submitting" | "queued" | "downloadFailed" | "queryPaused"
    ) {
        return None;
    }
    let next = match receipt {
        Some("queued" | "in_progress" | "downloading" | "paused") if has_job => return None,
        Some("download_failed") if has_job => "downloadFailed",
        Some("query_expired") if has_job => "queryPaused",
        _ => "paused",
    };
    (next != current).then_some(next)
}
pub fn suspend(status: &str, chained: bool) -> bool {
    chained
        || matches!(
            status,
            "submitting" | "queued" | "queryPaused" | "downloadFailed"
        )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn video_retake_recovers_receipts_without_replaying_or_interrupting_live_jobs() {
        assert_eq!(restore("queued", Some("completed"), true), Some("paused"));
        assert_eq!(restore("submitting", None, false), Some("paused"));
        assert_eq!(
            restore("queued", Some("download_failed"), true),
            Some("downloadFailed")
        );
        assert_eq!(
            restore("queued", Some("query_expired"), true),
            Some("queryPaused")
        );
        assert_eq!(
            restore("queryPaused", Some("completed"), true),
            Some("paused")
        );
        assert_eq!(
            restore("downloadFailed", Some("download_failed"), true),
            None
        );
        assert_eq!(
            restore("downloadFailed", Some("completed"), true),
            Some("paused")
        );
        assert_eq!(restore("completed", Some("completed"), true), None);
        assert_eq!(restore("paused", Some("completed"), true), None);
        for status in ["queued", "in_progress", "downloading"] {
            assert_eq!(restore("submitting", Some(status), true), None);
            assert_eq!(restore("queued", Some(status), false), Some("paused"));
        }
    }
    #[test]
    fn video_repair_revokes_unsubmitted_attempts_including_unfinished_remote_receipts() {
        for state in ["submitting", "queued", "queryPaused", "downloadFailed"] {
            assert!(suspend(state, false));
        }
        for state in ["completed", "paused"] {
            assert!(suspend(state, true));
            assert!(!suspend(state, false));
        }
    }
}
