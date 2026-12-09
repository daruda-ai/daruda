use super::*;
use crate::remote_channel::runtime::{BotSession, SessionOwner};
use crate::remote_channel::transport::Credentials;
use daruda_store::inbox::{InboxSeed, InboxStore};
use std::time::{Duration, Instant};

/// Take `bot` free of any contention, as a worker of `handoff` does.
fn serve(root: &std::path::Path, bot: &str, handoff: &Handoff) -> SessionOwner {
    let mut turn = handoff.turn();
    let lock::Claim::Ours { _lock: lease } = crate::test_support::once_released(
        || turn.claim(root, bot, &AtomicBool::new(false)).unwrap(),
        |claim| matches!(claim, lock::Claim::Theirs),
    ) else {
        panic!("a free bot is ours to take");
    };
    owner(bot, lease, &mut turn)
}

fn owner(bot: &str, lease: daruda_store::inbox::InboxLease, turn: &mut Turn<'_>) -> SessionOwner {
    let inbox = InboxStore::open(lease, "test", || Ok(InboxSeed::default())).unwrap();
    turn.opened(bot, inbox.released());
    SessionOwner(Arc::new(BotSession::new(
        Arc::new(Credentials {
            bot: bot.into(),
            app: None,
        }),
        Arc::new(inbox),
        Default::default(),
    )))
}

fn released(owner: &SessionOwner) -> InboxReleased {
    owner.0.inbox.released()
}

/// The defect this guards: reopening while an in-flight claim still held
/// the old writer answered `Theirs`, and the worker reported its own bot
/// as held by another daruda for a whole retry delay.
#[test]
fn a_reopen_waits_for_its_own_retired_writer_instead_of_calling_it_foreign() {
    let root = tempfile::tempdir().unwrap();
    let handoff = Handoff::default();
    let serving = serve(root.path(), "bot", &handoff);
    let in_flight = serving.0.clone();
    drop(serving);
    assert!(
        matches!(lock::claim(root.path(), "bot"), lock::Claim::Theirs),
        "a clone of the retired writer still holds the lease"
    );

    let releasing = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        drop(in_flight);
    });
    let claim = handoff
        .turn()
        .claim(root.path(), "bot", &AtomicBool::new(false));
    releasing.join().unwrap();
    assert!(matches!(claim, Some(lock::Claim::Ours { .. })));
    assert!(handoff.0.lock().unwrap().is_none());
}

/// Only the connection's own writer is waited out; another holder is still
/// reported at once, and a writer for a different bot is no reason to wait.
#[test]
fn a_lease_this_connection_never_opened_is_still_someone_elses() {
    let root = tempfile::tempdir().unwrap();
    let _other = serve(root.path(), "bot", &Handoff::default());
    let handoff = Handoff::default();
    let serving = serve(root.path(), "previous-bot", &handoff);
    let _in_flight = serving.0.clone();
    drop(serving);

    let started = Instant::now();
    let claim = handoff
        .turn()
        .claim(root.path(), "bot", &AtomicBool::new(false));
    assert!(matches!(claim, Some(lock::Claim::Theirs)));
    assert!(started.elapsed() < Duration::from_secs(1));
    assert!(
        handoff.0.lock().unwrap().is_some(),
        "the other bot's release is still owed"
    );
}

/// A worker stopped while it waits leaves the writer owed, so the worker
/// replacing it waits for the same release rather than calling it foreign.
#[test]
fn stopping_ends_the_wait_and_leaves_the_writer_to_the_next_asker() {
    let root = tempfile::tempdir().unwrap();
    let handoff = Handoff::default();
    let serving = serve(root.path(), "bot", &handoff);
    let in_flight = serving.0.clone();
    drop(serving);
    assert!(
        handoff
            .turn()
            .claim(root.path(), "bot", &AtomicBool::new(true))
            .is_none()
    );

    drop(in_flight);
    let claim = handoff
        .turn()
        .claim(root.path(), "bot", &AtomicBool::new(false));
    assert!(matches!(claim, Some(lock::Claim::Ours { .. })));
}

/// A predecessor's writer that outlasts the patience is asked about again
/// later rather than waited on forever, and is never called foreign.
#[test]
fn a_writer_that_outlasts_the_patience_is_asked_again_not_called_foreign() {
    let root = tempfile::tempdir().unwrap();
    let handoff = Handoff::default();
    let serving = serve(root.path(), "bot", &handoff);
    let in_flight = serving.0.clone();
    drop(serving);
    let claim = handoff.turn().claim_within(
        root.path(),
        "bot",
        &AtomicBool::new(false),
        Duration::from_millis(50),
    );
    assert!(claim.is_none());

    drop(in_flight);
    let claim = handoff
        .turn()
        .claim(root.path(), "bot", &AtomicBool::new(false));
    assert!(matches!(claim, Some(lock::Claim::Ours { .. })));
}

/// The defect this guards: a worker replaced for a new recipient kept its
/// writer until its blocking transport call returned, and the replacement
/// read that lease as another daruda's and idled a whole retry delay. Through
/// the shared handoff it takes the bot as soon as the old writer is gone —
/// and never before, so the two never hold the inbox at once.
#[test]
fn a_replacement_takes_over_its_predecessors_writer_without_overlap() {
    let root = tempfile::tempdir().unwrap();
    let handoff = Handoff::default();
    let old = serve(root.path(), "bot", &handoff);
    let old_released = released(&old);
    // The old worker is still blocked in its session, holding its writer.
    let blocked = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        drop(old);
    });

    let replacement = handoff.clone();
    let started = Instant::now();
    let claim = replacement
        .turn()
        .claim(root.path(), "bot", &AtomicBool::new(false));
    assert!(
        matches!(claim, Some(lock::Claim::Ours { .. })),
        "the predecessor's lease is not another daruda's"
    );
    assert!(
        old_released.is_released(),
        "the replacement claimed while its predecessor still held the inbox"
    );
    assert!(started.elapsed() < Duration::from_secs(5));
    blocked.join().unwrap();
}

/// A replacement that asks while its predecessor is between taking the
/// claim and recording its writer waits for that turn, so the writer it
/// must wait out is known before it asks.
#[test]
fn a_replacement_waits_for_a_predecessor_still_opening_its_writer() {
    let root = tempfile::tempdir().unwrap();
    let handoff = Handoff::default();
    let predecessor = handoff.clone();
    let (opening, opened) = std::sync::mpsc::channel();
    let (owner_tx, owner_rx) = std::sync::mpsc::channel();
    let path = root.path().to_owned();
    let old = std::thread::spawn(move || {
        let mut turn = predecessor.turn();
        let Some(lock::Claim::Ours { _lock: lease }) =
            turn.claim(&path, "bot", &AtomicBool::new(false))
        else {
            panic!("a free bot is ours to take");
        };
        opening.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        let owner = owner("bot", lease, &mut turn);
        owner_tx.send(released(&owner)).unwrap();
        drop(turn);
        std::thread::sleep(Duration::from_millis(100));
        drop(owner);
    });

    opened.recv().unwrap();
    let claim = handoff
        .turn()
        .claim(root.path(), "bot", &AtomicBool::new(false));
    assert!(matches!(claim, Some(lock::Claim::Ours { .. })));
    assert!(owner_rx.recv().unwrap().is_released());
    old.join().unwrap();
}
