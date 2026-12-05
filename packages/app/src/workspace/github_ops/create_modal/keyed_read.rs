//! A read the form makes about what is typed now: its answer is kept with
//! what it was asked for, so an answer to an earlier value is never shown
//! for a later one, and a newer read drops the one still running.

use std::time::Duration;

use gpui::{Context, Task, Window};

use super::CreatePrModal;

pub(super) struct KeyedRead<K, V> {
    /// The last answer, with what it was asked for.
    latest: Option<(K, V)>,
    /// The read in flight; replaced (so dropped) by a newer one.
    in_flight: Option<Task<()>>,
}

impl<K, V> Default for KeyedRead<K, V> {
    fn default() -> Self {
        Self {
            latest: None,
            in_flight: None,
        }
    }
}

impl<K: PartialEq, V> KeyedRead<K, V> {
    /// The answer, when it was read for `key`.
    pub(super) fn current(&self, key: &K) -> Option<&V> {
        self.latest
            .as_ref()
            .filter(|(asked, _)| asked == key)
            .map(|(_, value)| value)
    }

    /// Drop the read in flight; the last answer stays for its key.
    pub(super) fn cancel(&mut self) {
        self.in_flight = None;
    }

    fn land(&mut self, key: K, value: V) {
        self.latest = Some((key, value));
        self.in_flight = None;
    }

    #[cfg(feature = "screenshot")]
    pub(super) fn seed(&mut self, key: K, value: V) {
        self.land(key, value);
    }
}

impl CreatePrModal {
    /// Read `work` for `key` into the read `slot` names, after `delay` when
    /// typing. An older read of that slot still running is dropped.
    pub(super) fn start_keyed_read<K, V>(
        &mut self,
        slot: fn(&mut Self) -> &mut KeyedRead<K, V>,
        key: K,
        delay: Option<Duration>,
        work: impl FnOnce() -> V + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) where
        K: PartialEq + 'static,
        V: Send + 'static,
    {
        let task = cx.spawn_in(window, async move |this, cx| {
            if let Some(delay) = delay {
                cx.background_executor().timer(delay).await;
            }
            let value = cx.background_executor().spawn(async move { work() }).await;
            // SILENT-OK: the form may have closed before the answer came.
            let _ = this.update(cx, |this, cx| {
                slot(this).land(key, value);
                cx.notify();
            });
        });
        slot(self).in_flight = Some(task);
    }
}

#[cfg(test)]
mod tests {
    use super::KeyedRead;

    #[test]
    fn an_answer_shows_only_for_what_it_was_asked_for() {
        let mut read = KeyedRead::<String, u64>::default();
        assert_eq!(read.current(&"main".to_owned()), None);
        read.land("main".to_owned(), 7);
        assert_eq!(read.current(&"main".to_owned()), Some(&7));
        assert_eq!(read.current(&"dev".to_owned()), None, "another base");
        read.cancel();
        assert_eq!(read.current(&"main".to_owned()), Some(&7), "kept");
    }
}
