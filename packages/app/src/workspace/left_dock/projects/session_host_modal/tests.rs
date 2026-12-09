use super::*;
use crate::lane::session_host::{SessionHostError, SessionHostField};
use crate::test_support::init_gpui_component;
use daruda_config::SessionHostKind;
use gpui::{TestAppContext, WindowHandle};

fn ssh_entry(label: &str, target: &str) -> SessionHostEntry {
    SessionHostEntry {
        id: SessionHostId::new(),
        label: label.to_string(),
        kind: SessionHostKind::Ssh {
            target: target.to_string(),
        },
    }
}

fn docker_entry(label: &str, container: &str) -> SessionHostEntry {
    SessionHostEntry {
        id: SessionHostId::new(),
        label: label.to_string(),
        kind: SessionHostKind::Docker {
            container: container.to_string(),
        },
    }
}

fn build_modal(
    cx: &mut TestAppContext,
    current: Option<LaneSessionHost>,
    has_legacy_remote_cwd: bool,
    catalog: Vec<SessionHostEntry>,
) -> (WindowHandle<SessionHostModal>, Entity<SessionHostModal>) {
    init_gpui_component(cx);
    let initial = SessionHostInitial {
        lane_ref: LaneRef {
            project: 0,
            lane: 0,
        },
        current,
        has_legacy_remote_cwd,
        catalog,
    };
    let wh = cx.add_window(|window, cx| {
        SessionHostModal::new(WeakEntity::new_invalid(), initial, window, cx)
    });
    let modal = wh.root(cx).unwrap();
    (wh, modal)
}

fn select_entry(
    wh: &WindowHandle<SessionHostModal>,
    modal: &Entity<SessionHostModal>,
    cx: &mut TestAppContext,
    entry_id: SessionHostId,
) {
    let select = modal.read_with(cx, |m, _| m.registry_select.clone());
    let value = SharedString::from(entry_id.as_inner().to_string());
    // SILENT-OK: window may drop after modal closes / dialog dismiss on focus restore
    let _ = wh.update(cx, |_root, window, cx| {
        select.update(cx, |s, cx_state| {
            s.set_selected_value(&value, window, cx_state);
        });
    });
}

fn select_local(
    wh: &WindowHandle<SessionHostModal>,
    modal: &Entity<SessionHostModal>,
    cx: &mut TestAppContext,
) {
    let select = modal.read_with(cx, |m, _| m.registry_select.clone());
    let value = SharedString::from(LOCAL_SELECT_VALUE);
    // SILENT-OK: window may drop after modal closes / dialog dismiss on focus restore
    let _ = wh.update(cx, |_root, window, cx| {
        select.update(cx, |s, cx_state| {
            s.set_selected_value(&value, window, cx_state);
        });
    });
}

fn set_session_path(
    wh: &WindowHandle<SessionHostModal>,
    modal: &Entity<SessionHostModal>,
    cx: &mut TestAppContext,
    value: &str,
) {
    let input_state = modal.read_with(cx, |m, _| m.session_path_input.clone());
    // SILENT-OK: window may drop after modal closes / dialog dismiss on focus restore
    let _ = wh.update(cx, |_root, window, cx| {
        input_state.update(cx, |i, cx_state| {
            i.set_value(value.to_string(), window, cx_state);
        });
    });
}

#[gpui::test]
fn seeds_local_and_blank_when_never_answered(cx: &mut TestAppContext) {
    let (_wh, modal) = build_modal(cx, None, false, vec![]);
    modal.read_with(cx, |m, cx| {
        assert!(!m.orphaned);
        assert_eq!(m.build_host(cx), Ok(LaneSessionHost::Local));
    });
}

/// A `Fresh` registry link pre-selects its own catalog entry, and
/// re-saving without touching the dropdown reproduces the same host
/// (registry id included) since the catalog target hasn't moved.
#[gpui::test]
fn seeds_the_dropdown_from_a_fresh_registry_link(cx: &mut TestAppContext) {
    let entry = ssh_entry("Build box", "vm-work");
    let current = LaneSessionHost::Ssh {
        target: "vm-work".into(),
        session_path: "/srv/app".into(),
        registry_id: Some(entry.id),
    };
    let (_wh, modal) = build_modal(cx, Some(current.clone()), false, vec![entry]);
    modal.read_with(cx, |m, cx| {
        assert!(!m.orphaned);
        assert_eq!(m.build_host(cx), Ok(current));
    });
}

/// Picking a registry entry stores its id plus the entry's current
/// target as the lane's cached value, keyed off the user's session path.
#[gpui::test]
fn picking_a_registry_entry_saves_its_id_and_target(cx: &mut TestAppContext) {
    let entry = ssh_entry("Build box", "build-box");
    let entry_id = entry.id;
    let (wh, modal) = build_modal(cx, None, false, vec![entry]);
    select_entry(&wh, &modal, cx, entry_id);
    set_session_path(&wh, &modal, cx, "/home/user/project");
    modal.read_with(cx, |m, cx| {
        assert_eq!(
            m.build_host(cx),
            Ok(LaneSessionHost::Ssh {
                target: "build-box".into(),
                session_path: "/home/user/project".into(),
                registry_id: Some(entry_id),
            })
        );
    });
}

#[gpui::test]
fn picking_a_docker_registry_entry_saves_its_id_and_container(cx: &mut TestAppContext) {
    let entry = docker_entry("Dev container", "dev-1");
    let entry_id = entry.id;
    let (wh, modal) = build_modal(cx, None, false, vec![entry]);
    select_entry(&wh, &modal, cx, entry_id);
    set_session_path(&wh, &modal, cx, "/workspace");
    modal.read_with(cx, |m, cx| {
        assert_eq!(
            m.build_host(cx),
            Ok(LaneSessionHost::Docker {
                container: "dev-1".into(),
                session_path: "/workspace".into(),
                registry_id: Some(entry_id),
            })
        );
    });
}

#[gpui::test]
fn picking_a_registry_entry_rejects_an_empty_session_path(cx: &mut TestAppContext) {
    let entry = ssh_entry("Build box", "build-box");
    let entry_id = entry.id;
    let (wh, modal) = build_modal(cx, None, false, vec![entry]);
    select_entry(&wh, &modal, cx, entry_id);
    modal.read_with(cx, |m, cx| {
        assert_eq!(
            m.build_host(cx),
            Err(SharedString::from(daruda_settings::labels::host_error(
                SessionHostError::Empty(SessionHostField::SessionPath)
            )))
        );
    });
}

#[gpui::test]
fn picking_a_registry_entry_rejects_a_session_path_that_would_escape_the_quoting(
    cx: &mut TestAppContext,
) {
    let entry = ssh_entry("Build box", "build-box");
    let entry_id = entry.id;
    let (wh, modal) = build_modal(cx, None, false, vec![entry]);
    select_entry(&wh, &modal, cx, entry_id);
    set_session_path(&wh, &modal, cx, "/srv/a\"b");
    modal.read_with(cx, |m, cx| {
        assert_eq!(
            m.build_host(cx),
            Err(SharedString::from(daruda_settings::labels::host_error(
                SessionHostError::Unsafe(SessionHostField::SessionPath)
            )))
        );
    });
}

/// A catalog with no entries offers only "Local" — nothing crashes, and
/// the modal's hint condition (`catalog.is_empty()`, read by `render`)
/// is exactly this.
#[gpui::test]
fn an_empty_catalog_only_offers_local(cx: &mut TestAppContext) {
    let (_wh, modal) = build_modal(cx, None, false, vec![]);
    modal.read_with(cx, |m, cx| {
        assert!(m.catalog.is_empty());
        assert_eq!(m.build_host(cx), Ok(LaneSessionHost::Local));
    });
}

/// The core regression guard: an `Orphaned` host (its `registry_id` no
/// longer resolves) must show the banner, but opening the modal and
/// saving immediately — without touching the dropdown — must reproduce
/// the lane's last-known value byte for byte, never Local.
#[gpui::test]
fn an_orphaned_host_shows_the_banner_and_saving_untouched_keeps_its_value(cx: &mut TestAppContext) {
    let missing_id = SessionHostId::new();
    let current = LaneSessionHost::Ssh {
        target: "cached-target".into(),
        session_path: "/srv/app".into(),
        registry_id: Some(missing_id),
    };
    let (_wh, modal) = build_modal(cx, Some(current.clone()), false, vec![]);
    modal.read_with(cx, |m, cx| {
        assert!(m.orphaned);
        assert_eq!(m.build_host(cx), Ok(current));
    });
}

/// The other half of the regression guard: a legacy free-input host
/// (`registry_id: None`) is `Unlinked`, not `Orphaned` — no banner — but
/// still must round-trip untouched on an immediate Save, since it was
/// never broken, just never registered.
#[gpui::test]
fn a_legacy_free_input_host_shows_no_banner_and_saving_untouched_keeps_its_value(
    cx: &mut TestAppContext,
) {
    let current = LaneSessionHost::Docker {
        container: "dev-1".into(),
        session_path: "/workspace".into(),
        registry_id: None,
    };
    // An unrelated catalog entry must not change the outcome.
    let unrelated = ssh_entry("Unrelated", "other-box");
    let (_wh, modal) = build_modal(cx, Some(current.clone()), false, vec![unrelated]);
    modal.read_with(cx, |m, cx| {
        assert!(!m.orphaned);
        assert_eq!(m.build_host(cx), Ok(current));
    });
}

/// A legacy/orphaned lane can still be migrated forward: explicitly
/// picking a registry entry replaces "keep current" and the saved host
/// now points at the registry going forward.
#[gpui::test]
fn a_legacy_host_can_be_migrated_to_a_registry_entry(cx: &mut TestAppContext) {
    let current = LaneSessionHost::Ssh {
        target: "old-free-text".into(),
        session_path: "/srv/app".into(),
        registry_id: None,
    };
    let entry = ssh_entry("Build box", "build-box");
    let entry_id = entry.id;
    let (wh, modal) = build_modal(cx, Some(current), false, vec![entry]);
    select_entry(&wh, &modal, cx, entry_id);
    modal.read_with(cx, |m, cx| {
        assert_eq!(
            m.build_host(cx),
            Ok(LaneSessionHost::Ssh {
                target: "build-box".into(),
                session_path: "/srv/app".into(),
                registry_id: Some(entry_id),
            })
        );
    });
}

/// Explicitly picking Local overrides the "keep current" default —
/// deliberate, unlike leaving the default untouched.
#[gpui::test]
fn explicitly_picking_local_overrides_keep_current(cx: &mut TestAppContext) {
    let current = LaneSessionHost::Ssh {
        target: "cached-target".into(),
        session_path: "/srv/app".into(),
        registry_id: None,
    };
    let (wh, modal) = build_modal(cx, Some(current), false, vec![]);
    select_local(&wh, &modal, cx);
    modal.read_with(cx, |m, cx| {
        assert_eq!(m.build_host(cx), Ok(LaneSessionHost::Local));
    });
}

/// Drives the in-modal legacy-combo notice (`has_legacy_remote_cwd`) —
/// `open_session_host_modal` computes it as `session_host.is_none() &&
/// remote_cwd.is_some()`; this only checks it round-trips into the
/// modal's own field, which the render path reads to show the banner.
#[gpui::test]
fn legacy_notice_flag_round_trips_from_the_snapshot(cx: &mut TestAppContext) {
    let (_wh, modal) = build_modal(cx, None, true, vec![]);
    modal.read_with(cx, |m, _| assert!(m.has_legacy_remote_cwd));

    let (_wh, modal) = build_modal(cx, None, false, vec![]);
    modal.read_with(cx, |m, _| assert!(!m.has_legacy_remote_cwd));
}
