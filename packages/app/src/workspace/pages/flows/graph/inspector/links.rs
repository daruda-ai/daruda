//! Link candidates use the cached file plus every pending draft.
use super::model::InspectorModel;
use daruda_flow::NodeId;

impl InspectorModel {
    pub(in crate::workspace) fn link_candidates(&self) -> Option<(Vec<String>, Vec<String>)> {
        let draft = self.draft()?;
        let mut file = self.baseline.as_ref()?.file()?.clone();
        for (id, mut fields) in self.pending_fields() {
            fields.id = id.to_string();
            super::apply::node_fields(&mut file, &id, &fields);
        }
        let deps: Vec<NodeId> = draft
            .fields()
            .deps
            .iter()
            .map(|dep| NodeId::from(dep.as_str()))
            .collect();
        let found = daruda_flow::authoring::link_candidates(&file, draft.node(), &deps);
        Some((
            found.deps.into_iter().map(NodeId::into_string).collect(),
            found.outputs.into_iter().map(NodeId::into_string).collect(),
        ))
    }
}
