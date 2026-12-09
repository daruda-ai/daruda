use gpui::{App, AppContext as _, Context, Window};

use daruda_store::observability::error_report::{ErrorReport, ErrorSeverity};

use super::file_view_pane::{CharPos, DiffSource, FileViewMode, PaneFileView};
use super::pane::{FileContent, Pane, PaneContent, PaneSpawnError};
use super::pane_tree::{PaneId, PaneLayout};
use super::side_group::PanePlace;
use crate::path_ext::PathExt as _;
use crate::workspace::Workspace;
use crate::workspace::main_area::tab_strip::TabId;

impl Workspace {
    // ---- Focused-pane file-viewer accessors ----
    //
    // Each open file lives in its own `Pane` carrying
    // `PaneContent::File(FileContent)`; "the file viewer" — for
    // action handlers, key contexts, dock highlighting — is
    // whichever file pane the keyboard is in, on either tab group.

    pub(in crate::workspace) fn focused_file_view(&self) -> Option<&PaneFileView> {
        let id = self.keyboard_pane();
        self.active_runtime()
            .panes
            .iter()
            .find(|p| p.id == id)
            .and_then(|p| p.file_view())
    }

    /// The file a panel's row stands for: the one the keyboard is in, or,
    /// while the keyboard is elsewhere, the one the side tabs show. A row
    /// opened from a panel leaves the keyboard in the panel, so with files
    /// opening beside the tabs this is what the row is highlighted for and
    /// what a second Enter walks into.
    pub(in crate::workspace) fn shown_file_view(&self) -> Option<(PaneId, &PaneFileView)> {
        let runtime = self.active_runtime();
        let view_of = |id: PaneId| {
            runtime
                .panes
                .iter()
                .find(|p| p.id == id)
                .and_then(|p| p.file_view())
                .map(|view| (id, view))
        };
        view_of(self.keyboard_pane()).or_else(|| {
            let drawn = self.groups_shown() != super::side_group::GroupsShown::Tabs;
            runtime
                .side
                .shown_pane()
                .filter(|_| drawn)
                .and_then(view_of)
        })
    }

    /// Focused pane's TerminalView, when the focused pane is a
    /// terminal. Used by command-history picker and other actions
    /// that target the currently-active terminal.
    pub(in crate::workspace) fn focused_terminal_view(
        &self,
    ) -> Option<&gpui::Entity<daruda_terminal::view::TerminalView>> {
        let id = self.active_runtime().focused_pane_id;
        self.active_runtime()
            .panes
            .iter()
            .find(|p| p.id == id)
            .and_then(|p| p.terminal_view())
    }

    /// Step into the already-open viewer when `path` is the file the focused
    /// pane is showing; `false` when it is not, leaving the caller to open it.
    ///
    /// This is what gives a left-dock panel's Enter two stages: the first
    /// opens the file and keeps the panel focused so the arrows keep working,
    /// the second walks into the viewer. Without it the panel's focus rule
    /// leaves no keyboard way in at all. Mirrors zed's `git_panel::open_diff`,
    /// which focuses the ProjectDiff when it already shows the selected entry.
    pub(in crate::workspace) fn step_into_open_file_view(
        &mut self,
        path: Option<std::path::PathBuf>,
        source: DiffSource,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(path) = path else {
            return false;
        };
        // The pane is in the lane on screen, so its lane is that one.
        let open = self
            .shown_file_view()
            .map(|(_, fv)| (fv.path.clone(), fv.source.clone()));
        let Some((open_path, open_source)) = open else {
            return false;
        };
        // `source` is part of the identity for the same reason
        // `find_existing_file_tab` keys on it: the staged diff and the working
        // copy of one path are two different panes, and Enter on one must not
        // walk into the other.
        if open_path != path || open_source != source {
            return false;
        }
        let Some((pane, _)) = self.shown_file_view() else {
            return false;
        };
        // Entering is a commit — see `release_preview_tab_for_pane`.
        self.release_preview_tab_for_pane(pane);
        self.focus_pane(pane, window, cx);
        true
    }

    pub(in crate::workspace) fn focused_file_view_mut(&mut self) -> Option<&mut PaneFileView> {
        let id = self.keyboard_pane();
        self.active_runtime_mut()
            .panes
            .iter_mut()
            .find(|p| p.id == id)
            .and_then(|p| p.file_view_mut())
    }

    pub(in crate::workspace) fn focused_file_content(&self) -> Option<&FileContent> {
        let id = self.keyboard_pane();
        self.active_runtime()
            .panes
            .iter()
            .find(|p| p.id == id)
            .and_then(|p| p.file_content())
    }

    pub(in crate::workspace) fn focused_file_content_mut(&mut self) -> Option<&mut FileContent> {
        let id = self.keyboard_pane();
        self.active_runtime_mut()
            .panes
            .iter_mut()
            .find(|p| p.id == id)
            .and_then(|p| p.file_content_mut())
    }

    /// Index of the scratch tab — the one a left-dock preview opened and a
    /// later one may take over. `None` when there is none.
    ///
    /// Two things read this and must never disagree: the reuse decision in
    /// `open_pane_file_view`, and the tab strip, which renders this tab in
    /// italics so the user can see which one is about to be taken over.
    ///
    /// Unsaved edits take a tab out of the slot. That single rule does both
    /// jobs: skimming past an edited tab opens beside it instead of throwing
    /// the edits away, and the italic drops the moment the user types — so
    /// what the strip shows is exactly what the reuse will do.
    pub(in crate::workspace) fn preview_tab_index(&self, cx: &App) -> Option<usize> {
        match self.preview_slot(cx)? {
            (PanePlace::Tab(index), _) => Some(index),
            (PanePlace::Side(_), _) => None,
        }
    }

    /// The scratch tab, among the tabs or the side tabs, and its pane: what
    /// the next preview replaces. `None` when there is none, or it holds
    /// unsaved edits.
    pub(in crate::workspace) fn preview_slot(&self, cx: &App) -> Option<(PanePlace, PaneId)> {
        // Multi-tab mode never reuses a tab, so nothing is replaceable and the
        // strip must not italicise one as though it were.
        if !self.mirrors.file_viewer_preview_tab {
            return None;
        }
        let (place, pane_id) = self.recorded_preview_slot()?;
        let pane = self
            .active_runtime()
            .panes
            .iter()
            .find(|p| p.id == pane_id)?;
        (!pane.is_dirty(cx)).then_some((place, pane_id))
    }

    /// The recorded slot, before the unsaved-edits veto. Private on purpose —
    /// every consumer wants [`Self::preview_slot`]'s answer.
    fn recorded_preview_slot(&self) -> Option<(PanePlace, PaneId)> {
        let runtime = self.active_runtime();
        let preview_id = runtime.preview_tab()?;
        let (place, pane_id) = match runtime
            .side
            .tabs()
            .iter()
            .position(|tab| tab.id == preview_id)
        {
            Some(index) => (PanePlace::Side(index), runtime.side.tabs()[index].pane),
            None => {
                let (index, tab) = runtime
                    .tabs
                    .iter()
                    .enumerate()
                    .find(|(_, tab)| tab.id == preview_id)?;
                let PaneLayout::Pane(pane_id) = tab.layout else {
                    return None;
                };
                (PanePlace::Tab(index), pane_id)
            }
        };
        runtime
            .panes
            .iter()
            .any(|p| p.id == pane_id && p.file_view().is_some())
            .then_some((place, pane_id))
    }

    /// The id of the tab at `place`, in whichever strip it is.
    pub(in crate::workspace) fn tab_id_at(&self, place: PanePlace) -> Option<TabId> {
        let runtime = self.active_runtime();
        match place {
            PanePlace::Tab(index) => runtime.tabs.get(index).map(|tab| tab.id),
            PanePlace::Side(index) => runtime.side.tabs().get(index).map(|tab| tab.id),
        }
    }

    /// Find an existing single-pane tab in the lane on screen showing the
    /// given file (path + source). Returns `(tab_index, pane_id)`. Every pane
    /// there belongs to that lane, so the lane is not part of the match.
    pub(in crate::workspace) fn find_existing_file_tab(
        &self,
        path: &std::path::Path,
        source: &DiffSource,
    ) -> Option<(usize, PaneId)> {
        for (i, tab) in self.active_runtime().tabs.iter().enumerate() {
            if let PaneLayout::Pane(pane_id) = tab.layout
                && let Some(pane) = self.active_runtime().panes.iter().find(|p| p.id == pane_id)
                && let Some(fv) = pane.file_view()
                && daruda_core::path::same_path(&fv.path, path)
                && fv.source == *source
            {
                return Some((i, pane_id));
            }
        }
        None
    }

    /// Construct a file-viewer `Pane` (no tab side-effects). Allocates
    /// the pane id, creates a per-pane `InputState` for the find panel
    /// (and its subscription), and seeds `PaneFileView` with `Loading`.
    /// Caller is responsible for adding the pane + tab and kicking off
    /// `load_pane_file_content`.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::workspace) fn create_file_pane(
        &mut self,
        origin: crate::workspace::main_area::file_view_pane::FileOrigin,
        path: std::path::PathBuf,
        source: DiffSource,
        live_status: Option<char>,
        view_mode: FileViewMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Pane {
        let pane_id = self.alloc_pane_id();

        let cached_title = path
            .file_name()
            .map(|n| gpui::SharedString::from(n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| {
                gpui::SharedString::from(crate::surface::strings::file_viewer::untitled_tab_title())
            });

        let search_input = cx.new(|cx_state| {
            crate::ui::InputState::new(window, cx_state)
                .placeholder(crate::surface::strings::file_viewer::search_placeholder())
        });
        // The subscription is owned by `FileContent` and dropped with
        // the pane. Capture `pane_id` so the closure can locate the
        // right pane even when focus has moved.
        let search_subscription = cx.subscribe_in(
            &search_input,
            window,
            move |this, inp, ev: &crate::ui::InputEvent, _window, cx| match ev {
                crate::ui::InputEvent::Change => {
                    let query = inp.read(cx).value().to_string();
                    if let Some(pane) = this
                        .active_runtime_mut()
                        .panes
                        .iter_mut()
                        .find(|p| p.id == pane_id)
                        && let Some(fv) = pane.file_view_mut()
                    {
                        fv.search_update_query(&query);
                    }
                    this.scroll_file_viewer_to_focused_match(cx);
                    cx.notify();
                }
                crate::ui::InputEvent::PressEnter { .. } => {
                    if let Some(pane) = this
                        .active_runtime_mut()
                        .panes
                        .iter_mut()
                        .find(|p| p.id == pane_id)
                        && let Some(fv) = pane.file_view_mut()
                    {
                        fv.search_next_match();
                    }
                    this.scroll_file_viewer_to_focused_match(cx);
                    cx.notify();
                }
                _ => {}
            },
        );

        let focus_handle = cx.focus_handle();
        let language = crate::ui::highlighter::language_for_extension(path.extension_str());
        let editor_state = cx.new(|cx_state| {
            let mut state = crate::ui::EditorState::new(window, cx_state)
                .soft_wrap(false)
                .language(language);
            state.set_context_menu_enabled(false);
            state
        });
        let owner = self.active;
        let editor_subscription = cx.observe(&editor_state, move |ws, _, cx| {
            ws.reconcile_file_selection_action(owner, pane_id, cx);
        });
        let editor_changes = cx.subscribe(
            &editor_state,
            move |ws, _, event: &crate::ui::InputEvent, cx| {
                if matches!(event, crate::ui::InputEvent::Change) {
                    ws.file_selection_source_changed(owner, pane_id, cx);
                }
            },
        );
        Pane {
            id: pane_id,
            content: PaneContent::File(FileContent {
                selection_action: None,
                _editor_subscriptions: [editor_subscription, editor_changes],
                view: PaneFileView::loading(origin, path, source, live_status, view_mode),
                scroll_handle: gpui::ScrollHandle::new(),
                search_input,
                focus_handle,
                _search_subscription: search_subscription,
                cached_title,
                editor_state,
                saved_text: String::new(),
                images: Default::default(),
            }),
        }
    }

    /// View-dispatched mouse-down handler for the file viewer.
    /// Coordinate-to-byte conversion is done in the View; the state
    /// transition lives on `PaneFileView::handle_mouse_down`. No-op
    /// when no file viewer is focused.
    pub(super) fn file_view_mouse_down(
        &mut self,
        hit: CharPos,
        shift: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(fv) = self.focused_file_view_mut() else {
            return;
        };
        fv.handle_mouse_down(hit, shift);
        cx.notify();
    }

    /// View-dispatched mouse-move/drag handler. State transition lives
    /// on `PaneFileView::handle_mouse_drag`; we only forward the result
    /// to `cx.notify()` when the model actually changed.
    pub(super) fn file_view_mouse_drag(
        &mut self,
        active: CharPos,
        still_pressed: bool,
        hovered: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(fv) = self.focused_file_view_mut() else {
            return;
        };
        if fv.handle_mouse_drag(active, still_pressed, hovered) {
            cx.notify();
        }
    }

    /// Markdown block pointer move on the focused file view; see
    /// [`PaneFileView::markdown_block_drag_move`].
    pub(in crate::workspace) fn markdown_block_drag_move(
        &mut self,
        pending: Option<(usize, bool)>,
        block_idx: usize,
        left_pressed: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(fv) = self.focused_file_view_mut()
            && fv.markdown_block_drag_move(pending, block_idx, left_pressed)
        {
            cx.notify();
        }
    }

    /// Markdown block pointer release on the focused file view; see
    /// [`PaneFileView::markdown_block_drag_release`].
    pub(in crate::workspace) fn markdown_block_drag_release(
        &mut self,
        pending: Option<(usize, bool)>,
        block_idx: usize,
        cx: &mut Context<Self>,
    ) {
        if let Some(fv) = self.focused_file_view_mut()
            && fv.markdown_block_drag_release(pending, block_idx)
        {
            cx.notify();
        }
    }

    /// Settle a live file-view selection drag (char or markdown block).
    /// Shared by the workspace mouse-up and the missed-release branch of
    /// the root `on_mouse_move`: a button released outside the window
    /// never reaches the bubble-phase mouse-up, and a markdown block's own
    /// bubble handler only fires when the cursor re-enters over that very
    /// block — re-entering over the body padding or another region would
    /// otherwise leave the selection stuck `InProgress`. The root move
    /// handler spans the whole window, so routing the settle through here
    /// catches the release wherever the cursor lands. No-op when no drag
    /// is in progress (`end_selection_drag` is idempotent).
    pub(in crate::workspace) fn end_file_selection_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(fv) = self.focused_file_view_mut()
            && fv.end_selection_drag()
        {
            cx.notify();
        }
    }

    /// Surface a pane-spawn failure on both the pinned status bar and
    /// the transient toast queue. Shared by `add_tab` and
    /// `split_focused_pane` to report failures with the same wording.
    pub(in crate::workspace) fn report_pane_error(
        &mut self,
        context: &str,
        err: PaneSpawnError,
        cx: &mut Context<Self>,
    ) {
        let msg = crate::surface::strings::error::pane_spawn_status(context, err.to_string());
        self.last_error = Some(msg.clone().into());
        let report = ErrorReport::new(crate::surface::strings::error::pane_spawn_failed(context))
            .severity(ErrorSeverity::Error)
            .from_error(&err)
            .at(file!(), line!())
            .with_context("context", context)
            .dedup("pane.spawn")
            .build();
        self.report_error(report, cx);
    }
}
