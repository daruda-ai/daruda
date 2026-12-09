use super::*;
use std::{cell::RefCell, collections::BTreeMap};

#[test]
fn profile_and_connection_names_do_not_collide() {
    assert_ne!(
        service(LEGACY_TELEGRAM_SERVICE),
        LEGACY_TELEGRAM_SERVICE,
        "tests run under a profile suffix"
    );
    assert_ne!(channel_service("work"), channel_service("personal"));
    assert_ne!(channel_service("work"), service(LEGACY_TELEGRAM_SERVICE));
}

#[test]
fn reads_are_hermetic_and_empty_values_are_missing() {
    assert!(read("test", BOT_TOKEN).is_none());
    assert!(!has_bot_token(ChannelKind::Telegram, "telegram-main"));
    assert!(bot_token(ChannelKind::Telegram, "telegram-main").is_none());
    assert!(remove_bot_token(ChannelKind::Telegram, "telegram-main").is_err());
    assert_eq!(normalize(b" \n"), None);
    assert_eq!(normalize(b" token \n"), Some("token".into()));
    assert_eq!(normalize(&[0xff]), None);
}

/// An in-memory credential store that records every mutation.
#[derive(Default)]
struct Fake {
    entries: RefCell<BTreeMap<(String, String), String>>,
    fail_writes: bool,
    mutations: RefCell<Vec<(String, String)>>,
}

impl Fake {
    fn with(entries: &[(&str, &str, &str)]) -> Self {
        let fake = Self::default();
        for (service, account, value) in entries {
            fake.entries
                .borrow_mut()
                .insert(((*service).into(), (*account).into()), (*value).into());
        }
        fake
    }

    fn get(&self, service: &str, account: &str) -> Option<String> {
        self.entries
            .borrow()
            .get(&(service.into(), account.into()))
            .cloned()
    }
}

impl Store for Fake {
    fn read(&self, service: &str, account: &str) -> Option<String> {
        self.get(service, account)
    }

    fn write(&self, service: &str, account: &str, value: &str) -> std::io::Result<()> {
        self.mutations
            .borrow_mut()
            .push((service.into(), account.into()));
        if self.fail_writes {
            return Err(std::io::Error::other("store refused the write"));
        }
        self.entries
            .borrow_mut()
            .insert((service.into(), account.into()), value.into());
        Ok(())
    }

    fn delete(&self, service: &str, account: &str) -> std::io::Result<()> {
        self.mutations
            .borrow_mut()
            .push((service.into(), account.into()));
        self.entries
            .borrow_mut()
            .remove(&(service.into(), account.into()))
            .map(drop)
            .ok_or_else(|| std::io::Error::other("no such entry"))
    }
}

const ID: &str = "telegram-main";

fn legacy() -> String {
    service(LEGACY_TELEGRAM_SERVICE)
}

fn channel() -> String {
    channel_service(ID)
}

fn legacy_untouched(store: &Fake) -> bool {
    store
        .mutations
        .borrow()
        .iter()
        .all(|(service, _)| *service != legacy())
}

#[test]
fn bot_token_lookup_falls_back_only_for_an_undeclined_telegram_channel() {
    let legacy = legacy();
    let channel = channel();
    /// Label, channel kind, stored entries, what the lookup finds.
    type Case<'a> = (
        &'a str,
        ChannelKind,
        Vec<(&'a str, &'a str, &'a str)>,
        BotToken,
    );
    let cases: &[Case] = &[
        (
            "the channel's own token wins over the legacy one",
            ChannelKind::Telegram,
            vec![
                (&channel, BOT_TOKEN, "new"),
                (&legacy, LEGACY_TELEGRAM_ACCOUNT, "old"),
            ],
            BotToken::Channel("new".into()),
        ),
        (
            "a Telegram channel without its own token uses the legacy one",
            ChannelKind::Telegram,
            vec![(&legacy, LEGACY_TELEGRAM_ACCOUNT, "old")],
            BotToken::Legacy("old".into()),
        ),
        (
            "a removed token is not replaced by the legacy one",
            ChannelKind::Telegram,
            vec![
                (&channel, LEGACY_DECLINED, "1"),
                (&legacy, LEGACY_TELEGRAM_ACCOUNT, "old"),
            ],
            BotToken::Missing,
        ),
        (
            "other kinds never read the Telegram bridge's token",
            ChannelKind::Slack,
            vec![(&legacy, LEGACY_TELEGRAM_ACCOUNT, "old")],
            BotToken::Missing,
        ),
        (
            "no token anywhere",
            ChannelKind::Telegram,
            vec![],
            BotToken::Missing,
        ),
    ];
    for (label, kind, entries, expected) in cases {
        let store = Fake::with(entries);
        assert_eq!(lookup(&store, *kind, ID), *expected, "{label}");
        assert!(
            store.mutations.borrow().is_empty(),
            "{label}: lookup writes"
        );
    }
}

#[test]
fn a_legacy_token_is_copied_forward_and_the_legacy_entry_kept() {
    let store = Fake::with(&[(&legacy(), LEGACY_TELEGRAM_ACCOUNT, "old")]);
    assert_eq!(
        bot_token_in(&store, ChannelKind::Telegram, ID).as_deref(),
        Some("old")
    );
    assert_eq!(store.get(&channel(), BOT_TOKEN).as_deref(), Some("old"));
    assert_eq!(
        store.get(&legacy(), LEGACY_TELEGRAM_ACCOUNT).as_deref(),
        Some("old")
    );
    assert!(legacy_untouched(&store));
    // The copy is now the channel's own: a later legacy edit is not followed.
    store
        .entries
        .borrow_mut()
        .insert((legacy(), LEGACY_TELEGRAM_ACCOUNT.into()), "changed".into());
    assert_eq!(
        bot_token_in(&store, ChannelKind::Telegram, ID).as_deref(),
        Some("old")
    );
}

#[test]
fn a_failed_copy_still_serves_the_legacy_token_and_retries() {
    let store = Fake {
        fail_writes: true,
        ..Fake::with(&[(&legacy(), LEGACY_TELEGRAM_ACCOUNT, "old")])
    };
    for _ in 0..2 {
        assert_eq!(
            bot_token_in(&store, ChannelKind::Telegram, ID).as_deref(),
            Some("old")
        );
    }
    assert_eq!(store.mutations.borrow().len(), 2, "each read retries");
    assert!(store.get(&channel(), BOT_TOKEN).is_none());
    assert!(legacy_untouched(&store));
}

#[test]
fn removing_a_telegram_token_declines_the_legacy_one_without_touching_it() {
    // Only the legacy token: nothing of the channel's own to delete.
    let store = Fake::with(&[(&legacy(), LEGACY_TELEGRAM_ACCOUNT, "old")]);
    remove_bot_token_in(&store, ChannelKind::Telegram, ID).unwrap();
    assert!(bot_token_in(&store, ChannelKind::Telegram, ID).is_none());
    assert_eq!(
        store.get(&legacy(), LEGACY_TELEGRAM_ACCOUNT).as_deref(),
        Some("old")
    );
    assert!(legacy_untouched(&store));

    // A copied token is deleted; the legacy one still is not served again.
    let store = Fake::with(&[
        (&channel(), BOT_TOKEN, "old"),
        (&legacy(), LEGACY_TELEGRAM_ACCOUNT, "old"),
    ]);
    remove_bot_token_in(&store, ChannelKind::Telegram, ID).unwrap();
    assert!(bot_token_in(&store, ChannelKind::Telegram, ID).is_none());
    assert!(legacy_untouched(&store));

    // A token saved after the removal is served.
    store.write(&channel(), BOT_TOKEN, "again").unwrap();
    assert_eq!(
        bot_token_in(&store, ChannelKind::Telegram, ID).as_deref(),
        Some("again")
    );
}

#[test]
fn a_refused_decline_deletes_nothing() {
    let store = Fake {
        fail_writes: true,
        ..Fake::with(&[(&channel(), BOT_TOKEN, "new")])
    };
    assert!(remove_bot_token_in(&store, ChannelKind::Telegram, ID).is_err());
    assert_eq!(store.get(&channel(), BOT_TOKEN).as_deref(), Some("new"));
}

#[test]
fn other_kinds_remove_only_their_own_token() {
    let store = Fake::with(&[(&channel_service("slack-main"), BOT_TOKEN, "x")]);
    remove_bot_token_in(&store, ChannelKind::Slack, "slack-main").unwrap();
    assert_eq!(
        *store.mutations.borrow(),
        vec![(channel_service("slack-main"), BOT_TOKEN.to_owned())]
    );
}
