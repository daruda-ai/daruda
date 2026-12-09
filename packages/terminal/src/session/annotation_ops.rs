//! Public annotation API on top of the interval tree.
//!
//! Wraps the payload-aware methods on `IntervalTree<MarkPayload>` with
//! `TerminalSession`-level validation: a single-line range constraint
//! (dialog-side enforcement is the first layer, this is the second) and a
//! typed error enum that surfaces the few cases the caller actually
//! needs to distinguish from "succeeded".
//!
//! No persistence handling lives here — the tree's sink machinery does
//! its own `tracing::warn!` logging when an `append` fails, and never
//! propagates the error to the mutation method's caller. The
//! [`AnnotationError::PersistenceFailed`] variant is reserved for a
//! future revision where sink errors do surface.

use std::fmt;
use std::io;

use super::TerminalSession;
use super::interval_tree::{AnnotationPayload, LineCoord, LineRange, MarkId, MarkPayload, MarkRef};

/// Failure modes surfaced from the annotation API.
///
/// The `PersistenceFailed` variant is reserved for a future change where
/// sink errors propagate out of the tree (today they are logged via
/// `tracing::warn!` inside `interval_tree::lifecycle`). It is *not*
/// constructed by any code path in this module today; keeping the variant
/// avoids a downstream API break when sink-error reporting lands.
#[derive(Debug)]
pub enum AnnotationError {
    /// The supplied range was outside the live coordinate space, or
    /// violates the single-line constraint (`range.start != range.end`).
    CoordOutOfRange,
    /// No annotation with the given id exists.
    NotFound,
    /// The persistence sink returned an io error. Reserved for future
    /// use — not constructed today.
    PersistenceFailed(io::Error),
}

impl fmt::Display for AnnotationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AnnotationError::CoordOutOfRange => {
                f.write_str("annotation range is outside the live coordinate space")
            }
            AnnotationError::NotFound => f.write_str("annotation not found"),
            AnnotationError::PersistenceFailed(err) => {
                write!(f, "annotation persistence failed: {err}")
            }
        }
    }
}

impl std::error::Error for AnnotationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            AnnotationError::PersistenceFailed(err) => Some(err),
            _ => None,
        }
    }
}

impl TerminalSession {
    /// Create a new annotation covering `range` with the supplied `text`.
    ///
    /// Only single-line ranges are supported (`range.start == range.end`).
    /// Multi-line input is rejected with [`AnnotationError::CoordOutOfRange`].
    /// Newlines inside `text` are preserved — the constraint is only on the
    /// y-axis coordinates of `range`.
    pub fn add_annotation(
        &mut self,
        range: LineRange,
        text: String,
    ) -> Result<MarkId, AnnotationError> {
        if range.start != range.end {
            return Err(AnnotationError::CoordOutOfRange);
        }
        let payload = MarkPayload::Annotation(AnnotationPayload::new(text));
        Ok(self.interval_tree.insert_payload(range, payload))
    }

    /// Replace the text of an existing annotation. Returns
    /// [`AnnotationError::NotFound`] if `id` does not refer to a current
    /// annotation, or if the payload is no longer an `Annotation` variant
    /// (future-proofing — only `Annotation` exists today).
    pub fn update_annotation_text(
        &mut self,
        id: MarkId,
        text: String,
    ) -> Result<(), AnnotationError> {
        let ok = self.interval_tree.update_payload(id, |p| {
            // Single-variant today; the `if let` future-proofs against
            // additional `MarkPayload` variants in later SPs.
            #[allow(irrefutable_let_patterns)]
            if let MarkPayload::Annotation(a) = p {
                a.text = text;
                a.touch_updated();
            }
        });
        if !ok {
            return Err(AnnotationError::NotFound);
        }
        Ok(())
    }

    /// Delete the annotation with `id`. Returns [`AnnotationError::NotFound`]
    /// if no such annotation exists.
    pub fn remove_annotation(&mut self, id: MarkId) -> Result<(), AnnotationError> {
        match self.interval_tree.remove_payload(id) {
            Some(_) => Ok(()),
            None => Err(AnnotationError::NotFound),
        }
    }

    /// All annotations overlapping `range`, filtered by alt-screen
    /// visibility. Marks whose payload variant is not `Annotation` are
    /// skipped (future variants will gain their own accessors).
    pub fn annotations_in_range(
        &self,
        range: LineRange,
    ) -> Vec<(MarkId, &AnnotationPayload, LineRange)> {
        let alt_active = self.interval_tree.alt_screen_active();
        self.interval_tree
            .overlap(range)
            .filter_map(|m: MarkRef<'_, MarkPayload>| match m.payload {
                MarkPayload::Annotation(a) => {
                    if alt_active && a.hidden_in_alt_screen {
                        None
                    } else {
                        Some((m.id, a, m.range))
                    }
                }
            })
            .collect()
    }

    /// Look up an annotation by id. Returns `None` when no mark exists
    /// with that id, when the payload is not the `Annotation` variant,
    /// or when the mark is hidden by the alt-screen filter.
    ///
    /// O(1) lookup via the tree's `by_id` index — used by the edit
    /// dialog so the lookup works even when the annotation is scrolled
    /// out of the visible viewport.
    pub fn annotation_by_id(&self, id: MarkId) -> Option<&AnnotationPayload> {
        let alt_active = self.interval_tree.alt_screen_active();
        #[allow(irrefutable_let_patterns)]
        let MarkPayload::Annotation(a) = self.interval_tree.get_payload(id)? else {
            return None;
        };
        if alt_active && a.hidden_in_alt_screen {
            return None;
        }
        Some(a)
    }

    /// First annotation whose range contains `line` and whose column span
    /// (when present) contains `col`. Returns `None` when no annotation
    /// matches or the matching mark is hidden by the alt-screen filter.
    pub fn annotation_at_point(
        &self,
        line: LineCoord,
        col: u16,
    ) -> Option<(MarkId, &AnnotationPayload)> {
        let alt_active = self.interval_tree.alt_screen_active();
        for m in self.interval_tree.at_line(line) {
            // Single-variant today; the `let-else` future-proofs against
            // additional `MarkPayload` variants in later SPs.
            #[allow(irrefutable_let_patterns)]
            let MarkPayload::Annotation(a) = m.payload else {
                continue;
            };
            if alt_active && a.hidden_in_alt_screen {
                continue;
            }
            let col_match = match (a.start_col, a.end_col) {
                (Some(s), Some(e)) => col >= s && col <= e,
                // `None`-bounded spans mean "whole line": always match.
                _ => true,
            };
            if col_match {
                return Some((m.id, a));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests;
