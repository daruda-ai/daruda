use super::*;
use gpui::TestAppContext;
use std::path::Path;
use tempfile::TempDir;

/// Build a Workspace rooted at `root` with a single project/lane.
/// Returns the entity plus the persistence-dir guard (bound by the
/// caller so its on-disk dir lives for the test). The `add_window`
/// handle is dropped here — the GPUI test executor keeps the entity
/// alive independently, so the returned `Entity<Workspace>` stays usable.
fn workspace_at(cx: &mut TestAppContext, root: &Path) -> (gpui::Entity<Workspace>, TempDir) {
    crate::test_support::init_gpui_component(cx);
    let config = daruda_config::Config::default();
    let project = daruda_store::project::Project::from_path(root);
    let data_dir = tempfile::tempdir().unwrap();
    let data_path = data_dir.path().to_path_buf();
    let wh = cx.add_window(|window, cx| {
        Workspace::new_with_project_for_test(&config, Some(project), data_path, window, cx)
    });
    (wh.root(cx).unwrap(), data_dir)
}

#[gpui::test]
fn recompute_for_present_lane_sets_present(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let (ws, _data_dir) = workspace_at(cx, temp.path());
    ws.update(cx, |ws, _cx| {
        let r = ws.active_ref();
        ws.recompute_availability_for(r);
        assert_eq!(
            ws.lane_for(r).unwrap().availability,
            LaneAvailability::Present
        );
        assert_eq!(
            ws.project_for(r.project).unwrap().availability,
            LaneAvailability::Present
        );
    });
}

#[gpui::test]
fn recompute_for_removed_lane_dir_sets_missing(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let (ws, _data_dir) = workspace_at(cx, temp.path());
    // Remove the lane root out from under it, then reclassify. The
    // persistence dir (`_data_dir`) is a separate tempdir and stays.
    drop(temp);
    ws.update(cx, |ws, _cx| {
        let r = ws.active_ref();
        ws.recompute_availability_for(r);
        assert_eq!(
            ws.lane_for(r).unwrap().availability,
            LaneAvailability::Missing
        );
        assert_eq!(
            ws.project_for(r.project).unwrap().availability,
            LaneAvailability::Missing
        );
    });
}

#[gpui::test]
fn recompute_all_classifies_every_lane(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let (ws, _data_dir) = workspace_at(cx, temp.path());
    ws.update(cx, |ws, _cx| {
        ws.recompute_availability();
        let r = ws.active_ref();
        assert_eq!(
            ws.lane_for(r).unwrap().availability,
            LaneAvailability::Present
        );
    });
}

#[gpui::test]
fn set_lane_availability_noop_for_unknown_ref(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let (ws, _data_dir) = workspace_at(cx, temp.path());
    ws.update(cx, |ws, _cx| {
        let bogus = LaneRef {
            project: 999,
            lane: 999,
        };
        // Must not panic and must leave existing lanes untouched.
        ws.set_lane_availability(bogus, LaneAvailability::Missing);
        let r = ws.active_ref();
        assert_eq!(
            ws.lane_for(r).unwrap().availability,
            LaneAvailability::Present
        );
    });
}
