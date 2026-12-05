//! A worktree's live tabs and panes, one per lane in
//! `MainAreaContext::runtimes`. Saved and restored by `persistence`.

use crate::workspace::main_area::pane;
use crate::workspace::main_area::pane_tree;
use crate::workspace::main_area::side_group::{KeyboardIn, PanePlace, SideGroup};
use crate::workspace::main_area::tab_strip::{TabId, TabStrip};

/// Runtime tab/pane state of a single lane. One of these lives in
/// `MainAreaContext::runtimes` per lane; the active lane is just the
/// entry under `Workspace::active`. Switching lanes re-points that key
/// rather than moving any fields.
#[derive(Default)]
pub(in crate::workspace) struct LaneRuntime {
    /// The tabs, the one shown and the ones shown before it.
    pub tabs: TabStrip,
    pub panes: Vec<pane::Pane>,
    pub focused_pane_id: pane_tree::PaneId,
    /// Id of the tab a left-dock preview opened, among these or the side
    /// tabs, if one is still open. The
    /// *only* tab a later preview may replace — anything the user committed
    /// to by entering it (Enter, a flow, an agent link) is not this one, and
    /// so survives skimming. One `Option` rather than a flag per tab, like
    /// zed's `Pane::preview_item_id`: two preview tabs is not a state that
    /// needs representing.
    ///
    /// Not serialized, for the reason the tabs shown before are not:
    /// previewing is a thing the user is doing right now, and a restored
    /// session is not in the middle of it. A restored tab is simply committed, so the first
    /// skim after a restart opens one new tab and reuses it from then on.
    ///
    /// Private: claimed and released through [`Self::claim_preview`] and
    /// [`Self::release_preview`].
    preview_tab_id: Option<TabId>,
    /// The tabs shown beside these: files, diffs and a pull request kept
    /// in view while the tabs on the left change.
    pub side: SideGroup,
    /// Which of the two groups the keyboard is in. Written by
    /// `Workspace::set_keyboard_in` only; read through [`Self::keyboard_in`].
    pub(in crate::workspace) keyboard: KeyboardIn,
}

impl LaneRuntime {
    /// A worktree as a restart leaves it: nothing previewed, the keyboard
    /// among the tabs.
    pub(in crate::workspace) fn restored(
        tabs: TabStrip,
        panes: Vec<pane::Pane>,
        focused_pane_id: pane_tree::PaneId,
        side: SideGroup,
    ) -> Self {
        Self {
            tabs,
            panes,
            focused_pane_id,
            side,
            ..Self::default()
        }
    }

    /// A worktree opened with one tab of one pane, the keyboard in it.
    pub(in crate::workspace) fn of_one_tab(tab: pane::TabEntry, pane: pane::Pane) -> Self {
        Self {
            focused_pane_id: pane.id,
            tabs: TabStrip::restored(vec![tab], 0),
            panes: vec![pane],
            ..Self::default()
        }
    }

    /// The scratch tab: the one a later skim replaces, if it is still open.
    pub(in crate::workspace) fn preview_tab(&self) -> Option<TabId> {
        self.preview_tab_id
    }

    /// Make `tab` the scratch tab; the one that was is kept as it is.
    pub(in crate::workspace) fn claim_preview(&mut self, tab: TabId) {
        self.preview_tab_id = Some(tab);
    }

    /// `tab` is kept from now on: entered, moved by hand or gone. Another
    /// tab's claim stands.
    pub(in crate::workspace) fn release_preview(&mut self, tab: TabId) {
        if self.preview_tab_id == Some(tab) {
            self.preview_tab_id = None;
        }
    }

    /// Where `pane` sits: a side tab, or a tab's split tree.
    pub(in crate::workspace) fn place_of(&self, pane: pane_tree::PaneId) -> Option<PanePlace> {
        self.side
            .position_of(pane)
            .map(PanePlace::Side)
            .or_else(|| {
                self.tabs
                    .iter()
                    .position(|tab| tab.layout.contains(pane))
                    .map(PanePlace::Tab)
            })
    }

    /// The group the keyboard is in. It can be in the side group only
    /// while that has a pane on show.
    pub(in crate::workspace) fn keyboard_in(&self) -> KeyboardIn {
        match self.keyboard {
            KeyboardIn::Side if self.side.shown_pane().is_some() => KeyboardIn::Side,
            KeyboardIn::Side | KeyboardIn::Tabs => KeyboardIn::Tabs,
        }
    }

    /// The pane the keyboard is in: the side group's, or the focused one.
    pub(in crate::workspace) fn keyboard_pane(&self) -> pane_tree::PaneId {
        match (self.keyboard_in(), self.side.shown_pane()) {
            (KeyboardIn::Side, Some(pane)) => pane,
            _ => self.focused_pane_id,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::LaneRuntime;

    #[test]
    fn a_restored_worktree_previews_nothing() {
        let runtime = LaneRuntime::restored(
            Default::default(),
            Vec::new(),
            Default::default(),
            Default::default(),
        );
        assert_eq!(runtime.preview_tab(), None);
    }
}
