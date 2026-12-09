use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use daruda_store::project::LaneRef;
use gpui::{AppContext, TestAppContext};

use super::GitLock;
use crate::lane::git::GitError;

/// Every locked op reports success or failure, so the helpers below can
/// stand in for real git work without hiding the shape the lock depends on.
fn ok() -> Result<(), GitError> {
    Ok(())
}

fn failed() -> Result<(), GitError> {
    Err(GitError::NotFound)
}

/// The invariant the whole module exists for, in one pass: the lock is held
/// for exactly one op, a second claim while it is held is refused outright
/// (not queued), the release lands before the continuation runs, and the two
/// locks do not interfere.
#[gpui::test]
fn one_op_holds_the_lock_and_releases_it_before_its_continuation(cx: &mut TestAppContext) {
    let (_wh, ws) = crate::workspace::tests::build_workspace(cx);
    let target = ws.read_with(cx, |ws, _| ws.active);

    // Each op adds its own weight, so the total names exactly which ran.
    let ran = Arc::new(AtomicUsize::new(0));
    // Recorded rather than asserted inside the continuation: a panic there
    // unwinds through a gpui task instead of failing the test.
    let released_first = Arc::new(AtomicUsize::new(0));

    ws.update(cx, |ws, cx| {
        let (ran_a, released) = (ran.clone(), released_first.clone());
        ws.spawn_locked_git_work(GitLock::Index, target, cx, ok, move |ws, _, _cx| {
            if !ws.git_lock_held(GitLock::Index) {
                released.store(1, Ordering::SeqCst);
            }
            ran_a.fetch_add(1, Ordering::SeqCst);
        });
        assert!(
            ws.git_lock_held(GitLock::Index),
            "the claim stands until the op finishes"
        );
        assert!(
            !ws.git_lock_held(GitLock::Repo),
            "staging and repo locks are independent"
        );

        let ran_b = ran.clone();
        ws.spawn_locked_git_work(GitLock::Index, target, cx, ok, move |_, _, _| {
            ran_b.fetch_add(10, Ordering::SeqCst);
        });
    });
    cx.run_until_parked();

    assert_eq!(
        ran.load(Ordering::SeqCst),
        1,
        "the second claim must be refused, not queued behind the first"
    );
    assert_eq!(
        released_first.load(Ordering::SeqCst),
        1,
        "the continuation must be free to start the next op"
    );
    ws.read_with(cx, |ws, _| {
        assert!(!ws.git_lock_held(GitLock::Index), "the lock cannot leak");
    });
}

/// A workspace over a fake repo with a second lane pointed at the same
/// checkout — enough for both lanes to answer a tracking read, which is
/// what the repo lock's fan-out has to reach.
fn build_two_lane_git_workspace(
    cx: &mut TestAppContext,
) -> (crate::workspace::tests::GitFixture, LaneRef, LaneRef) {
    let fx =
        crate::workspace::tests::GitFixture::open(cx, &daruda_config::Config::default(), |repo| {
            repo
        });
    let (first, second) = fx.ws.update(cx, |ws, _| {
        let first = ws.active;
        let project = ws.active_project_mut().unwrap();
        let lane = project.lanes.iter().map(|lane| lane.id).max().unwrap() + 1;
        let path = project.lanes[0].path.clone();
        project.lanes.push(crate::lane::Lane::git(
            lane,
            path.clone(),
            Some("main".into()),
            path.clone(),
            path,
            1,
        ));
        (
            first,
            LaneRef {
                project: project.id,
                lane,
            },
        )
    });
    (fx, first, second)
}

/// What the lock claim buys: the caller never re-reads git state by hand,
/// and the reach follows from which lock it took. A repo op moves refs the
/// whole repository shares, so a sibling lane's tracking has to come back
/// fresh too — that is the ahead/behind badge nobody was updating.
#[gpui::test]
fn a_repo_op_refreshes_every_lane_and_an_index_op_only_its_own(cx: &mut TestAppContext) {
    let (fx, first, second) = build_two_lane_git_workspace(cx);
    let ws = &fx.ws;
    ws.update(cx, |ws, _| {
        for target in [first, second] {
            let git = &mut ws.lane_scoped_mut(target).git;
            git.tracking = None;
            git.worktree = None;
        }
    });

    ws.update(cx, |ws, cx| {
        ws.spawn_locked_git_work(GitLock::Index, first, cx, ok, |_, _, _| {});
    });
    cx.run_until_parked();
    ws.read_with(cx, |ws, _| {
        assert!(
            ws.lane_git_worktree(first).is_some(),
            "an index op must re-read the tree it staged into"
        );
        assert!(
            ws.lane_scoped[&first].git.tracking.is_none(),
            "an index op moves no ref, so tracking must stay untouched"
        );
        assert!(
            ws.lane_git_worktree(second).is_none(),
            "an index op must not reach a sibling lane"
        );
    });

    ws.update(cx, |ws, cx| {
        ws.spawn_locked_git_work(GitLock::Repo, first, cx, ok, |_, _, _| {});
    });
    cx.run_until_parked();
    ws.read_with(cx, |ws, _| {
        for target in [first, second] {
            assert!(
                ws.lane_scoped[&target].git.tracking.is_some(),
                "a repo op moves refs every lane shares"
            );
        }
    });
}

/// A failed op leaves the repository as it was, so re-reading it would only
/// spend a subprocess to learn nothing.
#[gpui::test]
fn a_failed_op_invalidates_nothing(cx: &mut TestAppContext) {
    let (fx, first, _second) = build_two_lane_git_workspace(cx);
    let ws = &fx.ws;
    ws.update(cx, |ws, _| {
        let git = &mut ws.lane_scoped_mut(first).git;
        git.tracking = None;
        git.worktree = None;
    });

    ws.update(cx, |ws, cx| {
        ws.spawn_locked_git_work(GitLock::Repo, first, cx, failed, |_, _, _| {});
    });
    cx.run_until_parked();
    ws.read_with(cx, |ws, _| {
        let git = &ws.lane_scoped[&first].git;
        assert!(git.tracking.is_none() && git.worktree.is_none());
        assert!(!ws.git_lock_held(GitLock::Repo), "the lock still releases");
    });
}
#[gpui::test]
fn git_refresh_health_post_write_bypasses_cooldown(cx: &mut TestAppContext) {
    use super::super::health::{ReadOrigin, ReadOutcome};
    use crate::lane::git::GitEnvironmentFailure;
    let (fx, first, second) = build_two_lane_git_workspace(cx);
    let ws = &fx.ws;
    for lock in [GitLock::Index, GitLock::Repo] {
        ws.update(cx, |ws, cx| {
            let now = cx.background_executor().now();
            let permit = ws.git.health.admit(ReadOrigin::Automatic, now).unwrap();
            ws.git.health.finish(
                permit,
                ReadOutcome::Environment(GitEnvironmentFailure::ExecutableMissing),
                now,
            );
            for target in [first, second] {
                let git = &mut ws.lane_scoped_mut(target).git;
                git.tracking = None;
                git.worktree = None;
            }
            ws.spawn_locked_git_work(lock, first, cx, ok, |_, _, _| {});
        });
        cx.run_until_parked();
        ws.read_with(cx, |ws, _| {
            assert!(!ws.git.health.is_blocked());
            assert!(ws.lane_git_worktree(first).is_some());
            for target in [first, second] {
                assert!(ws.lane_scoped[&target].git.tracking.is_some());
            }
        });
    }
}
#[gpui::test]
fn git_refresh_health_activation_during_probe_refreshes_current_lane(cx: &mut TestAppContext) {
    use super::super::health::{ReadOrigin, ReadOutcome};
    use crate::lane::git::GitEnvironmentFailure;
    let (fx, first, second) = build_two_lane_git_workspace(cx);
    let ws = &fx.ws;
    cx.update_window(fx.window.into(), |_, window, cx| {
        ws.update(cx, |ws, cx| {
            let now = cx.background_executor().now();
            let permit = ws.git.health.admit(ReadOrigin::Automatic, now).unwrap();
            ws.git.health.finish(
                permit,
                ReadOutcome::Environment(GitEnvironmentFailure::ExecutableMissing),
                now,
            );
            for target in [first, second] {
                ws.lane_scoped_mut(target).git.worktree = None;
            }
            ws.refresh_worktree_status_manual(first, cx);
            ws.activate_lane(second, window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    ws.read_with(cx, |ws, _| {
        assert!(!ws.git.health.is_blocked());
        assert!(ws.lane_git_worktree(first).is_some());
        assert!(ws.lane_git_worktree(second).is_some());
    });
}
#[gpui::test]
fn git_refresh_health_manual_intent_survives_inflight_failure(cx: &mut TestAppContext) {
    use super::super::health::ReadOrigin;
    use super::super::status::ReadRequest;
    let (fx, first, _) = build_two_lane_git_workspace(cx);
    let ws = &fx.ws;
    ws.update(cx, |ws, cx| {
        ws.lane_scoped_mut(first).git.worktree = None;
        ws.run_git_axis(
            ReadRequest {
                target: first,
                recovery_origin: Some(ReadOrigin::Automatic),
            },
            |git| &mut git.worktree_refresh,
            || Err::<(), _>(GitError::NotFound),
            |_, _, _| false,
            crate::workspace::Workspace::refresh_worktree_status,
            cx,
        );
        ws.refresh_worktree_status_manual(first, cx);
    });
    cx.run_until_parked();
    ws.read_with(cx, |ws, _| {
        assert!(!ws.git.health.is_blocked());
        assert!(ws.lane_git_worktree(first).is_some());
        assert!(!ws.lane_scoped[&first].git.manual_refresh_pending);
    });
}
