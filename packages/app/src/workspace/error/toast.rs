//! Toast queue — Layer 1 of the error-reporting pipeline.
//!
//! A bounded ring of [`ErrorToast`]s mirrors the most recent
//! [`ErrorReport`]s (Layer 0 of the pipeline) into a UI-bound shape:
//! repeat counters, severity-driven expiry, and FIFO eviction when
//! the cap is hit. The renderer (`workspace/render/error_toast_overlay.rs`)
//! reads this struct snapshot-style; mutations route through
//! [`Workspace::report_error`].
//!
//! - **D3** — capacity 3; pushing onto a full queue evicts the oldest.
//! - **D4** — auto-dismiss = `severity.auto_dismiss_after()` from the
//!   moment of the most recent push (refreshed on dedup hit).
//!
//! GPUI-free: takes [`Instant`] from the caller so unit tests can
//! drive the clock without a `TestAppContext`.

use std::time::Instant;

use daruda_store::observability::error_report::ErrorReport;

/// Default capacity (D3). Public so tests can pin the value
/// without copying the literal.
pub(super) const TOAST_CAP: usize = 3;

/// Stable identifier for a live toast. Allocated by the queue at push
/// time and never reused within the queue's lifetime. The renderer
/// captures the id into its click handlers so a dismiss click sent
/// after an unrelated auto-expire shifts indices around still removes
/// the right toast (the index-based version was racy by 1 s).
pub(in crate::workspace) type ToastId = u64;

/// One live toast. Cheap to clone — the underlying [`ErrorReport`] is
/// already cheap-clone (small heap fields, stable timestamp).
#[derive(Clone, Debug)]
pub(in crate::workspace) struct ErrorToast {
    pub(in crate::workspace) id: ToastId,
    pub(in crate::workspace) report: ErrorReport,
    /// 1 on first push; incremented every time a report with the same
    /// `dedup_key` arrives while this toast is alive. The renderer
    /// only shows the badge when this is `>= 2`.
    pub(in crate::workspace) repeat_count: u32,
    /// Wall-clock instant after which the toast auto-dismisses. Set
    /// to `last_push_time + severity.auto_dismiss_after()`. Refreshed
    /// on every dedup hit so a busy error keeps its toast on screen.
    pub(super) expires_at: Instant,
}

/// Bounded FIFO of [`ErrorToast`]s. Capacity-stable across pushes —
/// pushing onto a full queue evicts the oldest entry.
#[derive(Debug)]
pub(in crate::workspace) struct ErrorToastQueue {
    toasts: Vec<ErrorToast>,
    capacity: usize,
    next_id: ToastId,
}

impl Default for ErrorToastQueue {
    fn default() -> Self {
        Self::new(TOAST_CAP)
    }
}

impl ErrorToastQueue {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            toasts: Vec::with_capacity(capacity),
            capacity,
            next_id: 1,
        }
    }

    /// Apply a freshly-built report to the queue.
    ///
    /// - When the report's `dedup_key` matches an existing toast, that
    ///   toast's `repeat_count` increments and its `expires_at`
    ///   refreshes from `now`. The toast is *not* moved within the
    ///   queue; visual position stays stable.
    /// - Otherwise the report becomes a new toast appended to the
    ///   end. If the queue is at capacity the oldest toast is evicted
    ///   (same path as user ✕ — the renderer treats both identically).
    ///
    /// Returns `true` when the queue's visible state changed and the
    /// renderer should be notified.
    pub(in crate::workspace) fn push(&mut self, report: ErrorReport, now: Instant) -> bool {
        let dismiss_after = report.severity.auto_dismiss_after();
        let expires_at = now + dismiss_after;

        if let Some(key) = report.dedup_key.as_deref()
            && let Some(existing) = self
                .toasts
                .iter_mut()
                .find(|t| t.report.dedup_key.as_deref() == Some(key))
        {
            existing.repeat_count = existing.repeat_count.saturating_add(1);
            existing.expires_at = expires_at;
            // Keep the most recent payload so the title / message / context
            // visible to the user reflect the latest occurrence.
            existing.report = report;
            return true;
        }

        if self.toasts.len() == self.capacity && !self.toasts.is_empty() {
            self.toasts.remove(0);
        }
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.toasts.push(ErrorToast {
            id,
            report,
            repeat_count: 1,
            expires_at,
        });
        true
    }

    /// Remove the toast with the given stable id. Returns `true` when
    /// a toast was found + removed. Stale ids (e.g. the toast already
    /// auto-expired between the user's click and this call) are a
    /// no-op — the caller can ignore the return value.
    pub(in crate::workspace) fn dismiss_id(&mut self, id: ToastId) -> bool {
        if let Some(pos) = self.toasts.iter().position(|t| t.id == id) {
            self.toasts.remove(pos);
            true
        } else {
            false
        }
    }

    /// Drop every toast whose `expires_at` is at or before `now`.
    /// Returns `true` when at least one toast was removed.
    pub(in crate::workspace) fn expire_tick(&mut self, now: Instant) -> bool {
        let before = self.toasts.len();
        self.toasts.retain(|t| t.expires_at > now);
        self.toasts.len() != before
    }

    pub(in crate::workspace) fn is_empty(&self) -> bool {
        self.toasts.is_empty()
    }

    #[cfg(test)]
    pub(in crate::workspace) fn len(&self) -> usize {
        self.toasts.len()
    }

    pub(in crate::workspace) fn iter(&self) -> std::slice::Iter<'_, ErrorToast> {
        self.toasts.iter()
    }
}

#[cfg(test)]
mod tests;
