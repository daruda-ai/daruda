//! What the pull request tests share: a window on a worktree that pushes
//! to a GitHub repository, pull requests in it, and a detail opened on one.

use crate::lane::git::{FakeRepo, PushTarget};
use crate::workspace::pages::Page;
use crate::workspace::pages::pull_requests::detail::{Load, PrDetailId};
use crate::workspace::tests::GitFixture;
use daruda_github::fake::FakeGh;
use daruda_github::{
    ActionsJob, CheckEntry, CheckKind, CheckRollup, CheckRun, CheckStatus, FailedCheck,
    MergeMethod, Mergeability, PrDetail, PrListItem, PrState, PrSummary, RepoId,
};
use daruda_store::project::LaneRef;
use gpui::{TestAppContext, VisualTestContext};

pub(in crate::workspace) const JOB: ActionsJob = ActionsJob { run: 11, job: 22 };

pub(in crate::workspace) fn repo() -> RepoId {
    RepoId::new("github.com", "o", "r")
}

pub(in crate::workspace) fn summary(number: u64, head: &str) -> PrSummary {
    PrSummary {
        number,
        url: format!("https://github.com/o/r/pull/{number}"),
        title: format!("PR {number}"),
        state: PrState::Open,
        head_branch: head.into(),
        cross_repo: false,
        checks: CheckRollup::Failing { failed: Some(1) },
        failed: vec![FailedCheck {
            workflow: Some("CI".into()),
            event: Some("pull_request".into()),
            name: "test".into(),
            details_url: Some("https://github.com/o/r/actions/runs/11/job/22".into()),
            job: Some(JOB),
        }],
        review: None,
        updated_at: "2026-01-01T00:00:00Z".into(),
    }
}

pub(in crate::workspace) fn item(number: u64, head: &str) -> PrListItem {
    PrListItem {
        repo: repo(),
        pr: summary(number, head),
        author: Some("alice".into()),
        head_owner: None,
        base_branch: "main".into(),
        comments: 0,
    }
}

pub(in crate::workspace) fn detail(number: u64, head: &str) -> PrDetail {
    PrDetail {
        summary: summary(number, head),
        body: "Body".into(),
        head_sha: "abc".into(),
        base_branch: "main".into(),
        author: Some("alice".into()),
        mergeability: Mergeability::Ready,
        methods: Vec::new(),
        default_method: None,
        reviewers: Vec::new(),
        checks: vec![CheckEntry {
            run: CheckRun {
                kind: CheckKind::Run,
                workflow: Some("CI".into()),
                event: Some("pull_request".into()),
                name: "test".into(),
                status: CheckStatus::Failure,
                details_url: None,
                started_at: None,
                completed_at: None,
            },
            job: Some(JOB),
            duration: None,
        }],
        checks_truncated: false,
        open_threads: 0,
        open_threads_more: false,
        viewer_can: daruda_github::ViewerCan::default()
            .with(daruda_github::Permission::Close, true)
            .with(daruda_github::Permission::Reopen, true),
        auto_merge: None,
        queue: None,
        node_id: format!("PR_{number}"),
        changed_files: None,
    }
}

/// A window whose one lane pushes `feat` to o/r, linked to PR #7, which
/// GitHub can describe, with one failing Actions job whose log it prints.
pub(in crate::workspace) fn window(cx: &mut TestAppContext) -> (GitFixture, FakeGh, LaneRef) {
    let gh = crate::test_support::fake_gh(cx);
    // Chats focused by a handoff connect; none reaches a real adapter.
    cx.update(|cx| {
        super::Workspace::fake_agent_connections_for_test(cx);
    });
    gh.set_prs(&repo(), vec![summary(7, "feat")]);
    gh.set_pr_detail(&repo(), 7, detail(7, "feat"));
    gh.set_failed_log(
        JOB,
        "job\tstep\t2026-01-01T00:00:00.0000000Z ##[group]Run cargo test\n\
         job\tstep\t2026-01-01T00:00:01.0000000Z test parse ... \u{1b}[31mFAILED\u{1b}[0m\n\
         job\tstep\t2026-01-01T00:00:02.0000000Z ##[error]Process completed with exit code 101.",
    );
    let f = GitFixture::open(cx, &daruda_config::Config::default(), |repo: FakeRepo| {
        repo.push_target(PushTarget {
            remote: "origin".into(),
            url: "git@github.com:o/r.git".into(),
            branch: "feat".into(),
            published: true,
            has_upstream: false,
            review: None,
        })
    });
    let linked = f.ws.read_with(cx, |ws, _| ws.active_ref());
    f.ws.update(cx, |ws, cx| ws.refresh_git_status(linked, cx));
    cx.run_until_parked();
    let (window, ws) = (f.window, f.ws.downgrade());
    cx.update(|cx| crate::window_registry::WindowRegistry::register(window.into(), ws, cx));
    cx.update(crate::github::PrPoller::tick);
    cx.run_until_parked();
    f.ws.update(cx, |ws, cx| ws.show_page(Page::PullRequests, cx));
    (f, gh, linked)
}

/// Click a row, as the page does, without waiting for GitHub.
pub(in crate::workspace) fn open(f: &GitFixture, item: PrListItem, cx: &mut TestAppContext) {
    let mut vcx = VisualTestContext::from_window(f.window.into(), cx);
    vcx.update(|window, cx| {
        f.ws.update(cx, |ws, cx| ws.open_pr_detail(item, window, cx));
    });
}

pub(in crate::workspace) fn id(f: &GitFixture, cx: &mut TestAppContext) -> PrDetailId {
    shown(f, cx).expect("a detail is shown").0
}

/// A detail GitHub lets merge with a merge commit or a squash, whose failed
/// checks are two jobs of run 11 and one of run 12.
pub(in crate::workspace) fn mergeable(number: u64, head: &str) -> PrDetail {
    let mut detail = detail(number, head);
    detail.methods = vec![MergeMethod::Merge, MergeMethod::Squash];
    let failed = |job: ActionsJob| {
        let mut entry = detail.checks[0].clone();
        entry.job = Some(job);
        entry
    };
    detail.checks = vec![
        failed(JOB),
        failed(ActionsJob { run: 11, job: 23 }),
        failed(ActionsJob { run: 12, job: 30 }),
    ];
    detail
}

/// The detail of #7, read, with `detail` as GitHub's answer.
pub(in crate::workspace) fn opened(
    cx: &mut TestAppContext,
    detail: PrDetail,
) -> (GitFixture, FakeGh, PrDetailId) {
    let (f, gh, _) = window(cx);
    gh.set_pr_detail(&repo(), 7, detail);
    open(&f, item(7, "feat"), cx);
    cx.run_until_parked();
    let id = id(&f, cx);
    (f, gh, id)
}

pub(in crate::workspace) fn set_github_enabled(cx: &mut TestAppContext, enabled: bool) {
    cx.update(|cx| {
        let mut config = daruda_config::Config::default();
        config.github.enabled = enabled;
        cx.global_mut::<crate::settings_store::SettingsStore>()
            .set_user_for_testing(config);
    });
}

/// The detail the page shows: its id, its number and what was read.
pub(in crate::workspace) fn shown(
    f: &GitFixture,
    cx: &mut TestAppContext,
) -> Option<(PrDetailId, u64, Load<PrDetail>)> {
    f.ws.read_with(cx, |ws, _| {
        let detail = ws.pages.pull_requests.detail()?;
        Some((detail.id(), detail.item().pr.number, detail.load().clone()))
    })
}
