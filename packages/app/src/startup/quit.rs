//! The app's one quit hook: what must end, and in what order, within a
//! single deadline before the process exits.

use gpui::App;

use daruda_store::observability::error_report::{ErrorReport, ErrorSeverity};
use daruda_store::observability::log_writer::LogWriter;

use crate::agent::adapter_prep;
use crate::runs::{QUIT_FLUSH_DEADLINE, RunsHost};

/// Signal flows and adapter installs first and start the phone card edits so
/// all proceed while journals flush; then wait on the cards, the flows, and
/// the installs. GPUI gives returned quit futures little time, so every phase
/// blocks here instead.
pub(crate) fn install(cx: &mut App) {
    cx.on_app_quit(|cx| {
        run(std::time::Instant::now() + QUIT_FLUSH_DEADLINE, cx);
        async {}
    })
    .detach();
}

fn run(until: std::time::Instant, cx: &mut App) {
    // Unsent review text first: a write that cannot wait on the rest.
    crate::github::DraftStore::flush(cx);
    crate::github::LinkStore::flush(cx);
    RunsHost::quit_begin(cx);
    adapter_prep::quit_begin();
    let cards = crate::remote_channel::cards::quit::begin(cx);
    RunsHost::quit_flush(until, cx);
    cards.wait(until);
    RunsHost::quit_wait(until, cx);
    if !adapter_prep::quit_wait(until) {
        // Told to end at the start of this hook, so one still running is
        // blocked where it cannot see that (a stalled download). The next
        // preparation removes any working directory it leaves.
        LogWriter::log(
            ErrorReport::new("An adapter preparation did not end before quit")
                .severity(ErrorSeverity::Warning)
                .dedup("adapter_prep.quit_wait")
                .at(file!(), line!())
                .build(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote_channel::cards::tests::EditCapture;
    use crate::remote_channel::global::Delivery;

    /// The installed hook is what settles phone cards on quit.
    #[gpui::test]
    fn quitting_the_app_cancels_live_phone_cards(cx: &mut gpui::TestAppContext) {
        let tasks = tempfile::tempdir().unwrap();
        cx.update(|cx| {
            RunsHost::install(
                RunsHost::open(daruda_store::tasks::TaskStore::in_directory(
                    tasks.path(),
                    None,
                    "test",
                    crate::runs::no_hook(),
                )),
                cx,
            );
            let mut telegram =
                crate::remote_channel::global::test_support::install_telegram(true, Some(42), cx);
            cx.set_global(EditCapture::default());
            let (_, _answer) =
                crate::control::approval::request("Approve this".into(), Delivery::Explicit, cx);
            telegram.begin_send(10, cx).unwrap()(cx);
            install(cx);
        });
        cx.quit();
        cx.read(|cx| {
            // Latched for the rest of this test process; no test can prepare
            // an adapter, so only this hook's own wiring reads it.
            assert!(adapter_prep::quitting(), "preparations were not canceled");
            let edits = &cx.global::<EditCapture>().edits;
            assert_eq!(edits.len(), 1);
            assert_eq!(
                edits[0].label,
                crate::surface::strings::notification::card_cancelled_at_quit()
            );
        });
    }
}
