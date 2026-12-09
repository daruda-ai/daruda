//! The order the project sidebar shows groups and projects in, shared by
//! every surface that arranges projects as the sidebar does: its tree, the
//! collapsed rail, drag-and-drop renumbering, and the remote app home.
//! GPUI-free.
//!
//! Top-level rows interleave groups and ungrouped projects by their shared
//! `tab_order` pool; a group's member projects follow their own `tab_order`.

use daruda_store::project::GroupId;

/// What ordering reads of one group.
#[derive(Clone, Copy, Debug)]
pub(in crate::workspace) struct GroupKey {
    pub id: GroupId,
    pub tab_order: u32,
}

/// What ordering reads of one project.
#[derive(Clone, Copy, Debug)]
pub(in crate::workspace) struct ProjectKey {
    pub group: Option<GroupId>,
    pub tab_order: u32,
}

/// One top-level row, by index into the slices [`arrange`] was given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::workspace) enum TopRow {
    /// A group and its member projects, in their order.
    Group {
        group: usize,
        members: Vec<usize>,
    },
    UngroupedProject(usize),
}

impl TopRow {
    fn tab_order(&self, groups: &[GroupKey], projects: &[ProjectKey]) -> u32 {
        match self {
            TopRow::Group { group, .. } => groups[*group].tab_order,
            TopRow::UngroupedProject(project) => projects[*project].tab_order,
        }
    }
}

/// The sidebar's top-level rows. Sorts are stable: on a `tab_order` tie a
/// group comes before an ungrouped project, and otherwise the input order
/// decides. A group without members still has its row; a project naming a
/// group that is not in `groups` has none, as the sidebar shows it nowhere.
pub(in crate::workspace) fn arrange(groups: &[GroupKey], projects: &[ProjectKey]) -> Vec<TopRow> {
    let mut rows: Vec<TopRow> = Vec::with_capacity(groups.len() + projects.len());
    for (index, group) in groups.iter().enumerate() {
        rows.push(TopRow::Group {
            group: index,
            members: members(group.id, projects),
        });
    }
    rows.extend(
        (0..projects.len())
            .filter(|&p| projects[p].group.is_none())
            .map(TopRow::UngroupedProject),
    );
    rows.sort_by_key(|row| row.tab_order(groups, projects));
    rows
}

/// The projects of `group`, by index into `projects`, in their order; ties
/// keep input order.
pub(in crate::workspace) fn members(group: GroupId, projects: &[ProjectKey]) -> Vec<usize> {
    let mut members: Vec<usize> = (0..projects.len())
        .filter(|&p| projects[p].group == Some(group))
        .collect();
    members.sort_by_key(|&p| projects[p].tab_order);
    members
}

#[cfg(test)]
mod tests;
