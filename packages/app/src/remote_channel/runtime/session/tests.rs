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
