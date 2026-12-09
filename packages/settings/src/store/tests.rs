use super::*;
use daruda_config::ShellConfig;
use gpui::{BorrowAppContext, TestAppContext};

/// `init(cx)` is idempotent — calling it twice does not overwrite
/// an already-populated store. Mirrors the `tasks_global::init`
/// A fixture must not inherit — or overwrite — the settings of whoever
/// runs the suite. This is the guard for both halves: the read (a store
/// starts at defaults, not at the file) and the write (the patch path
/// addresses a temp file, not `config_path()`).
#[gpui::test]
fn a_test_store_never_addresses_the_developers_config(cx: &mut TestAppContext) {
    cx.update(|cx| {
        SettingsStore::init(cx);
        let store = SettingsStore::global(cx);
        assert_ne!(
            store.writer.path,
            daruda_config::config_path(),
            "a patch from a test must not land in the developer's config"
        );
        // Field-wise, because `Config` is not `PartialEq`: these are the
        // switches a real user turns on and a fixture must not see.
        let user = store.user();
        let default = Config::default();
        assert_eq!(user.telegram.enabled, default.telegram.enabled);
        assert_eq!(
            user.telegram.authorized_chat_id,
            default.telegram.authorized_chat_id
        );
        assert_eq!(
            user.orchestrator.enabled, default.orchestrator.enabled,
            "a fixture must not inherit whichever switches they have on"
        );
    });
}

/// fixture expectation that production entry + test setup both
/// call `init` without panicking on the second `set_global`.
#[gpui::test]
fn init_is_idempotent(cx: &mut TestAppContext) {
    cx.update(|cx| {
        SettingsStore::init(cx);
        // Stamp a sentinel so we can detect a clobbering second init.
        cx.update_global::<SettingsStore, _>(|store, _| {
            let mut cfg = (*store.user).clone();
            cfg.shell = ShellConfig {
                close_pane_on_exit: !cfg.shell.close_pane_on_exit,
                ..cfg.shell.clone()
            };
            store.set_user_for_testing(cfg);
        });
        let sentinel = SettingsStore::global(cx).user().shell.close_pane_on_exit;

        SettingsStore::init(cx);
        assert_eq!(
            SettingsStore::global(cx).user().shell.close_pane_on_exit,
            sentinel,
            "second init() must not clobber the existing global"
        );
    });
}

/// `observe_global` fires after `cx.update_global` returns and
/// the effect queue drains. Drains by splitting the test into
/// two `cx.update` closures — GPUI flushes effects on the
/// outer-update boundary. Guards the A2 step: workspace will
/// subscribe via this same mechanism.
#[gpui::test]
fn observe_global_fires_on_update(cx: &mut TestAppContext) {
    use std::cell::Cell;
    use std::rc::Rc;

    let count = Rc::new(Cell::new(0u32));

    let subscription = cx.update(|cx| {
        SettingsStore::init(cx);
        let count_for_cb = count.clone();
        cx.observe_global::<SettingsStore>(move |_cx| {
            count_for_cb.set(count_for_cb.get() + 1);
        })
    });

    cx.update(|cx| {
        cx.update_global::<SettingsStore, _>(|store, _| {
            let mut cfg = (*store.user).clone();
            cfg.shell.close_pane_on_exit = !cfg.shell.close_pane_on_exit;
            store.set_user_for_testing(cfg);
        });
    });

    cx.run_until_parked();
    assert_eq!(count.get(), 1, "observer must fire after update_global");
    drop(subscription);
}

#[gpui::test]
fn apply_patch_reloads_latest_file_before_writing(cx: &mut TestAppContext) {
    cx.update(|cx| {
        SettingsStore::init(cx);
        cx.update_global::<SettingsStore, _>(|store, _| {
            store.set_user_for_testing(Config::default());
            daruda_config::apply_settings_patch_to(
                &SettingsPatch::EditorFontSize(17.0),
                &store.writer.path,
            )
            .expect("external edit");

            store
                .apply_patch(SettingsPatch::TerminalFontSize(16.0))
                .expect("settings edit");

            assert_eq!(store.user().font.terminal.size, 16.0);
            assert_eq!(store.user().font.editor.size, 17.0);
            let disk = Config::load_from(&store.writer.path);
            assert_eq!(disk.font.terminal.size, 16.0);
            assert_eq!(disk.font.editor.size, 17.0);
        });
    });
}

#[gpui::test]
fn checked_patch_detects_a_disk_change_before_the_watcher_reload(cx: &mut TestAppContext) {
    cx.update(|cx| {
        SettingsStore::init(cx);
        cx.update_global::<SettingsStore, _>(|store, _| {
            store.set_user_for_testing(Config::default());
            let baseline = store.user().clone();
            std::fs::write(&store.writer.path, "[font]\nsize = 20.0\n").expect("external edit");

            let error = store
                .apply_patch_if_unchanged(SettingsPatch::TerminalFontSize(16.0), &baseline)
                .expect_err("stale cache must not hide the disk conflict");

            assert_eq!(
                error,
                daruda_config::SettingsPatchApplyError::Conflict(
                    daruda_config::SettingsFieldId::TerminalFontSize
                )
            );
            assert_eq!(store.user().font.terminal.size, 20.0);
            assert_eq!(
                Config::load_from(&store.writer.path).font.terminal.size,
                20.0
            );
        });
    });
}
