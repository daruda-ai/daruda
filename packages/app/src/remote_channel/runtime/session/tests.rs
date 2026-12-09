use super::*;
use daruda_store::inbox::ChannelKey;

/// Telegram attributes the legacy bridge's cursor before its claim, as the
/// legacy bridge does, so its first claim continues past the old offset;
/// the others import inside the open and read nothing here.
#[test]
fn only_telegram_reads_its_history_before_the_claim() {
    for (kind, expected) in [
        (ChannelKind::Slack, None),
        (ChannelKind::Discord, None),
        (
            ChannelKind::Telegram,
            Some(InboxSeed {
                monotonic: [(ChannelKey::new("telegram"), 41)].into(),
                ..InboxSeed::default()
            }),
        ),
    ] {
        let data = tempfile::tempdir().unwrap();
        std::fs::write(
            daruda_store::telegram::telegram_state_path_in(data.path()),
            r#"{"update_offset":42}"#,
        )
        .unwrap();
        assert_eq!(
            pre_claim_seed(kind, data.path(), "bot-token").unwrap(),
            expected,
            "{kind:?}"
        );
        if expected.is_none() {
            assert_eq!(
                std::fs::read_dir(data.path()).unwrap().count(),
                1,
                "{kind:?} wrote nothing beside the legacy file"
            );
        }
    }
}

/// Open `bot` from `profile` as a worker does: attribute the legacy cursor,
/// then claim and open the shared inbox. `None` while another holds it.
fn open_from(
    locks: &std::path::Path,
    profile: &std::path::Path,
    bot: &str,
) -> Option<daruda_store::inbox::InboxStore> {
    let seed = pre_claim_seed(ChannelKind::Telegram, profile, bot)
        .unwrap()
        .unwrap();
    match crate::remote_channel::lock::claim(locks, bot) {
        crate::remote_channel::lock::Claim::Ours { _lock: lease } => {
            Some(daruda_store::inbox::InboxStore::open(lease, "test", || Ok(seed)).unwrap())
        }
        _ => None,
    }
}

/// Wait out a lease just dropped, which a forked child may still hold.
fn released(locks: &std::path::Path, bot: &str) {
    let lease = crate::test_support::once_released(
        || {
            daruda_store::inbox::InboxLease::try_acquire(
                locks,
                &crate::remote_channel::lock::digest_of(bot),
            )
        },
        |lease| matches!(lease, Ok(None)),
    )
    .unwrap()
    .unwrap();
    drop(lease);
}

/// The inbox is shared by every profile serving the bot, but each profile's
/// legacy cursor is attributed once, on its own first open: a second
/// profile's history does not move an inbox the first already started, a
/// different bot inherits nothing, and the legacy file is never rewritten.
#[test]
fn an_existing_shared_inbox_still_consumes_each_profiles_legacy_source_once() {
    let locks = tempfile::tempdir().unwrap();
    let first_profile = tempfile::tempdir().unwrap();
    let second_profile = tempfile::tempdir().unwrap();
    let source = daruda_store::telegram::telegram_state_path_in(second_profile.path());
    std::fs::write(&source, br#"{"update_offset":200}"#).unwrap();
    let bytes = std::fs::read(&source).unwrap();
    let modified = std::fs::metadata(&source).unwrap().modified().unwrap();
    let telegram = ChannelKey::new("telegram");

    let first = open_from(locks.path(), first_profile.path(), "bot-a").unwrap();
    assert!(
        open_from(locks.path(), second_profile.path(), "bot-a").is_none(),
        "held by the first profile"
    );
    drop(first);
    released(locks.path(), "bot-a");

    let second = open_from(locks.path(), second_profile.path(), "bot-a").unwrap();
    assert_eq!(second.snapshot().maximum(&telegram), Some(-1));
    drop(second);
    released(locks.path(), "bot-a");

    for _ in 0..2 {
        let changed = open_from(locks.path(), second_profile.path(), "bot-b").unwrap();
        assert_eq!(changed.snapshot().maximum(&telegram), None);
        drop(changed);
        released(locks.path(), "bot-b");
    }
    assert_eq!(std::fs::read(&source).unwrap(), bytes);
    assert_eq!(
        std::fs::metadata(&source).unwrap().modified().unwrap(),
        modified
    );
}
