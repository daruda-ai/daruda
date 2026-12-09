//! Typed registry for open Workspace and singleton windows.
//!
//! Keeps window lookup in one GPUI global instead of scattering
//! `cx.windows() + downcast::<T>()` loops. Singleton handles store the inner
//! entity as well as the window handle because wrapped roots cannot always be
//! recovered by downcast.

use std::collections::HashSet;

use gpui::{AnyWindowHandle, App, AppContext, Global, WeakEntity};

use crate::workspace::Workspace;

/// GPUI global mapping open windows to their typed workspace/singleton entity.
/// `Default` lets tests and production paths create it lazily via
/// `default_global`, without a separate init call.
#[derive(Default)]
pub(crate) struct WindowRegistry {
    workspaces: Vec<(AnyWindowHandle, WeakEntity<Workspace>)>,
    /// The workspace hosting the app-global orchestrator session.
    orchestrator: Option<(AnyWindowHandle, WeakEntity<Workspace>)>,
}

impl Global for WindowRegistry {}

impl WindowRegistry {
    /// Add a workspace once construction has produced its window handle.
    pub(crate) fn register(
        handle: AnyWindowHandle,
        workspace: WeakEntity<Workspace>,
        cx: &mut App,
    ) {
        cx.default_global::<WindowRegistry>()
            .workspaces
            .push((handle, workspace));
        // A registered workspace is the first moment a restart's owed phone
        // results have a host for the orchestrator.
        crate::orchestrator::recovered::on_window_registered(cx);
        crate::browser_tool::on_window_registered(cx);
    }

    /// Remove a workspace from the `cx.on_release` hook.
    pub(crate) fn deregister(workspace: &WeakEntity<Workspace>, cx: &mut App) {
        if cx.try_global::<WindowRegistry>().is_some() {
            cx.global_mut::<WindowRegistry>()
                .workspaces
                .retain(|(_, w)| w != workspace);
        }
    }

    /// Apply `f` to every live workspace and lazily prune closed windows.
    ///
    /// The orchestrator's host remains a normal workspace in this list.
    pub(crate) fn for_each_workspace<F>(cx: &mut App, f: F)
    where
        F: FnMut(&mut Workspace, &mut gpui::Window, &mut gpui::Context<Workspace>),
    {
        let pairs = Self::workspace_pairs(cx);
        Self::for_each_pair(pairs, cx, f);
    }

    /// Snapshot the workspace list so the shared borrow on the global is released
    /// before any per-window update closure runs.
    fn workspace_pairs(cx: &App) -> Vec<(AnyWindowHandle, WeakEntity<Workspace>)> {
        cx.try_global::<WindowRegistry>()
            .map(|r| r.workspaces.clone())
            .unwrap_or_default()
    }

    /// Walk live workspace handles and prune closed windows.
    fn for_each_pair<F>(
        pairs: Vec<(AnyWindowHandle, WeakEntity<Workspace>)>,
        cx: &mut App,
        mut f: F,
    ) where
        F: FnMut(&mut Workspace, &mut gpui::Window, &mut gpui::Context<Workspace>),
    {
        let mut stale: HashSet<AnyWindowHandle> = HashSet::new();
        for (handle, weak) in pairs {
            // Enter via the root-type-agnostic window handle, then route into
            // the inner `Workspace` entity.
            let result = cx.update_window(handle, |_root, window, cx_w| {
                let Some(ws) = weak.upgrade() else {
                    return;
                };
                ws.update(cx_w, |ws, cx| f(ws, window, cx));
            });
            if result.is_err() {
                stale.insert(handle);
            }
        }
        if !stale.is_empty() && cx.try_global::<WindowRegistry>().is_some() {
            let registry = cx.global_mut::<WindowRegistry>();
            registry.workspaces.retain(|(h, _)| !stale.contains(h));
            if registry
                .orchestrator
                .as_ref()
                .is_some_and(|(h, _)| stale.contains(h))
            {
                registry.orchestrator = None;
            }
        }
    }

    /// All registered workspace window handles.
    pub(crate) fn all_handles(cx: &App) -> Vec<AnyWindowHandle> {
        cx.try_global::<WindowRegistry>()
            .map(|r| r.workspaces.iter().map(|(h, _)| *h).collect())
            .unwrap_or_default()
    }

    /// Atomically drain handles; a second close-all caller sees an empty list.
    pub(crate) fn drain_handles(cx: &mut App) -> Vec<AnyWindowHandle> {
        if cx.try_global::<WindowRegistry>().is_none() {
            return Vec::new();
        }
        let registry = cx.global_mut::<WindowRegistry>();
        let handles: Vec<AnyWindowHandle> = registry.workspaces.iter().map(|(h, _)| *h).collect();
        registry.orchestrator = None;
        registry.workspaces.clear();
        handles
    }

    /// Exclude the caller before reading entities so an operation inside a
    /// workspace update never re-enters that same workspace.
    pub(crate) fn any_other_workspace(
        caller: gpui::EntityId,
        cx: &App,
        mut matches: impl FnMut(&Workspace) -> bool,
    ) -> bool {
        Self::workspace_pairs(cx)
            .into_iter()
            .filter(|(_, workspace)| workspace.entity_id() != caller)
            .filter_map(|(_, workspace)| workspace.upgrade())
            .any(|workspace| matches(workspace.read(cx)))
    }

    /// Return the active window when it is a registered Workspace.
    pub(crate) fn active_workspace_handle(cx: &App) -> Option<AnyWindowHandle> {
        let active = cx.active_window()?;
        cx.try_global::<WindowRegistry>()?
            .workspaces
            .iter()
            .find(|(h, _)| *h == active)
            .map(|(h, _)| *h)
    }

    /// Return `(handle, weak_entity)` for the active workspace.
    pub(crate) fn active_workspace(cx: &App) -> Option<(AnyWindowHandle, WeakEntity<Workspace>)> {
        let active = cx.active_window()?;
        cx.try_global::<WindowRegistry>()?
            .workspaces
            .iter()
            .find(|(h, _)| *h == active)
            .map(|(h, w)| (*h, w.clone()))
    }

    /// The window already showing the workspace `uuid` names, if one is
    /// open.
    ///
    /// A `WorkspaceUuid` is the key of one on-disk record, so two windows
    /// holding the same one both write `workspaces/<uuid>.json` and the
    /// last save wins — an emptied window can erase the projects the other
    /// still has open. The open paths consult this first and focus the
    /// existing window rather than minting a duplicate.
    pub(crate) fn workspace_window_for_uuid(
        uuid: daruda_store::project::WorkspaceUuid,
        cx: &App,
    ) -> Option<AnyWindowHandle> {
        cx.try_global::<WindowRegistry>()?
            .workspaces
            .iter()
            .find(|(_, weak)| weak.upgrade().is_some_and(|ws| ws.read(cx).uuid() == uuid))
            .map(|(h, _)| *h)
    }

    /// First registered workspace, for callers with no OS-focused window to
    /// go by — screenshot and replay runs, the orchestrator host, and the
    /// Settings fallback when no window is key. Deterministic (registration
    /// order) but arbitrary when more than one workspace window is open.
    pub(crate) fn first_workspace(cx: &App) -> Option<(AnyWindowHandle, WeakEntity<Workspace>)> {
        cx.try_global::<WindowRegistry>()?
            .workspaces
            .first()
            .cloned()
    }

    /// Remember the host without changing its normal workspace registration.
    pub(crate) fn register_orchestrator(
        handle: AnyWindowHandle,
        workspace: WeakEntity<Workspace>,
        cx: &mut App,
    ) {
        let registry = cx.default_global::<WindowRegistry>();
        let already_this_host = registry
            .orchestrator
            .as_ref()
            .is_some_and(|(_, held)| held.entity_id() == workspace.entity_id());
        registry.orchestrator = Some((handle, workspace.clone()));
        if already_this_host {
            // The hook below is already installed for this entity. Registering
            // the same host twice happens on a retried start, and a second
            // subscription would accumulate one per attempt.
            return;
        }
        // Separate from the constructor's own release hook, which knows only
        // about the workspace list. It clears through `clear_orchestrator_if`
        // so a host released *after* another window has taken the slot cannot
        // wipe the new entry.
        if let Some(entity) = workspace.upgrade() {
            entity
                .update(cx, |_, cx| {
                    cx.on_release(move |_, cx| Self::clear_orchestrator_if(&workspace, cx))
                })
                .detach();
        }
    }

    /// Drop the orchestrator entry unconditionally — used when replacing one,
    /// where the slot is about to be refilled.
    pub(crate) fn clear_orchestrator(cx: &mut App) {
        if cx.try_global::<WindowRegistry>().is_some() {
            cx.global_mut::<WindowRegistry>().orchestrator = None;
        }
    }

    /// Drop the orchestrator entry only if it still names `workspace`.
    ///
    /// What a released window's `cx.on_release` hook must call: replacing the
    /// orchestrator closes the old window *after* the new one has taken the
    /// slot, so an unconditional clear from the old hook would evict the
    /// replacement.
    pub(crate) fn clear_orchestrator_if(workspace: &WeakEntity<Workspace>, cx: &mut App) {
        if cx.try_global::<WindowRegistry>().is_some() {
            let registry = cx.global_mut::<WindowRegistry>();
            if registry
                .orchestrator
                .as_ref()
                .is_some_and(|(_, w)| w == workspace)
            {
                registry.orchestrator = None;
            }
        }
    }

    /// Return the live orchestrator entry, if one is up.
    pub(crate) fn orchestrator(cx: &App) -> Option<(AnyWindowHandle, WeakEntity<Workspace>)> {
        cx.try_global::<WindowRegistry>()?.orchestrator.clone()
    }

    /// Look up the window that owns a workspace entity.
    pub(crate) fn handle_for_workspace(
        entity_id: gpui::EntityId,
        cx: &App,
    ) -> Option<AnyWindowHandle> {
        cx.try_global::<WindowRegistry>()?
            .workspaces
            .iter()
            .find(|(_, weak)| weak.entity_id() == entity_id)
            .map(|(h, _)| *h)
    }

    /// Inverse of [`Self::handle_for_workspace`], used by cached pane entities
    /// that need to dispatch into their owning `Workspace`.
    pub(crate) fn workspace_for_window(
        handle: AnyWindowHandle,
        cx: &App,
    ) -> Option<WeakEntity<Workspace>> {
        cx.try_global::<WindowRegistry>()?
            .workspaces
            .iter()
            .find(|(h, _)| *h == handle)
            .map(|(_, weak)| weak.clone())
    }
}

#[cfg(test)]
mod tests;
