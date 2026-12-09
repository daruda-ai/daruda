//! The values a page's row buttons carry, and the numbering that keeps them
//! naming the board they were shown on. GPUI-free.

use crate::remote_channel::bridge::PaneRef;

/// Distinct from every other button value: a card's is a bare
/// `Uuid::simple` or `apv:` / `qst:` / `faq:` plus one, a listing row's
/// `lst:`, a thread root's `thr:stop:`.
const PREFIX: &str = "hom";
const SELECT: &str = "sel";
const STOP: &str = "stop";

/// What a row button asks of its pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    Select,
    Stop,
}

/// A row button's value, read back: the act, and the row of the board
/// numbered `generation` it was shown on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Tap {
    pub generation: u64,
    pub index: usize,
    pub act: Act,
}

impl Tap {
    pub(super) fn token(self) -> String {
        let act = match self.act {
            Act::Select => SELECT,
            Act::Stop => STOP,
        };
        format!("{PREFIX}:{}:{}:{act}", self.generation, self.index)
    }

    /// `None` when `data` is no row button's value.
    pub(crate) fn parse(data: &str) -> Option<Self> {
        let mut parts = data.split(':');
        if parts.next()? != PREFIX {
            return None;
        }
        let generation = parts.next()?.parse().ok()?;
        let index = parts.next()?.parse().ok()?;
        let act = match parts.next()? {
            SELECT => Act::Select,
            STOP => Act::Stop,
            _ => return None,
        };
        parts.next().is_none().then_some(Self {
            generation,
            index,
            act,
        })
    }
}

/// The generation a board's buttons carry. The page's own, apart from the
/// `/list` table's, so neither expires the other's buttons. Seeded at random
/// because a page outlives a restart on the person's screen, and bumped only
/// when the rows name other panes, so an unchanged board is not sent again.
pub(super) struct Numbering {
    generation: u64,
    panes: Vec<PaneRef>,
}

impl Default for Numbering {
    fn default() -> Self {
        Self {
            generation: uuid::Uuid::new_v4().as_u128() as u64,
            panes: Vec::new(),
        }
    }
}

impl Numbering {
    /// The generation for a board whose rows name `panes`, in order.
    pub(super) fn number(&mut self, panes: Vec<PaneRef>) -> u64 {
        if panes != self.panes {
            self.generation = self.generation.wrapping_add(1);
            self.panes = panes;
        }
        self.generation
    }
}

#[cfg(test)]
mod tests;
