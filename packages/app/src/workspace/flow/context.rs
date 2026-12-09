//! Flow state owned by [`crate::workspace::Workspace`]: what the Flows tab browses,
//! and the question modal this window has up.
//! Running flows are not here — the process owns them
//! ([`crate::runs::RunsHost`]), so closing this window leaves them going.
//! Where flow locks live is not here either — lane and project removal read
//! it too (`Workspace::lock_root`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use daruda_store::project::LaneRef;
use gpui::{Context, WeakEntity, Window};

use super::ask_modal::FlowAskModal;
use super::browser::FlowBrowser;
use crate::workspace::Workspace;

pub(in crate::workspace) struct FlowContext {
    pub(in crate::workspace) browser: FlowBrowser,
    /// The question modal this window raised. Weak: the dialog owns it, so
    /// once the dialog closes this no longer upgrades.
    pub(in crate::workspace) ask_modal: Option<WeakEntity<FlowAskModal>>,
    /// The lanes whose flow directories the watcher covers, as
    /// `respawn_flow_watcher` last anchored it through [`Self::watch_lanes`].
    watched_lanes: Vec<LaneRef>,
    /// Run directories the Flows panel's Continue is still reading in the
    /// background. A second Continue for one of them is the same click, not
    /// a second resume to refuse as already running.
    resume_reads: HashSet<PathBuf>,
}

impl FlowContext {
    pub(in crate::workspace) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        Self {
            browser: FlowBrowser::new(window, cx),
            ask_modal: None,
            watched_lanes: Vec::new(),
            resume_reads: HashSet::new(),
        }
    }

    /// Record that the watcher now covers `lanes`, and return those it did
    /// not cover before: their cached listings may have missed changes.
    pub(in crate::workspace) fn watch_lanes(&mut self, lanes: Vec<LaneRef>) -> Vec<LaneRef> {
        let previous = std::mem::replace(&mut self.watched_lanes, lanes);
        self.watched_lanes
            .iter()
            .filter(|lane| !previous.contains(lane))
            .copied()
            .collect()
    }

    /// Start reading `run_dir` for a Continue. `false` when it is already
    /// being read: the second click is the same one.
    pub(in crate::workspace) fn begin_resume_read(&mut self, run_dir: &Path) -> bool {
        self.resume_reads.insert(run_dir.to_path_buf())
    }

    /// The read [`Self::begin_resume_read`] started for `run_dir` has landed.
    pub(in crate::workspace) fn end_resume_read(&mut self, run_dir: &Path) {
        self.resume_reads.remove(run_dir);
    }

    #[cfg(test)]
    pub(in crate::workspace) fn resume_reads(&self) -> &HashSet<PathBuf> {
        &self.resume_reads
    }
}

#[cfg(test)]
mod tests {
    use daruda_store::project::LaneRef;
    use gpui::TestAppContext;

    /// Only lanes the watcher did not already cover come back, so a respawn
    /// re-reads just the listings it may have missed.
    #[gpui::test]
    fn watch_lanes_returns_only_the_newly_covered_lanes(cx: &mut TestAppContext) {
        let (_window, ws) = crate::workspace::tests::build_workspace(cx);
        let lane = |project, lane| LaneRef { project, lane };
        ws.update(cx, |ws, _| {
            let flows = &mut ws.flows;
            flows.watch_lanes(vec![lane(0, 0), lane(0, 1)]);
            assert_eq!(
                flows.watch_lanes(vec![lane(0, 1), lane(1, 0)]),
                vec![lane(1, 0)],
                "a kept lane is not new; a lane id watched under another project is"
            );
            assert_eq!(
                flows.watch_lanes(vec![lane(0, 1), lane(1, 0)]),
                Vec::<LaneRef>::new(),
                "the same set again adds nothing"
            );
            assert_eq!(
                flows.watch_lanes(vec![lane(0, 0)]),
                vec![lane(0, 0)],
                "a lane dropped earlier is new once it returns"
            );
        });
    }
}
