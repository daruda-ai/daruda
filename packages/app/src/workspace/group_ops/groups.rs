//! The window's project groups and the counter their ids are minted from,
//! held as one value so a restore or a save cannot take one without the
//! other.

use daruda_store::project::{GroupId, SerializedGroup};

/// The left dock's groups, in the order they were created, and the next
/// [`GroupId`]. Ids come only from [`Self::add`], monotonically, so a
/// deleted group's id is not handed out again.
#[derive(Debug, Clone, Default)]
pub(in crate::workspace) struct Groups {
    list: Vec<SerializedGroup>,
    next: GroupId,
}

impl Groups {
    /// The groups and counter as the workspace record stored them.
    pub(in crate::workspace) fn restored(list: Vec<SerializedGroup>, next: GroupId) -> Self {
        Self { list, next }
    }

    /// The groups and counter for the workspace record, in the shape
    /// [`Self::restored`] takes back.
    pub(in crate::workspace) fn to_disk(&self) -> (Vec<SerializedGroup>, GroupId) {
        (self.list.clone(), self.next)
    }

    /// Mint an id and append the group `build` makes for it.
    pub(in crate::workspace) fn add(
        &mut self,
        build: impl FnOnce(GroupId) -> SerializedGroup,
    ) -> GroupId {
        let id = self.next;
        // Saturating keeps the counter monotonic at the (unreachable) edge.
        self.next = self.next.saturating_add(1);
        let group = build(id);
        debug_assert_eq!(group.id, id, "a group carries the id minted for it");
        self.list.push(group);
        id
    }

    pub(in crate::workspace) fn iter(&self) -> std::slice::Iter<'_, SerializedGroup> {
        self.list.iter()
    }

    pub(in crate::workspace) fn len(&self) -> usize {
        self.list.len()
    }

    /// The group at `index` in creation order, the index
    /// `project_order::arrange` reports rows by.
    pub(in crate::workspace) fn at(&self, index: usize) -> &SerializedGroup {
        &self.list[index]
    }

    pub(in crate::workspace) fn contains(&self, id: GroupId) -> bool {
        self.list.iter().any(|group| group.id == id)
    }

    /// Whether `id` names a group that is collapsed; `false` for no group.
    pub(in crate::workspace) fn is_collapsed(&self, id: GroupId) -> bool {
        self.list
            .iter()
            .any(|group| group.id == id && group.is_collapsed)
    }

    pub(in crate::workspace) fn get_mut(&mut self, id: GroupId) -> Option<&mut SerializedGroup> {
        self.list.iter_mut().find(|group| group.id == id)
    }

    /// Remove the group with `id`; `false` when there is none.
    pub(in crate::workspace) fn remove(&mut self, id: GroupId) -> bool {
        let before = self.list.len();
        self.list.retain(|group| group.id != id);
        self.list.len() != before
    }

    /// The id the next [`Self::add`] mints.
    #[cfg(test)]
    pub(in crate::workspace) fn next_id(&self) -> GroupId {
        self.next
    }
}

#[cfg(test)]
mod tests {
    use daruda_store::project::{GroupId, SerializedGroup};

    use super::Groups;

    fn named(id: GroupId, name: &str) -> SerializedGroup {
        SerializedGroup {
            id,
            name: name.to_string(),
            color: None,
            tab_order: 0,
            is_collapsed: false,
        }
    }

    #[test]
    fn ids_are_never_reused_after_a_remove() {
        let mut groups = Groups::default();
        let a = groups.add(|id| named(id, "a"));
        let b = groups.add(|id| named(id, "b"));
        assert!(groups.remove(b));
        assert!(!groups.remove(b), "a second remove finds nothing");
        let c = groups.add(|id| named(id, "c"));
        assert_eq!((a, b, c), (0, 1, 2));
        assert_eq!(groups.len(), 2);
        assert!(groups.contains(a) && groups.contains(c) && !groups.contains(b));
    }

    #[test]
    fn restore_and_save_carry_the_counter_with_the_list() {
        // A counter ahead of the list (its last group was deleted) survives
        // the round trip, so the deleted id is not minted again.
        let stored = vec![named(0, "a")];
        let mut groups = Groups::restored(stored.clone(), 5);
        assert_eq!(groups.to_disk(), (stored, 5));
        assert_eq!(groups.add(|id| named(id, "b")), 5);
        assert_eq!(groups.next_id(), 6);
    }

    #[test]
    fn mint_saturates_at_the_edge() {
        let mut groups = Groups::restored(Vec::new(), GroupId::MAX);
        assert_eq!(groups.add(|id| named(id, "a")), GroupId::MAX);
        assert_eq!(groups.next_id(), GroupId::MAX);
    }

    #[test]
    fn is_collapsed_names_only_a_collapsed_group() {
        let mut groups = Groups::default();
        let id = groups.add(|id| named(id, "a"));
        assert!(!groups.is_collapsed(id));
        groups.get_mut(id).unwrap().is_collapsed = true;
        assert!(groups.is_collapsed(id));
        assert!(!groups.is_collapsed(id + 1), "no group is not collapsed");
    }
}
